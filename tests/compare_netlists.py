#!/usr/bin/env python3
"""Compare KiCad netlists on the upstream QA projects.

Modes:
- `--semantic` (non-determinism-aware parity gate per determinism.md): parses
  kicadsexpr and kicadxml exports into canonical structures — components keyed
  by (ref, sheet path), libparts keyed by (lib, part), and nets keyed by name
  with sorted (ref, pin) node sets plus netclass sets — and diffs those. Net
  codes are checked only for name↔code isomorphism (they are assigned in
  upstream hash order and must not be compared as raw integers).
- default: compares XML net names and pin membership.
- `--full FORMAT`: compares the whole exported file instead, ignoring only the
  export date, tool version and absolute source path. Diagnostic only: raw
  line order may depend on documented upstream non-determinism
  (determinism.md), so a `--full` mismatch is not by itself a parity failure.
"""

import argparse
from collections import Counter
import difflib
import re
from pathlib import Path
import shutil
import subprocess
from tempfile import TemporaryDirectory
from xml.etree import ElementTree


def export_netlist(command, schematic, destination, timeout):
    result = subprocess.run(
        [*command, str(schematic), "--format", "kicadxml", "--output", str(destination)],
        capture_output=True,
        text=True,
        timeout=timeout,
    )
    if result.returncode:
        detail = result.stderr.strip() or result.stdout.strip()
        raise RuntimeError(f"{command[0]} exited {result.returncode}: {detail}")

    return Counter(
        (
            net.attrib["name"],
            tuple(sorted((node.attrib["ref"], node.attrib["pin"]) for node in net.findall("node"))),
        )
        for net in ElementTree.parse(destination).findall("./nets/net")
    )


# Lines that legitimately differ between two exports of the same project.
VOLATILE_LINE = re.compile(r"\(date \"\d|<date>\d|\(tool |<tool>|\(source \"/|<source>/")


def export_full(command, schematic, destination, timeout, file_format):
    result = subprocess.run(
        [*command, str(schematic), "--format", file_format, "--output", str(destination)],
        capture_output=True,
        text=True,
        timeout=timeout,
    )
    if result.returncode:
        detail = result.stderr.strip() or result.stdout.strip()
        raise RuntimeError(f"{command[0]} exited {result.returncode}: {detail}")

    return [line for line in destination.read_text().splitlines() if not VOLATILE_LINE.search(line)]


def compare_project_full(project, ki2, kicad_cli, timeout, file_format):
    with TemporaryDirectory(prefix="ki2-netlist-") as directory:
        copy = Path(directory) / project.parent.name
        shutil.copytree(project.parent, copy)
        schematic = copy / project.with_suffix(".kicad_sch").name
        if not schematic.is_file():
            raise RuntimeError(f"missing schematic {schematic.name}")

        expected = export_full(
            [kicad_cli, "sch", "export", "netlist"], schematic, copy / "upstream.net", timeout,
            file_format,
        )
        actual = export_full([ki2, "netlist"], schematic, copy / "local.net", timeout, file_format)
        return expected, actual


def compare_project(project, ki2, kicad_cli, timeout):
    with TemporaryDirectory(prefix="ki2-netlist-") as directory:
        copy = Path(directory) / project.parent.name
        shutil.copytree(project.parent, copy)
        schematic = copy / project.with_suffix(".kicad_sch").name
        if not schematic.is_file():
            raise RuntimeError(f"missing schematic {schematic.name}")

        expected = export_netlist(
            [kicad_cli, "sch", "export", "netlist"], schematic, copy / "upstream.xml", timeout
        )
        actual = export_netlist([ki2, "netlist"], schematic, copy / "local.xml", timeout)
        return expected, actual


# ---------------------------------------------------------------------------
# --semantic mode: canonical semantic structures per determinism.md
# ---------------------------------------------------------------------------

