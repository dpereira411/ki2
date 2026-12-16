#![allow(clippy::approx_constant)]
#![allow(unused_imports)]

mod support;
#[path = "support/integration.rs"]
mod integration;

use integration::{
    bom_fixture, env_lock, fixture, init_git_repo_with_head, ki2_binary, ki2_command, temp_dir_path,
    temp_schematic,
};
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::{Mutex, MutexGuard, OnceLock};
use std::time::{SystemTime, UNIX_EPOCH};
use std::{env, fs};

use ki2::core::SchematicProject;
use ki2::diagnostic::{DiagnosticKind, Severity};
use ki2::erc;
use ki2::error::Error;
use ki2::loader::{DrawingSheetSource, load_schematic_tree};
use ki2::model::{
    EmbeddedFileType, FieldAutoplacement, FillType, Group, LabelKind, LabelShape, LabelSpin,
    LineKind, MirrorAxis, PropertyKind, ResolvedSimLibrary, ResolvedSimModelKind, SchItem,
    ShapeKind, SheetPinShape, SheetSide, SimLibraryKind, SimLibrarySource, SimModelOrigin,
    SimValueBinding, StrokeStyle, TextHJustify, TextKind, TextVJustify,
};
use ki2::netlist::render_reduced_xml_netlist;
use ki2::parser::parse_schematic_file;
use ki2::sim::{
    SimLibraryContent, classify_symbol_sim_library_kind, collect_symbol_sim_library_sources,
    load_symbol_sim_library_content, resolve_symbol_sim_library, resolve_symbol_sim_library_source,
    resolve_symbol_sim_model,
};
use uuid::Uuid;

#[test]
fn sheet_variant_in_bom_respects_20260306_fix_boundary() {
    let old_src = r#"(kicad_sch
  (version 20260305)
  (generator "eeschema")
  (uuid "63000000-0000-0000-0000-00000000002b")
  (sheet
    (at 0 0)
    (size 20 10)
    (property "Sheetname" "Child")
    (property "Sheetfile" "child.kicad_sch")
    (instances
      (project "demo"
        (path "/S"
          (variant
            (name "OLD")
            (in_bom yes))))))
)"#;
    let old_path = temp_schematic("sheet_variant_in_bom_old", old_src);
    let old = parse_schematic_file(Path::new(&old_path)).expect("old version must parse");
    let old_sheet = old
        .screen
        .items
        .iter()
        .find_map(|item| match item {
            SchItem::Sheet(sheet) => Some(sheet),
            _ => None,
        })
        .expect("old sheet");
    assert!(!old_sheet.instances[0].variants["OLD"].in_bom);

    let new_src = r#"(kicad_sch
  (version 20260306)
  (generator "eeschema")
  (uuid "63000000-0000-0000-0000-00000000002c")
  (sheet
    (at 0 0)
    (size 20 10)
    (property "Sheetname" "Child")
    (property "Sheetfile" "child.kicad_sch")
    (instances
      (project "demo"
        (path "/S"
          (variant
            (name "NEW")
            (in_bom yes))))))
)"#;
    let new_path = temp_schematic("sheet_variant_in_bom_new", new_src);
    let new = parse_schematic_file(Path::new(&new_path)).expect("new version must parse");
    let new_sheet = new
        .screen
        .items
        .iter()
        .find_map(|item| match item {
            SchItem::Sheet(sheet) => Some(sheet),
            _ => None,
        })
        .expect("new sheet");
    assert!(new_sheet.instances[0].variants["NEW"].in_bom);

    let _ = fs::remove_file(old_path);
    let _ = fs::remove_file(new_path);
}

#[test]
fn parses_bom_prefixed_schematic_header() {
    let src = "\u{feff}(kicad_sch\n  (version 20260306)\n  (generator \"eeschema\")\n  (uuid \"bom-root\")\n  (paper \"A4\")\n)";
    let path = temp_schematic("bom_prefixed_schematic", src);
    let schematic = parse_schematic_file(Path::new(&path)).expect("must parse UTF-8 BOM");

    let uuid = schematic.screen.uuid.as_deref().expect("root uuid");
    assert!(Uuid::parse_str(uuid).is_ok());
    assert_ne!(uuid, "bom-root");

    let _ = fs::remove_file(path);
}

