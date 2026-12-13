#!/usr/bin/env python3
"""Compare KiCad netlists on the upstream QA projects.

By default this compares XML net names and pin membership. With --full FORMAT it compares the
whole exported file instead, ignoring only the export date, tool version and absolute source path.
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
        help="compare whole exported files in this format",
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