def sexpr_parse(text):
    """Parse a KiCad S-expression document into nested Python lists.

    Quoted strings become Python strings; bare atoms stay strings; the
    distinction does not matter for the tagged extraction below.
    """
    tokens = []
    index, length = 0, len(text)
    while index < length:
        char = text[index]
        if char in " \t\r\n":
            index += 1
        elif char == "(":
            tokens.append("(")
            index += 1
        elif char == ")":
            tokens.append(")")
            index += 1
        elif char == '"':
            index += 1
            chunks = []
            while index < length:
                char = text[index]
                if char == "\\" and index + 1 < length:
                    chunks.append(text[index + 1])
                    index += 2
                elif char == '"':
                    index += 1
                    break
                else:
                    chunks.append(char)
                    index += 1
            tokens.append(("str", "".join(chunks)))
        else:
            start = index
            while index < length and text[index] not in " \t\r\n()\"":
                index += 1
            tokens.append(("str", text[start:index]))

    def parse_from(position):
        items = []
        while position < len(tokens):
            token = tokens[position]
            if token == "(":
                value, position = parse_from(position + 1)
                items.append(value)
            elif token == ")":
                return items, position + 1
            else:
                items.append(token[1])
                position += 1
        return items, position

    document, _ = parse_from(0)
    return document


def sexpr_children(node, tag):
    """All direct sub-lists of `node` whose head atom equals `tag`."""
    return [child for child in node if isinstance(child, list) and child and child[0] == tag]


def sexpr_atom(node, tag, default=""):
    """The first plain string after the `tag` head, e.g. (ref \"C24\") -> C24."""
    for child in sexpr_children(node, tag):
        atoms = [item for item in child[1:] if isinstance(item, str)]
        if atoms:
            return atoms[0]
        return default
    return default


def canonical_from_xml(path):
    root = ElementTree.parse(path)
    return canonical_from_parts(
        components=root.findall("./components/comp"),
        libparts=root.findall("./libparts/libpart"),
        nets=root.findall("./nets/net"),
        xml=True,
    )


def canonical_from_sexpr(path):
    document = sexpr_parse(path.read_text())
    export = document[0] if document and isinstance(document[0], list) else document
    components = sexpr_children(export, "comp") if not sexpr_children(export, "components") else sexpr_children(sexpr_children(export, "components")[0], "comp")
    libparts_node = sexpr_children(export, "libparts")
    libparts = sexpr_children(libparts_node[0], "libpart") if libparts_node else []
    nets_node = sexpr_children(export, "nets")
    nets = sexpr_children(nets_node[0], "net") if nets_node else []
    return canonical_from_parts(components, libparts, nets, xml=False)


def split_classes(raw):
    """A net's class list is compared as a set per determinism.md (upstream
    appends duplicate Default entries and orders by netclass priority)."""
    return frozenset(part for part in raw.split(",") if part)