#[test]
fn cli_bom_default_fields_skip_excluded_and_mark_dnp() {
    let path = temp_schematic("cli_bom_default", &bom_fixture());
    let output_path = path.with_extension("csv");
    let output = ki2_command()
        .args(["bom", path.to_str().expect("path string")])
        .output()
        .expect("run ki2 bom");
    assert!(
        output.status.success(),
        "bom must succeed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let report = fs::read_to_string(&output_path).expect("read bom");
    assert_eq!(
        report,
        "\"Refs\",\"Value\",\"Footprint\",\"Qty\",\"DNP\"\n\
         \"R1\",\"10k\",\"R_1206\",\"1\",\"\"\n\
         \"R2\",\"10k\",\"R_1206\",\"1\",\"\"\n\
         \"R3\",\"10k\",\"R_1206\",\"1\",\"\"\n\
         \"R4\",\"10k\",\"R_1206\",\"1\",\"DNP\"\n\
         \"U1\",\"IC\",\"R_1206\",\"1\",\"\"\n"
    );
    let _ = fs::remove_file(path);
    let _ = fs::remove_file(output_path);
}

#[test]
fn cli_bom_grouped_by_value_uses_ref_ranges() {
    let path = temp_schematic("cli_bom_grouped", &bom_fixture());
    let output_path = path.with_extension("csv");
    let output = ki2_command()
        .args([
            "bom",
            path.to_str().expect("path string"),
            "--group-by",
            "Value",
        ])
        .output()
        .expect("run ki2 bom grouped");
    assert!(
        output.status.success(),
        "bom must succeed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let report = fs::read_to_string(&output_path).expect("read bom");
    assert_eq!(
        report,
        "\"Refs\",\"Value\",\"Footprint\",\"Qty\",\"DNP\"\n\
         \"R1-R4\",\"10k\",\"R_1206\",\"4\",\"DNP\"\n\
         \"U1\",\"IC\",\"R_1206\",\"1\",\"\"\n"
    );
    let _ = fs::remove_file(path);
    let _ = fs::remove_file(output_path);
}

#[test]
fn cli_bom_sort_by_value_asserts_semantic_equivalence_classes() {
    // Regression: rows equivalent under ValueStringCompare modifiers
    // ("22uF"/"22uH", "4,7uF"/"4.7uF", "2.2uF"/"2,2uH") are ordered upstream
    // only by libc++ std::sort instability over EE_RTREE traversal input
    // order (determinism.md #2, retired). The semantic contract is strict
    // order between distinct sort keys plus multiset membership within each
    // equal-sort-key equivalence class; rows inside a class are tied-break
    // deterministically by first reference.
    let path = support::upstream_fixture("netlists/video/video.kicad_sch");
    let output_path = std::env::temp_dir().join("ki2_video_bom_value_sort.csv");
    let output = ki2_command()
        .args([
            "bom",
            path.to_str().expect("path string"),
            "--sort-field",
            "Value",
            "--output",
            output_path.to_str().expect("output path string"),
        ])
        .output()
        .expect("run ki2 bom video");
    assert!(
        output.status.success(),
        "bom must succeed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let report = fs::read_to_string(&output_path).expect("read bom");
    let mut lines = report.lines();
    let header = parse_bom_csv_line(lines.next().expect("bom header"));
    let value_column = header
        .iter()
        .position(|field| field == "Value")
        .expect("Value column");
    let refs_column = header
        .iter()
        .position(|field| field == "Refs")
        .expect("Refs column");
    let rows: Vec<(String, String)> = lines
        .map(|line| {
            let fields = parse_bom_csv_line(line);
            (fields[value_column].clone(), fields[refs_column].clone())
        })
        .collect();
    integration::assert_bom_equivalence_class_order(
        &rows,
        ki2::string_utils::value_string_compare,
        &[
            ("2.2uF", &["C42", "L1"]),
            (
                "4.7uF",
                &["C38", "C54", "C55", "C56", "C57", "C67", "C68", "C69"],
            ),
            ("22uF", &["C51", "C52", "L2", "L3", "L4", "L5"]),
            ("470", &["R31", "R32", "R33", "R34", "R35", "R36"]),
        ],
    );
    let _ = fs::remove_file(output_path);
}

// upstream: none - minimal RFC 4180 quoted-field reader for BOM CSV rows
// parity_status: local-only
// local_kind: local-only-permanent
// divergence: none
// local_only_reason: test-side CSV parsing; upstream has no equivalent routine
// replaced_by: none
// remove_when: none
fn parse_bom_csv_line(line: &str) -> Vec<String> {
    let mut fields = Vec::new();
    let mut field = String::new();
    let mut chars = line.chars().peekable();
    let mut in_quotes = false;
    while let Some(character) = chars.next() {
        if in_quotes {
            if character == '"' {
                if chars.peek() == Some(&'"') {
                    chars.next();
                    field.push('"');
                } else {
                    in_quotes = false;
                }
            } else {
                field.push(character);
            }
        } else if character == '"' {
            in_quotes = true;
        } else if character == ',' {
            fields.push(std::mem::take(&mut field));
        } else {
            field.push(character);
        }
    }
    fields.push(field);
    fields
}

#[test]
fn cli_bom_exclude_dnp_drops_dnp_rows() {
    let path = temp_schematic("cli_bom_exclude_dnp", &bom_fixture());
    let output_path = path.with_extension("csv");
    let output = ki2_command()
        .args([
            "bom",
            path.to_str().expect("path string"),
            "--exclude-dnp",
        ])
        .output()
        .expect("run ki2 bom exclude-dnp");
    assert!(output.status.success());
    let report = fs::read_to_string(&output_path).expect("read bom");
    assert!(!report.contains("R4"), "{report}");
    let _ = fs::remove_file(path);
    let _ = fs::remove_file(output_path);
}

#[test]
fn cli_python_bom_excludes_excluded_from_bom_components() {
    let path = temp_schematic("cli_python_bom", &bom_fixture());
    let output_path = path.with_file_name(format!(
        "{}-bom.xml",
        path.file_stem().expect("stem").to_string_lossy()
    ));
    let output = ki2_command()
        .args(["python-bom", path.to_str().expect("path string")])
        .output()
        .expect("run ki2 python-bom");
    assert!(
        output.status.success(),
        "python-bom must succeed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let report = fs::read_to_string(&output_path).expect("read python-bom xml");
    assert!(report.contains("<comp ref=\"R1\">"), "{report}");
    assert!(report.contains("<comp ref=\"R4\">"), "{report}");
    assert!(!report.contains("<comp ref=\"R5\">"), "{report}");
    let _ = fs::remove_file(path);
    let _ = fs::remove_file(output_path);
}


#[test]
fn cli_bom_variant_excludes_variant_excluded_from_bom() {
    let dir = env::temp_dir().join(format!(
        "ki2_bom_variant_{}",
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("clock")
            .as_nanos()
    ));
    fs::create_dir_all(&dir).expect("mkdir");
    let root_path = dir.join("root.kicad_sch");
    let child_path = dir.join("child.kicad_sch");
    let output_path = root_path.with_extension("csv");

    let child_src = r#"(kicad_sch
  (version 20260306)
  (generator "eeschema")
  (uuid "72000000-0000-0000-0000-000000000101")
  (paper "A4")
  (lib_symbols
    (symbol "Device:R"
      (property "Reference" "R" (id 0) (at 0 0 0) (effects (font (size 1 1))))
      (property "Value" "R" (id 1) (at 0 0 0) (effects (font (size 1 1))))
      (symbol "R_1_1"
        (pin passive line (at 0 0 180) (length 2.54)
          (name "~" (effects (font (size 1 1))))
          (number "1" (effects (font (size 1 1))))))))
  (symbol
    (lib_id "Device:R")
    (uuid "72000000-0000-0000-0000-000000000102")
    (property "Reference" "R?")
    (property "Value" "seed")
    (property "Footprint" "seed-footprint")
    (instances
      (project "demo"
        (path "/72000000-0000-0000-0000-000000000111/72000000-0000-0000-0000-000000000112"
          (reference "R1")
          (unit 1)
          (value "10k")
          (footprint "Resistor_SMD:R_0603")
          (variant
            (name "ALT")
            (dnp yes)
            (in_bom no))))))
)"#;
    let root_src = r#"(kicad_sch
  (version 20260306)
  (generator "eeschema")
  (uuid "72000000-0000-0000-0000-000000000111")
  (paper "A4")
  (sheet
    (at 0 0)
    (size 10 10)
    (uuid "72000000-0000-0000-0000-000000000112")
    (property "Sheetname" "A")
    (property "Sheetfile" "child.kicad_sch"))
  (sheet_instances
    (path "" (page "1"))
    (path "/72000000-0000-0000-0000-000000000112" (page "1")))
)"#;

    fs::write(&root_path, root_src).expect("write root");
    fs::write(&child_path, child_src).expect("write child");

    let output = ki2_command()
        .args(["bom", root_path.to_str().expect("path string")])
        .output()
        .expect("run ki2 bom default");
    assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
    let report = fs::read_to_string(&output_path).expect("read default bom");
    assert!(report.contains("\"R1\",\"10k\""), "{report}");

    let output = ki2_command()
        .args([
            "bom",
            root_path.to_str().expect("path string"),
            "--variant",
            "ALT",
        ])
        .output()
        .expect("run ki2 bom variant");
    assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
    let report = fs::read_to_string(&output_path).expect("read variant bom");
    assert!(!report.contains("R1"), "{report}");

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn cli_bom_excludes_symbol_contained_in_excluded_rule_area() {
    // upstream: SCH_ITEM::ResolveExcludedFromBOM consults rule areas
    // in the item's rule-area cache; a symbol whose field box enters
    // an (in_bom no) rule area is excluded. Native-verified with
    // kicad-cli 10.0.0 (R1 contained via long Value field, excluded;
    // control R2 outside remains).
    let dir = env::temp_dir().join(format!(
        "ki2_bom_rule_area_{}",
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("clock")
            .as_nanos()
    ));
    fs::create_dir_all(&dir).expect("mkdir");
    let root_path = dir.join("root.kicad_sch");
    let output_path = root_path.with_extension("csv");
    let src = r#"(kicad_sch
  (version 20260306)
  (generator "eeschema")
  (uuid "74000000-0000-0000-0000-000000000001")
  (paper "A4")
  (lib_symbols
    (symbol "TEST:R"
      (property "Reference" "R" (id 0) (at 0 0 0) (effects (font (size 1 1))))
      (property "Value" "R" (id 1) (at 0 0 0) (effects (font (size 1 1))))
      (symbol "R_1_1"
        (pin passive line (at 5.08 0 0) (length 2.54) (name "1" (effects (font (size 1 1)))) (number "1" (effects (font (size 1 1))))))))
  (rule_area (polyline (pts (xy 0 0) (xy 30 0) (xy 30 20) (xy 0 20)) (stroke (width 0) (type dash)) (fill (type none)) (uuid "74000000-0000-0000-0000-0000000000aa")) (in_bom no))
  (symbol (lib_id "TEST:R") (at 42 10 0) (unit 1) (uuid "74000000-0000-0000-0000-0000000000a1")
    (property "Reference" "R1" (id 0) (at 42 8 0) (effects (font (size 1 1))))
    (property "Value" "VERYLONGVALUESTRINGGGGGGGGG" (id 1) (at 45 10 0) (effects (font (size 1.27 1.27)) (justify right)))
    (instances (project "probe" (path "/74000000-0000-0000-0000-000000000001/74000000-0000-0000-0000-0000000000a1" (reference "R1") (unit 1)))))
  (symbol (lib_id "TEST:R") (at 60 10 0) (unit 1) (uuid "74000000-0000-0000-0000-0000000000a2")
    (property "Reference" "R2" (id 0) (at 60 8 0) (effects (font (size 1 1))))
    (property "Value" "control" (id 1) (at 60 12 0) (effects (font (size 1 1))))
    (instances (project "probe" (path "/74000000-0000-0000-0000-000000000001/74000000-0000-0000-0000-0000000000a2" (reference "R2") (unit 1)))))
)"#;
    fs::write(&root_path, src).expect("write root");

    let output = ki2_command()
        .args(["bom", root_path.to_str().expect("path string")])
        .output()
        .expect("run ki2 bom");
    assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
    let report = fs::read_to_string(&output_path).expect("read bom");
    assert!(!report.contains("\"R1\""), "{report}");
    assert!(report.contains("\"R2\",\"control\""), "{report}");

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn cli_bom_keeps_symbol_with_unresolved_long_title_field_outside_rule_area() {
    // upstream: SCH_FIELD::GetBoundingBox caches EDA_TEXT::GetTextBox
    // at insert time with unresolved (raw) field text, so a
    // "${TITLE}" field measures at literal width for rule-area
    // containment even though shown text resolves long. Native-
    // verified with kicad-cli 10.0.0 (R1 stays in BOM).
    let dir = env::temp_dir().join(format!(
        "ki2_bom_rule_area_var_{}",
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("clock")
            .as_nanos()
    ));
    fs::create_dir_all(&dir).expect("mkdir");
    let root_path = dir.join("root.kicad_sch");
    let output_path = root_path.with_extension("csv");
    let src = r#"(kicad_sch
  (version 20260306)
  (generator "eeschema")
  (uuid "74000000-0000-0000-0000-000000000001")
  (paper "A4")
  (title_block (title "VERYLONGTITLESTRINGGGGGGGGGGGGGGGGGGGGG") (date "2026-01-01") (rev "1") (company "X") (comment 1 "c"))
  (lib_symbols
    (symbol "TEST:R"
      (property "Reference" "R" (id 0) (at 0 0 0) (effects (font (size 1 1))))
      (property "Value" "R" (id 1) (at 0 0 0) (effects (font (size 1 1))))
      (symbol "R_1_1"
        (pin passive line (at 5.08 0 0) (length 2.54) (name "1" (effects (font (size 1 1)))) (number "1" (effects (font (size 1 1))))))))
  (rule_area (polyline (pts (xy 0 0) (xy 30 0) (xy 30 20) (xy 0 20)) (stroke (width 0) (type dash)) (fill (type none)) (uuid "74000000-0000-0000-0000-0000000000aa")) (in_bom no))
  (symbol (lib_id "TEST:R") (at 42 10 0) (unit 1) (uuid "74000000-0000-0000-0000-0000000000a1")
    (property "Reference" "R1" (id 0) (at 42 8 0) (effects (font (size 1 1))))
    (property "Value" "${TITLE}" (id 1) (at 45 10 0) (effects (font (size 1.27 1.27)) (justify right)))
    (instances (project "probe" (path "/74000000-0000-0000-0000-000000000001/74000000-0000-0000-0000-0000000000a1" (reference "R1") (unit 1)))))
)"#;
    fs::write(&root_path, src).expect("write root");

    let output = ki2_command()
        .args(["bom", root_path.to_str().expect("path string")])
        .output()
        .expect("run ki2 bom");
    assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
    let report = fs::read_to_string(&output_path).expect("read bom");
    assert!(report.contains("\"R1\""), "{report}");

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn cli_python_bom_filters_excluded_stacked_pin_nodes() {
    let path = temp_schematic(
        "cli_python_bom_stacked",
        r#"(kicad_sch
  (version 20230121)
  (generator "eeschema")
  (uuid "11111111-1111-1111-1111-111111111111")
  (paper "A4")
  (lib_symbols
    (symbol "Device:R"
      (property "Reference" "R" (id 0) (at 0 0 0) (effects (font (size 1 1))))
      (property "Value" "R" (id 1) (at 0 0 0) (effects (font (size 1 1))))
      (symbol "R_1_1"
        (pin passive line (at 0 0 180) (length 2.54)
          (name "~" (effects (font (size 1 1))))
          (number "1" (effects (font (size 1 1)))))))
    (symbol "Device:U"
      (property "Reference" "U" (id 0) (at 0 0 0) (effects (font (size 1 1))))
      (property "Value" "U" (id 1) (at 0 0 0) (effects (font (size 1 1))))
      (symbol "U_1_1"
        (pin passive line (at 0 0 180) (length 2.54)
          (name "~" (effects (font (size 1 1))))
          (number "[1,2]" (effects (font (size 1 1))))))))
  (wire (pts (xy 20 50) (xy 60 50))
    (stroke (width 0) (type default)))
  (label "NETX" (at 40 50 0)
    (effects (font (size 1 1))))
  (symbol
    (lib_id "Device:R")
    (uuid "22222222-2222-2222-2222-222222222222")
    (at 20 50 0)
    (property "Reference" "R1" (at 20 48 0) (effects (font (size 1 1))))
    (property "Value" "10k" (at 20 52 0) (effects (font (size 1 1)))))
  (symbol
    (lib_id "Device:U")
    (uuid "33333333-3333-3333-3333-333333333333")
    (at 60 50 0)
    (in_bom no)
    (property "Reference" "U1" (at 60 48 0) (effects (font (size 1 1))))
    (property "Value" "IC" (at 60 52 0) (effects (font (size 1 1)))))
  (sheet_instances
    (path "/" (page "1"))))"#,
    );
    let output_path = path.with_extension("xml");
    let output = ki2_command()
        .args([
            "python-bom",
            path.to_str().expect("path string"),
            "--output",
            output_path.to_str().expect("output string"),
        ])
        .output()
        .expect("run ki2 python-bom stacked");
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let report = fs::read_to_string(&output_path).expect("read python-bom xml");
    assert!(report.contains("<net code=\"1\" name=\"/NETX\""), "{report}");
    assert!(!report.contains("ref=\"U1\""), "{report}");
    let _ = fs::remove_file(path);
    let _ = fs::remove_file(output_path);
}

#[test]
fn cli_bom_creates_missing_output_directory() {
    let path = temp_schematic("cli_bom_nested_out", &bom_fixture());
    let nested = env::temp_dir().join(format!(
        "ki2_bom_nested_{}/sub/out.csv",
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("clock")
            .as_nanos()
    ));
    let output = ki2_command()
        .args([
            "bom",
            path.to_str().expect("path string"),
            "--output",
            nested.to_str().expect("nested string"),
        ])
        .output()
        .expect("run ki2 bom nested");
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(nested.is_file());
    let _ = fs::remove_file(path);
    let _ = fs::remove_dir_all(nested.parent().expect("parent").parent().expect("grandparent"));
}

#[test]
fn cli_bom_help_succeeds() {
    for command in ["bom", "python-bom", "netlist"] {
        let output = ki2_command()
            .args([command, "--help"])
            .output()
            .expect("run ki2 --help");
        assert!(output.status.success(), "{command}: {}", String::from_utf8_lossy(&output.stderr));
        assert!(String::from_utf8_lossy(&output.stdout).contains("usage: ki2"));
    }
}

#[test]
fn cli_bom_uses_schematic_settings_presets() {
    let dir = env::temp_dir().join(format!(
        "ki2_bom_preset_{}",
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("clock")
            .as_nanos()
    ));
    fs::create_dir_all(&dir).expect("mkdir");
    let sch_path = dir.join("var.kicad_sch");
    let pro_path = dir.join("var.kicad_pro");
    let output_path = dir.join("out.csv");
    fs::write(
        &sch_path,
        r#"(kicad_sch
  (version 20230121)
  (generator "eeschema")
  (uuid "11111111-1111-1111-1111-111111111111")
  (paper "A4")
  (lib_symbols
    (symbol "Device:R"
      (property "Reference" "R" (id 0) (at 0 0 0) (effects (font (size 1 1))))
      (property "Value" "R" (id 1) (at 0 0 0) (effects (font (size 1 1))))
      (symbol "R_1_1"
        (pin passive line (at 0 0 180) (length 2.54)
          (name "~" (effects (font (size 1 1))))
          (number "1" (effects (font (size 1 1))))))))
  (symbol
    (lib_id "Device:R")
    (uuid "22222222-2222-2222-2222-222222222222")
    (at 20 50 0)
    (property "Reference" "R1" (at 20 48 0) (effects (font (size 1 1))))
    (property "Value" "10k" (at 20 52 0) (effects (font (size 1 1)))))
  (symbol
    (lib_id "Device:R")
    (uuid "33333333-3333-3333-3333-333333333333")
    (at 40 50 0)
    (property "Reference" "R2" (at 40 48 0) (effects (font (size 1 1))))
    (property "Value" "10k" (at 40 52 0) (effects (font (size 1 1)))))
  (sheet_instances
    (path "/" (page "1"))))"#,
    )
    .expect("write schematic");
    fs::write(
        &pro_path,
        r#"{
  "meta": {"version": 1},
  "schematic": {
    "bom_presets": [
      {
        "name": "Mine",
        "sort_field": "Reference",
        "sort_asc": true,
        "filter_string": "",
        "group_symbols": true,
        "exclude_dnp": false,
        "include_excluded_from_bom": false,
        "fields_ordered": [
          {"name": "Reference", "label": "Refs", "show": true, "group_by": false},
          {"name": "Value", "label": "Val", "show": true, "group_by": true},
          {"name": "${QUANTITY}", "label": "Qty", "show": true, "group_by": false}
        ]
      }
    ],
    "bom_fmt_presets": [
      {
        "name": "MineFmt",
        "field_delimiter": ";",
        "string_delimiter": "'",
        "ref_delimiter": ",",
        "ref_range_delimiter": "",
        "keep_tabs": false,
        "keep_line_breaks": false
      }
    ]
  }
}"#,
    )
    .expect("write project");

    let output = ki2_command()
        .args([
            "bom",
            sch_path.to_str().expect("path string"),
            "--preset",
            "Mine",
            "--format-preset",
            "MineFmt",
            "--output",
            output_path.to_str().expect("output string"),
        ])
        .output()
        .expect("run ki2 bom preset");
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let report = fs::read_to_string(&output_path).expect("read preset bom");
    assert_eq!(report, "'Refs';'Val';'Qty'\n'R1,R2';'10k';'2'\n");

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn cli_bom_wildcard_includes_template_field_names() {
    let dir = env::temp_dir().join(format!(
        "ki2_bom_template_{}",
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("clock")
            .as_nanos()
    ));
    fs::create_dir_all(&dir).expect("mkdir");
    let sch_path = dir.join("var.kicad_sch");
    let output_path = dir.join("out.csv");
    fs::write(
        &sch_path,
        r#"(kicad_sch
  (version 20230121)
  (generator "eeschema")
  (uuid "11111111-1111-1111-1111-111111111111")
  (paper "A4")
  (lib_symbols
    (symbol "Device:R"
      (property "Reference" "R" (id 0) (at 0 0 0) (effects (font (size 1 1))))
      (property "Value" "R" (id 1) (at 0 0 0) (effects (font (size 1 1))))
      (symbol "R_1_1"
        (pin passive line (at 0 0 180) (length 2.54)
          (name "~" (effects (font (size 1 1))))
          (number "1" (effects (font (size 1 1))))))))
  (symbol
    (lib_id "Device:R")
    (uuid "22222222-2222-2222-2222-222222222222")
    (at 20 50 0)
    (property "Reference" "R1" (at 20 48 0) (effects (font (size 1 1))))
    (property "Value" "10k" (at 20 52 0) (effects (font (size 1 1))))
    (property "Tolerance" "1%" (at 20 54 0) (effects (font (size 1 1)))))
  (sheet_instances
    (path "/" (page "1"))))"#,
    )
    .expect("write schematic");
    fs::write(
        dir.join("var.kicad_pro"),
        r#"{
  "meta": {"version": 1},
  "schematic": {
    "drawing": {
      "field_names": [
        {"name": "Tolerance", "visible": true, "url": false},
        {"name": "ZZZ", "visible": true, "url": false},
        {"name": "Value", "visible": true, "url": false}
      ]
    }
  }
}"#,
    )
    .expect("write project");

    let output = ki2_command()
        .args([
            "bom",
            sch_path.to_str().expect("path string"),
            "--fields",
            "Reference,Tolerance",
            "--output",
            output_path.to_str().expect("output string"),
        ])
        .output()
        .expect("run ki2 bom template field");
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let report = fs::read_to_string(&output_path).expect("read bom");
    assert_eq!(
        report,
        "\"Reference\",\"Tolerance\"\n\"R1\",\"1%\"\n"
    );

    let output = ki2_command()
        .args([
            "bom",
            sch_path.to_str().expect("path string"),
            "--fields",
            "Reference,*",
            "--output",
            output_path.to_str().expect("output string"),
        ])
        .output()
        .expect("run ki2 bom wildcard");
    assert!(output.status.success());
    let report = fs::read_to_string(&output_path).expect("read wildcard bom");
    assert!(report.contains("\"Tolerance\""), "{report}");
    assert!(report.contains("\"ZZZ\""), "{report}");
    assert!(report.contains("\"1%\""), "{report}");

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn cli_bom_wildcard_merges_global_app_settings_template_fields() {
    // upstream: SCHEMATIC_SETTINGS drawing.field_names PARAM_LAMBDA merges global
    // app-settings templates (TEMPLATES::resolveTemplates: project entries first,
    // then globals not overridden by name). Verified against kicad-cli with
    // KICAD_CONFIG_HOME pointing at a synthetic eeschema.json.
    let dir = env::temp_dir().join(format!(
        "ki2_bom_global_template_{}",
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("clock")
            .as_nanos()
    ));
    let cfg_dir = dir.join("cfg").join("10.0");
    fs::create_dir_all(&cfg_dir).expect("mkdir config");
    fs::write(
        cfg_dir.join("eeschema.json"),
        r#"{"drawing": {"field_names": "(templatefields (field (name \"GTPL\") visible) (field (name \"G2\") visible url) (field (name \"Reference\") visible))"}}"#,
    )
    .expect("write global settings");
    let sch_path = dir.join("var.kicad_sch");
    let output_path = dir.join("out.csv");
    fs::write(
        &sch_path,
        r#"(kicad_sch
  (version 20230121)
  (generator "eeschema")
  (uuid "11111111-1111-1111-1111-111111111111")
  (paper "A4")
  (lib_symbols
    (symbol "Device:R"
      (property "Reference" "R" (id 0) (at 0 0 0) (effects (font (size 1 1))))
      (property "Value" "R" (id 1) (at 0 0 0) (effects (font (size 1 1))))
      (symbol "R_1_1"
        (pin passive line (at 0 0 180) (length 2.54)
          (name "~" (effects (font (size 1 1))))
          (number "1" (effects (font (size 1 1))))))))
  (symbol
    (lib_id "Device:R")
    (uuid "22222222-2222-2222-2222-222222222222")
    (at 20 50 0)
    (property "Reference" "R1" (at 20 48 0) (effects (font (size 1 1))))
    (property "Value" "10k" (at 20 52 0) (effects (font (size 1 1))))
    (property "Tolerance" "1%" (at 20 54 0) (effects (font (size 1 1)))))
  (sheet_instances
    (path "/" (page "1"))))"#,
    )
    .expect("write schematic");
    fs::write(
        dir.join("var.kicad_pro"),
        r#"{
  "meta": {"version": 1},
  "schematic": {
    "drawing": {
      "field_names": [
        {"name": "GTPL", "visible": true, "url": false},
        {"name": "PTPL", "visible": true, "url": false},
        {"name": "Value", "visible": true, "url": false}
      ]
    }
  }
}"#,
    )
    .expect("write project");

    let output = ki2_command()
        .env("KICAD_CONFIG_HOME", dir.join("cfg"))
        .args([
            "bom",
            sch_path.to_str().expect("path string"),
            "--fields",
            "Reference,*",
            "--output",
            output_path.to_str().expect("output string"),
        ])
        .output()
        .expect("run ki2 bom with global templates");
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let report = fs::read_to_string(&output_path).expect("read wildcard bom");
    let header = report.lines().next().expect("bom header");
    // Project GTPL overrides the global GTPL (single entry, project position);
    // the mandatory global "Reference" is rejected; G2 appends after PTPL.
    assert_eq!(
        header,
        "\"Reference\",\"Value\",\"Footprint\",\"Datasheet\",\"Description\",\"${QUANTITY}\",\"${ITEM_NUMBER}\",\"${DNP}\",\"${EXCLUDE_FROM_BOM}\",\"${EXCLUDE_FROM_BOARD}\",\"${EXCLUDE_FROM_SIM}\",\"Tolerance\",\"GTPL\",\"PTPL\",\"G2\""
    );
    assert!(report.contains("\"R1\""), "{report}");

    let _ = fs::remove_dir_all(&dir);
}

