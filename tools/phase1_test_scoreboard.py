#!/usr/bin/env python3
"""Phase 1 upstream Boost test scoreboard.

Classifies all upstream KiCad eeschema Boost test cases bundled under
tests/upstream/kicad/qa/tests/eeschema/ against:
  1. Phase 1 CLI scope (validate, erc, non-SPICE netlist, bom, python-bom),
  2. Phase 1 reachability output from tools/phase1_reachability.py
     (--reachability-json or fallback PHASE1_REACHABILITY.md), and
  3. Existing coverage mapped in TEST_PARITY.md.

Intended as a read-only progress gauge and domain-focus tool, NOT a TDD queue.
"""

import argparse
import glob
import json
import os
import re
from collections import Counter, defaultdict

# Explicit out-of-scope file patterns for Phase 1 (validate, erc, non-SPICE netlist, bom).
# Each tuple is (regex matching path relative to qa/tests/eeschema/, reason).
OUT_OF_SCOPE_FILES = [
    (r"^sch_io/(altium|geda|pads|eagle|easyeda|cadstar|ltspice)/", "out-of-scope: third-party CAD importer"),
    (r"^test_eagle_plugin\.cpp$", "out-of-scope: third-party CAD importer"),
    (r"^test_symbol_import_manager\.cpp$", "out-of-scope: third-party CAD importer"),
    (r"^test_remote_symbol_", "out-of-scope: remote/HTTP symbol download"),
    (r"^test_annotation_", "out-of-scope: interactive annotation"),
    (r"^test_issue226(20|51)_.*annotation\.cpp$", "out-of-scope: interactive annotation"),
    (r"^test_sch_reference_list\.cpp$", "out-of-scope: interactive annotation"),
    (r"^test_save_load_schematic\.cpp$", "out-of-scope: schematic writer / save"),
    (r"^test_saveas_copy_subsheets\.cpp$", "out-of-scope: schematic writer / save-as"),
    (r"^test_history_autosave_legacy\.cpp$", "out-of-scope: editor autosave / history"),
    (r"^test_design_block_duplicate\.cpp$", "out-of-scope: editor design-block save"),
    (r"^test_.*clipboard_export\.cpp$", "out-of-scope: GUI clipboard export"),
    (r"^test_autoplace_fields\.cpp$", "out-of-scope: GUI field autoplacement"),
    (r"^test_ee_grid_helper\.cpp$", "out-of-scope: GUI grid helper"),
    (r"^test_issue20173_paste_subsheet\.cpp$", "out-of-scope: GUI paste action"),
    (r"^test_issue22864_align_sheet_pins\.cpp$", "out-of-scope: GUI sheet-pin alignment"),
    (r"^test_junction_place\.cpp$", "out-of-scope: GUI junction placement"),
    (r"^test_pin_stacked_layout\.cpp$", "out-of-scope: GUI pin layout"),
    (r"^test_pin_text_overlap\.cpp$", "out-of-scope: GUI text overlap"),
    (r"^test_sch_commit\.cpp$", "out-of-scope: editor undo/commit"),
    (r"^test_sch_rule_area_destruction\.cpp$", "out-of-scope: GUI object-lifetime"),
    (r"^test_shape_corner_radius\.cpp$", "out-of-scope: GUI shape geometry"),
    (r"^test_symbol_library_manager\.cpp$", "out-of-scope: symbol editor buffer"),
    (r"^test_symbol_library_parse_error\.cpp$", "out-of-scope: symbol editor save guard"),
    (r"^test_module\.cpp$", "out-of-scope: test harness entrypoint"),
]

# Domain grouping for Phase 1 in-scope files.
DOMAIN_RULES = [
    (r"^erc/", "erc"),
    (r"netlist|incremental_netlister", "netlist"),
    (r"connectivity|resolve_drivers|bus_|crossing_label|junction|nc_pin|label_bus|issue18119|issue18299|issue23058|issue23143", "connectivity"),
    (r"netclass|issue16915", "netclass"),
    (r"sheet|hierarchy|flat_hierarchy|multi_top_level|issue22576|issue22938|issue23403|project_name_instances|legacy_load|legacy_power|schematic", "loader_hierarchy"),
    (r"symbol|lib_part|pin|stacked_pin|issue22286", "symbol_and_library"),
    (r"rtree|label_bounding_box|textbox|table|group|ee_item|biu", "model_and_rtree"),
]

TEST_CASE_RE = re.compile(
    r"\bBOOST_(?:AUTO|FIXTURE)_TEST_CASE\s*\(\s*([A-Za-z_]\w*)"
)


def load_reachable_classes(reach_json_path, reach_md_path):
    """Return set of Phase 1 reachable C++ class names."""
    classes = set()
    if reach_json_path and os.path.isfile(reach_json_path):
        data = json.load(open(reach_json_path, encoding="utf-8"))
        for node in data.get("union", []):
            if "::" in node:
                classes.add(node.split("::")[-2])
        return classes
    if reach_md_path and os.path.isfile(reach_md_path):
        text = open(reach_md_path, encoding="utf-8").read()
        # Only read sections before "## Defined in eeschema/ but NOT Phase-1 reachable"
        cut = text.find("## Defined in eeschema/ but NOT Phase-1 reachable")
        if cut >= 0:
            text = text[:cut]
        for m in re.finditer(r"`([A-Z][A-Za-z0-9_]+)`×\d+", text):
            cls = m.group(1)
            if not cls.startswith(("SIM_", "SPICE_", "KIBIS", "IBIS")) and cls != "IbisParser":
                classes.add(cls)
    return classes