def canonical_from_parts(components, libparts, nets, xml):
    canon_components = {}
    for comp in components:
        if xml:
            ref = comp.attrib.get("ref", "")
            value = (comp.findtext("value") or "").strip()
            footprint = (comp.findtext("footprint") or "").strip()
            fields = {
                field.attrib.get("name", ""): (field.text or "").strip()
                for field in comp.findall("./fields/field")
            }
            properties = {
                prop.attrib.get("name", ""): prop.attrib.get("value", "")
                for prop in comp.findall("property")
            }
            libsource = comp.find("libsource")
            lib_part = (
                libsource.attrib.get("lib", ""),
                libsource.attrib.get("part", ""),
                libsource.attrib.get("description", ""),
            ) if libsource is not None else ("", "", "")
            sheetpath = comp.find("sheetpath")
            sheet_names = sheetpath.attrib.get("names", "") if sheetpath is not None else ""
            sheet_tstamps = sheetpath.attrib.get("tstamps", "") if sheetpath is not None else ""
            comp_tstamps = (comp.findtext("tstamps") or "").strip()
            units = {
                unit.attrib.get("name", ""): sorted(pin.attrib.get("num", "") for pin in unit.findall("./pins/pin"))
                for unit in comp.findall("./units/unit")
            }
        else:
            ref = sexpr_atom(comp, "ref")
            value = sexpr_atom(comp, "value")
            footprint = sexpr_atom(comp, "footprint")
            fields = {}
            for fields_node in sexpr_children(comp, "fields"):
                for field in sexpr_children(fields_node, "field"):
                    fields[sexpr_atom(field, "name")] = sexpr_atom(field, "value")
            properties = {}
            for prop in sexpr_children(comp, "property"):
                properties[sexpr_atom(prop, "name")] = sexpr_atom(prop, "value")
            libsource = sexpr_children(comp, "libsource")
            lib_part = (
                sexpr_atom(libsource[0], "lib"),
                sexpr_atom(libsource[0], "part"),
                sexpr_atom(libsource[0], "description"),
            ) if libsource else ("", "", "")
            sheetpath = sexpr_children(comp, "sheetpath")
            sheet_names = sexpr_atom(sheetpath[0], "names") if sheetpath else ""
            sheet_tstamps = sexpr_atom(sheetpath[0], "tstamps") if sheetpath else ""
            comp_tstamps = sexpr_atom(comp, "tstamps")
            units = {}
            for units_node in sexpr_children(comp, "units"):
                for unit in sexpr_children(units_node, "unit"):
                    pin_numbers = []
                    for pins_node in sexpr_children(unit, "pins"):
                        for pin in sexpr_children(pins_node, "pin"):
                            pin_numbers.append(sexpr_atom(pin, "num"))
                    units[sexpr_atom(unit, "name")] = sorted(pin_numbers)

        key = (ref, sheet_names)
        record = {
            "value": value,
            "footprint": footprint,
            "fields": fields,
            "properties": properties,
            "libsource": lib_part,
            "sheetpath_tstamps": sheet_tstamps,
            "tstamps": comp_tstamps,
            "units": units,
        }
        if key in canon_components and canon_components[key] != record:
            raise RuntimeError(f"conflicting component records for {key}")
        canon_components[key] = record

    canon_libparts = {}
    for libpart in libparts:
        if xml:
            lib = libpart.attrib.get("lib", "")
            part = libpart.attrib.get("part", "")
            fields = {
                field.attrib.get("name", ""): (field.text or "").strip()
                for field in libpart.findall("./fields/field")
            }
            pins = sorted(
                (pin.attrib.get("num", ""), pin.attrib.get("name", ""), pin.attrib.get("type", ""))
                for pin in libpart.findall("./pins/pin")
            )
        else:
            lib = sexpr_atom(libpart, "lib")
            part = sexpr_atom(libpart, "part")
            fields = {}
            for fields_node in sexpr_children(libpart, "fields"):
                for field in sexpr_children(fields_node, "field"):
                    fields[sexpr_atom(field, "name")] = sexpr_atom(field, "value")
            pins = []
            for pins_node in sexpr_children(libpart, "pins"):
                for pin in sexpr_children(pins_node, "pin"):
                    pins.append((sexpr_atom(pin, "num"), sexpr_atom(pin, "name"), sexpr_atom(pin, "type")))
            pins.sort()
        canon_libparts[(lib, part)] = {"fields": fields, "pins": pins}

    canon_nets = {}
    code_to_names = {}
    for net in nets:
        if xml:
            name = net.attrib.get("name", "")
            classes = split_classes(net.attrib.get("class", ""))
            nodes = sorted(
                (
                    node.attrib.get("ref", ""),
                    node.attrib.get("pin", ""),
                    node.attrib.get("pinfunction", ""),
                    node.attrib.get("pintype", ""),
                )
                for node in net.findall("node")
            )
            code = net.attrib.get("code", "")
        else:
            name = sexpr_atom(net, "name")
            classes = split_classes(sexpr_atom(net, "class"))
            nodes = []
            for node in sexpr_children(net, "node"):
                nodes.append(
                    (
                        sexpr_atom(node, "ref"),
                        sexpr_atom(node, "pin"),
                        sexpr_atom(node, "pinfunction"),
                        sexpr_atom(node, "pintype"),
                    )
                )
            nodes.sort()
            code = sexpr_atom(net, "code")

        record = {"nodes": nodes, "classes": classes}
        if name in canon_nets and canon_nets[name] != record:
            raise RuntimeError(f"conflicting net records for {name}")
        canon_nets[name] = record
        code_to_names.setdefault(code, set()).add(name)

    # Net-code isomorphism: upstream assigns codes in hash order, so codes are
    # never compared as integers; only require each code to name exactly one
    # net (a bijection), which any two exports must satisfy independently.
    non_bijection = {code: names for code, names in code_to_names.items() if len(names) > 1}

    return {"components": canon_components, "libparts": canon_libparts, "nets": canon_nets, "non_bijection": non_bijection}


