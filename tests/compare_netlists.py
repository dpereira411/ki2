#!/usr/bin/env python3
"""Compare KiCad XML net names and pin membership on the upstream QA projects."""

import argparse
from collections import Counter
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
    parser.add_argument("qa_dir", type=Path, help="KiCad qa/data/eeschema directory")
    parser.add_argument("--ki2", default="target/debug/ki2")
    parser.add_argument("--kicad-cli", default="kicad-cli")
    parser.add_argument("--timeout", type=float, default=60, help="seconds per export")
    args = parser.parse_args()

    ki2 = shutil.which(args.ki2)
    kicad_cli = shutil.which(args.kicad_cli)
    if not ki2 or not kicad_cli:
        parser.error("build ki2 and supply paths to both binaries")
    # Subprocesses use absolute paths so this also works with relative options.
    ki2 = str(Path(ki2).resolve())
    kicad_cli = str(Path(kicad_cli).resolve())

    projects = sorted((args.qa_dir / "netlists").glob("*/*.kicad_pro"))
    if not projects:
        parser.error(f"no QA netlist projects found under {args.qa_dir / 'netlists'}")

    matched = 0
    for project in projects:
        name = project.parent.name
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