def load_test_parity_map(parity_md_path):
    """Parse TEST_PARITY.md into (file_status, case_status) dicts."""
    file_status = {}
    case_status = {}
    if not os.path.isfile(parity_md_path):
        return file_status, case_status
    for line in open(parity_md_path, encoding="utf-8"):
        if not line.startswith("|"):
            continue
        parts = [p.strip() for p in line.split("|")[1:-1]]
        if len(parts) < 2:
            continue
        col0, status = parts[0], parts[1].lower()
        if status not in ("equivalent", "partial", "blocked", "missing", "out of scope") and not status.startswith("out of scope"):
            continue
        # Extract all `file.cpp::Case` or `file.cpp` mentions in column 0
        for m in re.finditer(r"`([A-Za-z0-9_./-]+\.cpp)(?:::([A-Za-z0-9_]+))?`", col0):
            fname, cname = m.group(1), m.group(2)
            if cname:
                case_status[(fname, cname)] = status
            else:
                file_status[fname] = status
        # Also catch `/ ::CaseName` shorthand on the same row
        base_file = re.search(r"`([A-Za-z0-9_./-]+\.cpp)::", col0)
        if base_file:
            fname = base_file.group(1)
            for m in re.finditer(r"::([A-Za-z0-9_]+)`", col0):
                case_status[(fname, m.group(1))] = status
    return file_status, case_status


def strip_comments(text):
    text = re.sub(r"//[^\n]*", "", text)
    text = re.sub(r"/\*.*?\*/", "", text, flags=re.S)
    return text


def classify_domain(rel_path):
    for pat, dom in DOMAIN_RULES:
        if re.search(pat, rel_path):
            return dom
    return "other"


def out_of_scope_reason(rel_path):
    for pat, reason in OUT_OF_SCOPE_FILES:
        if re.search(pat, rel_path):
            return reason
    return None


def main():
    ap = argparse.ArgumentParser(description=__doc__)
    ap.add_argument("--tests-dir", default="tests/upstream/kicad/qa/tests/eeschema")
    ap.add_argument("--reachability-json", default="")
    ap.add_argument("--reachability-md", default="PHASE1_REACHABILITY.md")
    ap.add_argument("--test-parity", default="TEST_PARITY.md")
    ap.add_argument("--out-tsv", default="")
    args = ap.parse_args()

    reach_classes = load_reachable_classes(args.reachability_json, args.reachability_md)
    file_status, case_status = load_test_parity_map(args.test_parity)

    cpp_files = sorted(glob.glob(os.path.join(args.tests_dir, "**", "*.cpp"), recursive=True))
    rows = []
    status_counts = Counter()
    oos_reasons = Counter()
    domain_gaps = defaultdict(list)

    for path in cpp_files:
        rel = os.path.relpath(path, args.tests_dir)
        raw = open(path, encoding="utf-8", errors="replace").read()
        cleaned = strip_comments(raw)
        cases = TEST_CASE_RE.findall(cleaned)
        if not cases:
            continue

        matched_classes = sorted(
            cls for cls in reach_classes
            if re.search(rf"\b{re.escape(cls)}\b", cleaned)
        )
        oos = out_of_scope_reason(rel)
        domain = classify_domain(rel)

        for case in cases:
            mapped = case_status.get((rel, case)) or case_status.get((os.path.basename(rel), case)) or file_status.get(rel) or file_status.get(os.path.basename(rel))
            if oos:
                st = "out-of-scope"
                detail = oos
                oos_reasons[oos] += 1
            elif mapped and mapped.startswith("out of scope"):
                st = "out-of-scope"
                detail = "out-of-scope: marked in TEST_PARITY.md"
                oos_reasons[detail] += 1
            elif mapped == "equivalent":
                st = "covered"
                detail = domain
            elif mapped == "partial":
                st = "partial"
                detail = domain
            else:
                st = "gap"
                detail = domain
                domain_gaps[domain].append((rel, case))

            status_counts[st] += 1
            rows.append((rel, case, st, detail, ",".join(matched_classes[:8])))

    total = len(rows)
    in_scope = total - status_counts["out-of-scope"]
    print(f"Upstream Boost cases scanned: {total} (across {len(cpp_files)} .cpp files)")
    print(f"  out-of-scope (Phase 1): {status_counts['out-of-scope']}")
    print(f"  Phase 1 in-scope:       {in_scope}")
    print(f"    covered (equivalent): {status_counts['covered']}")
    print(f"    partial:              {status_counts['partial']}")
    print(f"    gap (uncovered):      {status_counts['gap']}")
    print("\nOut-of-scope breakdown:")
    for reason, cnt in oos_reasons.most_common():
        print(f"  {cnt:4d}  {reason}")
    print("\nPhase 1 uncovered gaps by domain:")
    for dom, items in sorted(domain_gaps.items(), key=lambda kv: -len(kv[1])):
        by_file = Counter(f for f, _ in items)
        top_files = ", ".join(f"{f}({n})" for f, n in by_file.most_common(5))
        print(f"  {dom:20s}: {len(items):3d}  [{top_files}]")

    if args.out_tsv:
        with open(args.out_tsv, "w", encoding="utf-8") as fh:
            fh.write("file\tcase\tstatus\tdetail\tphase1_classes\n")
            for r in rows:
                fh.write("\t".join(r) + "\n")
        print(f"\nWrote {args.out_tsv} ({len(rows)} rows)")


if __name__ == "__main__":
    main()