def diff_canonical(expected, actual):
    lines = []
    expected_components, actual_components = expected["components"], actual["components"]
    for key in sorted(set(expected_components) - set(actual_components)):
        lines.append(f"  missing component {key}")
    for key in sorted(set(actual_components) - set(expected_components)):
        lines.append(f"  extra component {key}")
    for key in sorted(set(expected_components) & set(actual_components)):
        if expected_components[key] != actual_components[key]:
            lines.append(f"  component {key} differs:")
            for field in sorted(expected_components[key]):
                if expected_components[key][field] != actual_components[key][field]:
                    lines.append(f"    {field}: expected {expected_components[key][field]!r}, actual {actual_components[key][field]!r}")

    for key in sorted(set(expected["libparts"]) - set(actual["libparts"])):
        lines.append(f"  missing libpart {key}")
    for key in sorted(set(actual["libparts"]) - set(expected["libparts"])):
        lines.append(f"  extra libpart {key}")
    for key in sorted(set(expected["libparts"]) & set(actual["libparts"])):
        if expected["libparts"][key] != actual["libparts"][key]:
            lines.append(f"  libpart {key} differs: expected {expected['libparts'][key]!r}, actual {actual['libparts'][key]!r}")

    expected_nets, actual_nets = expected["nets"], actual["nets"]
    for name in sorted(set(expected_nets) - set(actual_nets)):
        lines.append(f"  missing net {name}")
    for name in sorted(set(actual_nets) - set(expected_nets)):
        lines.append(f"  extra net {name}")
    for name in sorted(set(expected_nets) & set(actual_nets)):
        expected_nodes = set(expected_nets[name]["nodes"])
        actual_nodes = set(actual_nets[name]["nodes"])
        if expected_nodes != actual_nodes:
            missing = sorted(expected_nodes - actual_nodes)
            extra = sorted(actual_nodes - expected_nodes)
            lines.append(f"  net {name} nodes differ: {len(missing)} missing, {len(extra)} extra")
            for node in missing[:4]:
                lines.append(f"    expected {node}")
            for node in extra[:4]:
                lines.append(f"    actual {node}")
        if expected_nets[name]["classes"] != actual_nets[name]["classes"]:
            lines.append(
                f"  net {name} classes differ: expected {sorted(expected_nets[name]['classes'])},"
                f" actual {sorted(actual_nets[name]['classes'])}"
            )

    if expected["non_bijection"]:
        lines.append(f"  upstream net codes are not a bijection: {expected['non_bijection']}")
    if actual["non_bijection"]:
        lines.append(f"  ki2 net codes are not a bijection: {actual['non_bijection']}")
    return lines