// upstream: qa/tests/eeschema/test_sch_sheet_list.cpp::TestSheetListPageProperties
//   + SCH_SHEET_PATH::GetPageNumber() via the SCHEMATIC::ResolveTextVar
//   "${#}" token: CLI load leaves sheet page numbers empty unless the
//   file's sheet-instance data carries page tokens (SetInitialPageNumbers
//   is GUI-only via SCH_EDIT_FRAME::OpenProjectFiles). Native-verified:
//   kicad-cli bom resolves ${#} to the token page ("1" root, "7" child),
//   and to empty when the tokens are absent.
#[test]
fn bom_page_token_uses_sheet_instance_page_tokens() {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .expect("clock")
        .as_nanos();
    let dir = env::temp_dir().join(format!("ki2_bom_page_token_{nanos}"));
    fs::create_dir_all(&dir).expect("mkdir");

    let lib_symbols = r##"  (lib_symbols
    (symbol "Device:R"
      (property "Reference" "R" (id 0) (at 0 0 0) (effects (font (size 1.27 1.27))))
      (property "Value" "R" (id 1) (at 0 0 0) (effects (font (size 1.27 1.27))))
      (property "Footprint" "" (id 2) (at 0 0 0) (effects (font (size 1.27 1.27))))
      (symbol "R_1_1"
        (pin passive line (at 0 2.54 0) (length 2.54) (name "1" (effects (font (size 1.27 1.27)))) (number "1" (effects (font (size 1.27 1.27)))))
        (pin passive line (at 0 -2.54 0) (length 2.54) (name "2" (effects (font (size 1.27 1.27)))) (number "2" (effects (font (size 1.27 1.27))))))))"##;
    let symbol = |reference: &str, footprint: &str, uuid: &str, pin1: &str, pin2: &str| {
        format!(
            r##"  (symbol (lib_id "Device:R") (at 20 20 0) (unit 1)
    (uuid "{uuid}")
    (property "Reference" "{reference}" (at 20 18 0) (effects (font (size 1.27 1.27))))
    (property "Value" "1k" (at 20 20 0) (effects (font (size 1.27 1.27))))
    (property "Footprint" "{footprint}" (at 20 20 0) (effects (font (size 1.27 1.27))))
    (pin "1" (uuid "{pin1}"))
    (pin "2" (uuid "{pin2}"))
  )"##
        )
    };
    let sub_src = format!(
        r##"(kicad_sch
  (version 20260306)
  (generator "eeschema")
  (uuid "73050000-0000-0000-0000-000000000200")
  (paper "A4")
{lib_symbols}
{}
  (sheet_instances
    (path "/73050000-0000-0000-0000-000000000000/73050000-0000-0000-0000-000000000201" (page "2"))
  )
)"##,
        symbol(
            "U2",
            "SUBFP${#}",
            "73050000-0000-0000-0000-000000000102",
            "73050000-0000-0000-0000-000000000121",
            "73050000-0000-0000-0000-000000000122",
        )
    );
    let root_with_tokens = format!(
        r##"(kicad_sch
  (version 20260306)
  (generator "eeschema")
  (uuid "73050000-0000-0000-0000-000000000000")
  (paper "A4")
{lib_symbols}
{}
  (sheet (at 60 20) (size 20 10)
    (stroke (width 0.1524) (type default))
    (uuid "73050000-0000-0000-0000-000000000201")
    (property "Sheet name" "SUB" (id 0) (at 60 20 0) (effects (font (size 1.27 1.27))))
    (property "Sheet file" "sub.kicad_sch" (id 1) (at 60 20 0) (effects (font (size 1.27 1.27))))
    (pin "SIG" input (at 60 25 0) (effects (font (size 1.27 1.27))) (uuid "73050000-0000-0000-0000-000000000202"))
  )
  (sheet_instances
    (path "/" (page "1"))
    (path "/73050000-0000-0000-0000-000000000000/73050000-0000-0000-0000-000000000201" (page "7"))
  )
)"##,
        symbol(
            "U1",
            "ROOTFP${#}",
            "73050000-0000-0000-0000-000000000101",
            "73050000-0000-0000-0000-000000000111",
            "73050000-0000-0000-0000-000000000112",
        )
    );
    let root_path = dir.join("root.kicad_sch");
    fs::write(dir.join("sub.kicad_sch"), sub_src).expect("write sub schematic");
    fs::write(
        dir.join("root.kicad_pro"),
        r#"{"meta": {"filename": "root.kicad_pro", "version": 1}, "sheets": [["73050000-0000-0000-0000-000000000000", "root"], ["73050000-0000-0000-0000-000000000200", "SUB"]]}"#,
    )
    .expect("write project");

    let run_bom = |root_src: &str| -> String {
        fs::write(&root_path, root_src).expect("write root schematic");
        let output_path = dir.join("out.csv");
        let output = Command::new(ki2_binary())
            .args([
                "bom",
                "--output",
                output_path.to_str().expect("path string"),
                root_path.to_str().expect("path string"),
            ])
            .output()
            .expect("run ki2 bom");
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        fs::read_to_string(&output_path).expect("read bom")
    };

    // With sheet-instance page tokens: root "/" -> "1", child -> "7".
    fs::write(&root_path, &root_with_tokens).expect("write root schematic");
    let loaded = load_schematic_tree(&root_path).expect("load tree");
    let pages: Vec<Option<String>> = loaded
        .sheet_paths
        .iter()
        .map(|sheet_path| sheet_path.page.clone())
        .collect();
    assert_eq!(pages, vec![Some("1".to_string()), Some("7".to_string())]);
    let report = run_bom(&root_with_tokens);
    assert!(report.contains("\"U1\",\"1k\",\"ROOTFP1\""), "{report}");
    assert!(report.contains("\"U2\",\"1k\",\"SUBFP7\""), "{report}");

    // Without page tokens: pages stay empty (no sequential assignment).
    let root_without_tokens = root_with_tokens
        .replace("(page \"1\")", "")
        .replace("(page \"7\")", "");
    fs::write(&root_path, &root_without_tokens).expect("rewrite root schematic");
    let loaded = load_schematic_tree(&root_path).expect("load tokenless tree");
    assert!(
        loaded
            .sheet_paths
            .iter()
            .all(|sheet_path| sheet_path.page.is_none()),
        "expected empty pages, got {:?}",
        loaded
            .sheet_paths
            .iter()
            .map(|sheet_path| sheet_path.page.clone())
            .collect::<Vec<_>>()
    );
    let report = run_bom(&root_without_tokens);
    assert!(report.contains("\"U1\",\"1k\",\"ROOTFP\",\"1\""), "{report}");
    assert!(report.contains("\"U2\",\"1k\",\"SUBFP\",\"1\""), "{report}");

    let _ = fs::remove_dir_all(&dir);
}