def compare_project_semantic(project, ki2, kicad_cli, timeout, file_formats):
    with TemporaryDirectory(prefix="ki2-netlist-") as directory:
        copy = Path(directory) / project.parent.name
        shutil.copytree(project.parent, copy)
        schematic = copy / project.with_suffix(".kicad_sch").name
        if not schematic.is_file():
            raise RuntimeError(f"missing schematic {schematic.name}")

        differences = []
        for file_format in file_formats:
            expected_path = copy / f"upstream.{file_format}"
            actual_path = copy / f"local.{file_format}"
            export_full(
                [kicad_cli, "sch", "export", "netlist"], schematic, expected_path, timeout,
                file_format,
            )
            export_full([ki2, "netlist"], schematic, actual_path, timeout, file_format)
            if file_format == "kicadsexpr":
                expected = canonical_from_sexpr(expected_path)
                actual = canonical_from_sexpr(actual_path)
            else:
                expected = canonical_from_xml(expected_path)
                actual = canonical_from_xml(actual_path)
            for line in diff_canonical(expected, actual):
                differences.append(f"[{file_format}] {line}")
        return differences


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument(
        "qa_dir", nargs="?", type=Path,
        default=Path(__file__).resolve().parent / "upstream/kicad/qa/data/eeschema",
        help="override the bundled KiCad schematic fixture directory",
    )
    parser.add_argument("--ki2", default="target/debug/ki2")
    parser.add_argument("--kicad-cli", default="kicad-cli")
    parser.add_argument("--timeout", type=float, default=60, help="seconds per export")
    parser.add_argument(
        "--full",
        metavar="FORMAT",
        choices=["kicadsexpr", "kicadxml"],
        help="compare whole exported files in this format (diagnostic only)",
    )
    parser.add_argument(
        "--semantic",
        action="store_true",
        help="compare canonical semantic structures (components, libparts, nets) per determinism.md",
    )
    parser.add_argument("--only", help="compare only the project with this directory name")
    args = parser.parse_args()

    ki2 = shutil.which(args.ki2)
    kicad_cli = shutil.which(args.kicad_cli)
    if not ki2 or not kicad_cli:
        parser.error("build ki2 and supply paths to both binaries")
    # Subprocesses use absolute paths so this also works with relative options.
    ki2 = str(Path(ki2).resolve())
    kicad_cli = str(Path(kicad_cli).resolve())

    projects = sorted((args.qa_dir / "netlists").glob("*/*.kicad_pro"))
    if args.only:
        projects = [project for project in projects if project.parent.name == args.only]
    if not projects:
        parser.error(f"no QA netlist projects found under {args.qa_dir / 'netlists'}")

    matched = 0
    for project in projects:
        name = project.parent.name
        if args.full:
            try:
                expected, actual = compare_project_full(
                    project, ki2, kicad_cli, args.timeout, args.full
                )
            except (OSError, RuntimeError, subprocess.TimeoutExpired) as error:
                print(f"{name}: {error}", flush=True)
                continue

            diff = [
                line
                for line in difflib.unified_diff(expected, actual, "kicad", "ki2", n=0, lineterm="")
                if line[:1] in "+-" and not line.startswith(("+++", "---"))
            ]
            if not diff:
                matched += 1
                print(f"{name}: identical ({len(expected)} lines)", flush=True)
            else:
                print(f"{name}: {len(diff)} differing lines", flush=True)
                for line in diff[:8]:
                    print(f"  {line.strip()}")
            continue

        if args.semantic:
            try:
                differences = compare_project_semantic(
                    project, ki2, kicad_cli, args.timeout, ["kicadsexpr", "kicadxml"]
                )
            except (OSError, RuntimeError, subprocess.TimeoutExpired, ElementTree.ParseError) as error:
                print(f"{name}: {error}", flush=True)
                continue

            if not differences:
                matched += 1
                print(f"{name}: semantic match", flush=True)
            else:
                print(f"{name}: {len(differences)} semantic differences", flush=True)
                for line in differences[:8]:
                    print(line)
            continue

        try:
            expected, actual = compare_project(project, ki2, kicad_cli, args.timeout)
        except (OSError, RuntimeError, subprocess.TimeoutExpired, ElementTree.ParseError) as error:
            print(f"{name}: {error}", flush=True)
            continue

        if expected == actual:
            matched += 1
            print(f"{name}: match ({sum(expected.values())} nets)", flush=True)
        else:
            missing = expected - actual
            extra = actual - expected
            print(f"{name}: {sum(missing.values())} missing, {sum(extra.values())} extra net records")
            for label, records in [("expected", missing), ("actual", extra)]:
                for net_name, pins in sorted(records)[:5]:
                    print(f"  {label} {net_name}: {pins}")

    print(f"{matched}/{len(projects)} projects match")
    return int(matched != len(projects))


if __name__ == "__main__":
    raise SystemExit(main())
