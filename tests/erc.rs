#![allow(clippy::approx_constant)]
#![allow(unused_imports)]

#[path = "support/integration.rs"]
mod integration;
mod support;

use integration::{
    bom_fixture, env_lock, fixture, init_git_repo_with_head, ki2_binary, ki2_command,
    temp_dir_path, temp_schematic,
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
fn cli_erc_reports_clean_schematic() {
    let path = temp_schematic(
        "cli_erc_clean",
        r#"(kicad_sch
  (version 20260306)
  (generator "ki2")
  (paper "A4"))"#,
    );
    let report_path = path.with_file_name(format!(
        "{}-erc.rpt",
        path.file_stem()
            .and_then(|stem| stem.to_str())
            .expect("report stem")
    ));

    let output = ki2_command()
        .args(["erc", path.to_str().expect("path string")])
        .output()
        .expect("run ki2 erc");

    assert!(
        output.status.success(),
        "erc must succeed on clean schematic"
    );
    let stdout = String::from_utf8(output.stdout).expect("utf8 stdout");
    assert!(stdout.contains("found 0 violations"), "{stdout}");
    assert!(
        stdout.contains(report_path.to_str().expect("report path")),
        "{stdout}"
    );
    let report = fs::read_to_string(&report_path).expect("read report");
    assert!(
        report.contains("** ERC messages: 0  Errors 0  Warnings 0"),
        "{report}"
    );
    assert!(report.contains("found 0 violations"), "{report}");

    let _ = fs::remove_file(path);
    let _ = fs::remove_file(report_path);
}

#[test]
fn cli_erc_reports_violations() {
    let path = temp_schematic(
        "cli_erc_violation",
        r#"(kicad_sch
  (version 20260306)
  (generator "ki2")
  (paper "A4")
  (text "${ERC_ERROR worksheet-like failure}" (at 1 2 0) (effects (font (size 1 1)))))"#,
    );
    let report_path = path.with_extension("erc.txt");

    let output = ki2_command()
        .args([
            "erc",
            path.to_str().expect("path string"),
            "--output",
            report_path.to_str().expect("report path"),
        ])
        .output()
        .expect("run ki2 erc");

    assert!(
        output.status.success(),
        "erc must succeed without --exit-code-violations"
    );
    let stdout = String::from_utf8(output.stdout).expect("utf8 stdout");
    assert!(stdout.contains("worksheet-like failure"), "{stdout}");
    assert!(stdout.contains("found 2 violations"), "{stdout}");
    assert!(
        stdout.contains(report_path.to_str().expect("report path")),
        "{stdout}"
    );
    let report = fs::read_to_string(&report_path).expect("read report");
    assert!(
        report.contains("Report includes: error, warning"),
        "{report}"
    );
    assert!(report.contains("Coordinate units: mm"), "{report}");
    assert!(report.contains("***** Sheet"), "{report}");
    assert!(
        report.contains("** ERC messages: 2  Errors 2  Warnings 0"),
        "{report}"
    );
    assert!(report.contains("worksheet-like failure"), "{report}");
    assert!(report.contains("found 2 violations"), "{report}");

    let _ = fs::remove_file(path);
    let _ = fs::remove_file(report_path);
}

#[test]
fn cli_erc_writes_json_report() {
    let path = temp_schematic(
        "cli_erc_json",
        r#"(kicad_sch
  (version 20260306)
  (generator "ki2")
  (paper "A4")
  (text "${ERC_ERROR json failure}" (at 1 2 0) (effects (font (size 1 1)))))"#,
    );
    let report_path = path.with_extension("erc.json");

    let output = ki2_command()
        .args([
            "erc",
            path.to_str().expect("path string"),
            "--format",
            "json",
            "--output",
            report_path.to_str().expect("report path"),
        ])
        .output()
        .expect("run ki2 erc");

    assert!(
        output.status.success(),
        "erc must succeed without --exit-code-violations"
    );
    let stdout = String::from_utf8(output.stdout).expect("utf8 stdout");
    assert!(stdout.contains("found 2 violations"), "{stdout}");
    let report = fs::read_to_string(&report_path).expect("read report");
    let json: serde_json::Value = serde_json::from_str(&report).expect("json report");
    assert_eq!(
        json["source"],
        path.file_name().and_then(|name| name.to_str()).unwrap()
    );
    assert_eq!(json["coordinate_units"], "mm");
    assert_eq!(
        json["included_severities"],
        serde_json::json!(["error", "warning"])
    );
    assert_eq!(json["error_count"], 2);
    assert_eq!(json["warning_count"], 0);
    assert_eq!(json["ignored_checks"], serde_json::json!([]));
    assert_eq!(json["violation_count"], 2);
    assert_eq!(json["violations"][0]["code"], "erc-generic-error");
    assert_eq!(
        json["sheets"][0]["violations"][0]["code"],
        "erc-generic-error"
    );

    let _ = fs::remove_file(path);
    let _ = fs::remove_file(report_path);
}

#[test]
fn cli_erc_exit_code_violations_matches_flag() {
    let path = temp_schematic(
        "cli_erc_exit_code_violations",
        r#"(kicad_sch
  (version 20260306)
  (generator "ki2")
  (paper "A4")
  (text "${ERC_ERROR exit code failure}" (at 1 2 0) (effects (font (size 1 1)))))"#,
    );
    let report_path = path.with_extension("erc.rpt");

    let output = ki2_command()
        .args([
            "erc",
            path.to_str().expect("path string"),
            "--exit-code-violations",
            "--output",
            report_path.to_str().expect("report path"),
        ])
        .output()
        .expect("run ki2 erc");

    assert!(
        !output.status.success(),
        "erc must exit nonzero when --exit-code-violations is set and violations exist"
    );

    let _ = fs::remove_file(path);
    let _ = fs::remove_file(report_path);
}

#[test]
fn cli_erc_filters_reported_severities() {
    let path = temp_schematic(
        "cli_erc_severity_filter",
        r#"(kicad_sch
  (version 20260306)
  (generator "ki2")
  (paper "A4")
  (text "${ERC_WARNING warning only}" (at 1 2 0) (effects (font (size 1 1))))
  (text "${ERC_ERROR error only}" (at 3 4 0) (effects (font (size 1 1)))))"#,
    );
    let report_path = path.with_extension("erc.rpt");

    let output = ki2_command()
        .args([
            "erc",
            path.to_str().expect("path string"),
            "--severity-warning",
            "--units",
            "in",
            "--format",
            "report",
            "--output",
            report_path.to_str().expect("report path"),
        ])
        .output()
        .expect("run ki2 erc");

    assert!(output.status.success(), "warning-only erc must succeed");
    let stdout = String::from_utf8(output.stdout).expect("utf8 stdout");
    assert!(stdout.contains("warning only"), "{stdout}");
    assert!(!stdout.contains("error only"), "{stdout}");
    assert!(stdout.contains("found 1 violations"), "{stdout}");

    let report = fs::read_to_string(&report_path).expect("read report");
    assert!(report.contains("Report includes: warning"), "{report}");
    assert!(report.contains("Coordinate units: in"), "{report}");
    assert!(report.contains("***** Sheet"), "{report}");
    assert!(
        report.contains("** ERC messages: 1  Errors 0  Warnings 1"),
        "{report}"
    );
    assert!(report.contains("warning only"), "{report}");
    assert!(!report.contains("error only"), "{report}");

    let _ = fs::remove_file(path);
    let _ = fs::remove_file(report_path);
}

#[test]
fn erc_reports_symbol_and_sheet_field_name_whitespace() {
    let dir = env::temp_dir().join(format!(
        "ki2_erc_field_name_whitespace_{}",
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("clock")
            .as_nanos()
    ));
    fs::create_dir_all(&dir).expect("mkdir");
    let root_path = dir.join("root.kicad_sch");
    let child_path = dir.join("child.kicad_sch");
    let table_path = dir.join("sym-lib-table");
    let lib_path = dir.join("Device.kicad_sym");

    let table_src = r#"(sym_lib_table
  (version 7)
  (lib (name "Device") (type "KiCad") (uri "${KIPRJMOD}/Device.kicad_sym") (options "") (descr "")))
"#;
    let lib_src = r#"(kicad_symbol_lib
  (version 20241209)
  (generator "kicad_symbol_editor")
  (symbol "R"))
"#;
    let child_src = r#"(kicad_sch
  (version 20260306)
  (generator "eeschema")
  (uuid "73000000-0000-0000-0000-000000000002")
  (paper "A4")
  (symbol
    (lib_id "Device:R")
    (at 0 0 0)
    (property " trailing " "x")))
"#;
    let root_src = r#"(kicad_sch
  (version 20260306)
  (generator "eeschema")
  (uuid "73000000-0000-0000-0000-000000000001")
  (paper "A4")
  (sheet
    (at 0 0)
    (size 10 10)
    (uuid "73000000-0000-0000-0000-000000000003")
    (property "Sheetname" "Child")
    (property "Sheetfile" "child.kicad_sch")
    (property " leading " "y"))
  (sheet_instances
    (path "" (page "1"))
    (path "/73000000-0000-0000-0000-000000000003" (page "2")))
)"#;

    fs::write(&table_path, table_src).expect("write sym-lib-table");
    fs::write(&lib_path, lib_src).expect("write Device.kicad_sym");
    fs::write(&root_path, root_src).expect("write root");
    fs::write(&child_path, child_src).expect("write child");

    let load = load_schematic_tree(&root_path).expect("load tree");
    let project = SchematicProject::from_load_result(load);
    let diagnostics = erc::run(&project);

    assert_eq!(diagnostics.len(), 2);
    assert!(diagnostics.iter().all(|diagnostic| {
        diagnostic.code == "erc-field-name-whitespace"
            && diagnostic.kind == DiagnosticKind::Validation
            && diagnostic.severity == ki2::diagnostic::Severity::Warning
    }));
    assert!(diagnostics.iter().any(|diagnostic| {
        diagnostic.message == "Field name has leading or trailing whitespace: ' leading '"
    }));
    assert!(diagnostics.iter().any(|diagnostic| {
        diagnostic.message == "Field name has leading or trailing whitespace: ' trailing '"
    }));

    let _ = fs::remove_file(table_path);
    let _ = fs::remove_file(lib_path);
    let _ = fs::remove_file(root_path);
    let _ = fs::remove_file(child_path);
    let _ = fs::remove_dir(dir);
}

#[test]
fn erc_reports_duplicate_sheet_names_case_insensitively() {
    let dir = env::temp_dir().join(format!(
        "ki2_erc_duplicate_sheet_names_{}",
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("clock")
            .as_nanos()
    ));
    fs::create_dir_all(&dir).expect("mkdir");
    let path = dir.join("root.kicad_sch");
    let child_a = dir.join("child-a.kicad_sch");
    let child_b = dir.join("child-b.kicad_sch");

    fs::write(
        &path,
        r#"(kicad_sch
  (version 20260306)
  (generator "eeschema")
  (uuid "73100000-0000-0000-0000-000000000001")
  (paper "A4")
  (sheet
    (at 0 0)
    (size 10 10)
    (uuid "73100000-0000-0000-0000-000000000002")
    (property "Sheetname" "Child")
    (property "Sheetfile" "child-a.kicad_sch"))
  (sheet
    (at 20 0)
    (size 10 10)
    (uuid "73100000-0000-0000-0000-000000000003")
    (property "Sheetname" "child")
    (property "Sheetfile" "child-b.kicad_sch"))
)"#,
    )
    .expect("write root");
    fs::write(
        &child_a,
        r#"(kicad_sch (version 20260306) (generator "eeschema") (uuid "73100000-0000-0000-0000-000000000011"))"#,
    )
    .expect("write child a");
    fs::write(
        &child_b,
        r#"(kicad_sch (version 20260306) (generator "eeschema") (uuid "73100000-0000-0000-0000-000000000012"))"#,
    )
    .expect("write child b");

    let load = load_schematic_tree(&path).expect("load tree");
    let project = SchematicProject::from_load_result(load);
    let diagnostics = erc::run(&project);

    assert!(diagnostics.iter().any(|diagnostic| {
        diagnostic.code == "erc-duplicate-sheet-name"
            && diagnostic.kind == DiagnosticKind::Validation
            && diagnostic.severity == ki2::diagnostic::Severity::Error
            && diagnostic.message == "Duplicate sheet names within a given sheet"
    }));

    let _ = fs::remove_file(path);
    let _ = fs::remove_file(child_a);
    let _ = fs::remove_file(child_b);
    let _ = fs::remove_dir(dir);
}

#[test]
fn erc_reports_same_local_and_global_labels() {
    let path = temp_schematic(
        "erc_same_local_global_label",
        r#"(kicad_sch
  (version 20260306)
  (generator "ki2")
  (paper "A4")
  (label "SIG" (at 0 0 0) (effects (font (size 1 1))))
  (global_label "SIG" (shape input) (at 10 0 0) (effects (font (size 1 1)))))"#,
    );

    let loaded = load_schematic_tree(&path).expect("load tree");
    let project = SchematicProject::from_load_result(loaded);
    let diagnostics = erc::run(&project);

    assert!(diagnostics.iter().any(|diagnostic| {
        diagnostic.code == "erc-same-local-global-label"
            && diagnostic.message == "Local and global labels have same name"
    }));

    let _ = fs::remove_file(path);
}

#[test]
fn erc_reports_similar_labels_that_differ_only_by_case() {
    let path = temp_schematic(
        "erc_similar_labels",
        r#"(kicad_sch
  (version 20260306)
  (generator "ki2")
  (paper "A4")
  (label "Net_A" (at 0 0 0) (effects (font (size 1 1))))
  (global_label "net_a" (shape input) (at 10 0 0) (effects (font (size 1 1)))))"#,
    );

    let loaded = load_schematic_tree(&path).expect("load tree");
    let project = SchematicProject::from_load_result(loaded);
    let diagnostics = erc::run(&project);

    assert!(diagnostics.iter().any(|diagnostic| {
        diagnostic.code == "erc-similar-labels"
            && diagnostic.severity == ki2::diagnostic::Severity::Warning
            && diagnostic.message == "Labels are similar (lower/upper case difference only)"
    }));

    let _ = fs::remove_file(path);
}

#[test]
fn erc_reports_connected_driver_conflicts() {
    let path = temp_schematic(
        "erc_driver_conflict",
        r#"(kicad_sch
  (version 20260306)
  (generator "ki2")
  (paper "A4")
  (wire (pts (xy 0 0) (xy 10 0)))
  (global_label "NET_B" (shape input) (at 0 0 0) (effects (font (size 1 1))))
  (global_label "NET_A" (shape input) (at 10 0 0) (effects (font (size 1 1)))))"#,
    );

    let loaded = load_schematic_tree(&path).expect("load tree");
    let project = SchematicProject::from_load_result(loaded);
    let diagnostics = erc::run(&project);

    assert!(diagnostics.iter().any(|diagnostic| {
        diagnostic.code == "erc-multiple-net-names"
            && diagnostic.severity == ki2::diagnostic::Severity::Warning
            && diagnostic
                .message
                .contains("Both NET_A and NET_B are attached to the same items; NET_A will be used in the netlist")
    }));

    let _ = fs::remove_file(path);
}

#[test]
fn erc_dynamic_power_reused_screen_keeps_upstream_driver_occurrence() {
    let path = support::upstream_fixture("ERC_dynamic_power_symbol_test.kicad_sch");

    let loaded = load_schematic_tree(&path).expect("load tree");
    let project = SchematicProject::from_load_result(loaded);
    let diagnostics = erc::run(&project);
    let conflicts = diagnostics
        .iter()
        .filter(|diagnostic| diagnostic.code == "erc-multiple-net-names")
        .collect::<Vec<_>>();

    assert!(
        conflicts.iter().any(|diagnostic| diagnostic.message.contains(
            "Both REF_NODE and param_subsheet_2 are attached to the same items; REF_NODE will be used in the netlist"
        )),
        "{conflicts:#?}"
    );
    assert!(
        conflicts.iter().all(|diagnostic| {
            !diagnostic.message.contains("param_subsheet_1")
                && !diagnostic
                    .message
                    .contains("Both REF_NODE and param_subsheet are")
        }),
        "{conflicts:#?}"
    );

    let off_grid_count = diagnostics
        .iter()
        .filter(|diagnostic| diagnostic.code == "erc-endpoint-off-grid")
        .count();
    assert!(
        off_grid_count <= 23,
        "reused screens must not be counted per occurrence: {off_grid_count}"
    );
}

#[test]
fn erc_ignores_sheet_pin_only_secondary_driver_names() {
    let dir = temp_dir_path("erc_sheet_pin_secondary_driver");
    fs::create_dir_all(&dir).expect("create temp dir");
    let root_path = dir.join("root.kicad_sch");
    let child_path = dir.join("child.kicad_sch");

    fs::write(
        &child_path,
        r#"(kicad_sch
  (version 20260306)
  (generator "ki2")
  (paper "A4")
  (hierarchical_label "PARENT_NET" (shape input) (at 0 5 0) (effects (font (size 1 1)))))"#,
    )
    .expect("write child");

    fs::write(
        &root_path,
        format!(
            r#"(kicad_sch
  (version 20260306)
  (generator "ki2")
  (paper "A4")
  (sheet
    (at 0 0)
    (size 20 10)
    (uuid "83050000-0000-0000-0000-000000000321")
    (property "Sheetname" "Child" (id 0) (at 0 0 0) (effects (font (size 1 1))))
    (property "Sheetfile" "{}" (id 1) (at 0 0 0) (effects (font (size 1 1))))
    (pin "PARENT_NET" input (at 0 5 180) (uuid "83050000-0000-0000-0000-000000000322")))
  (wire (pts (xy 0 5) (xy 10 5)))
  (label "LOCAL_NET" (at 10 5 0) (effects (font (size 1 1)))))"#,
            child_path.display()
        ),
    )
    .expect("write root");

    let loaded = load_schematic_tree(&root_path).expect("load tree");
    let project = SchematicProject::from_load_result(loaded);
    let diagnostics = erc::run(&project);

    assert!(
        !diagnostics
            .iter()
            .any(|diagnostic| diagnostic.code == "erc-multiple-net-names"),
        "sheet-pin-only secondary drivers should not emit driver conflicts"
    );

    let _ = fs::remove_file(root_path);
    let _ = fs::remove_file(child_path);
    let _ = fs::remove_dir(dir);
}

#[test]
fn erc_reports_single_global_labels() {
    let path = temp_schematic(
        "erc_single_global_label",
        r#"(kicad_sch
  (version 20260306)
  (generator "ki2")
  (paper "A4")
  (global_label "NET_A" (shape input) (at 0 0 0) (effects (font (size 1 1)))))"#,
    );

    let loaded = load_schematic_tree(&path).expect("load tree");
    let project = SchematicProject::from_load_result(loaded);
    let diagnostics = erc::run(&project)
        .into_iter()
        .filter(|diagnostic| diagnostic.code == "erc-single-global-label")
        .collect::<Vec<_>>();

    assert!(diagnostics.is_empty(), "{diagnostics:#?}");

    let _ = fs::remove_file(path);
}

#[test]
fn erc_uses_project_rule_severity_overrides() {
    let dir = temp_dir_path("erc_rule_severity_override");
    fs::create_dir_all(&dir).expect("create temp dir");
    let schematic_path = dir.join("erc_rule_severity_override.kicad_sch");
    let project_path = dir.join("erc_rule_severity_override.kicad_pro");

    fs::write(
        &schematic_path,
        r#"(kicad_sch
  (version 20260306)
  (generator "ki2")
  (paper "A4")
  (global_label "NET_A" (shape input) (at 0 0 0) (effects (font (size 1 1)))))"#,
    )
    .expect("write schematic");

    fs::write(
        &project_path,
        r#"{
  "erc": {
    "rule_severities": {
      "single_global_label": "error"
    }
  }
}"#,
    )
    .expect("write project");

    let loaded = load_schematic_tree(&schematic_path).expect("load tree");
    let project = SchematicProject::from_load_result(loaded);
    let diagnostics = erc::run(&project)
        .into_iter()
        .filter(|diagnostic| diagnostic.code == "erc-single-global-label")
        .collect::<Vec<_>>();

    assert_eq!(diagnostics.len(), 1);
    assert_eq!(diagnostics[0].severity, ki2::diagnostic::Severity::Error);
    assert_eq!(
        diagnostics[0].message,
        "Global label only appears once in the schematic"
    );

    let _ = fs::remove_file(schematic_path);
    let _ = fs::remove_file(project_path);
    let _ = fs::remove_dir(dir);
}

#[test]
fn erc_allows_repeated_global_labels() {
    let path = temp_schematic(
        "erc_repeated_global_labels",
        r#"(kicad_sch
  (version 20260306)
  (generator "ki2")
  (paper "A4")
  (wire (pts (xy 0 0) (xy 10 0)))
  (global_label "NET_A" (shape input) (at 0 0 0) (effects (font (size 1 1))))
  (global_label "NET_A" (shape input) (at 10 0 0) (effects (font (size 1 1)))))"#,
    );

    let loaded = load_schematic_tree(&path).expect("load tree");
    let project = SchematicProject::from_load_result(loaded);
    let diagnostics = erc::run(&project);

    assert!(
        !diagnostics
            .iter()
            .any(|diagnostic| diagnostic.code == "erc-single-global-label"),
        "{diagnostics:#?}"
    );

    let _ = fs::remove_file(path);
}

#[test]
fn erc_reports_root_hierarchical_labels() {
    let path = temp_schematic(
        "erc_root_hierarchical_label",
        r#"(kicad_sch
  (version 20260306)
  (generator "ki2")
  (paper "A4")
  (hierarchical_label "NET_A" (shape input) (at 0 0 0) (effects (font (size 1 1)))))"#,
    );

    let loaded = load_schematic_tree(&path).expect("load tree");
    let project = SchematicProject::from_load_result(loaded);
    let diagnostics = erc::run(&project)
        .into_iter()
        .filter(|diagnostic| diagnostic.code == "erc-pin-not-connected")
        .collect::<Vec<_>>();

    assert_eq!(diagnostics.len(), 1);
    assert_eq!(
        diagnostics[0].message,
        "Hierarchical label 'NET_A' in root sheet cannot be connected to non-existent parent sheet"
    );

    let _ = fs::remove_file(path);
}

#[test]
fn erc_reports_hierarchical_sheet_name_mismatches() {
    let dir = env::temp_dir().join(format!(
        "ki2_erc_hier_sheet_mismatch_{}",
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("clock")
            .as_nanos()
    ));
    fs::create_dir_all(&dir).expect("mkdir");
    let root_path = dir.join("root.kicad_sch");
    let child_path = dir.join("child.kicad_sch");

    let child_src = r#"(kicad_sch
  (version 20260306)
  (generator "ki2")
  (paper "A4")
  (hierarchical_label "OUT" (shape input) (at 0 5 0) (effects (font (size 1 1)))))"#;
    let root_src = format!(
        r#"(kicad_sch
  (version 20260306)
  (generator "ki2")
  (paper "A4")
  (wire (pts (xy -5 5) (xy 0 5)))
  (sheet (at 0 0) (size 20 10)
    (uuid "81111111-1111-1111-1111-111111111111")
    (property "Sheetname" "Child" (id 0) (at 0 0 0) (effects (font (size 1 1))))
    (property "Sheetfile" "{}" (id 1) (at 0 0 0) (effects (font (size 1 1))))
    (pin "IN" input (at 0 5 180) (uuid "82222222-2222-2222-2222-222222222222"))))"#,
        child_path.display()
    );

    fs::write(&root_path, root_src).expect("write root");
    fs::write(&child_path, child_src).expect("write child");

    let loaded = load_schematic_tree(&root_path).expect("load tree");
    let project = SchematicProject::from_load_result(loaded);
    let diagnostics = erc::run(&project)
        .into_iter()
        .filter(|diagnostic| diagnostic.code == "erc-hier-label-mismatch")
        .collect::<Vec<_>>();

    assert_eq!(diagnostics.len(), 2);
    assert!(diagnostics.iter().any(|diagnostic| {
        diagnostic
            .message
            .contains("Sheet pin IN has no matching hierarchical label inside the sheet")
    }));
    assert!(diagnostics.iter().any(|diagnostic| {
        diagnostic
            .message
            .contains("Hierarchical label OUT has no matching sheet pin in the parent sheet")
    }));

    let _ = fs::remove_file(root_path);
    let _ = fs::remove_file(child_path);
    let _ = fs::remove_dir(dir);
}

#[test]
fn erc_reports_dangling_sheet_pins() {
    let dir = env::temp_dir().join(format!(
        "ki2_erc_dangling_sheet_pin_{}",
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("clock")
            .as_nanos()
    ));
    fs::create_dir_all(&dir).expect("mkdir");
    let root_path = dir.join("root.kicad_sch");
    let child_path = dir.join("child.kicad_sch");

    let child_src = r#"(kicad_sch
  (version 20260306)
  (generator "ki2")
  (paper "A4")
  (hierarchical_label "IN" (shape input) (at 0 5 0) (effects (font (size 1 1)))))"#;
    let root_src = format!(
        r#"(kicad_sch
  (version 20260306)
  (generator "ki2")
  (paper "A4")
  (sheet (at 0 0) (size 20 10)
    (uuid "83333333-3333-3333-3333-333333333333")
    (property "Sheetname" "Child" (id 0) (at 0 0 0) (effects (font (size 1 1))))
    (property "Sheetfile" "{}" (id 1) (at 0 0 0) (effects (font (size 1 1))))
    (pin "IN" input (at 0 5 180) (uuid "84444444-4444-4444-4444-444444444444"))))"#,
        child_path.display()
    );

    fs::write(&root_path, root_src).expect("write root");
    fs::write(&child_path, child_src).expect("write child");

    let loaded = load_schematic_tree(&root_path).expect("load tree");
    let project = SchematicProject::from_load_result(loaded);
    let diagnostics = erc::run(&project)
        .into_iter()
        .filter(|diagnostic| diagnostic.code == "erc-pin-not-connected")
        .collect::<Vec<_>>();

    assert!(
        diagnostics
            .iter()
            .any(|diagnostic| diagnostic.message == "Pin not connected")
    );

    let _ = fs::remove_file(root_path);
    let _ = fs::remove_file(child_path);
    let _ = fs::remove_dir(dir);
}

#[test]
fn erc_matches_hierarchical_sheet_pins_by_shown_text() {
    let dir = env::temp_dir().join(format!(
        "ki2_erc_hier_sheet_shown_text_{}",
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("clock")
            .as_nanos()
    ));
    fs::create_dir_all(&dir).expect("mkdir");
    let root_path = dir.join("root.kicad_sch");
    let child_path = dir.join("child.kicad_sch");

    let child_src = r#"(kicad_sch
  (version 20260306)
  (generator "ki2")
  (paper "A4")
  (hierarchical_label "Child" (shape input) (at 0 5 0) (effects (font (size 1 1)))))"#;
    let root_src = format!(
        r#"(kicad_sch
  (version 20260306)
  (generator "ki2")
  (paper "A4")
  (sheet (at 0 0) (size 20 10)
    (uuid "91111111-1111-1111-1111-111111111111")
    (property "Sheetname" "Child" (id 0) (at 0 0 0) (effects (font (size 1 1))))
    (property "Sheetfile" "{}" (id 1) (at 0 0 0) (effects (font (size 1 1))))
    (pin "${{SHEETNAME}}" input (at 0 5 180) (uuid "92222222-2222-2222-2222-222222222222"))))"#,
        child_path.display()
    );

    fs::write(&root_path, root_src).expect("write root");
    fs::write(&child_path, child_src).expect("write child");

    let loaded = load_schematic_tree(&root_path).expect("load tree");
    let project = SchematicProject::from_load_result(loaded);
    let diagnostics = erc::run(&project)
        .into_iter()
        .filter(|diagnostic| diagnostic.code == "erc-hier-label-mismatch")
        .collect::<Vec<_>>();

    assert!(diagnostics.is_empty(), "{diagnostics:#?}");

    let _ = fs::remove_file(root_path);
    let _ = fs::remove_file(child_path);
    let _ = fs::remove_dir(dir);
}

#[test]
fn erc_reports_dangling_directive_labels() {
    let path = temp_schematic(
        "erc_dangling_directive_label",
        r#"(kicad_sch
  (version 20260306)
  (generator "ki2")
  (paper "A4")
  (directive_label "D" (shape dot) (at 5 0 0) (effects (font (size 1 1)))))"#,
    );

    let loaded = load_schematic_tree(&path).expect("load tree");
    let project = SchematicProject::from_load_result(loaded);
    let diagnostics = erc::run(&project)
        .into_iter()
        .filter(|diagnostic| diagnostic.code == "erc-label-dangling")
        .collect::<Vec<_>>();

    assert!(
        diagnostics
            .iter()
            .any(|diagnostic| diagnostic.message == "Label not connected")
    );

    let _ = fs::remove_file(path);
}

#[test]
fn erc_allows_overlapping_directive_labels() {
    let path = temp_schematic(
        "erc_overlapping_directive_labels",
        r#"(kicad_sch
  (version 20260306)
  (generator "ki2")
  (paper "A4")
  (directive_label "D" (shape dot) (at 5 0 0) (effects (font (size 1 1))))
  (directive_label "D2" (shape dot) (at 5 0 0) (effects (font (size 1 1)))))"#,
    );

    let loaded = load_schematic_tree(&path).expect("load tree");
    let project = SchematicProject::from_load_result(loaded);
    let diagnostics = erc::run(&project);

    assert!(
        !diagnostics
            .iter()
            .any(|diagnostic| diagnostic.code == "erc-label-dangling"),
        "{diagnostics:#?}"
    );

    let _ = fs::remove_file(path);
}

#[test]
fn erc_reports_directive_label_inside_rule_area_as_dangling() {
    // upstream: SCH_RULE_AREA::RefreshContainedItemsAndDirectives attaches a
    //   directive only when GetPolyShape().CollideEdge(point, nullptr, 5)
    //   hits the border; an interior directive is not attached
    //   (m_connected_rule_areas stays empty) and IsDangling() stays true.
    let path = temp_schematic(
        "erc_directive_label_rule_area",
        r#"(kicad_sch
  (version 20260306)
  (generator "ki2")
  (paper "A4")
  (rule_area (polyline (pts (xy 0 0) (xy 10 0) (xy 10 10) (xy 0 10))))
  (directive_label "D" (shape dot) (at 5 5 0) (effects (font (size 1 1)))))"#,
    );

    let loaded = load_schematic_tree(&path).expect("load tree");
    let project = SchematicProject::from_load_result(loaded);
    let diagnostics = erc::run(&project);

    assert!(
        diagnostics
            .iter()
            .any(|diagnostic| diagnostic.code == "erc-label-dangling"),
        "{diagnostics:#?}"
    );

    let _ = fs::remove_file(path);
}

#[test]
fn erc_allows_directive_label_on_rule_area_border() {
    // upstream: border CollideEdge attachment clears IsDangling() even with
    //   no wire connection.
    let path = temp_schematic(
        "erc_directive_label_rule_area_border",
        r#"(kicad_sch
  (version 20260306)
  (generator "ki2")
  (paper "A4")
  (rule_area (polyline (pts (xy 0 0) (xy 10 0) (xy 10 10) (xy 0 10))))
  (directive_label "D" (shape dot) (at 5 0 0) (effects (font (size 1 1)))))"#,
    );

    let loaded = load_schematic_tree(&path).expect("load tree");
    let project = SchematicProject::from_load_result(loaded);
    let diagnostics = erc::run(&project);

    assert!(
        !diagnostics
            .iter()
            .any(|diagnostic| diagnostic.code == "erc-label-dangling"),
        "{diagnostics:#?}"
    );

    let _ = fs::remove_file(path);
}

#[test]
fn erc_deduplicates_reused_screen_label_checks_by_driver_instance() {
    let dir = env::temp_dir().join(format!(
        "ki2_erc_reused_label_driver_{}",
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("clock")
            .as_nanos()
    ));
    fs::create_dir_all(&dir).expect("mkdir");
    let root_path = dir.join("root.kicad_sch");
    let child_path = dir.join("child.kicad_sch");

    let child_src = r#"(kicad_sch
  (version 20260306)
  (generator "eeschema")
  (uuid "73926000-0000-0000-0000-000000000101")
  (paper "A4")
  (global_label "SIG" (shape input) (at 5 0 0) (effects (font (size 1 1)))))"#;
    let root_src = r#"(kicad_sch
  (version 20260306)
  (generator "eeschema")
  (uuid "73926000-0000-0000-0000-000000000001")
  (paper "A4")
  (sheet (at 0 0) (size 10 10) (uuid "73926000-0000-0000-0000-000000000002")
    (property "Sheetname" "A")
    (property "Sheetfile" "child.kicad_sch"))
  (sheet (at 20 0) (size 10 10) (uuid "73926000-0000-0000-0000-000000000003")
    (property "Sheetname" "B")
    (property "Sheetfile" "child.kicad_sch"))
  (sheet_instances
    (path "" (page "1"))
    (path "/73926000-0000-0000-0000-000000000001/73926000-0000-0000-0000-000000000002" (page "2"))
    (path "/73926000-0000-0000-0000-000000000001/73926000-0000-0000-0000-000000000003" (page "3"))))"#;

    fs::write(&root_path, root_src).expect("write root");
    fs::write(&child_path, child_src).expect("write child");

    let loaded = load_schematic_tree(&root_path).expect("load tree");
    let project = SchematicProject::from_load_result(loaded);
    let diagnostics = erc::run(&project)
        .into_iter()
        .filter(|diagnostic| diagnostic.code == "erc-label-dangling")
        .collect::<Vec<_>>();

    assert_eq!(diagnostics.len(), 1);
    assert_eq!(diagnostics[0].message, "Label not connected");

    let _ = fs::remove_file(root_path);
    let _ = fs::remove_file(child_path);
    let _ = fs::remove_dir(dir);
}

#[test]
fn erc_reports_floating_wires_and_dangling_endpoints() {
    let path = temp_schematic(
        "erc_floating_wire",
        r#"(kicad_sch
  (version 20260306)
  (generator "ki2")
  (paper "A4")
  (wire (pts (xy 0 0) (xy 10 0))))"#,
    );

    let loaded = load_schematic_tree(&path).expect("load tree");
    let project = SchematicProject::from_load_result(loaded);
    let diagnostics = erc::run(&project);

    assert!(diagnostics.iter().any(|diagnostic| {
        diagnostic.code == "erc-wire-dangling"
            && diagnostic.message == "Wires not connected to anything"
    }));
    assert_eq!(
        diagnostics
            .iter()
            .filter(|diagnostic| {
                diagnostic.code == "erc-unconnected-wire-endpoint"
                    && diagnostic.message == "Unconnected wire endpoint"
            })
            .count(),
        2
    );

    let _ = fs::remove_file(path);
}

#[test]
fn erc_allows_connected_wire_endpoints() {
    let path = temp_schematic(
        "erc_connected_wire",
        r#"(kicad_sch
  (version 20260306)
  (generator "ki2")
  (paper "A4")
  (global_label "NET" (shape input) (at 0 0 0) (effects (font (size 1 1))))
  (global_label "NET" (shape input) (at 10 0 0) (effects (font (size 1 1))))
  (wire (pts (xy 0 0) (xy 10 0))))"#,
    );

    let loaded = load_schematic_tree(&path).expect("load tree");
    let project = SchematicProject::from_load_result(loaded);
    let diagnostics = erc::run(&project);

    assert!(
        !diagnostics.iter().any(|diagnostic| {
            diagnostic.code == "erc-wire-dangling"
                || diagnostic.code == "erc-unconnected-wire-endpoint"
        }),
        "{diagnostics:#?}"
    );

    let _ = fs::remove_file(path);
}

#[test]
fn erc_reports_floating_bus_entries_and_dangling_bus_entry_endpoints() {
    let path = temp_schematic(
        "erc_floating_bus_entry",
        r#"(kicad_sch
  (version 20260306)
  (generator "ki2")
  (paper "A4")
  (bus_entry (at 0 0) (size 10 10)))"#,
    );

    let loaded = load_schematic_tree(&path).expect("load tree");
    let project = SchematicProject::from_load_result(loaded);
    let diagnostics = erc::run(&project);

    assert!(diagnostics.iter().any(|diagnostic| {
        diagnostic.code == "erc-wire-dangling"
            && diagnostic.message == "Wires not connected to anything"
    }));
    assert!(diagnostics.iter().any(|diagnostic| {
        diagnostic.code == "erc-unconnected-wire-endpoint"
            && diagnostic.message == "Unconnected wire to bus entry"
    }));
    assert!(diagnostics.iter().any(|diagnostic| {
        diagnostic.code == "erc-unconnected-wire-endpoint"
            && diagnostic.message == "Unconnected wire to bus entry"
    }));

    let _ = fs::remove_file(path);
}

#[test]
fn erc_allows_bus_entry_endpoint_connected_to_wire() {
    let path = temp_schematic(
        "erc_connected_bus_entry",
        r#"(kicad_sch
  (version 20260306)
  (generator "ki2")
  (paper "A4")
  (wire (pts (xy -5 0) (xy 0 0)))
  (bus_entry (at 0 0) (size 10 10)))"#,
    );

    let loaded = load_schematic_tree(&path).expect("load tree");
    let project = SchematicProject::from_load_result(loaded);
    let diagnostics = erc::run(&project);

    assert_eq!(
        diagnostics
            .iter()
            .filter(|diagnostic| {
                diagnostic.code == "erc-unconnected-wire-endpoint"
                    && diagnostic.message == "Unconnected wire to bus entry"
            })
            .count(),
        1,
        "{diagnostics:#?}"
    );

    let _ = fs::remove_file(path);
}

#[test]
fn erc_keeps_fractionally_rounded_driverless_bus_entry_connected() {
    let loaded = load_schematic_tree(&fixture("bus_entry_fractional_rounding.kicad_sch"))
        .expect("load fractional bus-entry fixture");
    let project = SchematicProject::from_load_result(loaded);
    let diagnostics = erc::run(&project);

    assert_eq!(
        diagnostics
            .iter()
            .filter(|diagnostic| {
                diagnostic.code == "erc-unconnected-wire-endpoint"
                    && diagnostic.message == "Unconnected wire to bus entry"
            })
            .count(),
        0,
        "the rounded bus-entry endpoint must attach to the driverless bus: {diagnostics:#?}"
    );
    assert_eq!(
        diagnostics
            .iter()
            .filter(|diagnostic| diagnostic.code == "erc-wire-dangling")
            .count(),
        1,
        "fixture must retain the dangling wire component: {diagnostics:#?}"
    );
}

#[test]
fn erc_bus_touching_wire_side_of_entry_does_not_satisfy_bus_entry_wire_endpoint() {
    let path = temp_schematic(
        "erc_bus_touching_bus_entry_wire_side",
        r#"(kicad_sch
  (version 20260306)
  (generator "ki2")
  (paper "A4")
  (wire (pts (xy -5 0) (xy 0 0)))
  (bus (pts (xy -10 0) (xy 0 0)))
  (bus (pts (xy 20 20) (xy 30 20)))
  (bus_entry (at 0 0) (size 10 10)))"#,
    );

    let loaded = load_schematic_tree(&path).expect("load tree");
    let project = SchematicProject::from_load_result(loaded);
    let diagnostics = erc::run(&project);

    assert_eq!(
        diagnostics
            .iter()
            .filter(|diagnostic| {
                diagnostic.code == "erc-unconnected-wire-endpoint"
                    && diagnostic.message == "Unconnected wire to bus entry"
            })
            .count(),
        1,
        "{diagnostics:#?}"
    );

    let _ = fs::remove_file(path);
}

#[test]
fn erc_two_wires_at_bus_entry_leave_one_endpoint_dangling() {
    let path = temp_schematic(
        "erc_two_wires_at_bus_entry",
        r#"(kicad_sch
  (version 20260306)
  (generator "ki2")
  (paper "A4")
  (wire (pts (xy -5 0) (xy 0 0)))
  (wire (pts (xy 10 10) (xy 15 10)))
  (bus_entry (at 0 0) (size 10 10)))"#,
    );

    let loaded = load_schematic_tree(&path).expect("load tree");
    let project = SchematicProject::from_load_result(loaded);
    let diagnostics = erc::run(&project);

    assert_eq!(
        diagnostics
            .iter()
            .filter(|diagnostic| {
                diagnostic.code == "erc-unconnected-wire-endpoint"
                    && diagnostic.message == "Unconnected wire to bus entry"
            })
            .count(),
        1,
        "same-kind wire contacts connect only the first matching end per KiCad's state machine: {diagnostics:#?}"
    );

    let _ = fs::remove_file(path);
}

#[test]
fn erc_bus_entry_midpoint_bus_connection_satisfies_only_bus_side_endpoint() {
    let path = temp_schematic(
        "erc_bus_entry_midpoint_bus_connection",
        r#"(kicad_sch
  (version 20260306)
  (generator "ki2")
  (paper "A4")
  (wire (pts (xy -5 5) (xy 0 0)))
  (bus (pts (xy -10 0) (xy 10 0)))
  (bus_entry (at 0 0) (size -5 5)))"#,
    );

    let loaded = load_schematic_tree(&path).expect("load tree");
    let project = SchematicProject::from_load_result(loaded);
    let diagnostics = erc::run(&project);

    assert_eq!(
        diagnostics
            .iter()
            .filter(|diagnostic| {
                diagnostic.code == "erc-unconnected-wire-endpoint"
                    && diagnostic.message == "Unconnected wire to bus entry"
            })
            .count(),
        0,
        "{diagnostics:#?}"
    );

    let _ = fs::remove_file(path);
}

#[test]
fn erc_reports_bus_to_net_conflicts_from_connected_lines() {
    let path = temp_schematic(
        "erc_bus_to_net_lines",
        r#"(kicad_sch
  (version 20260306)
  (generator "ki2")
  (paper "A4")
  (wire (pts (xy -10 0) (xy 0 0)))
  (bus (pts (xy 0 0) (xy 10 0))))"#,
    );

    let loaded = load_schematic_tree(&path).expect("load tree");
    let project = SchematicProject::from_load_result(loaded);
    let diagnostics = erc::run(&project);

    assert!(diagnostics.iter().any(|diagnostic| {
        diagnostic.code == "erc-bus-to-net-conflict"
            && diagnostic.message == "Invalid connection between bus and net items"
    }));

    let _ = fs::remove_file(path);
}

#[test]
fn erc_reports_bus_to_net_conflicts_from_bus_label_and_wire() {
    let path = temp_schematic(
        "erc_bus_to_net_label",
        r#"(kicad_sch
  (version 20260306)
  (generator "ki2")
  (paper "A4")
  (wire (pts (xy 0 0) (xy 10 0)))
  (global_label "DATA[0..7]" (shape input) (at 0 0 0) (effects (font (size 1 1))))
  (global_label "NET_A" (shape input) (at 10 0 0) (effects (font (size 1 1)))))"#,
    );

    let loaded = load_schematic_tree(&path).expect("load tree");
    let project = SchematicProject::from_load_result(loaded);
    let diagnostics = erc::run(&project);

    assert!(diagnostics.iter().any(|diagnostic| {
        diagnostic.code == "erc-bus-to-net-conflict"
            && diagnostic.message == "Invalid connection between bus and net items"
    }));

    let _ = fs::remove_file(path);
}

#[test]
fn erc_reports_bus_to_bus_conflicts() {
    let dir = env::temp_dir().join(format!(
        "ki2_erc_bus_to_bus_conflict_{}",
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("clock")
            .as_nanos()
    ));
    fs::create_dir_all(&dir).expect("mkdir");
    let root_path = dir.join("root.kicad_sch");
    let child_path = dir.join("child.kicad_sch");

    let child_src = r#"(kicad_sch
  (version 20260306)
  (generator "ki2")
  (paper "A4")
  (hierarchical_label "ADDR[0..7]" (shape input) (at 0 5 0) (effects (font (size 1 1)))))"#;
    let root_src = format!(
        r#"(kicad_sch
  (version 20260306)
  (generator "ki2")
  (paper "A4")
  (wire (pts (xy -5 5) (xy 0 5)))
  (sheet (at 0 0) (size 20 10)
    (uuid "85555555-5555-5555-5555-555555555555")
    (property "Sheetname" "Child" (id 0) (at 0 0 0) (effects (font (size 1 1))))
    (property "Sheetfile" "{}" (id 1) (at 0 0 0) (effects (font (size 1 1))))
    (pin "ADDR[0..7]" input (at 0 5 180) (uuid "86666666-6666-6666-6666-666666666666")))
  (global_label "DATA[0..7]" (shape input) (at -5 5 0) (effects (font (size 1 1)))))"#,
        child_path.display()
    );

    fs::write(&root_path, root_src).expect("write root");
    fs::write(&child_path, child_src).expect("write child");

    let loaded = load_schematic_tree(&root_path).expect("load tree");
    let project = SchematicProject::from_load_result(loaded);
    let diagnostics = erc::run(&project);

    assert!(diagnostics.iter().any(|diagnostic| {
        diagnostic.code == "erc-bus-to-net-conflict"
            && diagnostic.message == "Invalid connection between bus and net items"
    }));

    let _ = fs::remove_file(root_path);
    let _ = fs::remove_file(child_path);
    let _ = fs::remove_dir(dir);
}

#[test]
fn erc_reports_bus_to_bus_conflicts_from_sheet_pin_shown_text() {
    let dir = env::temp_dir().join(format!(
        "ki2_erc_bus_to_bus_shown_text_{}",
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("clock")
            .as_nanos()
    ));
    fs::create_dir_all(&dir).expect("mkdir");
    let root_path = dir.join("root.kicad_sch");
    let child_path = dir.join("child.kicad_sch");

    let child_src = r#"(kicad_sch
  (version 20260306)
  (generator "ki2")
  (paper "A4")
  (hierarchical_label "Child[0..7]" (shape input) (at 0 5 0) (effects (font (size 1 1)))))"#;
    let root_src = format!(
        r#"(kicad_sch
  (version 20260306)
  (generator "ki2")
  (paper "A4")
  (wire (pts (xy -5 5) (xy 0 5)))
  (sheet (at 0 0) (size 20 10)
    (uuid "95555555-5555-5555-5555-555555555555")
    (property "Sheetname" "Child" (id 0) (at 0 0 0) (effects (font (size 1 1))))
    (property "Sheetfile" "{}" (id 1) (at 0 0 0) (effects (font (size 1 1))))
    (pin "${{SHEETNAME}}[0..7]" input (at 0 5 180) (uuid "96666666-6666-6666-6666-666666666666")))
  (global_label "DATA[0..7]" (shape input) (at -5 5 0) (effects (font (size 1 1)))))"#,
        child_path.display()
    );

    fs::write(&root_path, root_src).expect("write root");
    fs::write(&child_path, child_src).expect("write child");

    let loaded = load_schematic_tree(&root_path).expect("load tree");
    let project = SchematicProject::from_load_result(loaded);
    let diagnostics = erc::run(&project);

    assert!(diagnostics.iter().any(|diagnostic| {
        diagnostic.code == "erc-bus-to-net-conflict"
            && diagnostic.message == "Invalid connection between bus and net items"
    }));

    let _ = fs::remove_file(root_path);
    let _ = fs::remove_file(child_path);
    let _ = fs::remove_dir(dir);
}

#[test]
fn erc_allows_bus_to_bus_overlap_on_shared_member() {
    let path = temp_schematic(
        "erc_bus_to_bus_overlap",
        r#"(kicad_sch
  (version 20260306)
  (generator "ki2")
  (paper "A4")
  (wire (pts (xy -5 5) (xy 10 5)))
  (global_label "DATA[0..7]" (shape input) (at -5 5 0) (effects (font (size 1 1))))
  (hierarchical_label "DATA[7..9]" (shape input) (at 10 5 0) (effects (font (size 1 1)))))"#,
    );

    let loaded = load_schematic_tree(&path).expect("load tree");
    let project = SchematicProject::from_load_result(loaded);
    let diagnostics = erc::run(&project);

    assert!(
        !diagnostics
            .iter()
            .any(|diagnostic| diagnostic.code == "erc-bus-to-bus-conflict"),
        "{diagnostics:#?}"
    );

    let _ = fs::remove_file(path);
}

#[test]
fn erc_reports_bus_entry_member_conflicts() {
    let path = temp_schematic(
        "erc_bus_entry_conflict",
        r#"(kicad_sch
  (version 20260306)
  (generator "ki2")
  (paper "A4")
  (wire (pts (xy -5 5) (xy 0 0)))
  (bus (pts (xy 0 0) (xy 10 0)))
  (bus_entry (at 0 0) (size -5 5))
  (label "ADDR9" (at -5 5 0) (effects (font (size 1 1))))
  (global_label "DATA[0..7]" (shape input) (at 10 0 0) (effects (font (size 1 1)))))"#,
    );

    let loaded = load_schematic_tree(&path).expect("load tree");
    let project = SchematicProject::from_load_result(loaded);
    let diagnostics = erc::run(&project);

    assert!(diagnostics.iter().any(|diagnostic| {
        diagnostic.code == "erc-bus-entry-conflict"
            && diagnostic.message
                == "Net /ADDR9 is graphically connected to bus DATA[0..7] but is not a member of that bus"
    }));
    assert!(
        !diagnostics
            .iter()
            .any(|diagnostic| diagnostic.code == "erc-bus-to-net-conflict"),
        "{diagnostics:#?}"
    );

    let _ = fs::remove_file(path);
}

#[test]
fn erc_allows_prefixed_bus_group_member_entries() {
    let path = temp_schematic(
        "erc_bus_entry_prefixed_group_member",
        r#"(kicad_sch
  (version 20260306)
  (generator "ki2")
  (paper "A4")
  (wire (pts (xy -5 5) (xy 0 0)))
  (bus (pts (xy 0 0) (xy 10 0)))
  (bus_entry (at 0 0) (size -5 5))
  (global_label "USB.DP" (shape input) (at -5 5 0) (effects (font (size 1 1))))
  (global_label "USB{DP DM}" (shape input) (at 10 0 0) (effects (font (size 1 1)))))"#,
    );

    let loaded = load_schematic_tree(&path).expect("load tree");
    let project = SchematicProject::from_load_result(loaded);
    let diagnostics = erc::run(&project);

    assert!(
        !diagnostics
            .iter()
            .any(|diagnostic| diagnostic.code == "erc-bus-entry-conflict"),
        "{diagnostics:#?}"
    );

    let _ = fs::remove_file(path);
}

#[test]
fn erc_allows_bus_alias_member_entries() {
    let path = temp_schematic(
        "erc_bus_entry_alias_member",
        r#"(kicad_sch
  (version 20260306)
  (generator "ki2")
  (paper "A4")
  (bus_alias "DATA" (members D[0..3]))
  (wire (pts (xy -5 5) (xy 0 0)))
  (bus (pts (xy 0 0) (xy 10 0)))
  (bus_entry (at 0 0) (size -5 5))
  (global_label "D0" (shape input) (at -5 5 0) (effects (font (size 1 1))))
  (global_label "DATA" (shape input) (at 10 0 0) (effects (font (size 1 1)))))"#,
    );

    let loaded = load_schematic_tree(&path).expect("load tree");
    let project = SchematicProject::from_load_result(loaded);
    let diagnostics = erc::run(&project);

    assert!(
        !diagnostics
            .iter()
            .any(|diagnostic| diagnostic.code == "erc-bus-entry-conflict"),
        "{diagnostics:#?}"
    );

    let _ = fs::remove_file(path);
}

#[test]
fn erc_reports_one_bus_entry_conflict_from_driver_name() {
    let path = temp_schematic(
        "erc_bus_entry_driver_name_conflict",
        r#"(kicad_sch
  (version 20260306)
  (generator "ki2")
  (paper "A4")
  (wire (pts (xy -10 5) (xy 0 0)))
  (bus (pts (xy 0 0) (xy 10 0)))
  (bus_entry (at 0 0) (size -5 5))
  (label "ADDR9" (at -10 5 0) (effects (font (size 1 1))))
  (label "ALT9" (at -5 5 0) (effects (font (size 1 1))))
  (global_label "DATA[0..7]" (shape input) (at 10 0 0) (effects (font (size 1 1)))))"#,
    );

    let loaded = load_schematic_tree(&path).expect("load tree");
    let project = SchematicProject::from_load_result(loaded);
    let diagnostics = erc::run(&project);

    let conflicts = diagnostics
        .iter()
        .filter(|diagnostic| diagnostic.code == "erc-bus-entry-conflict")
        .collect::<Vec<_>>();
    assert_eq!(conflicts.len(), 1, "{diagnostics:#?}");
    // upstream ercCheckBusEntryConnections: net name is
    // m_driver_connection->Name() (ALT9 label driver), not the
    // alphabetical first test name; verified against native kicad-cli
    // ERC on this fixture (net_not_bus_member /ALT9).
    assert_eq!(
        conflicts[0].message,
        "Net /ALT9 is graphically connected to bus DATA[0..7] but is not a member of that bus"
    );

    let _ = fs::remove_file(path);
}

#[test]
fn erc_counts_buses_as_four_way_junction_items() {
    let path = temp_schematic(
        "erc_four_way_excludes_bus",
        r#"(kicad_sch
  (version 20260306)
  (generator "ki2")
  (paper "A4")
  (wire (pts (xy -10 0) (xy 0 0)))
  (wire (pts (xy 0 0) (xy 10 0)))
  (wire (pts (xy 0 -10) (xy 0 0)))
  (bus (pts (xy 0 0) (xy 0 10)))
  (junction (at 0 0)))"#,
    );

    let loaded = load_schematic_tree(&path).expect("load tree");
    let project = SchematicProject::from_load_result(loaded);
    // upstream TestFourWayJunction connMap counts SCH_LINE items
    // including buses: 3 wires + 1 bus at the origin is four items.
    let diagnostics = erc::check_four_way_junction(&project);

    assert!(
        diagnostics
            .iter()
            .any(|diagnostic| diagnostic.code == "erc-four-way-junction"),
        "{diagnostics:#?}"
    );

    let _ = fs::remove_file(path);
}

#[test]
fn erc_suppresses_bus_entry_conflicts_for_global_label_override() {
    let path = temp_schematic(
        "erc_bus_entry_global_override",
        r#"(kicad_sch
  (version 20260306)
  (generator "ki2")
  (paper "A4")
  (wire (pts (xy -10 5) (xy 0 0)))
  (bus (pts (xy 0 0) (xy 10 0)))
  (bus_entry (at 0 0) (size -5 5))
  (label "ADDR9" (at -10 5 0) (effects (font (size 1 1))))
  (global_label "OVERRIDE" (shape input) (at -5 5 0) (effects (font (size 1 1))))
  (global_label "DATA[0..7]" (shape input) (at 10 0 0) (effects (font (size 1 1)))))"#,
    );

    let loaded = load_schematic_tree(&path).expect("load tree");
    let project = SchematicProject::from_load_result(loaded);
    let diagnostics = erc::run(&project);

    assert!(
        !diagnostics
            .iter()
            .any(|diagnostic| diagnostic.code == "erc-bus-entry-conflict"),
        "{diagnostics:#?}"
    );

    let _ = fs::remove_file(path);
}

#[test]
fn erc_allows_connected_directive_labels() {
    let path = temp_schematic(
        "erc_connected_directive_label",
        r#"(kicad_sch
  (version 20260306)
  (generator "ki2")
  (paper "A4")
  (wire (pts (xy 0 0) (xy 10 0)))
  (directive_label "D" (shape dot) (at 5 0 0) (effects (font (size 1 1)))))"#,
    );

    let loaded = load_schematic_tree(&path).expect("load tree");
    let project = SchematicProject::from_load_result(loaded);
    let diagnostics = erc::run(&project);

    assert!(
        !diagnostics.iter().any(|diagnostic| {
            diagnostic.code == "erc-label-dangling"
                && diagnostic.message.contains("Directive label")
        }),
        "{diagnostics:#?}"
    );

    let _ = fs::remove_file(path);
}

#[test]
fn erc_allows_similar_local_labels_on_different_sheets() {
    let dir = env::temp_dir().join(format!(
        "ki2_erc_similar_local_labels_{}",
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("clock")
            .as_nanos()
    ));
    fs::create_dir_all(&dir).expect("mkdir");
    let root_path = dir.join("root.kicad_sch");
    let child_path = dir.join("child.kicad_sch");

    let child_src = r#"(kicad_sch
  (version 20260306)
  (generator "ki2")
  (paper "A4")
  (label "net_a" (at 0 0 0) (effects (font (size 1 1)))))"#;
    let root_src = format!(
        r#"(kicad_sch
  (version 20260306)
  (generator "ki2")
  (paper "A4")
  (sheet (at 0 0) (size 20 20)
    (uuid 11111111-1111-1111-1111-111111111111)
    (property "Sheetname" "Child" (id 0) (at 0 0 0) (effects (font (size 1 1))))
    (property "Sheetfile" "{}" (id 1) (at 0 0 0) (effects (font (size 1 1)))))
  (label "Net_A" (at 0 0 0) (effects (font (size 1 1))))
  (sheet_instances
    (path "/"
      (page "1"))
    (path "/11111111-1111-1111-1111-111111111111"
      (page "2"))))"#,
        child_path.display()
    );

    fs::write(&root_path, root_src).expect("write root");
    fs::write(&child_path, child_src).expect("write child");

    let loaded = load_schematic_tree(&root_path).expect("load tree");
    let project = SchematicProject::from_load_result(loaded);
    let diagnostics = erc::run(&project);

    assert!(
        !diagnostics
            .iter()
            .any(|diagnostic| diagnostic.code == "erc-similar-labels"),
        "{diagnostics:#?}"
    );

    let _ = fs::remove_file(root_path);
    let _ = fs::remove_file(child_path);
    let _ = fs::remove_dir(dir);
}

#[test]
fn erc_reports_footprint_filter_mismatches() {
    let path = temp_schematic(
        "erc_footprint_filter_mismatch",
        r#"(kicad_sch
  (version 20260306)
  (generator "ki2")
  (paper "A4")
  (lib_symbols
    (symbol "Device:R"
      (property "Reference" "R" (id 0) (at 0 0 0) (effects (font (size 1 1))))
      (property "Value" "R" (id 1) (at 0 0 0) (effects (font (size 1 1))))
      (property "ki_fp_filters" "R_* 0603")))
  (symbol
    (lib_id "Device:R")
    (at 0 0 0)
    (unit 1)
    (property "Reference" "R1" (at 0 0 0) (effects (font (size 1 1))))
    (property "Value" "10k" (at 0 0 0) (effects (font (size 1 1))))
    (property "Footprint" "Package_SO:SOIC-8" (at 0 0 0) (effects (font (size 1 1))))))"#,
    );

    let pro_path = path.with_extension("kicad_pro");
    fs::write(
        &pro_path,
        r#"{"erc": {"rule_severities": {"footprint_filter": "error"}}}"#,
    )
    .expect("write project");

    let loaded = load_schematic_tree(&path).expect("load tree");
    let project = SchematicProject::from_load_result(loaded);
    let diagnostics = erc::check_footprint_filters(&project);

    assert!(diagnostics.iter().any(|diagnostic| {
        diagnostic.code == "erc-footprint-link-issues"
            && diagnostic
                .message
                .contains("Assigned footprint (soic-8) doesn't match footprint filters (R_* 0603)")
    }));

    let _ = fs::remove_file(pro_path);
    let _ = fs::remove_file(path);
}

#[test]
fn erc_allows_matching_footprint_filters() {
    let path = temp_schematic(
        "erc_footprint_filter_match",
        r#"(kicad_sch
  (version 20260306)
  (generator "ki2")
  (paper "A4")
  (lib_symbols
    (symbol "Device:R"
      (property "Reference" "R" (id 0) (at 0 0 0) (effects (font (size 1 1))))
      (property "Value" "R" (id 1) (at 0 0 0) (effects (font (size 1 1))))
      (property "ki_fp_filters" "R_* 0603")))
  (symbol
    (lib_id "Device:R")
    (at 0 0 0)
    (unit 1)
    (property "Reference" "R1" (at 0 0 0) (effects (font (size 1 1))))
    (property "Value" "10k" (at 0 0 0) (effects (font (size 1 1))))
    (property "Footprint" "Resistor_SMD:R_0603_1608Metric" (at 0 0 0) (effects (font (size 1 1))))))"#,
    );

    let pro_path = path.with_extension("kicad_pro");
    fs::write(
        &pro_path,
        r#"{"erc": {"rule_severities": {"footprint_filter": "error"}}}"#,
    )
    .expect("write project");

    let loaded = load_schematic_tree(&path).expect("load tree");
    let project = SchematicProject::from_load_result(loaded);
    let diagnostics = erc::check_footprint_filters(&project);

    assert!(
        !diagnostics
            .iter()
            .any(|diagnostic| diagnostic.code == "erc-footprint-link-issues"),
        "{diagnostics:#?}"
    );

    let _ = fs::remove_file(pro_path);
    let _ = fs::remove_file(path);
}

#[test]
fn erc_reports_invalid_stacked_pin_notation() {
    let path = temp_schematic(
        "erc_invalid_stacked_pin_notation",
        r#"(kicad_sch
  (version 20260306)
  (generator "ki2")
  (paper "A4")
  (lib_symbols
    (symbol "Device:U"
      (property "Reference" "U" (id 0) (at 0 0 0) (effects (font (size 1 1))))
      (property "Value" "U" (id 1) (at 0 0 0) (effects (font (size 1 1))))
      (symbol "U_1_1"
        (pin input line (at 0 0 180) (length 2.54)
          (name "IN" (effects (font (size 1 1))))
          (number "[1-A]" (effects (font (size 1 1))))))))
  (symbol
    (lib_id "Device:U")
    (at 0 0 0)
    (unit 1)
    (property "Reference" "U1" (at 0 0 0) (effects (font (size 1 1))))
    (property "Value" "IC" (at 0 0 0) (effects (font (size 1 1))))))"#,
    );

    let loaded = load_schematic_tree(&path).expect("load tree");
    let project = SchematicProject::from_load_result(loaded);
    let diagnostics = erc::run(&project);

    assert!(diagnostics.iter().any(|diagnostic| {
        diagnostic.code == "erc-stacked-pin-syntax"
            && diagnostic.severity == ki2::diagnostic::Severity::Warning
            && diagnostic.message == "Pin name resembles stacked pin"
    }));

    let _ = fs::remove_file(path);
}

#[test]
fn erc_allows_valid_stacked_pin_notation() {
    let path = temp_schematic(
        "erc_valid_stacked_pin_notation",
        r#"(kicad_sch
  (version 20260306)
  (generator "ki2")
  (paper "A4")
  (lib_symbols
    (symbol "Device:U"
      (property "Reference" "U" (id 0) (at 0 0 0) (effects (font (size 1 1))))
      (property "Value" "U" (id 1) (at 0 0 0) (effects (font (size 1 1))))
      (symbol "U_1_1"
        (pin input line (at 0 0 180) (length 2.54)
          (name "IN" (effects (font (size 1 1))))
          (number "[1, 2, 3]" (effects (font (size 1 1))))))))
  (symbol
    (lib_id "Device:U")
    (at 0 0 0)
    (unit 1)
    (property "Reference" "U1" (at 0 0 0) (effects (font (size 1 1))))
    (property "Value" "IC" (at 0 0 0) (effects (font (size 1 1))))))"#,
    );

    let loaded = load_schematic_tree(&path).expect("load tree");
    let project = SchematicProject::from_load_result(loaded);
    let diagnostics = erc::run(&project);

    assert!(
        !diagnostics
            .iter()
            .any(|diagnostic| diagnostic.code == "erc-stacked-pin-syntax"),
        "{diagnostics:#?}"
    );

    let _ = fs::remove_file(path);
}

#[test]
fn erc_reports_ground_pins_on_non_ground_nets() {
    let path = temp_schematic(
        "erc_ground_pin_not_ground",
        r##"(kicad_sch
  (version 20260306)
  (generator "ki2")
  (paper "A4")
  (lib_symbols
    (symbol "Device:SplitGround"
      (property "Reference" "U" (id 0) (at 0 0 0) (effects (font (size 1 1))))
      (property "Value" "SplitGround" (id 1) (at 0 0 0) (effects (font (size 1 1))))
      (symbol "SplitGround_1_1"
        (pin power_in line (at 0 0 180) (length 2.54)
          (name "GND" (effects (font (size 1 1))))
          (number "1" (effects (font (size 1 1)))))
        (pin power_in line (at 10 0 0) (length 2.54)
          (name "AGND" (effects (font (size 1 1))))
          (number "2" (effects (font (size 1 1))))))))
  (symbol
    (lib_id "Device:SplitGround")
    (at 0 0 0)
    (unit 1)
    (property "Reference" "U1" (at 0 0 0) (effects (font (size 1 1))))
    (property "Value" "SplitGround" (at 0 0 0) (effects (font (size 1 1)))))
  (wire (pts (xy 0 0) (xy -10 0)))
  (global_label "VCC" (shape input) (at -10 0 0) (effects (font (size 1 1))))
  (wire (pts (xy 10 0) (xy 20 0)))
  (global_label "GND" (shape input) (at 20 0 0) (effects (font (size 1 1)))))"##,
    );

    let loaded = load_schematic_tree(&path).expect("load tree");
    let project = SchematicProject::from_load_result(loaded);
    let diagnostics = erc::run(&project);

    assert!(diagnostics.iter().any(|diagnostic| {
        diagnostic.code == "erc-ground-pin-not-ground"
            && diagnostic
                .message
                .contains("Pin GND not connected to ground net")
    }));

    let _ = fs::remove_file(path);
}

#[test]
fn erc_allows_ground_pins_on_ground_nets() {
    let path = temp_schematic(
        "erc_ground_pin_grounded",
        r##"(kicad_sch
  (version 20260306)
  (generator "ki2")
  (paper "A4")
  (lib_symbols
    (symbol "power:G"
      (power)
      (property "Reference" "#PWR" (id 0) (at 0 0 0) (effects (font (size 1 1))))
      (property "Value" "G" (id 1) (at 0 0 0) (effects (font (size 1 1))))
      (symbol "G_1_1"
        (pin power_in line (at 0 0 180) (length 2.54)
          (name "GND" (effects (font (size 1 1))))
          (number "1" (effects (font (size 1 1))))))))
  (symbol
    (lib_id "power:G")
    (at 0 0 0)
    (unit 1)
    (property "Reference" "#PWR1" (at 0 0 0) (effects (font (size 1 1))))
    (property "Value" "G" (at 0 0 0) (effects (font (size 1 1)))))
  (wire (pts (xy 0 0) (xy -10 0)))
  (global_label "GND" (shape input) (at -10 0 0) (effects (font (size 1 1)))))"##,
    );

    let loaded = load_schematic_tree(&path).expect("load tree");
    let project = SchematicProject::from_load_result(loaded);
    let diagnostics = erc::run(&project);

    assert!(
        !diagnostics
            .iter()
            .any(|diagnostic| diagnostic.code == "erc-ground-pin-not-ground"),
        "{diagnostics:#?}"
    );

    let _ = fs::remove_file(path);
}

#[test]
fn erc_reports_duplicate_pin_numbers_on_different_nets() {
    let path = temp_schematic(
        "erc_duplicate_pin_nets",
        r#"(kicad_sch
  (version 20260306)
  (generator "ki2")
  (paper "A4")
  (lib_symbols
    (symbol "Device:BadDup"
      (property "Reference" "U" (id 0) (at 0 0 0) (effects (font (size 1 1))))
      (property "Value" "BadDup" (id 1) (at 0 0 0) (effects (font (size 1 1))))
      (symbol "BadDup_1_1"
        (pin passive line (at 0 0 180) (length 2.54)
          (name "A" (effects (font (size 1 1))))
          (number "1" (effects (font (size 1 1)))))
        (pin passive line (at 10 0 0) (length 2.54)
          (name "B" (effects (font (size 1 1))))
          (number "1" (effects (font (size 1 1))))))))
  (symbol
    (lib_id "Device:BadDup")
    (at 0 0 0)
    (unit 1)
    (property "Reference" "U1" (at 0 0 0) (effects (font (size 1 1))))
    (property "Value" "BadDup" (at 0 0 0) (effects (font (size 1 1)))))
  (wire (pts (xy 0 0) (xy -10 0)))
  (global_label "NET_A" (shape input) (at -10 0 0) (effects (font (size 1 1))))
  (wire (pts (xy 10 0) (xy 20 0)))
  (global_label "NET_B" (shape input) (at 20 0 0) (effects (font (size 1 1)))))"#,
    );

    let loaded = load_schematic_tree(&path).expect("load tree");
    let project = SchematicProject::from_load_result(loaded);
    let diagnostics = erc::run(&project);

    assert!(diagnostics.iter().any(|diagnostic| {
        diagnostic.code == "erc-duplicate-pin-nets"
            && diagnostic
                .message
                .contains("Pin 1 on symbol 'U1' is connected to different nets: NET_A and NET_B")
    }));

    let _ = fs::remove_file(path);
}

#[test]
fn erc_ignores_duplicate_jumper_pin_numbers() {
    let path = temp_schematic(
        "erc_duplicate_jumper_pin_nets",
        r#"(kicad_sch
  (version 20260306)
  (generator "ki2")
  (paper "A4")
  (lib_symbols
    (symbol "Device:JumperDup"
      (duplicate_pin_numbers_are_jumpers yes)
      (property "Reference" "JP" (id 0) (at 0 0 0) (effects (font (size 1 1))))
      (property "Value" "JumperDup" (id 1) (at 0 0 0) (effects (font (size 1 1))))
      (symbol "JumperDup_1_1"
        (pin passive line (at 0 0 180) (length 2.54)
          (name "A" (effects (font (size 1 1))))
          (number "1" (effects (font (size 1 1)))))
        (pin passive line (at 10 0 0) (length 2.54)
          (name "B" (effects (font (size 1 1))))
          (number "1" (effects (font (size 1 1))))))))
  (symbol
    (lib_id "Device:JumperDup")
    (at 0 0 0)
    (unit 1)
    (property "Reference" "JP1" (at 0 0 0) (effects (font (size 1 1))))
    (property "Value" "JumperDup" (at 0 0 0) (effects (font (size 1 1)))))
  (wire (pts (xy 0 0) (xy -10 0)))
  (global_label "NET_A" (shape input) (at -10 0 0) (effects (font (size 1 1))))
  (wire (pts (xy 10 0) (xy 20 0)))
  (global_label "NET_B" (shape input) (at 20 0 0) (effects (font (size 1 1)))))"#,
    );

    let loaded = load_schematic_tree(&path).expect("load tree");
    let project = SchematicProject::from_load_result(loaded);
    let diagnostics = erc::run(&project);

    assert!(
        !diagnostics
            .iter()
            .any(|diagnostic| diagnostic.code == "erc-duplicate-pin-nets"),
        "{diagnostics:#?}"
    );

    let _ = fs::remove_file(path);
}

#[test]
fn erc_reports_multiunit_pin_number_on_different_nets() {
    let path = temp_schematic(
        "erc_multiunit_pin_conflict",
        r#"(kicad_sch
  (version 20260306)
  (generator "ki2")
  (paper "A4")
  (lib_symbols
    (symbol "Device:SplitUnit"
      (property "Reference" "U" (id 0) (at 0 0 0) (effects (font (size 1 1))))
      (property "Value" "SplitUnit" (id 1) (at 0 0 0) (effects (font (size 1 1))))
      (symbol "SplitUnit_1_1"
        (pin passive line (at 0 0 180) (length 2.54)
          (name "A" (effects (font (size 1 1))))
          (number "1" (effects (font (size 1 1))))))
      (symbol "SplitUnit_2_1"
        (pin passive line (at 0 0 180) (length 2.54)
          (name "B" (effects (font (size 1 1))))
          (number "1" (effects (font (size 1 1))))))))
  (symbol
    (lib_id "Device:SplitUnit")
    (at 0 0 0)
    (unit 1)
    (property "Reference" "U1" (at 0 0 0) (effects (font (size 1 1))))
    (property "Value" "SplitUnit" (at 0 0 0) (effects (font (size 1 1)))))
  (symbol
    (lib_id "Device:SplitUnit")
    (at 20 0 0)
    (unit 2)
    (property "Reference" "U1" (at 20 0 0) (effects (font (size 1 1))))
    (property "Value" "SplitUnit" (at 20 0 0) (effects (font (size 1 1)))))
  (wire (pts (xy 0 0) (xy -10 0)))
  (global_label "NET_A" (shape input) (at -10 0 0) (effects (font (size 1 1))))
  (wire (pts (xy 20 0) (xy 30 0)))
  (global_label "NET_B" (shape input) (at 30 0 0) (effects (font (size 1 1)))))"#,
    );

    let loaded = load_schematic_tree(&path).expect("load tree");
    let project = SchematicProject::from_load_result(loaded);
    let diagnostics = erc::run(&project);

    // The two net names appear in unordered_map iteration order upstream
    // (pointer-ordered subgraph creation feeding NET_MAP), so only their
    // presence in the message is asserted, not their relative order.
    assert!(diagnostics.iter().any(|diagnostic| {
        diagnostic.code == "erc-different-unit-net"
            && diagnostic.message.contains("Pin 1 is connected to both")
            && diagnostic.message.contains("NET_A")
            && diagnostic.message.contains("NET_B")
    }));

    let _ = fs::remove_file(path);
}

#[test]
fn erc_allows_multiunit_pin_number_on_same_net() {
    let path = temp_schematic(
        "erc_multiunit_pin_same_net",
        r#"(kicad_sch
  (version 20260306)
  (generator "ki2")
  (paper "A4")
  (lib_symbols
    (symbol "Device:SplitUnit"
      (property "Reference" "U" (id 0) (at 0 0 0) (effects (font (size 1 1))))
      (property "Value" "SplitUnit" (id 1) (at 0 0 0) (effects (font (size 1 1))))
      (symbol "SplitUnit_1_1"
        (pin passive line (at 0 0 180) (length 2.54)
          (name "A" (effects (font (size 1 1))))
          (number "1" (effects (font (size 1 1))))))
      (symbol "SplitUnit_2_1"
        (pin passive line (at 0 0 180) (length 2.54)
          (name "B" (effects (font (size 1 1))))
          (number "1" (effects (font (size 1 1))))))))
  (symbol
    (lib_id "Device:SplitUnit")
    (at 0 0 0)
    (unit 1)
    (property "Reference" "U1" (at 0 0 0) (effects (font (size 1 1))))
    (property "Value" "SplitUnit" (at 0 0 0) (effects (font (size 1 1)))))
  (symbol
    (lib_id "Device:SplitUnit")
    (at 20 0 0)
    (unit 2)
    (property "Reference" "U1" (at 20 0 0) (effects (font (size 1 1))))
    (property "Value" "SplitUnit" (at 20 0 0) (effects (font (size 1 1)))))
  (wire (pts (xy 0 0) (xy -10 0)))
  (wire (pts (xy 20 0) (xy -10 0)))
  (global_label "NET_A" (shape input) (at -10 0 0) (effects (font (size 1 1)))))"#,
    );

    let loaded = load_schematic_tree(&path).expect("load tree");
    let project = SchematicProject::from_load_result(loaded);
    let diagnostics = erc::run(&project);

    assert!(
        !diagnostics
            .iter()
            .any(|diagnostic| diagnostic.code == "erc-different-unit-net"),
        "{diagnostics:#?}"
    );

    let _ = fs::remove_file(path);
}

#[test]
#[ignore = "requires the installed KiCad symbol libraries"]
fn erc_noconnects_stub_wire_matches_native_counts() {
    // Regression: the PT_NC pin stub wire must produce exactly one
    // wire_dangling, one unconnected-wire-endpoint (far end; the pin at
    // the near end owns it in upstream's screen-level dangling state),
    // and one no-connect-connected marker. Layered live copies of the
    // wire item must not duplicate the floating/endpoint events.
    let path = support::upstream_fixture("netlists/noconnects/noconnects.kicad_sch");
    let loaded = load_schematic_tree(&path).expect("load tree");
    let project = SchematicProject::from_load_result(loaded);
    let diagnostics = erc::run(&project);
    let count = |code: &str| {
        diagnostics
            .iter()
            .filter(|diagnostic| diagnostic.code == code)
            .count()
    };
    assert_eq!(diagnostics.len(), 23, "{diagnostics:#?}");
    assert_eq!(count("erc-wire-dangling"), 1);
    assert_eq!(count("erc-unconnected-wire-endpoint"), 1);
    assert_eq!(count("erc-nc-pin-connected"), 1);
    assert_eq!(count("erc-pin-not-connected"), 10);
    assert_eq!(count("erc-power-pin-not-driven"), 7);
    assert_eq!(count("erc-pin-not-driven"), 2);
    assert_eq!(count("erc-lib-symbol-mismatch"), 1);
}

#[test]
#[ignore = "requires the installed KiCad symbol and footprint libraries"]
fn erc_off_grid_reports_once_per_symbol_on_shared_fixture() {
    // Regression: upstream TestOffGridEndpoints breaks after the first
    // off-grid pin PER SYMBOL (per unique screen); ki2 previously
    // deduplicated per schematic file and under-reported (25 vs the
    // native 35 on this fixture, verified with kicad-cli).
    let path =
        support::upstream_fixture("netlists/complex_hierarchy_shared/complex_hierarchy.kicad_sch");
    let loaded = load_schematic_tree(&path).expect("load tree");
    let project = SchematicProject::from_load_result(loaded);
    let diagnostics = erc::run(&project);
    assert_eq!(
        diagnostics
            .iter()
            .filter(|diagnostic| diagnostic.code == "erc-endpoint-off-grid")
            .count(),
        35,
        "{diagnostics:#?}"
    );
    // Equivalence-filter traversal-order regressions (native-verified
    // counts): the R#1-RV#1 stub's wire_dangling marker loses its
    // len2 collision against the LM358N lib marker, and the pin-3
    // different-unit-net marker wins its collision against a lib
    // marker. Both flips were wrong while the filter simulation
    // replayed a clone-side ERC reinsert wave on top of the
    // occurrence-aware load passes.
    let count = |code: &str| {
        diagnostics
            .iter()
            .filter(|diagnostic| diagnostic.code == code)
            .count()
    };
    assert_eq!(diagnostics.len(), 144, "{diagnostics:#?}");
    assert_eq!(count("erc-wire-dangling"), 32);
    assert_eq!(count("erc-different-unit-net"), 3);
    assert_eq!(count("erc-lib-symbol-issues"), 73);
}

#[test]
fn erc_reports_off_grid_endpoints_from_project_grid() {
    let dir = std::env::temp_dir().join(format!(
        "ki2_erc_off_grid_{}",
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("clock")
            .as_nanos()
    ));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).expect("mkdir");
    let root_path = dir.join("root.kicad_sch");
    let project_path = dir.join("root.kicad_pro");

    fs::write(
        &root_path,
        r#"(kicad_sch
  (version 20260306)
  (generator "ki2")
  (paper "A4")
  (lib_symbols
    (symbol "Device:OffGrid"
      (property "Reference" "U" (id 0) (at 0 0 0) (effects (font (size 1 1))))
      (property "Value" "OffGrid" (id 1) (at 0 0 0) (effects (font (size 1 1))))
      (symbol "OffGrid_1_1"
        (pin passive line (at 0 0 180) (length 2.54)
          (name "A" (effects (font (size 1 1))))
          (number "1" (effects (font (size 1 1))))))))
  (symbol
    (lib_id "Device:OffGrid")
    (at 1 0 0)
    (unit 1)
    (property "Reference" "U1" (at 1 0 0) (effects (font (size 1 1))))
    (property "Value" "OffGrid" (at 1 0 0) (effects (font (size 1 1)))))
  (wire (pts (xy 0 0) (xy 1 0)))
  (bus_entry (at 1 1) (size 0.5 0.5)))"#,
    )
    .expect("write schematic");
    fs::write(
        &project_path,
        "{\n  \"meta\": {\n    \"version\": 2\n  },\n  \"schematic\": {\n    \"connection_grid_size\": 50.0\n  }\n}\n",
    )
    .expect("write project");

    let loaded = load_schematic_tree(&root_path).expect("load tree");
    let project = SchematicProject::from_load_result(loaded);
    let diagnostics = erc::run(&project);

    assert_eq!(
        diagnostics
            .iter()
            .filter(|diagnostic| diagnostic.code == "erc-endpoint-off-grid")
            .count(),
        4,
        "{diagnostics:#?}"
    );

    let _ = fs::remove_file(root_path);
    let _ = fs::remove_file(project_path);
    let _ = fs::remove_dir(dir);
}

#[test]
fn erc_allows_on_grid_endpoints_from_project_grid() {
    let dir = std::env::temp_dir().join(format!(
        "ki2_erc_on_grid_{}",
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("clock")
            .as_nanos()
    ));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).expect("mkdir");
    let root_path = dir.join("root.kicad_sch");
    let project_path = dir.join("root.kicad_pro");

    fs::write(
        &root_path,
        r#"(kicad_sch
  (version 20260306)
  (generator "ki2")
  (paper "A4")
  (lib_symbols
    (symbol "Device:OnGrid"
      (property "Reference" "U" (id 0) (at 0 0 0) (effects (font (size 1 1))))
      (property "Value" "OnGrid" (id 1) (at 0 0 0) (effects (font (size 1 1))))
      (symbol "OnGrid_1_1"
        (pin passive line (at 0 0 180) (length 2.54)
          (name "A" (effects (font (size 1 1))))
          (number "1" (effects (font (size 1 1))))))))
  (symbol
    (lib_id "Device:OnGrid")
    (at 1.27 0 0)
    (unit 1)
    (property "Reference" "U1" (at 1.27 0 0) (effects (font (size 1 1))))
    (property "Value" "OnGrid" (at 1.27 0 0) (effects (font (size 1 1)))))
  (wire (pts (xy 0 0) (xy 1.27 0)))
  (bus_entry (at 1.27 1.27) (size 1.27 1.27)))"#,
    )
    .expect("write schematic");
    fs::write(
        &project_path,
        "{\n  \"meta\": {\n    \"version\": 2\n  },\n  \"schematic\": {\n    \"connection_grid_size\": 50.0\n  }\n}\n",
    )
    .expect("write project");

    let loaded = load_schematic_tree(&root_path).expect("load tree");
    let project = SchematicProject::from_load_result(loaded);
    let diagnostics = erc::run(&project);

    assert!(
        !diagnostics
            .iter()
            .any(|diagnostic| diagnostic.code == "erc-endpoint-off-grid"),
        "{diagnostics:#?}"
    );

    let _ = fs::remove_file(root_path);
    let _ = fs::remove_file(project_path);
    let _ = fs::remove_dir(dir);
}

#[test]
fn erc_reports_unresolved_text_variables_on_exercised_items() {
    let dir = env::temp_dir().join(format!(
        "ki2_erc_unresolved_text_vars_{}",
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("clock")
            .as_nanos()
    ));
    fs::create_dir_all(&dir).expect("mkdir");
    let root_path = dir.join("root.kicad_sch");
    let child_path = dir.join("child.kicad_sch");

    fs::write(
        &root_path,
        r#"(kicad_sch
  (version 20260306)
  (generator "eeschema")
  (uuid "73200000-0000-0000-0000-000000000001")
  (paper "A4")
  (text "${UNKNOWN_TEXT}" (at 0 0 0))
  (symbol
    (lib_id "Device:R")
    (at 10 0 0)
    (property "Custom" "${UNKNOWN_FIELD}"))
  (global_label "GL" (shape input) (at 20 0 0)
    (property "Custom" "${UNKNOWN_LABEL_FIELD}"))
  (sheet
    (at 0 20)
    (size 20 10)
    (uuid "73200000-0000-0000-0000-000000000002")
    (property "Sheetname" "Child")
    (property "Sheetfile" "child.kicad_sch")
    (pin "${UNKNOWN_PIN}" input (at 20 5 180)))
  (sheet_instances
    (path "" (page "1"))
    (path "/73200000-0000-0000-0000-000000000002" (page "2")))
)"#,
    )
    .expect("write root");
    fs::write(
        &child_path,
        r#"(kicad_sch (version 20260306) (generator "eeschema") (uuid "73200000-0000-0000-0000-000000000003"))"#,
    )
    .expect("write child");

    let load = load_schematic_tree(&root_path).expect("load tree");
    let project = SchematicProject::from_load_result(load);
    let diagnostics = erc::run(&project)
        .into_iter()
        .filter(|diagnostic| diagnostic.code == "erc-unresolved-variable")
        .collect::<Vec<_>>();

    // ki2's simulated visitMarkers equivalence drops the sheet-pin
    // marker (len2 collision with the label-field marker); native
    // drops both on this synthetic fixture (inconsistent-comparator
    // tree-shape class, cf. bus_pci SYSRST) — counts differ by design
    // here, messages all use the upstream default.
    assert_eq!(diagnostics.len(), 3);
    assert!(
        diagnostics
            .iter()
            .all(|diagnostic| diagnostic.message == "Unresolved text variable")
    );

    let _ = fs::remove_file(root_path);
    let _ = fs::remove_file(child_path);
    let _ = fs::remove_dir(dir);
}

#[test]
fn erc_reports_text_assertions_on_exercised_items() {
    let path = temp_schematic(
        "erc_text_assertions",
        r#"(kicad_sch
  (version 20260306)
  (generator "eeschema")
  (uuid "73300000-0000-0000-0000-000000000001")
  (paper "A4")
  (text "${ERC_WARNING top level warning}" (at 0 0 0))
  (text_box "${ERC_ERROR textbox error}" (at 0 10 0) (size 5 5))
  (symbol
    (lib_id "Device:R")
    (at 10 0 0)
    (property "Custom" "${ERC_WARNING symbol warning}"))
  (global_label "GL" (shape input) (at 20 0 0)
    (property "Custom" "${ERC_ERROR label error}"))
)"#,
    );

    let load = load_schematic_tree(&path).expect("load tree");
    let project = SchematicProject::from_load_result(load);
    let diagnostics = erc::run(&project)
        .into_iter()
        .filter(|diagnostic| {
            diagnostic.code == "erc-generic-warning" || diagnostic.code == "erc-generic-error"
        })
        .collect::<Vec<_>>();

    assert_eq!(diagnostics.len(), 4);
    assert!(diagnostics.iter().any(|diagnostic| {
        diagnostic.code == "erc-generic-warning" && diagnostic.message == "top level warning"
    }));
    assert!(diagnostics.iter().any(|diagnostic| {
        diagnostic.code == "erc-generic-error" && diagnostic.message == "textbox error"
    }));
    assert!(diagnostics.iter().any(|diagnostic| {
        diagnostic.code == "erc-generic-warning" && diagnostic.message == "symbol warning"
    }));
    assert!(diagnostics.iter().any(|diagnostic| {
        diagnostic.code == "erc-generic-error" && diagnostic.message == "label error"
    }));

    let _ = fs::remove_file(path);
}

// upstream: SCH_SYMBOL::ResolveTextVar() special-token branches
//   (SIM.* empty, FOOTPRINT_LIBRARY/NAME split, UNIT sub-reference,
//   SHORT_REFERENCE, SYMBOL_LIBRARY/NAME/DESCRIPTION/KEYWORDS,
//   EXCLUDE_FROM_*/DNP) — verified against kicad-cli 10.0.0 ERC: every
//   special token resolves, ${UNKNOWN_THING} and lowercase ${unit}
//   (case-sensitive IsSameAs) stay unresolved.
#[test]
fn erc_symbol_special_text_vars_resolve_like_upstream() {
    let path = temp_schematic(
        "erc_symbol_special_text_vars",
        r#"(kicad_sch
  (version 20260306)
  (generator "eeschema")
  (uuid "73510000-0000-0000-0000-000000000001")
  (paper "A4")
  (symbol
    (lib_id "Device:R")
    (at 10 0 0)
    (unit 2)
    (uuid "73510000-0000-0000-0000-000000000002")
    (property "Reference" "U1")
    (property "Value" "${UNIT}-${SYMBOL_NAME}-${SIM.DEVICE}")
    (property "Footprint" "MyLib:MyFp")
    (property "Custom" "${FOOTPRINT_LIBRARY}/${FOOTPRINT_NAME}/${SHORT_REFERENCE}/${SYMBOL_LIBRARY}")
    (property "Custom2" "${EXCLUDE_FROM_BOM}")
    (property "Custom3" "${UNKNOWN_THING}")
    (property "Custom4" "${unit}")
    (property "Custom5" "${SYMBOL_DESCRIPTION}/${SYMBOL_KEYWORDS}/${EXCLUDE_FROM_SIM}/${DNP}")
    (instances
      (project "probe"
        (path "/73510000-0000-0000-0000-000000000002" (reference "U1") (unit 2)))))
)"#,
    );

    let load = load_schematic_tree(&path).expect("load tree");
    let project = SchematicProject::from_load_result(load);
    let diagnostics = erc::run(&project)
        .into_iter()
        .filter(|diagnostic| diagnostic.code == "erc-unresolved-variable")
        .collect::<Vec<_>>();

    assert_eq!(diagnostics.len(), 2);
    assert!(
        diagnostics
            .iter()
            .all(|diagnostic| diagnostic.message == "Unresolved text variable")
    );

    let sheet_path = &project.sheet_paths[0];
    let symbol = project.schematics[0]
        .screen
        .items
        .iter()
        .find_map(|item| match item {
            SchItem::Symbol(symbol) => Some(symbol),
            _ => None,
        })
        .expect("placed symbol");
    assert_eq!(
        project
            .resolved_symbol_property_value(sheet_path, symbol, "Value")
            .as_deref(),
        Some("B-R-")
    );
    assert_eq!(
        project
            .resolved_symbol_property_value(sheet_path, symbol, "Custom")
            .as_deref(),
        Some("MyLib/MyFp/U1/Device")
    );
    assert_eq!(
        project
            .resolved_symbol_property_value(sheet_path, symbol, "Custom2")
            .as_deref(),
        Some("")
    );
    assert_eq!(
        project
            .resolved_symbol_property_value(sheet_path, symbol, "Custom5")
            .as_deref(),
        Some("///")
    );

    let _ = fs::remove_file(path);
}

// upstream: SCH_SYMBOL::ResolveTextVar() pin-function branch —
//   PIN_NAME/PIN_BASE_NAME/PIN_ALT_LIST from lib pins, NET_NAME/
//   SHORT_NET_NAME/NET_CLASS(pin) through pin connections (unconnected
//   pin -> "/<NO NET>" / ""), REFERENCE(pin)/UNIT(pin) from the lib
//   pin's unit, missing pin -> "<Unresolved: pin N>" (still resolved).
//   Verified against kicad-cli 10.0.0: ERC reports no unresolved
//   variables and the netlist value resolves every token.
#[test]
fn erc_symbol_pin_function_text_vars_resolve_like_upstream() {
    let path = temp_schematic(
        "erc_symbol_pin_function_text_vars",
        r#"(kicad_sch
  (version 20260306)
  (generator "eeschema")
  (uuid "73710000-0000-0000-0000-000000000001")
  (paper "A4")
  (lib_symbols
    (symbol "Device:R"
      (property "Reference" "R" (id 0) (at 0 0 0) (effects (font (size 1 1))))
      (property "Value" "R" (id 1) (at 0 0 0) (effects (font (size 1 1))))
      (symbol "R_1_1"
        (pin passive line (at 0 0 180) (length 2.54)
          (name "A" (effects (font (size 1 1))))
          (number "1" (effects (font (size 1 1))))
          (alternate "ALT1" passive line))
        (pin passive line (at 10 0 0) (length 2.54)
          (name "B" (effects (font (size 1 1))))
          (number "2" (effects (font (size 1 1))))))))
  (wire (pts (xy 0 0) (xy 5 0)))
  (global_label "SIG1" (shape bidirectional) (at 0 0 0))
  (symbol
    (lib_id "Device:R")
    (at 5 0 0)
    (uuid "73710000-0000-0000-0000-000000000002")
    (property "Reference" "U1" (at 5 -2 0) (effects (font (size 1 1))))
    (property "Value" "${PIN_NAME(1)}|${PIN_BASE_NAME(1)}|${PIN_ALT_LIST(1)}|${NET_NAME(1)}|${SHORT_NET_NAME(1)}|${NET_CLASS(1)}|${NET_NAME(2)}|${SHORT_NET_NAME(2)}|${REFERENCE(2)}|${UNIT(2)}|${PIN_NAME(9)}" (at 5 2 0) (effects (font (size 1 1))))
    (property "Custom" "${PIN_NAME(1)}|${PIN_BASE_NAME(1)}|${PIN_ALT_LIST(1)}|${REFERENCE(2)}|${SHORT_REFERENCE(2)}|${UNIT(2)}|${PIN_NAME(9)}" (at 5 4 0) (effects (font (size 1 1))))))
"#,
    );

    let load = load_schematic_tree(&path).expect("load tree");
    let project = SchematicProject::from_load_result(load);
    let diagnostics = erc::run(&project)
        .into_iter()
        .filter(|diagnostic| diagnostic.code == "erc-unresolved-variable")
        .collect::<Vec<_>>();
    assert_eq!(diagnostics.len(), 0, "{diagnostics:?}");

    let sheet_path = &project.sheet_paths[0];
    let symbol = project.schematics[0]
        .screen
        .items
        .iter()
        .find_map(|item| match item {
            SchItem::Symbol(symbol) => Some(symbol),
            _ => None,
        })
        .expect("placed symbol");
    assert_eq!(
        project
            .resolved_symbol_property_value(sheet_path, symbol, "Custom")
            .as_deref(),
        Some("A|A|ALT1|U1A|U1|A|<Unresolved: pin 9>")
    );

    // Netlist <value> resolves through the same chain with the project
    // graph (NET_CLASS(1) -> Default, NET_NAME(2) -> "/<NO NET>"), matching
    // the kicad-cli export verified during development.
    let xml_path = path.with_extension("xml");
    let output = ki2_command()
        .args([
            "netlist",
            "--format",
            "xml",
            "--output",
            xml_path.to_str().expect("path string"),
            path.to_str().expect("path string"),
        ])
        .output()
        .expect("run ki2 netlist");
    assert!(output.status.success(), "netlist must succeed");
    let xml = fs::read_to_string(&xml_path).expect("read netlist");
    assert!(
        xml.contains(
            "<value>A|A|ALT1|SIG1|SIG1|Default|/&lt;NO NET&gt;||U1A|A|&lt;Unresolved: pin 9&gt;</value>"
        ),
        "{xml}"
    );

    let _ = fs::remove_file(path);
    let _ = fs::remove_file(xml_path);
}

#[test]
fn erc_reports_unresolved_text_variables_in_linked_library_items() {
    let path = temp_schematic(
        "erc_unresolved_lib_text",
        r#"(kicad_sch
  (version 20260306)
  (generator "eeschema")
  (uuid "73400000-0000-0000-0000-000000000001")
  (paper "A4")
  (lib_symbols
    (symbol "Device:R"
      (property "Reference" "R")
      (property "Value" "R")
      (symbol "R_1_1"
        (text "${UNKNOWN_LIB_TEXT}" (at 0 0 0))
        (text_box "${UNKNOWN_LIB_BOX}" (at 0 10 0) (size 5 5)))))
  (symbol
    (lib_id "Device:R")
    (at 0 0 0))
)"#,
    );

    let load = load_schematic_tree(&path).expect("load tree");
    let project = SchematicProject::from_load_result(load);
    let diagnostics = erc::run(&project)
        .into_iter()
        .filter(|diagnostic| diagnostic.code == "erc-unresolved-variable")
        .collect::<Vec<_>>();

    assert_eq!(diagnostics.len(), 2);
    assert!(
        diagnostics
            .iter()
            .all(|diagnostic| diagnostic.message == "Unresolved text variable")
    );

    let _ = fs::remove_file(path);
}

#[test]
fn erc_reports_text_assertions_in_linked_library_items() {
    let path = temp_schematic(
        "erc_lib_text_assertions",
        r#"(kicad_sch
  (version 20260306)
  (generator "eeschema")
  (uuid "73500000-0000-0000-0000-000000000001")
  (paper "A4")
  (lib_symbols
    (symbol "Device:R"
      (property "Reference" "R")
      (property "Value" "R")
      (symbol "R_1_1"
        (text "${ERC_WARNING lib text warning}" (at 0 0 0))
        (text_box "${ERC_ERROR lib box error}" (at 0 10 0) (size 5 5)))))
  (symbol
    (lib_id "Device:R")
    (at 0 0 0))
)"#,
    );

    let load = load_schematic_tree(&path).expect("load tree");
    let project = SchematicProject::from_load_result(load);
    let diagnostics = erc::run(&project)
        .into_iter()
        .filter(|diagnostic| {
            diagnostic.code == "erc-generic-warning" || diagnostic.code == "erc-generic-error"
        })
        .collect::<Vec<_>>();

    assert!(diagnostics.iter().any(|diagnostic| {
        diagnostic.code == "erc-generic-warning" && diagnostic.message == "lib text warning"
    }));
    assert!(diagnostics.iter().any(|diagnostic| {
        diagnostic.code == "erc-generic-error" && diagnostic.message == "lib box error"
    }));

    let _ = fs::remove_file(path);
}

#[test]
fn erc_reports_different_multiunit_footprints() {
    let path = temp_schematic(
        "erc_multiunit_footprints",
        r#"(kicad_sch
  (version 20260306)
  (generator "eeschema")
  (uuid "73600000-0000-0000-0000-000000000001")
  (paper "A4")
  (symbol
    (lib_id "Device:U")
    (at 0 0 0)
    (unit 1)
    (property "Reference" "U1")
    (property "Footprint" "Package_SO:SOIC-8"))
  (symbol
    (lib_id "Device:U")
    (at 20 0 0)
    (unit 2)
    (property "Reference" "U1")
    (property "Footprint" "Package_DIP:DIP-8_W7.62mm"))
)"#,
    );

    let load = load_schematic_tree(&path).expect("load tree");
    let project = SchematicProject::from_load_result(load);
    let diagnostics = erc::run(&project)
        .into_iter()
        .filter(|diagnostic| diagnostic.code == "erc-different-unit-footprint")
        .collect::<Vec<_>>();

    assert_eq!(diagnostics.len(), 1);
    assert_eq!(
        diagnostics[0].message,
        "Different footprints assigned to U1 and U1"
    );

    let _ = fs::remove_file(path);
}

#[test]
fn erc_reports_missing_units_for_multiunit_symbols() {
    let path = temp_schematic(
        "erc_missing_units",
        r#"(kicad_sch
  (version 20260306)
  (generator "eeschema")
  (uuid "73700000-0000-0000-0000-000000000001")
  (paper "A4")
  (lib_symbols
    (symbol "Device:U"
      (property "Reference" "U")
      (property "Value" "U")
      (symbol "U_1_1" (text "A" (at 0 0 0)))
      (symbol "U_2_1" (text "B" (at 0 0 0)))))
  (symbol
    (lib_id "Device:U")
    (at 0 0 0)
    (unit 1)
    (property "Reference" "U1"))
)"#,
    );

    let load = load_schematic_tree(&path).expect("load tree");
    let project = SchematicProject::from_load_result(load);
    let diagnostics = erc::run(&project)
        .into_iter()
        .filter(|diagnostic| diagnostic.code == "erc-missing-unit")
        .collect::<Vec<_>>();

    assert_eq!(diagnostics.len(), 1);
    assert_eq!(diagnostics[0].message, "Symbol U1 has unplaced units [ B ]");

    let _ = fs::remove_file(path);
}

#[test]
fn erc_reports_undefined_netclasses_from_project_settings() {
    let dir = env::temp_dir().join(format!(
        "ki2_erc_missing_netclasses_{}",
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("clock")
            .as_nanos()
    ));
    fs::create_dir_all(&dir).expect("mkdir");
    let root_path = dir.join("root.kicad_sch");
    let project_path = dir.join("root.kicad_pro");

    fs::write(
        &root_path,
        r#"(kicad_sch
  (version 20260306)
  (generator "eeschema")
  (uuid "73800000-0000-0000-0000-000000000001")
  (paper "A4")
  (global_label "GL" (shape input) (at 0 0 0)
    (property "Netclass" "Fast"))
)"#,
    )
    .expect("write root");
    fs::write(
        &project_path,
        r#"{
  "meta": { "version": 2 },
  "net_settings": {
    "classes": [
      { "name": "Default" }
    ]
  }
}"#,
    )
    .expect("write project");

    let load = load_schematic_tree(&root_path).expect("load tree");
    let project = SchematicProject::from_load_result(load);
    let diagnostics = erc::run(&project)
        .into_iter()
        .filter(|diagnostic| diagnostic.code == "erc-undefined-netclass")
        .collect::<Vec<_>>();

    assert_eq!(diagnostics.len(), 1);
    assert_eq!(diagnostics[0].message, "Netclass Fast is not defined");

    let _ = fs::remove_file(root_path);
    let _ = fs::remove_file(project_path);
    let _ = fs::remove_dir(dir);
}

#[test]
fn erc_undefined_netclass_uses_canonical_field_name() {
    // upstream: ERC_TESTER::TestMissingNetclasses() matches
    //   GetCanonicalName() == "Netclass" exactly: a label-parent field named
    //   "Net Class" canonicalizes to "Netclass" and is checked, while a
    //   lowercase "netclass" user field does not match and is not checked.
    let dir = env::temp_dir().join(format!(
        "ki2_erc_missing_netclasses_canonical_{}",
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("clock")
            .as_nanos()
    ));
    fs::create_dir_all(&dir).expect("mkdir");
    let root_path = dir.join("root.kicad_sch");
    let project_path = dir.join("root.kicad_pro");

    fs::write(
        &root_path,
        r#"(kicad_sch
  (version 20260306)
  (generator "eeschema")
  (uuid "73800000-0000-0000-0000-000000000002")
  (paper "A4")
  (global_label "GL" (shape input) (at 0 0 0)
    (property "Net Class" "Fast"))
  (global_label "GL2" (shape input) (at 5 0 0)
    (property "netclass" "Slow"))
)"#,
    )
    .expect("write root");
    fs::write(
        &project_path,
        r#"{
  "meta": { "version": 2 },
  "net_settings": {
    "classes": [
      { "name": "Default" }
    ]
  }
}"#,
    )
    .expect("write project");

    let load = load_schematic_tree(&root_path).expect("load tree");
    let project = SchematicProject::from_load_result(load);
    let diagnostics = erc::run(&project)
        .into_iter()
        .filter(|diagnostic| diagnostic.code == "erc-undefined-netclass")
        .collect::<Vec<_>>();

    assert_eq!(diagnostics.len(), 1, "{diagnostics:#?}");
    assert_eq!(diagnostics[0].message, "Netclass Fast is not defined");

    let _ = fs::remove_file(root_path);
    let _ = fs::remove_file(project_path);
    let _ = fs::remove_dir(dir);
}

#[test]
fn erc_custom_drawing_sheet_items_not_tested_on_cli_path() {
    // upstream: ERC_TESTER::TestTextVars() drawing-sheet branch iterates
    //   DS_DRAW_ITEM_TEXT items for every sheet in m_sheetList;
    //   testAssertion() (raw ${ERC_WARNING}/${ERC_ERROR} text) runs first
    //   and suppresses the unresolved check for that item, gaining the
    //   " (in drawing sheet)" suffix — but only for items in the
    //   DS_DATA_MODEL singleton. The CLI jobs handler never loads the
    //   custom worksheet into that singleton for ERC (verified against
    //   kicad-cli 10.0.0: equivalent fixtures produce no DS markers), so
    //   the branch walks the built-in default worksheet, whose items
    //   carry no ${} tokens or assertions.
    let dir = env::temp_dir().join(format!(
        "ki2_erc_drawing_sheet_text_vars_{}",
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("clock")
            .as_nanos()
    ));
    fs::create_dir_all(&dir).expect("mkdir");
    let root_path = dir.join("root.kicad_sch");
    let child_path = dir.join("child.kicad_sch");
    let project_path = dir.join("root.kicad_pro");
    let worksheet_path = dir.join("custom.kicad_wks");

    fs::write(
        &worksheet_path,
        r#"(kicad_wks
  (version 20210606)
  (generator pl_editor)
  (tbtext "${UNKNOWN_VAR_XYZ}" (pos 87 6.9))
  (tbtext "${ERC_WARNING custom warn}" (pos 87 10.9))
  (tbtext "${ERC_ERROR custom err}" (pos 87 14.9))
)"#,
    )
    .expect("write worksheet");
    fs::write(
        &child_path,
        r#"(kicad_sch
  (version 20260306)
  (generator "eeschema")
  (uuid "75000000-0000-0000-0000-000000000302")
  (paper "A4")
  (wire (pts (xy 0 0) (xy 10 0)))
  (global_label "SIG" (shape input) (at 10 0 0))
)"#,
    )
    .expect("write child");
    fs::write(
        &root_path,
        r#"(kicad_sch
  (version 20260306)
  (generator "eeschema")
  (uuid "75000000-0000-0000-0000-000000000301")
  (paper "A4")
  (sheet
    (at 0 0)
    (size 10 10)
    (uuid "75000000-0000-0000-0000-000000000303")
    (property "Sheetname" "child")
    (property "Sheetfile" "child.kicad_sch"))
  (sheet_instances
    (path "" (page "1"))
    (path "/75000000-0000-0000-0000-000000000303" (page "2")))
)"#,
    )
    .expect("write root");
    fs::write(
        &project_path,
        r#"{
  "meta": { "version": 2 },
  "schematic": {
    "page_layout_descr_file": "${KIPRJMOD}/custom.kicad_wks"
  }
}"#,
    )
    .expect("write project");

    let loaded = load_schematic_tree(&root_path).expect("load tree");
    let project = SchematicProject::from_load_result(loaded);
    let diagnostics = erc::run(&project);

    let count = |code: &str| {
        diagnostics
            .iter()
            .filter(|diagnostic| diagnostic.code == code)
            .count()
    };
    // CLI ERC never loads the custom worksheet: no DS markers at all.
    assert_eq!(count("erc-unresolved-variable"), 0, "{diagnostics:#?}");
    assert_eq!(count("erc-generic-warning"), 0, "{diagnostics:#?}");
    assert_eq!(count("erc-generic-error"), 0, "{diagnostics:#?}");

    let _ = fs::remove_file(root_path);
    let _ = fs::remove_file(child_path);
    let _ = fs::remove_file(project_path);
    let _ = fs::remove_file(worksheet_path);
    let _ = fs::remove_dir(dir);
}

#[test]
fn erc_custom_drawing_sheet_skips_dummy_context_on_cli_path() {
    // upstream: ERC_TESTER::TestTextVars() builds DS_DRAW_ITEM_LIST with
    //   dummy context (page "1", count 1, dummyFilename/dummySheet/
    //   dummyLayer, sheet path unset) and BuildFullText resolves the WS
    //   tokens (#, ##, SHEETNAME, SHEETPATH, FILENAME, FILEPATH, LAYER,
    //   VARIANT, VARIANT_DESC) before the title-block/project chain.
    let dir = env::temp_dir().join(format!(
        "ki2_erc_drawing_sheet_dummy_{}",
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("clock")
            .as_nanos()
    ));
    fs::create_dir_all(&dir).expect("mkdir");
    let root_path = dir.join("root.kicad_sch");
    let project_path = dir.join("root.kicad_pro");
    let worksheet_path = dir.join("custom.kicad_wks");

    fs::write(
        &worksheet_path,
        r#"(kicad_wks
  (version 20210606)
  (generator pl_editor)
  (tbtext "${LAYER}" (pos 10 1))
  (tbtext "${VARIANT}" (pos 10 2))
  (tbtext "${VARIANT_DESC}" (pos 10 3))
  (tbtext "${SHEETPATH}" (pos 10 4))
  (tbtext "${FILENAME}" (pos 10 5))
  (tbtext "${FILEPATH}" (pos 10 6))
  (tbtext "${SHEETNAME}" (pos 10 7))
  (tbtext "${#}/${##}" (pos 10 8))
  (tbtext "${TITLE}" (pos 10 9))
  (tbtext "${UNKNOWN_VAR_XYZ}" (pos 10 10))
)"#,
    )
    .expect("write worksheet");
    fs::write(
        &root_path,
        r#"(kicad_sch
  (version 20260306)
  (generator "eeschema")
  (uuid "75000000-0000-0000-0000-000000000501")
  (paper "A4")
  (title_block (title "My Title"))
  (wire (pts (xy 0 0) (xy 10 0)))
  (global_label "SIG" (shape input) (at 10 0 0))
)"#,
    )
    .expect("write root");
    fs::write(
        &project_path,
        r#"{
  "meta": { "version": 2 },
  "schematic": {
    "page_layout_descr_file": "${KIPRJMOD}/custom.kicad_wks"
  }
}"#,
    )
    .expect("write project");

    let loaded = load_schematic_tree(&root_path).expect("load tree");
    let project = SchematicProject::from_load_result(loaded);
    let diagnostics = erc::run(&project)
        .into_iter()
        .filter(|diagnostic| diagnostic.code == "erc-unresolved-variable")
        .collect::<Vec<_>>();

    // The custom worksheet is never loaded on the CLI ERC path, so even
    // the genuinely unknown token produces no marker (the dummy-context
    // resolver itself remains exercised via the default worksheet items).
    assert_eq!(diagnostics.len(), 0, "{diagnostics:#?}");

    let _ = fs::remove_file(root_path);
    let _ = fs::remove_file(project_path);
    let _ = fs::remove_file(worksheet_path);
    let _ = fs::remove_dir(dir);
}

// upstream: CONNECTION_GRAPH::ercCheckLabels — SINGLE_PIN fires per
//   label when allPins==1 even with multiple drivers (only the
//   driver-connection IsBus() early return suppresses the whole
//   subgraph, e.g. an unresolved "${param}" driver parsing as a bus
//   group). Verified against kicad-cli 10.0.0 ERC (two-label/one-pin
//   child probe reports both labels; dynamic-power subsheet fixture
//   reports none).
#[test]
fn erc_single_pin_label_fires_with_multiple_drivers() {
    let dir = env::temp_dir().join(format!(
        "ki2_single_pin_multi_driver_{}",
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("clock")
            .as_nanos()
    ));
    fs::create_dir_all(&dir).expect("mkdir");
    let root_path = dir.join("root.kicad_sch");
    let child_path = dir.join("child.kicad_sch");

    fs::write(
        &child_path,
        r##"(kicad_sch (version 20260306) (generator "eeschema") (uuid "73f00000-0000-0000-0000-000000000009") (paper "A4")
  (lib_symbols (symbol "Device:R" (property "Reference" "R" (id 0) (at 0 0 0) (effects (font (size 1 1)))) (property "Value" "R" (id 1) (at 0 0 0) (effects (font (size 1 1)))) (symbol "R_1_1" (pin passive line (at 0 0 180) (length 2.54) (name "1" (effects (font (size 1 1)))) (number "1" (effects (font (size 1 1))))) (pin passive line (at 10 0 0) (length 2.54) (name "2" (effects (font (size 1 1)))) (number "2" (effects (font (size 1 1))))))))
  (wire (pts (xy 0 0) (xy 5 0)))
  (label "SIG1" (at 0 0 0))
  (global_label "${U1:PIN_NAME(1)}" (shape bidirectional) (at 0 0 0))
  (symbol (lib_id "Device:R") (at 5 0 0) (uuid "73f00000-0000-0000-0000-000000000004") (property "Reference" "U1" (at 5 -2 0) (effects (font (size 1 1)))) (property "Value" "10k" (at 5 2 0) (effects (font (size 1 1)))) (instances (project "probe" (path "/73f00000-0000-0000-0000-000000000002/73f00000-0000-0000-0000-000000000004" (reference "U1") (unit 1)))))
)"##,
    )
    .expect("write child");
    fs::write(
        &root_path,
        r##"(kicad_sch (version 20260306) (generator "eeschema") (uuid "73f00000-0000-0000-0000-000000000001") (paper "A4")
  (sheet (at 0 10) (size 10 10) (uuid "73f00000-0000-0000-0000-000000000002") (property "Sheetname" "A") (property "Sheetfile" "child.kicad_sch"))
  (sheet_instances (path "" (page "1")) (path "/73f00000-0000-0000-0000-000000000002" (page "2"))))
"##,
    )
    .expect("write root");
    fs::write(
        dir.join("root.kicad_pro"),
        r##"{ "meta": { "filename": "root.kicad_pro", "version": 1 }, "net_settings": { "classes": [{ "name": "Default", "priority": 2147483647 }], "meta": { "version": 3 }, "netclass_assignments": {}, "netclass_patterns": [] }, "sheets": [["73f00000-0000-0000-0000-000000000001", "root"]] }"##,
    )
    .expect("write project");

    let loaded = load_schematic_tree(&root_path).expect("load tree");
    let project = SchematicProject::from_load_result(loaded);
    let isolated = erc::run(&project)
        .into_iter()
        .filter(|diagnostic| diagnostic.code == "erc-isolated-pin-label")
        .count();
    assert_eq!(isolated, 2);

    let _ = fs::remove_dir_all(dir);
}

#[test]
fn erc_ignores_custom_drawing_sheet_unresolved_on_cli_path() {
    let dir = std::env::temp_dir().join(format!(
        "ki2_erc_drawing_sheet_unresolved_{}",
        std::process::id()
    ));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).expect("create dir");
    let root_path = dir.join("demo.kicad_sch");
    let project_path = dir.join("demo.kicad_pro");
    let worksheet_path = dir.join("custom.kicad_wks");

    fs::write(
        &root_path,
        r#"(kicad_sch (version 20231120) (generator "ki2"))"#,
    )
    .expect("write schematic");
    fs::write(
        &project_path,
        "{\n  \"schematic\": {\n    \"page_layout_descr_file\": \"${KIPRJMOD}/custom.kicad_wks\"\n  }\n}\n",
    )
    .expect("write project");
    fs::write(
        &worksheet_path,
        r#"(kicad_wks
  (version 20210606)
  (generator pl_editor)
  (tbtext "${UNKNOWN_VAR}" (pos 1 2)))"#,
    )
    .expect("write worksheet");

    let load = load_schematic_tree(&root_path).expect("load tree");
    let project = SchematicProject::from_load_result(load);
    let diagnostics = erc::run(&project)
        .into_iter()
        .filter(|diagnostic| diagnostic.code == "erc-unresolved-variable")
        .collect::<Vec<_>>();

    // Native kicad-cli ERC never loads the custom worksheet (jobs handler
    // does not populate the DS singleton), so no DS marker is emitted.
    assert!(
        !diagnostics.iter().any(|diagnostic| {
            diagnostic.message == "Unresolved text variable in drawing sheet"
        }),
        "{diagnostics:#?}"
    );

    let _ = fs::remove_file(root_path);
    let _ = fs::remove_file(project_path);
    let _ = fs::remove_file(worksheet_path);
    let _ = fs::remove_dir(dir);
}

#[test]
fn erc_default_drawing_sheet_does_not_report_unresolved_text_variables() {
    let path = temp_schematic(
        "erc_default_drawing_sheet_resolves",
        r#"(kicad_sch
  (version 20231120)
  (generator "ki2")
  (uuid "60000000-0000-0000-0000-000000000103")
  (paper "A4")
  (title_block (title "Demo Title"))
  (sheet_instances (path "" (page "7"))))"#,
    );

    let load = load_schematic_tree(&path).expect("load tree");
    let project = SchematicProject::from_load_result(load);
    let diagnostics = erc::run(&project)
        .into_iter()
        .filter(|diagnostic| diagnostic.code == "erc-unresolved-variable")
        .collect::<Vec<_>>();

    assert!(diagnostics.is_empty(), "{diagnostics:?}");

    let _ = fs::remove_file(path);
}

#[test]
fn erc_ignores_custom_drawing_sheet_assertions_on_cli_path() {
    let dir = std::env::temp_dir().join(format!(
        "ki2_erc_drawing_sheet_assertions_{}",
        std::process::id()
    ));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).expect("create dir");
    let root_path = dir.join("demo.kicad_sch");
    let project_path = dir.join("demo.kicad_pro");
    let worksheet_path = dir.join("custom.kicad_wks");

    fs::write(
        &root_path,
        r#"(kicad_sch (version 20231120) (generator "ki2"))"#,
    )
    .expect("write schematic");
    fs::write(
        &project_path,
        "{\n  \"schematic\": {\n    \"page_layout_descr_file\": \"${KIPRJMOD}/custom.kicad_wks\"\n  }\n}\n",
    )
    .expect("write project");
    fs::write(
        &worksheet_path,
        r#"(kicad_wks
  (version 20210606)
  (generator pl_editor)
  (tbtext "${ERC_WARNING worksheet warning}" (pos 1 2))
  (tbtext "${ERC_ERROR worksheet error}" (pos 3 4)))"#,
    )
    .expect("write worksheet");

    let load = load_schematic_tree(&root_path).expect("load tree");
    let project = SchematicProject::from_load_result(load);
    let diagnostics = erc::run(&project)
        .into_iter()
        .filter(|diagnostic| {
            diagnostic.code == "erc-generic-warning" || diagnostic.code == "erc-generic-error"
        })
        .collect::<Vec<_>>();

    // upstream: testAssertion() with a null item appends
    //   " (in drawing sheet)" to the ERC_WARNING/ERC_ERROR message — but
    //   only for items in the loaded worksheet, which the CLI jobs path
    //   never loads (verified against kicad-cli 10.0.0).
    assert!(diagnostics.is_empty(), "{diagnostics:#?}");

    let _ = fs::remove_file(root_path);
    let _ = fs::remove_file(project_path);
    let _ = fs::remove_file(worksheet_path);
    let _ = fs::remove_dir(dir);
}

#[test]
fn erc_reports_labels_touching_multiple_wire_segments() {
    let path = temp_schematic(
        "erc_label_multiple_wires",
        r#"(kicad_sch
  (version 20260306)
  (generator "eeschema")
  (uuid "73900000-0000-0000-0000-000000000001")
  (paper "A4")
  (label "L" (at 0 0 0))
  (wire (pts (xy -10 0) (xy 10 0)))
  (wire (pts (xy 0 -10) (xy 0 10)))
)"#,
    );

    let load = load_schematic_tree(&path).expect("load tree");
    let project = SchematicProject::from_load_result(load);
    let diagnostics = erc::run(&project)
        .into_iter()
        .filter(|diagnostic| diagnostic.code == "erc-label-multiple-wires")
        .collect::<Vec<_>>();

    assert_eq!(diagnostics.len(), 1);
    assert_eq!(
        diagnostics[0].message,
        "Label connects more than one wire at 0, 0"
    );

    let _ = fs::remove_file(path);
}

#[test]
fn erc_reports_four_way_junctions() {
    let path = temp_schematic(
        "erc_four_way_junction",
        r#"(kicad_sch
  (version 20260306)
  (generator "eeschema")
  (uuid "73910000-0000-0000-0000-000000000001")
  (paper "A4")
  (wire (pts (xy -10 0) (xy 0 0)))
  (wire (pts (xy 0 0) (xy 10 0)))
  (wire (pts (xy 0 -10) (xy 0 0)))
  (wire (pts (xy 0 0) (xy 0 10)))
)"#,
    );

    let load = load_schematic_tree(&path).expect("load tree");
    let project = SchematicProject::from_load_result(load);
    // Four wire endpoints at the origin: upstream connMap size 4.
    let diagnostics = erc::check_four_way_junction(&project)
        .into_iter()
        .filter(|diagnostic| diagnostic.code == "erc-four-way-junction")
        .collect::<Vec<_>>();

    assert_eq!(diagnostics.len(), 1, "{diagnostics:#?}");

    let _ = fs::remove_file(path);
}

// upstream: qa/tests/eeschema/erc/test_erc_four_way.cpp::ERCFourWayJunctions
//   (issue17870 expects 6 findings with the rule at error severity)
#[test]
fn erc_four_way_junctions_issue17870_reports_six() {
    let path = Path::new("tests/upstream/kicad/qa/data/eeschema/issue17870.kicad_sch");
    let loaded = load_schematic_tree(path).expect("load tree");
    let project = SchematicProject::from_load_result(loaded);
    let diagnostics = erc::check_four_way_junction(&project)
        .into_iter()
        .filter(|diagnostic| diagnostic.code == "erc-four-way-junction")
        .collect::<Vec<_>>();

    assert_eq!(diagnostics.len(), 6, "{diagnostics:#?}");
}

#[test]
fn erc_reports_connected_no_connect_pins() {
    let path = temp_schematic(
        "erc_no_connect_pin_connected",
        r#"(kicad_sch
  (version 20260306)
  (generator "eeschema")
  (uuid "73920000-0000-0000-0000-000000000001")
  (paper "A4")
  (lib_symbols
    (symbol "Device:NC"
      (symbol "NC_1_1"
        (pin no_connect line
          (at 0 0 0)
          (length 2.54)
          (name "NC")
          (number "1")))))
  (symbol
    (lib_id "Device:NC")
    (at 0 0 0)
    (uuid "73920000-0000-0000-0000-000000000002"))
  (wire (pts (xy 0 0) (xy 10 0)))
)"#,
    );

    let load = load_schematic_tree(&path).expect("load tree");
    let project = SchematicProject::from_load_result(load);
    let diagnostics = erc::run(&project)
        .into_iter()
        .filter(|diagnostic| diagnostic.code == "erc-nc-pin-connected")
        .collect::<Vec<_>>();

    assert_eq!(diagnostics.len(), 1);
    assert_eq!(
        diagnostics[0].message,
        "Pin with 'no connection' type is connected"
    );

    let _ = fs::remove_file(path);
}

#[test]
fn erc_reports_connected_no_connect_markers_across_named_subgraphs() {
    let path = temp_schematic(
        "erc_connected_no_connect_marker_named_subgraphs",
        r#"(kicad_sch
  (version 20260306)
  (generator "eeschema")
  (uuid "73922000-0000-0000-0000-000000000001")
  (paper "A4")
  (lib_symbols
    (symbol "Device:IN"
      (symbol "IN_1_1"
        (pin input line
          (at 0 0 0)
          (length 2.54)
          (name "IN")
          (number "1")))))
  (symbol
    (lib_id "Device:IN")
    (at 0 0 0)
    (uuid "73922000-0000-0000-0000-000000000002"))
  (symbol
    (lib_id "Device:IN")
    (at 40 0 0)
    (uuid "73922000-0000-0000-0000-000000000003"))
  (wire (pts (xy -10 0) (xy 0 0)))
  (global_label "SHARED" (shape input) (at -10 0 0))
  (no_connect (at 0 0))
  (wire (pts (xy 30 0) (xy 40 0)))
  (global_label "SHARED" (shape input) (at 30 0 0))
)"#,
    );

    let load = load_schematic_tree(&path).expect("load tree");
    let project = SchematicProject::from_load_result(load);
    let diagnostics = erc::run(&project)
        .into_iter()
        .filter(|diagnostic| diagnostic.code == "erc-no-connect-connected")
        .collect::<Vec<_>>();

    assert_eq!(diagnostics.len(), 1);
    assert_eq!(
        diagnostics[0].message,
        "A pin with a \"no connection\" flag is connected"
    );

    let _ = fs::remove_file(path);
}

#[test]
fn erc_reports_dangling_no_connect_markers() {
    let path = temp_schematic(
        "erc_dangling_no_connect_marker",
        r#"(kicad_sch
  (version 20260306)
  (generator "ki2")
  (paper "A4")
  (no_connect (at 10 10)))"#,
    );

    let load = load_schematic_tree(&path).expect("load tree");
    let project = SchematicProject::from_load_result(load);
    let diagnostics = erc::run(&project)
        .into_iter()
        .filter(|diagnostic| diagnostic.code == "erc-no-connect-dangling")
        .collect::<Vec<_>>();

    assert_eq!(diagnostics.len(), 1);
    assert_eq!(diagnostics[0].severity, Severity::Warning);
    assert_eq!(diagnostics[0].message, "Unconnected \"no connection\" flag");

    let _ = fs::remove_file(path);
}

#[test]
fn erc_ignores_no_connect_on_hierarchical_label_with_remote_pin() {
    let dir = env::temp_dir().join(format!(
        "ki2_erc_hier_label_no_connect_{}",
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("clock")
            .as_nanos()
    ));
    fs::create_dir_all(&dir).expect("mkdir");
    let root_path = dir.join("root.kicad_sch");
    let child_path = dir.join("child.kicad_sch");

    let child_src = r#"(kicad_sch
  (version 20260306)
  (generator "ki2")
  (paper "A4")
  (hierarchical_label "SIG" (shape input) (at 0 5 0) (effects (font (size 1 1))))
  (no_connect (at 0 5)))"#;
    let root_src = format!(
        r#"(kicad_sch
  (version 20260306)
  (generator "ki2")
  (paper "A4")
  (lib_symbols
    (symbol "Device:IN"
      (symbol "IN_1_1"
        (pin input line
          (at 0 0 180)
          (length 2.54)
          (name "IN")
          (number "1")))))
  (symbol
    (lib_id "Device:IN")
    (at 30 5 0)
    (uuid "73923000-0000-0000-0000-000000000010"))
  (wire (pts (xy 0 5) (xy 30 5)))
  (sheet (at 0 0) (size 20 10)
    (uuid "73923000-0000-0000-0000-000000000011")
    (property "Sheetname" "Child" (id 0) (at 0 0 0) (effects (font (size 1 1))))
    (property "Sheetfile" "{}" (id 1) (at 0 0 0) (effects (font (size 1 1))))
    (pin "SIG" input (at 0 5 180) (uuid "73923000-0000-0000-0000-000000000012"))))"#,
        child_path.display()
    );

    fs::write(&root_path, root_src).expect("write root");
    fs::write(&child_path, child_src).expect("write child");

    let loaded = load_schematic_tree(&root_path).expect("load tree");
    let project = SchematicProject::from_load_result(loaded);
    let diagnostics = erc::run(&project);

    assert!(
        !diagnostics
            .iter()
            .any(|diagnostic| diagnostic.code == "erc-no-connect-connected"),
        "{diagnostics:#?}"
    );

    let _ = fs::remove_file(root_path);
    let _ = fs::remove_file(child_path);
    let _ = fs::remove_dir(dir);
}

#[test]
fn erc_ignores_no_connect_on_hierarchical_label_with_same_name_remote_label() {
    let dir = env::temp_dir().join(format!(
        "ki2_erc_hier_label_named_neighbor_{}",
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("clock")
            .as_nanos()
    ));
    fs::create_dir_all(&dir).expect("mkdir");
    let root_path = dir.join("root.kicad_sch");
    let child_path = dir.join("child.kicad_sch");

    let child_src = r#"(kicad_sch
  (version 20260306)
  (generator "ki2")
  (paper "A4")
  (hierarchical_label "SIG" (shape input) (at 0 5 0) (effects (font (size 1 1))))
  (no_connect (at 0 5))
  (hierarchical_label "SIG" (shape input) (at 20 5 0) (effects (font (size 1 1)))))"#;
    let root_src = format!(
        r#"(kicad_sch
  (version 20260306)
  (generator "ki2")
  (paper "A4")
  (sheet (at 0 0) (size 30 10)
    (uuid "73923100-0000-0000-0000-000000000011")
    (property "Sheetname" "Child" (id 0) (at 0 0 0) (effects (font (size 1 1))))
    (property "Sheetfile" "{}" (id 1) (at 0 0 0) (effects (font (size 1 1))))
    (pin "SIG" input (at 0 5 180) (uuid "73923100-0000-0000-0000-000000000012"))
    (pin "SIG" input (at 30 5 180) (uuid "73923100-0000-0000-0000-000000000013"))))"#,
        child_path.display()
    );

    fs::write(&root_path, root_src).expect("write root");
    fs::write(&child_path, child_src).expect("write child");

    let loaded = load_schematic_tree(&root_path).expect("load tree");
    let project = SchematicProject::from_load_result(loaded);
    let diagnostics = erc::run(&project)
        .into_iter()
        .filter(|diagnostic| diagnostic.code == "erc-no-connect-dangling")
        .collect::<Vec<_>>();

    assert!(diagnostics.is_empty(), "{diagnostics:#?}");

    let _ = fs::remove_file(root_path);
    let _ = fs::remove_file(child_path);
    let _ = fs::remove_dir(dir);
}

#[test]
fn erc_reports_labels_connected_to_only_one_pin() {
    let path = temp_schematic(
        "erc_label_single_pin",
        r#"(kicad_sch
  (version 20260306)
  (generator "eeschema")
  (uuid "73925000-0000-0000-0000-000000000001")
  (paper "A4")
  (lib_symbols
    (symbol "Device:IN"
      (symbol "IN_1_1"
        (pin input line
          (at 0 0 0)
          (length 2.54)
          (name "IN")
          (number "1")))))
  (symbol
    (lib_id "Device:IN")
    (at 0 0 0)
    (uuid "73925000-0000-0000-0000-000000000002"))
  (global_label "SIG" (shape input) (at 0 0 0) (effects (font (size 1 1))))
)"#,
    );

    let load = load_schematic_tree(&path).expect("load tree");
    let project = SchematicProject::from_load_result(load);
    let diagnostics = erc::run(&project)
        .into_iter()
        .filter(|diagnostic| diagnostic.code == "erc-isolated-pin-label")
        .collect::<Vec<_>>();

    assert_eq!(diagnostics.len(), 1);
    assert_eq!(diagnostics[0].severity, ki2::diagnostic::Severity::Warning);
    assert_eq!(diagnostics[0].message, "Label connected to only one pin");

    let _ = fs::remove_file(path);
}

#[test]
fn erc_reports_local_labels_not_connected_to_pins() {
    let path = temp_schematic(
        "erc_label_not_connected",
        r#"(kicad_sch
  (version 20260306)
  (generator "eeschema")
  (uuid "73926000-0000-0000-0000-000000000001")
  (paper "A4")
  (wire (pts (xy 0 0) (xy 10 0)))
  (label "SIG" (at 0 0 0) (effects (font (size 1 1))))
  (label "SIG" (at 10 0 0) (effects (font (size 1 1))))
)"#,
    );

    let load = load_schematic_tree(&path).expect("load tree");
    let project = SchematicProject::from_load_result(load);
    let diagnostics = erc::run(&project)
        .into_iter()
        .filter(|diagnostic| diagnostic.code == "erc-label-dangling")
        .collect::<Vec<_>>();

    assert_eq!(diagnostics.len(), 2);
    assert!(
        diagnostics
            .iter()
            .all(|diagnostic| diagnostic.severity == ki2::diagnostic::Severity::Error)
    );

    let _ = fs::remove_file(path);
}

#[test]
fn erc_reports_individually_dangling_label_even_when_same_name_neighbor_has_pin() {
    let path = temp_schematic(
        "erc_label_dangling_with_same_name_pin_neighbor",
        r#"(kicad_sch
  (version 20260306)
  (generator "eeschema")
  (uuid "73926000-0000-0000-0000-000000000111")
  (paper "A4")
  (lib_symbols
    (symbol "Device:IN"
      (symbol "IN_1_1"
        (pin input line
          (at 0 0 180)
          (length 2.54)
          (name "IN")
          (number "1")))))
  (symbol
    (lib_id "Device:IN")
    (at 30 0 0)
    (uuid "73926000-0000-0000-0000-000000000112"))
  (global_label "SIG" (shape input) (at 0 0 0) (effects (font (size 1 1))))
  (wire (pts (xy 20 0) (xy 30 0)))
  (global_label "SIG" (shape input) (at 20 0 0) (effects (font (size 1 1)))))"#,
    );

    let load = load_schematic_tree(&path).expect("load tree");
    let project = SchematicProject::from_load_result(load);
    let diagnostics = erc::run(&project)
        .into_iter()
        .filter(|diagnostic| diagnostic.code == "erc-label-dangling")
        .collect::<Vec<_>>();

    assert_eq!(diagnostics.len(), 1, "{diagnostics:#?}");
    assert_eq!(diagnostics[0].message, "Label not connected");

    let _ = fs::remove_file(path);
}

#[test]
fn erc_reports_conflicting_pin_types_on_same_net() {
    let path = temp_schematic(
        "erc_pin_to_pin_conflict",
        r#"(kicad_sch
  (version 20260306)
  (generator "eeschema")
  (uuid "73930000-0000-0000-0000-000000000001")
  (paper "A4")
  (lib_symbols
    (symbol "Device:DRV"
      (symbol "DRV_1_1"
        (pin output line
          (at 0 0 0)
          (length 2.54)
          (name "OUT")
          (number "1")))))
  (symbol
    (lib_id "Device:DRV")
    (at 0 0 0)
    (uuid "73930000-0000-0000-0000-000000000002")
    (property "Reference" "U1" (at 0 0 0) (effects (font (size 1 1))))
    (property "Value" "X" (at 0 0 0) (effects (font (size 1 1))))
    (instances (project "ki2" (path "/73930000-0000-0000-0000-000000000001" (reference "U1") (unit 1)))))
  (symbol
    (lib_id "Device:DRV")
    (at 10 0 0)
    (uuid "73930000-0000-0000-0000-000000000003")
    (property "Reference" "U2" (at 0 0 0) (effects (font (size 1 1))))
    (property "Value" "X" (at 0 0 0) (effects (font (size 1 1))))
    (instances (project "ki2" (path "/73930000-0000-0000-0000-000000000001" (reference "U2") (unit 1)))))
  (wire (pts (xy 0 0) (xy 10 0)))
  (sheet_instances (path "/73930000-0000-0000-0000-000000000001" (page "1")))
)"#,
    );

    let load = load_schematic_tree(&path).expect("load tree");
    let project = SchematicProject::from_load_result(load);
    let diagnostics = erc::run(&project)
        .into_iter()
        .filter(|diagnostic| {
            diagnostic.code == "erc-pin-to-pin" && diagnostic.severity == Severity::Error
        })
        .collect::<Vec<_>>();

    assert_eq!(diagnostics.len(), 1);
    assert_eq!(
        diagnostics[0].message,
        "Pins of type Output and Output are connected"
    );

    let _ = fs::remove_file(path);
}

#[test]
fn erc_reports_reused_screen_pin_conflicts_in_issue10926_fixture() {
    let path = support::upstream_fixture("issue10926_1.kicad_sch");

    let load = load_schematic_tree(&path).expect("load tree");
    let project = SchematicProject::from_load_result(load);
    let diagnostics = erc::run(&project);
    let pin_conflicts = diagnostics
        .iter()
        .filter(|diagnostic| {
            diagnostic.code == "erc-pin-to-pin" && diagnostic.severity == Severity::Error
        })
        .collect::<Vec<_>>();

    assert_eq!(pin_conflicts.len(), 3, "{pin_conflicts:#?}");
    assert!(
        pin_conflicts
            .iter()
            .all(|diagnostic| diagnostic.message == "Pins of type Output and Output are connected")
    );
    assert_eq!(
        pin_conflicts
            .iter()
            .filter(|diagnostic| {
                diagnostic
                    .path
                    .as_ref()
                    .is_some_and(|path| path.ends_with("issue10926_1_subsheet_1_1.kicad_sch"))
            })
            .count(),
        2
    );
    assert_eq!(
        pin_conflicts
            .iter()
            .filter(|diagnostic| {
                diagnostic
                    .path
                    .as_ref()
                    .is_some_and(|path| path.ends_with("issue10926_1_subsheet_1.kicad_sch"))
            })
            .count(),
        1
    );
    assert!(
        diagnostics
            .iter()
            .all(|diagnostic| diagnostic.code != "erc-label-dangling")
    );
    assert!(
        diagnostics
            .iter()
            .all(|diagnostic| diagnostic.code != "erc-unconnected-wire-endpoint")
    );
}

#[test]
fn erc_reports_root_sheet_hier_label_and_driver_gaps_in_issue10926_child_fixture() {
    let path = support::upstream_fixture("issue10926_1_subsheet_1.kicad_sch");

    let load = load_schematic_tree(&path).expect("load tree");
    let project = SchematicProject::from_load_result(load);
    let diagnostics = erc::run(&project);

    assert_eq!(
        diagnostics
            .iter()
            .filter(|diagnostic| {
                diagnostic.code == "erc-pin-to-pin" && diagnostic.severity == Severity::Error
            })
            .count(),
        1
    );
    assert_eq!(
        diagnostics
            .iter()
            .filter(|diagnostic| diagnostic.code == "erc-pin-not-connected")
            .count(),
        2
    );
    assert_eq!(
        diagnostics
            .iter()
            .filter(|diagnostic| diagnostic.code == "erc-isolated-pin-label")
            .count(),
        2
    );
    assert_eq!(
        diagnostics
            .iter()
            .filter(|diagnostic| diagnostic.code == "erc-pin-not-driven")
            .count(),
        1
    );
    assert!(
        diagnostics.iter().any(|diagnostic| {
            diagnostic.code == "erc-pin-not-driven"
                && diagnostic.message == "Input pin not driven by any Output pins"
        }),
        "{diagnostics:#?}"
    );
}

#[test]
fn erc_reports_dangling_symbol_pins_in_issue11926_fixture() {
    let path = support::upstream_fixture("issue11926.kicad_sch");

    let load = load_schematic_tree(&path).expect("load tree");
    let project = SchematicProject::from_load_result(load);
    let diagnostics = erc::run(&project);

    assert_eq!(
        diagnostics
            .iter()
            .filter(|diagnostic| diagnostic.code == "erc-pin-not-connected")
            .count(),
        2,
        "{diagnostics:#?}"
    );
    assert!(diagnostics.iter().all(|diagnostic| {
        diagnostic.code != "erc-no-connect-connected"
            && diagnostic.code != "erc-no-connect-dangling"
    }));
}

#[test]
fn erc_reports_dangling_global_label_on_no_connect_line_fixture() {
    let path = support::upstream_fixture("NoConnectOnLineWithGlobalLabel.kicad_sch");

    let load = load_schematic_tree(&path).expect("load tree");
    let project = SchematicProject::from_load_result(load);
    let diagnostics = erc::run(&project);

    assert!(
        diagnostics.iter().any(|diagnostic| {
            diagnostic.code == "erc-label-dangling" && diagnostic.message == "Label not connected"
        }),
        "{diagnostics:#?}"
    );
}

#[test]
fn erc_routes_unconnected_bus_entries_to_dangling_wire_checks() {
    let path = support::upstream_fixture("unconnected_bus_entry_qa.kicad_sch");

    let load = load_schematic_tree(&path).expect("load tree");
    let project = SchematicProject::from_load_result(load);
    let diagnostics = erc::run(&project);

    assert_eq!(
        diagnostics
            .iter()
            .filter(|diagnostic| diagnostic.code == "erc-wire-dangling")
            .count(),
        2,
        "{diagnostics:#?}"
    );
    assert!(
        diagnostics
            .iter()
            .all(|diagnostic| diagnostic.code != "erc-bus-entry-conflict"),
        "{diagnostics:#?}"
    );
    assert_eq!(
        diagnostics
            .iter()
            .filter(|diagnostic| diagnostic.code == "erc-endpoint-off-grid")
            .count(),
        4,
        "{diagnostics:#?}"
    );
    // upstream: test_erc_wire_bus_entry.cpp::ERCWireBusEntry expects 8 items
    // with UNCONNECTED_WIRE_ENDPOINT/WIRE_DANGLING/OFF_GRID all enabled, i.e.
    // 2 unconnected wire endpoints alongside the 2 dangling wires above.
    assert_eq!(
        diagnostics
            .iter()
            .filter(|diagnostic| diagnostic.code == "erc-unconnected-wire-endpoint")
            .count(),
        2,
        "{diagnostics:#?}"
    );
    assert_eq!(non_lib_symbol_diagnostic_count(&diagnostics), 8);
}

fn non_lib_symbol_diagnostic_count(diagnostics: &[ki2::diagnostic::Diagnostic]) -> usize {
    diagnostics
        .iter()
        .filter(|diagnostic| {
            // Library-environment-dependent findings, excluded by the
            // upstream QA battery the same way (severity ignores + no
            // TestFootprintFilters call).
            !matches!(
                diagnostic.code,
                "erc-lib-symbol-issues" | "erc-lib-symbol-mismatch" | "erc-footprint-link-issues"
            )
        })
        .count()
}

#[test]
fn erc_ignores_hidden_intersheet_ref_label_properties_in_label_fixture() {
    let path = support::upstream_fixture("erc_label_test.kicad_sch");

    let load = load_schematic_tree(&path).expect("load tree");
    let project = SchematicProject::from_load_result(load);
    let diagnostics = erc::run(&project);

    assert!(
        diagnostics
            .iter()
            .all(|diagnostic| diagnostic.code != "erc-unresolved-variable"),
        "{diagnostics:#?}"
    );
}

#[test]
fn erc_ignores_visible_intersheet_ref_label_properties_in_issue7203_fixture() {
    let path = support::upstream_fixture("issue7203.kicad_sch");

    let load = load_schematic_tree(&path).expect("load tree");
    let project = SchematicProject::from_load_result(load);
    let diagnostics = erc::run(&project);

    assert!(
        diagnostics
            .iter()
            .all(|diagnostic| diagnostic.code != "erc-unresolved-variable"),
        "{diagnostics:#?}"
    );
}

#[test]
fn erc_reports_hidden_unconnected_pins_in_issue6588_fixture() {
    let path = support::upstream_fixture("issue6588.kicad_sch");

    let load = load_schematic_tree(&path).expect("load tree");
    let project = SchematicProject::from_load_result(load);
    let diagnostics = erc::run(&project);

    assert_eq!(
        diagnostics
            .iter()
            .filter(|diagnostic| diagnostic.code == "erc-pin-not-connected")
            .count(),
        1,
        "{diagnostics:#?}"
    );
    assert_eq!(
        diagnostics
            .iter()
            .filter(|diagnostic| {
                diagnostic.code == "erc-pin-to-pin" && diagnostic.severity == Severity::Error
            })
            .count(),
        2,
        "{diagnostics:#?}"
    );
}

#[test]
#[ignore = "requires the installed KiCad symbol libraries"]
fn erc_multinetclasses_matches_native_counts() {
    // Native (kicad-cli --severity-all): 22 total — 11 pin_not_connected,
    // 4 isolated_pin_label, 7 undefined_netclass. R7 pin 1 (rotated
    // placement) is dropped by CompareMarkers squared-length equivalence
    // against the BUS.A2 isolated-pin-label marker at swapped coordinates.
    let path = support::upstream_fixture("netlists/multinetclasses/multinetclasses.kicad_sch");

    let load = load_schematic_tree(&path).expect("load tree");
    let project = SchematicProject::from_load_result(load);
    let diagnostics = erc::run(&project);

    let count = |code: &str| {
        diagnostics
            .iter()
            .filter(|diagnostic| diagnostic.code == code)
            .count()
    };
    assert_eq!(diagnostics.len(), 22, "{diagnostics:#?}");
    assert_eq!(count("erc-pin-not-connected"), 11, "{diagnostics:#?}");
    assert_eq!(count("erc-isolated-pin-label"), 4, "{diagnostics:#?}");
    assert_eq!(count("erc-undefined-netclass"), 7, "{diagnostics:#?}");
}

#[test]
fn erc_ignores_false_bus_entry_and_no_connect_warnings_in_issue12814_usage_fixture() {
    let path = support::upstream_fixture("issue12814_2.kicad_sch");

    let load = load_schematic_tree(&path).expect("load tree");
    let project = SchematicProject::from_load_result(load);
    let diagnostics = erc::run(&project);

    assert!(
        diagnostics
            .iter()
            .all(|diagnostic| diagnostic.code != "erc-unconnected-wire-endpoint"),
        "{diagnostics:#?}"
    );
    assert!(
        diagnostics
            .iter()
            .all(|diagnostic| diagnostic.code != "erc-no-connect-dangling"),
        "{diagnostics:#?}"
    );
    assert_eq!(
        diagnostics
            .iter()
            .filter(|diagnostic| diagnostic.code == "erc-pin-not-connected")
            .count(),
        1,
        "{diagnostics:#?}"
    );
    assert_eq!(
        diagnostics
            .iter()
            .filter(|diagnostic| diagnostic.code == "erc-isolated-pin-label")
            .count(),
        3,
        "{diagnostics:#?}"
    );
    assert_eq!(
        diagnostics
            .iter()
            .filter(|diagnostic| diagnostic.code == "erc-pin-not-driven")
            .count(),
        3,
        "{diagnostics:#?}"
    );
    assert_eq!(
        diagnostics
            .iter()
            .filter(|diagnostic| diagnostic.code == "erc-power-pin-not-driven")
            .count(),
        1,
        "{diagnostics:#?}"
    );
    assert!(diagnostics.iter().any(|diagnostic| {
        diagnostic.code == "erc-pin-not-connected"
            && diagnostic.message
                == "Hierarchical label 'A[0..2]' in root sheet cannot be connected to non-existent parent sheet"
    }));
}

#[test]
fn erc_ignores_false_bus_conflicts_in_issue18119_fixture() {
    let path = support::upstream_fixture("issue18119/issue18119.kicad_sch");

    let load = load_schematic_tree(&path).expect("load tree");
    let project = SchematicProject::from_load_result(load);
    let diagnostics = erc::run(&project);

    assert!(
        diagnostics
            .iter()
            .all(|diagnostic| diagnostic.code != "erc-bus-entry-conflict"),
        "{diagnostics:#?}"
    );
    assert!(
        diagnostics
            .iter()
            .all(|diagnostic| diagnostic.code != "erc-bus-to-bus-conflict"),
        "{diagnostics:#?}"
    );
    assert!(
        diagnostics
            .iter()
            .all(|diagnostic| diagnostic.code != "erc-isolated-pin-label"),
        "{diagnostics:#?}"
    );
    assert_eq!(
        diagnostics
            .iter()
            .filter(|diagnostic| diagnostic.code == "erc-multiple-net-names")
            .count(),
        2,
        "{diagnostics:#?}"
    );
}

#[test]
fn erc_ignores_false_bus_conflicts_in_issue18299_fixture() {
    let path = support::upstream_fixture("issue18299/issue18299.kicad_sch");

    let load = load_schematic_tree(&path).expect("load tree");
    let project = SchematicProject::from_load_result(load);
    let diagnostics = erc::run(&project);

    assert!(
        diagnostics
            .iter()
            .all(|diagnostic| diagnostic.code != "erc-bus-entry-conflict"),
        "{diagnostics:#?}"
    );
    assert!(
        diagnostics
            .iter()
            .all(|diagnostic| diagnostic.code != "erc-bus-to-bus-conflict"),
        "{diagnostics:#?}"
    );
    assert_eq!(
        diagnostics
            .iter()
            .filter(|diagnostic| diagnostic.code == "erc-label-dangling")
            .count(),
        4,
        "{diagnostics:#?}"
    );
    assert_eq!(
        diagnostics
            .iter()
            .filter(|diagnostic| diagnostic.code == "erc-pin-not-connected")
            .count(),
        1,
        "{diagnostics:#?}"
    );
    assert_eq!(
        diagnostics
            .iter()
            .filter(|diagnostic| diagnostic.code == "erc-unconnected-wire-endpoint")
            .count(),
        1,
        "{diagnostics:#?}"
    );
}

#[test]
fn erc_ignores_false_no_connect_warnings_in_issue13212_fixture() {
    let path = support::upstream_fixture("issue13212.kicad_sch");

    let load = load_schematic_tree(&path).expect("load tree");
    let project = SchematicProject::from_load_result(load);
    let diagnostics = erc::run(&project);

    assert!(
        diagnostics
            .iter()
            .all(|diagnostic| diagnostic.code != "erc-no-connect-connected"),
        "{diagnostics:#?}"
    );
    assert_eq!(
        diagnostics
            .iter()
            .filter(|diagnostic| diagnostic.code == "erc-isolated-pin-label")
            .count(),
        2,
        "{diagnostics:#?}"
    );
}

#[test]
fn erc_ignores_false_bus_entry_warnings_in_issue12814_drive_fixture() {
    let path = support::upstream_fixture("issue12814_1.kicad_sch");

    let load = load_schematic_tree(&path).expect("load tree");
    let project = SchematicProject::from_load_result(load);
    let diagnostics = erc::run(&project);

    assert!(
        diagnostics
            .iter()
            .all(|diagnostic| diagnostic.code != "erc-unconnected-wire-endpoint"),
        "{diagnostics:#?}"
    );
    assert_eq!(
        diagnostics
            .iter()
            .filter(|diagnostic| diagnostic.code == "erc-isolated-pin-label")
            .count(),
        2,
        "{diagnostics:#?}"
    );
    assert_eq!(
        diagnostics
            .iter()
            .filter(|diagnostic| diagnostic.code == "erc-power-pin-not-driven")
            .count(),
        1,
        "{diagnostics:#?}"
    );
    assert_eq!(
        diagnostics
            .iter()
            .filter(|diagnostic| diagnostic.code == "erc-pin-not-connected")
            .count(),
        1,
        "{diagnostics:#?}"
    );
    assert!(
        diagnostics
            .iter()
            .all(|diagnostic| diagnostic.code != "erc-multiple-net-names"),
        "{diagnostics:#?}"
    );
    assert!(
        diagnostics
            .iter()
            .all(|diagnostic| diagnostic.code != "erc-pin-to-pin"),
        "{diagnostics:#?}"
    );
}

#[test]
fn erc_uses_project_pin_map_overrides() {
    let dir = temp_dir_path("erc_pin_map_override");
    fs::create_dir_all(&dir).expect("create temp dir");
    let schematic_path = dir.join("erc_pin_map_override.kicad_sch");
    let project_path = dir.join("erc_pin_map_override.kicad_pro");

    fs::write(
        &schematic_path,
        r#"(kicad_sch
  (version 20260306)
  (generator "eeschema")
  (uuid "73930000-0000-0000-0000-000000000011")
  (paper "A4")
  (lib_symbols
    (symbol "Device:DRV"
      (symbol "DRV_1_1"
        (pin output line
          (at 0 0 0)
          (length 2.54)
          (name "OUT")
          (number "1")))))
  (symbol
    (lib_id "Device:DRV")
    (at 0 0 0)
    (uuid "73930000-0000-0000-0000-000000000012")
    (property "Reference" "U1" (at 0 0 0) (effects (font (size 1 1))))
    (property "Value" "X" (at 0 0 0) (effects (font (size 1 1))))
    (instances (project "ki2" (path "/73930000-0000-0000-0000-000000000011" (reference "U1") (unit 1)))))
  (symbol
    (lib_id "Device:DRV")
    (at 10 0 0)
    (uuid "73930000-0000-0000-0000-000000000013")
    (property "Reference" "U2" (at 0 0 0) (effects (font (size 1 1))))
    (property "Value" "X" (at 0 0 0) (effects (font (size 1 1))))
    (instances (project "ki2" (path "/73930000-0000-0000-0000-000000000011" (reference "U2") (unit 1)))))
  (wire (pts (xy 0 0) (xy 10 0)))
  (sheet_instances (path "/73930000-0000-0000-0000-000000000011" (page "1")))
)"#,
    )
    .expect("write schematic");

    fs::write(
        &project_path,
        r#"{
  "erc": {
    "pin_map": [
      [0,0,0,0,0,0,1,0,0,0,0,2],
      [0,1,0,1,0,0,1,0,2,2,2,2],
      [0,0,0,0,0,0,1,0,1,0,1,2],
      [0,1,0,0,0,0,1,1,2,1,1,2],
      [0,0,0,0,0,0,1,0,0,0,0,2],
      [0,0,0,0,0,0,0,0,0,0,0,2],
      [1,1,1,1,1,0,1,1,1,1,1,2],
      [0,0,0,1,0,0,1,0,0,0,0,2],
      [0,2,1,2,0,0,1,0,2,2,2,2],
      [0,2,0,1,0,0,1,0,2,0,0,2],
      [0,2,1,1,0,0,1,0,2,0,0,2],
      [2,2,2,2,2,2,2,2,2,2,2,2]
    ]
  }
}"#,
    )
    .expect("write project");

    let load = load_schematic_tree(&schematic_path).expect("load tree");
    let project = SchematicProject::from_load_result(load);
    let diagnostics = erc::run(&project);

    assert!(diagnostics.iter().any(|diagnostic| {
        diagnostic.code == "erc-pin-to-pin" && diagnostic.severity == Severity::Warning
    }));
    assert!(!diagnostics.iter().any(|diagnostic| {
        diagnostic.code == "erc-pin-to-pin" && diagnostic.severity == Severity::Error
    }));

    let _ = fs::remove_file(schematic_path);
    let _ = fs::remove_file(project_path);
    let _ = fs::remove_dir(dir);
}

#[test]
fn erc_reports_unspecified_pins_connected_to_power_inputs() {
    let path = temp_schematic(
        "erc_unspecified_power_input_warning",
        r##"(kicad_sch
  (version 20260306)
  (generator "ki2")
  (paper "A4")
  (lib_symbols
    (symbol "Connector_Generic:Conn_01x01"
      (property "Reference" "J" (id 0) (at 0 0 0) (effects (font (size 1 1))))
      (property "Value" "Conn_01x01" (id 1) (at 0 0 0) (effects (font (size 1 1))))
      (symbol "Conn_01x01_1_1"
        (pin unspecified line
          (at 0 0 180)
          (length 2.54)
          (name "Pin_1" (effects (font (size 1 1))))
          (number "1" (effects (font (size 1 1)))))))
    (symbol "power:GND"
      (power)
      (pin_numbers hide)
      (pin_names (offset 0) hide)
      (property "Reference" "#PWR" (id 0) (at 0 -6.35 0) (effects (font (size 1 1)) (hide)))
      (property "Value" "GND" (id 1) (at 0 -3.81 0) (effects (font (size 1 1))))
      (symbol "GND_0_1"
        (polyline
          (pts
            (xy 0 0) (xy 0 -1.27) (xy 1.27 -1.27) (xy 0 -2.54) (xy -1.27 -1.27) (xy 0 -1.27))
          (stroke (width 0) (type default))
          (fill (type none))))
      (symbol "GND_1_1"
        (pin power_in line
          (at 0 0 270)
          (length 0)
          (name "~" (effects (font (size 1 1))))
          (number "1" (effects (font (size 1 1))))))))
  (symbol
    (lib_id "Connector_Generic:Conn_01x01")
    (at 0 0 0)
    (uuid "73930000-0000-0000-0000-000000000212")
    (property "Reference" "J1" (at 0 0 0) (effects (font (size 1 1))))
    (property "Value" "Conn_01x01" (at 0 0 0) (effects (font (size 1 1)))))
  (symbol
    (lib_id "power:GND")
    (at 10 0 0)
    (uuid "73930000-0000-0000-0000-000000000213")
    (property "Reference" "#PWR01" (at 10 0 0) (effects (font (size 1 1)) (hide)))
    (property "Value" "GND" (at 10 0 0) (effects (font (size 1 1)))))
  (wire (pts (xy 0 0) (xy 10 0)))
)"##,
    );

    let load = load_schematic_tree(&path).expect("load tree");
    let project = SchematicProject::from_load_result(load);
    let diagnostics = erc::run(&project)
        .into_iter()
        .filter(|diagnostic| {
            diagnostic.code == "erc-pin-to-pin" && diagnostic.severity == Severity::Warning
        })
        .collect::<Vec<_>>();

    assert_eq!(diagnostics.len(), 1, "{diagnostics:#?}");
    assert_eq!(
        diagnostics[0].message,
        "Pins of type Unspecified and Power input are connected"
    );

    let _ = fs::remove_file(path);
}

#[test]
fn erc_skips_stacked_same_symbol_pin_conflicts() {
    let path = temp_schematic(
        "erc_stacked_same_symbol_conflict_skip",
        r#"(kicad_sch
  (version 20260306)
  (generator "ki2")
  (paper "A4")
  (lib_symbols
    (symbol "Device:STACKDRV"
      (property "Reference" "U" (id 0) (at 0 0 0) (effects (font (size 1 1))))
      (property "Value" "STACKDRV" (id 1) (at 0 0 0) (effects (font (size 1 1))))
      (symbol "STACKDRV_1_1"
        (pin output line (at 0 0 180) (length 2.54)
          (name "OUT" (effects (font (size 1 1))))
          (number "[1,2]" (effects (font (size 1 1))))))))
  (symbol
    (lib_id "Device:STACKDRV")
    (at 0 0 0)
    (uuid "73930000-0000-0000-0000-000000000112")
    (property "Reference" "U1" (at 0 0 0) (effects (font (size 1 1))))
    (property "Value" "STACKDRV" (at 0 0 0) (effects (font (size 1 1)))))
  (wire (pts (xy -10 0) (xy 0 0)))
  (global_label "STACKED" (shape input) (at -10 0 0) (effects (font (size 1 1)))))"#,
    );

    let load = load_schematic_tree(&path).expect("load tree");
    let project = SchematicProject::from_load_result(load);
    let diagnostics = erc::run(&project)
        .into_iter()
        .filter(|diagnostic| {
            diagnostic.code == "erc-pin-to-pin" && diagnostic.severity == Severity::Error
        })
        .collect::<Vec<_>>();

    assert!(diagnostics.is_empty(), "{diagnostics:#?}");

    let _ = fs::remove_file(path);
}

#[test]
fn erc_reports_input_pins_without_driver() {
    let path = temp_schematic(
        "erc_missing_driver",
        r#"(kicad_sch
  (version 20260306)
  (generator "eeschema")
  (uuid "73940000-0000-0000-0000-000000000001")
  (paper "A4")
  (lib_symbols
    (symbol "Device:IN"
      (symbol "IN_1_1"
        (pin input line
          (at 0 0 0)
          (length 2.54)
          (name "IN")
          (number "1")))))
  (symbol
    (lib_id "Device:IN")
    (at 0 0 0)
    (uuid "73940000-0000-0000-0000-000000000002")
    (property "Reference" "U1" (at 0 0 0) (effects (font (size 1 1))))
    (property "Value" "X" (at 0 0 0) (effects (font (size 1 1))))
    (instances (project "ki2" (path "/73940000-0000-0000-0000-000000000001" (reference "U1") (unit 1)))))
  (symbol
    (lib_id "Device:IN")
    (at 10 0 0)
    (uuid "73940000-0000-0000-0000-000000000003")
    (property "Reference" "U2" (at 0 0 0) (effects (font (size 1 1))))
    (property "Value" "X" (at 0 0 0) (effects (font (size 1 1))))
    (instances (project "ki2" (path "/73940000-0000-0000-0000-000000000001" (reference "U2") (unit 1)))))
  (wire (pts (xy 0 0) (xy 10 0)))
  (sheet_instances (path "/73940000-0000-0000-0000-000000000001" (page "1")))
)"#,
    );

    let load = load_schematic_tree(&path).expect("load tree");
    let project = SchematicProject::from_load_result(load);
    let diagnostics = erc::run(&project)
        .into_iter()
        .filter(|diagnostic| diagnostic.code == "erc-pin-not-driven")
        .collect::<Vec<_>>();

    assert_eq!(diagnostics.len(), 1);
    assert_eq!(
        diagnostics[0].message,
        "Input pin not driven by any Output pins"
    );

    let _ = fs::remove_file(path);
}

/// Upstream: qa/tests/eeschema/test_nc_pin_connectivity.cpp
/// ::NCPinStackedWithNormalPinERC — an NC pin stacked with a normal pin
/// yields exactly one TestNoConnectPins error.
#[test]
fn erc_reports_nc_pin_stacked_with_normal_pin_once() {
    let path = temp_schematic(
        "erc_nc_pin_stacked_normal",
        r#"(kicad_sch
  (version 20260306)
  (generator "ki2")
  (uuid "aaaaaaaa-bbbb-cccc-dddd-eeeeeeeeeeee")
  (paper "A4")
  (lib_symbols
    (symbol "TEST:symnc"
      (pin_names (offset 0.127))
      (in_bom yes) (on_board yes)
      (property "Reference" "U" (id 0) (at 0 0 0) (effects (font (size 1 1))))
      (property "Value" "symnc" (id 1) (at 0 0 0) (effects (font (size 1 1))))
      (symbol "symnc_1_1"
        (pin no_connect line (at 0 0 180) (length 2.54)
          (name "NC" (effects (font (size 1 1))))
          (number "1" (effects (font (size 1 1)))))))
    (symbol "TEST:symnorm"
      (pin_names (offset 0.127))
      (in_bom yes) (on_board yes)
      (property "Reference" "U" (id 0) (at 0 0 0) (effects (font (size 1 1))))
      (property "Value" "symnorm" (id 1) (at 0 0 0) (effects (font (size 1 1))))
      (symbol "symnorm_1_1"
        (pin input line (at 0 0 180) (length 2.54)
          (name "IN" (effects (font (size 1 1))))
          (number "1" (effects (font (size 1 1))))))))
  (symbol (lib_id "TEST:symnc") (at 10 10 0) (unit 1)
    (uuid "53058000-0000-0000-0000-0000000000aa")
    (property "Reference" "U1" (at 10 10 0) (effects (font (size 1 1))))
    (property "Value" "symnc" (at 10 10 0) (effects (font (size 1 1))))
    (instances (project "ki2" (path "/aaaaaaaa-bbbb-cccc-dddd-eeeeeeeeeeee" (reference "U1") (unit 1)))))
  (symbol (lib_id "TEST:symnorm") (at 10 10 0) (unit 1)
    (uuid "53058000-0000-0000-0000-0000000000cc")
    (property "Reference" "U2" (at 10 10 0) (effects (font (size 1 1))))
    (property "Value" "symnorm" (at 10 10 0) (effects (font (size 1 1))))
    (instances (project "ki2" (path "/aaaaaaaa-bbbb-cccc-dddd-eeeeeeeeeeee" (reference "U2") (unit 1)))))
  (sheet_instances (path "/aaaaaaaa-bbbb-cccc-dddd-eeeeeeeeeeee" (page "1")))
)"#,
    );

    let load = load_schematic_tree(&path).expect("load tree");
    let project = SchematicProject::from_load_result(load);
    let diagnostics = erc::run(&project)
        .into_iter()
        .filter(|diagnostic| diagnostic.code == "erc-nc-pin-connected")
        .collect::<Vec<_>>();

    assert_eq!(diagnostics.len(), 1, "{diagnostics:#?}");

    let _ = fs::remove_file(path);
}

/// Upstream: qa/tests/eeschema/test_nc_pin_connectivity.cpp ::Test1243 —
/// bundled fixture yields no TestNoConnectPins errors and no
/// pin-to-pin/no-connect-connected findings (lib mismatch is unrelated).
#[test]
fn erc_test1243_fixture_has_no_nc_pin_errors() {
    let path = support::upstream_fixture("test1243/test1243.kicad_sch");

    let load = load_schematic_tree(&path).expect("load tree");
    let project = SchematicProject::from_load_result(load);
    let diagnostics = erc::run(&project);
    let nc_errors = diagnostics
        .iter()
        .filter(|diagnostic| {
            diagnostic.code == "erc-nc-pin-connected"
                || diagnostic.code == "erc-no-connect-connected"
                || diagnostic.code == "erc-pin-to-pin"
        })
        .collect::<Vec<_>>();

    assert!(nc_errors.is_empty(), "{nc_errors:#?}");
}

#[test]
fn erc_reports_power_input_pins_without_power_driver() {
    let path = temp_schematic(
        "erc_missing_power_driver",
        r#"(kicad_sch
  (version 20260306)
  (generator "eeschema")
  (uuid "73941000-0000-0000-0000-000000000001")
  (paper "A4")
  (lib_symbols
    (symbol "Device:PWRIN"
      (symbol "PWRIN_1_1"
        (pin power_in line
          (at 0 0 0)
          (length 2.54)
          (name "VCC")
          (number "1")))))
  (symbol
    (lib_id "Device:PWRIN")
    (at 0 0 0)
    (uuid "73941000-0000-0000-0000-000000000002")
    (property "Reference" "U1" (at 0 0 0) (effects (font (size 1 1))))
    (property "Value" "X" (at 0 0 0) (effects (font (size 1 1))))
    (instances (project "ki2" (path "/73941000-0000-0000-0000-000000000001" (reference "U1") (unit 1)))))
  (symbol
    (lib_id "Device:PWRIN")
    (at 10 0 0)
    (uuid "73941000-0000-0000-0000-000000000003")
    (property "Reference" "U2" (at 0 0 0) (effects (font (size 1 1))))
    (property "Value" "X" (at 0 0 0) (effects (font (size 1 1))))
    (instances (project "ki2" (path "/73941000-0000-0000-0000-000000000001" (reference "U2") (unit 1)))))
  (wire (pts (xy 0 0) (xy 10 0)))
  (sheet_instances (path "/73941000-0000-0000-0000-000000000001" (page "1")))
)"#,
    );

    let load = load_schematic_tree(&path).expect("load tree");
    let project = SchematicProject::from_load_result(load);
    let diagnostics = erc::run(&project)
        .into_iter()
        .filter(|diagnostic| diagnostic.code == "erc-power-pin-not-driven")
        .collect::<Vec<_>>();

    assert_eq!(diagnostics.len(), 1);
    assert_eq!(
        diagnostics[0].message,
        "Input Power pin not driven by any Output Power pins"
    );

    let _ = fs::remove_file(path);
}

#[test]
fn erc_legacy_lib_symbol_mismatch_classifies_like_upstream() {
    let dir = env::temp_dir().join(format!(
        "ki2_legacy_lib_{}",
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("clock")
            .as_nanos()
    ));
    fs::create_dir_all(&dir).expect("mkdir");
    fs::write(
        dir.join("test.lib"),
        concat!(
            "EESchema-LIBRARY Version 2.4\n",
            "#encoding utf-8\n",
            "#\n# R\n#\n",
            "DEF R R 0 0 N Y 1 F N\n",
            "F0 \"R\" 80 0 50 V V C CNN\n",
            "F1 \"R\" 0 0 50 V V C CNN\n",
            "F2 \"\" -70 0 30 V V C CNN\n",
            "F3 \"\" 0 0 30 H V C CNN\n",
            "DRAW\n",
            "S -40 -100 40 100 0 1 10 N\n",
            "T 0 100 100 50 1 0 1 \"hidden-note\"\n",
            "X ~ 1 0 150 50 D 60 60 1 1 P\n",
            "X ~ 2 0 -150 50 U 60 60 1 1 P\n",
            "ENDDRAW\n",
            "ENDDEF\n",
            "#\n#End Library\n",
        ),
    )
    .expect("write legacy lib");
    fs::write(
        dir.join("sym-lib-table"),
        "(sym_lib_table (lib (name \"testlib\")(type Legacy)(uri ${KIPRJMOD}/test.lib)(options \"\")(descr \"\")))",
    )
    .expect("write sym lib table");
    let sch_path = dir.join("root.kicad_sch");
    fs::write(
        &sch_path,
        r#"(kicad_sch
  (version 20230121)
  (generator "eeschema")
  (uuid "11111111-1111-1111-1111-111111111111")
  (paper "A4")
  (lib_symbols
    (symbol "testlib:R" (pin_numbers hide) (pin_names (offset 0))
      (property "Reference" "R" (id 0) (at 2.032 0 90) (effects (font (size 1.27 1.27))))
      (property "Value" "R" (id 1) (at 0 0 90) (effects (font (size 1.27 1.27))))
      (property "Footprint" "" (id 2) (at -1.778 0 90) (effects (font (size 0.762 0.762))))
      (property "Datasheet" "" (id 3) (at 0 0 0) (effects (font (size 0.762 0.762))))
      (symbol "R_0_1"
        (rectangle (start -1.016 -2.54) (end 1.016 2.54) (stroke (width 0.254))))
      (symbol "R_1_1"
        (pin passive line (at 0 3.81 270) (length 1.27)
          (name "~" (effects (font (size 1.524 1.524))))
          (number "1" (effects (font (size 1.524 1.524)))))
        (pin passive line (at 0 -3.81 90) (length 1.27)
          (name "~" (effects (font (size 1.524 1.524))))
          (number "2" (effects (font (size 1.524 1.524))))))))
  (symbol
    (lib_id "testlib:R")
    (at 20 50 0)
    (unit 1)
    (property "Reference" "R1" (at 20 48 0) (effects (font (size 1 1))))
    (property "Value" "10k" (at 20 52 0) (effects (font (size 1 1)))))
  (sheet_instances
    (path "/" (page "1"))))"#,
    )
    .expect("write schematic");
    fs::write(dir.join("root.kicad_pro"), "{\"meta\": {\"version\": 1}}").expect("write project");

    let loaded = load_schematic_tree(&sch_path).expect("load schematic");
    let project = SchematicProject::from_load_result(loaded);
    let diagnostics = erc::run(&project);
    let mismatches: Vec<_> = diagnostics
        .iter()
        .filter(|diagnostic| diagnostic.code == "erc-lib-symbol-mismatch")
        .collect();
    let issues: Vec<_> = diagnostics
        .iter()
        .filter(|diagnostic| diagnostic.code == "erc-lib-symbol-issues")
        .collect();
    assert_eq!(mismatches.len(), 1, "{diagnostics:#?}");
    assert_eq!(
        mismatches[0].message,
        "Symbol 'R' doesn't match copy in library 'testlib'"
    );
    assert!(issues.is_empty(), "{diagnostics:#?}");

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn erc_lib_symbol_fields_match_by_identity_not_order_or_carrier() {
    // upstream LIB_SYMBOL::Compare (EQUALITY|ERC) matches fields by id/name, not
    // ordinal order, and does not compare SCH_TEXT drawings. The legacy parser
    // keeps user fields in `properties`; the sexpr parser puts them in "field"
    // draw items. Swapped user-field order plus a differing library text must
    // not produce a lib_symbol_mismatch (verified against kicad-cli ERC).
    let dir = env::temp_dir().join(format!(
        "ki2_field_order_{}",
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("clock")
            .as_nanos()
    ));
    fs::create_dir_all(&dir).expect("mkdir");
    fs::write(
        dir.join("test.lib"),
        concat!(
            "EESchema-LIBRARY Version 2.4\n",
            "#encoding utf-8\n",
            "#\n# R\n#\n",
            "DEF R R 0 0 N Y 1 F N\n",
            "F0 \"R\" 80 0 50 V V C CNN\n",
            "F1 \"R\" 0 0 50 V V C CNN\n",
            "F2 \"\" -70 0 30 V V C CNN\n",
            "F3 \"\" 0 0 30 H V C CNN\n",
            "F4 \"aval\" 0 0 50 H V C CNN \"AA\"\n",
            "F5 \"bval\" 0 0 50 H V C CNN \"BB\"\n",
            "DRAW\n",
            "S -40 -100 40 100 0 1 10 N\n",
            "T 0 100 100 50 0 0 1 \"note-a\"\n",
            "X ~ 1 0 150 50 D 60 60 1 1 P\n",
            "X ~ 2 0 -150 50 U 60 60 1 1 P\n",
            "ENDDRAW\n",
            "ENDDEF\n",
            "#\n#End Library\n",
        ),
    )
    .expect("write legacy lib");
    fs::write(
        dir.join("sym-lib-table"),
        "(sym_lib_table (lib (name \"testlib\")(type Legacy)(uri ${KIPRJMOD}/test.lib)(options \"\")(descr \"\")))",
    )
    .expect("write sym lib table");
    let sch_path = dir.join("root.kicad_sch");
    fs::write(
        &sch_path,
        r#"(kicad_sch
  (version 20230121)
  (generator "eeschema")
  (uuid "11111111-1111-1111-1111-111111111111")
  (paper "A4")
  (lib_symbols
    (symbol "testlib:R" (pin_numbers hide) (pin_names (offset 0))
      (property "Reference" "R" (id 0) (at 2.032 0 90) (effects (font (size 1.27 1.27))))
      (property "Value" "R" (id 1) (at 0 0 90) (effects (font (size 1.27 1.27))))
      (property "Footprint" "" (id 2) (at -1.778 0 90) (effects (font (size 0.762 0.762))))
      (property "Datasheet" "" (id 3) (at 0 0 0) (effects (font (size 0.762 0.762))))
      (property "Description" "" (id 4) (at 0 0 0) (hide yes) (effects (font (size 1.27 1.27))))
      (property "BB" "bval" (id 6) (at 0 0 0) (effects (font (size 1.27 1.27))))
      (property "AA" "aval" (id 5) (at 0 0 0) (effects (font (size 1.27 1.27))))
      (symbol "R_0_1"
        (text "note-b" (at 0 0 0) (effects (font (size 1.27 1.27))))
        (rectangle (start -1.016 -2.54) (end 1.016 2.54)
          (stroke (width 0.254) (type solid)) (fill (type none))))
      (symbol "R_1_1"
        (pin passive line (at 0 3.81 270) (length 1.27)
          (name "~" (effects (font (size 1.524 1.524))))
          (number "1" (effects (font (size 1.524 1.524)))))
        (pin passive line (at 0 -3.81 90) (length 1.27)
          (name "~" (effects (font (size 1.524 1.524))))
          (number "2" (effects (font (size 1.524 1.524))))))))
  (symbol
    (lib_id "testlib:R")
    (at 20 50 0)
    (unit 1)
    (property "Reference" "R1" (at 20 48 0) (effects (font (size 1 1))))
    (property "Value" "10k" (at 20 52 0) (effects (font (size 1 1)))))
  (sheet_instances
    (path "/" (page "1"))))"#,
    )
    .expect("write schematic");
    fs::write(dir.join("root.kicad_pro"), "{\"meta\": {\"version\": 1}}").expect("write project");

    let loaded = load_schematic_tree(&sch_path).expect("load schematic");
    let project = SchematicProject::from_load_result(loaded);
    let diagnostics = erc::run(&project);
    let mismatches: Vec<_> = diagnostics
        .iter()
        .filter(|diagnostic| diagnostic.code == "erc-lib-symbol-mismatch")
        .collect();
    assert!(mismatches.is_empty(), "{diagnostics:#?}");

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn erc_lib_symbol_shape_compare_uses_upstream_iu_epsilon() {
    // upstream SCH_SHAPE::compare + EDA_SHAPE::Compare: start position is exact
    // (SCH_ITEM::compare), while end points and stroke width tolerate EPSILON 2 IU
    // (= 0.0002mm at SCH_IU_PER_MM 1e4). RA (+2 IU end/width) is clean upstream;
    // RB (+3 IU end) and RC (+1 IU start) mismatch. Verified against kicad-cli ERC.
    let dir = env::temp_dir().join(format!(
        "ki2_shape_eps_{}",
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("clock")
            .as_nanos()
    ));
    fs::create_dir_all(&dir).expect("mkdir");
    let legacy_def = |name: &str| {
        format!(
            "#\n# {name}\n#\nDEF {name} {name} 0 0 N Y 1 F N\nF0 \"{name}\" 80 0 50 V V C CNN\nF1 \"{name}\" 0 0 50 V V C CNN\nF2 \"\" -70 0 30 V V C CNN\nF3 \"\" 0 0 30 H V C CNN\nDRAW\nS -40 -100 40 100 0 1 10 N\nX ~ 1 0 150 50 D 60 60 1 1 P\nX ~ 2 0 -150 50 U 60 60 1 1 P\nENDDRAW\nENDDEF\n"
        )
    };
    fs::write(
        dir.join("test.lib"),
        format!(
            "EESchema-LIBRARY Version 2.4\n#encoding utf-8\n{}{}{}#\n#End Library\n",
            legacy_def("RA"),
            legacy_def("RB"),
            legacy_def("RC")
        ),
    )
    .expect("write legacy lib");
    fs::write(
        dir.join("sym-lib-table"),
        "(sym_lib_table (lib (name \"testlib\")(type Legacy)(uri ${KIPRJMOD}/test.lib)(options \"\")(descr \"\")))",
    )
    .expect("write sym lib table");
    let embedded = |name: &str, rect_start: &str, rect_end: &str, width: &str| {
        format!(
            r#"(symbol "testlib:{name}" (pin_numbers hide) (pin_names (offset 0))
      (property "Reference" "{name}" (id 0) (at 2.032 0 90) (effects (font (size 1.27 1.27))))
      (property "Value" "{name}" (id 1) (at 0 0 90) (effects (font (size 1.27 1.27))))
      (property "Footprint" "" (id 2) (at -1.778 0 90) (effects (font (size 0.762 0.762))))
      (property "Datasheet" "" (id 3) (at 0 0 0) (effects (font (size 0.762 0.762))))
      (property "Description" "" (id 4) (at 0 0 0) (hide yes) (effects (font (size 1.27 1.27))))
      (symbol "{name}_0_1"
        (rectangle (start {rect_start}) (end {rect_end})
          (stroke (width {width}) (type solid)) (fill (type none))))
      (symbol "{name}_1_1"
        (pin passive line (at 0 3.81 270) (length 1.27)
          (name "~" (effects (font (size 1.524 1.524))))
          (number "1" (effects (font (size 1.524 1.524)))))
        (pin passive line (at 0 -3.81 90) (length 1.27)
          (name "~" (effects (font (size 1.524 1.524))))
          (number "2" (effects (font (size 1.524 1.524)))))))"#
        )
    };
    let placed = |name: &str| {
        format!(
            r#"  (symbol (lib_id "testlib:{name}") (at 20 50 0) (unit 1)
    (property "Reference" "{name}1" (at 20 48 0) (effects (font (size 1 1))))
    (property "Value" "{name}" (at 20 52 0) (effects (font (size 1 1))))) "#
        )
    };
    let sch_path = dir.join("root.kicad_sch");
    fs::write(
        &sch_path,
        format!(
            "(kicad_sch\n  (version 20230121)\n  (generator \"eeschema\")\n  (uuid \"11111111-1111-1111-1111-111111111111\")\n  (paper \"A4\")\n  (lib_symbols\n{}\n{}\n{})\n{}\n{}\n{}\n  (sheet_instances\n    (path \"/\" (page \"1\"))))",
            embedded("RA", "-1.016 -2.54", "1.0162 2.54", "0.2542"),
            embedded("RB", "-1.016 -2.54", "1.0163 2.54", "0.254"),
            embedded("RC", "-1.0159 -2.54", "1.016 2.54", "0.254"),
            placed("RA"),
            placed("RB"),
            placed("RC"),
        ),
    )
    .expect("write schematic");
    fs::write(dir.join("root.kicad_pro"), "{\"meta\": {\"version\": 1}}").expect("write project");

    let loaded = load_schematic_tree(&sch_path).expect("load schematic");
    let project = SchematicProject::from_load_result(loaded);
    let diagnostics = erc::run(&project);
    let mut mismatches: Vec<String> = diagnostics
        .iter()
        .filter(|diagnostic| diagnostic.code == "erc-lib-symbol-mismatch")
        .map(|diagnostic| diagnostic.message.clone())
        .collect();
    mismatches.sort();
    assert_eq!(
        mismatches,
        vec![
            "Symbol 'RB' doesn't match copy in library 'testlib'".to_string(),
            "Symbol 'RC' doesn't match copy in library 'testlib'".to_string(),
        ]
    );

    let _ = fs::remove_dir_all(&dir);
}

// upstream: qa/tests/eeschema/test_issue23058_jumper_pin_groups.cpp::Issue23058FileLoad
//   (bundled under tests/upstream/kicad/; see TEST_PARITY.md)
#[test]
#[ignore = "requires the installed KiCad symbol libraries"]
fn upstream_issue23058_file_loads_and_recalculates() {
    let path = support::upstream_fixture("issue23058/issue23058.kicad_sch");
    let loaded = load_schematic_tree(&path).expect("load bundled issue23058 schematic");
    let project = SchematicProject::from_load_result(loaded);
    // Recalculation must not crash on the out-of-bounds jumper group, and the
    // findings match upstream types: 2x pin_not_connected, 1x lib_symbol_mismatch
    let diagnostics = erc::run(&project);
    let mut codes: Vec<&str> = diagnostics
        .iter()
        .map(|diagnostic| diagnostic.code)
        .filter(|code| matches!(*code, "erc-pin-not-connected" | "erc-lib-symbol-mismatch"))
        .collect();
    codes.sort_unstable();
    assert_eq!(
        codes,
        vec![
            "erc-lib-symbol-mismatch",
            "erc-pin-not-connected",
            "erc-pin-not-connected"
        ]
    );
}

/// Upstream: qa/tests/eeschema/test_nc_pin_connectivity.cpp ::StackedNCPinsERC —
/// two symbols whose single PT_NC pins are stacked at the same position produce
/// zero TestPinToPin / TestNoConnectPins findings (pin-to-pin-warning, pin-to-pin
/// error and noconnect-connected all enabled, as in the upstream case).
#[test]
fn erc_stacked_nc_pins_on_separate_symbols_report_no_findings() {
    let path = temp_schematic(
        "erc_stacked_nc_two_symbols",
        r#"(kicad_sch
  (version 20260306)
  (generator "ki2")
  (uuid "aaaaaaaa-bbbb-cccc-dddd-eeeeeeeeeeee")
  (paper "A4")
  (lib_symbols
    (symbol "TEST:symnc1"
      (pin_names (offset 0.127))
      (in_bom yes) (on_board yes)
      (property "Reference" "U" (id 0) (at 0 0 0) (effects (font (size 1 1))))
      (property "Value" "symnc1" (id 1) (at 0 0 0) (effects (font (size 1 1))))
      (symbol "symnc1_1_1"
        (pin no_connect line (at 0 0 180) (length 2.54)
          (name "NC" (effects (font (size 1 1))))
          (number "1" (effects (font (size 1 1)))))))
    (symbol "TEST:symnc2"
      (pin_names (offset 0.127))
      (in_bom yes) (on_board yes)
      (property "Reference" "U" (id 0) (at 0 0 0) (effects (font (size 1 1))))
      (property "Value" "symnc2" (id 1) (at 0 0 0) (effects (font (size 1 1))))
      (symbol "symnc2_1_1"
        (pin no_connect line (at 0 0 180) (length 2.54)
          (name "NC" (effects (font (size 1 1))))
          (number "1" (effects (font (size 1 1))))))))
  (symbol (lib_id "TEST:symnc1") (at 10 10 0) (unit 1)
    (uuid "53058000-0000-0000-0000-0000000000aa")
    (property "Reference" "U1" (at 10 10 0) (effects (font (size 1 1))))
    (property "Value" "symnc1" (at 10 10 0) (effects (font (size 1 1))))
    (instances (project "ki2" (path "/aaaaaaaa-bbbb-cccc-dddd-eeeeeeeeeeee" (reference "U1") (unit 1)))))
  (symbol (lib_id "TEST:symnc2") (at 10 10 0) (unit 1)
    (uuid "53058000-0000-0000-0000-0000000000bb")
    (property "Reference" "U2" (at 10 10 0) (effects (font (size 1 1))))
    (property "Value" "symnc2" (at 10 10 0) (effects (font (size 1 1))))
    (instances (project "ki2" (path "/aaaaaaaa-bbbb-cccc-dddd-eeeeeeeeeeee" (reference "U2") (unit 1)))))
  (sheet_instances (path "/aaaaaaaa-bbbb-cccc-dddd-eeeeeeeeeeee" (page "1")))
)"#,
    );

    let load = load_schematic_tree(&path).expect("load tree");
    let project = SchematicProject::from_load_result(load);
    let diagnostics = erc::run(&project)
        .into_iter()
        .filter(|diagnostic| {
            diagnostic.code == "erc-pin-to-pin"
                || diagnostic.code == "erc-nc-pin-connected"
                || diagnostic.code == "erc-no-connect-connected"
        })
        .collect::<Vec<_>>();

    assert!(
        diagnostics.is_empty(),
        "stacked NC pins on separate symbols must not raise pin-to-pin/no-connect findings: {diagnostics:#?}"
    );

    let _ = fs::remove_file(path);
}
// upstream: qa/tests/eeschema/test_stacked_pin_conversion.cpp
//   ::TestDuplicatePinDetectionWithStackedNotation — CheckDuplicatePins
//   (symbol_checker.cpp:38) expands stacked notation before its duplicate
//   verdict, and ERC_TESTER::TestLibSymbolIssues (erc/erc.cpp:1735-1751)
//   skips the schematic-vs-library comparison while duplicates exist.
#[test]
fn erc_lib_symbol_mismatch_skipped_when_stacked_numbers_duplicate() {
    let dir = env::temp_dir().join(format!(
        "ki2_stacked_dup_{}",
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("clock")
            .as_nanos()
    ));
    fs::create_dir_all(&dir).expect("mkdir");

    // Deliberately different library copy (pin names "A" vs the schematic
    // copy's "~"): the comparison would report a mismatch unless the
    // duplicate-pin gate skips it.
    let legacy_def = "#\n# SD\n#\nDEF SD SD 0 0 N Y 1 F N\nF0 \"SD\" 80 0 50 V V C CNN\nF1 \"SD\" 0 0 50 V V C CNN\nDRAW\nS -40 -100 40 100 0 1 10 N\nX A 1 0 150 50 D 60 60 1 1 P\nX A 2 0 -150 50 U 60 60 1 1 P\nENDDRAW\nENDDEF\n";
    fs::write(
        dir.join("test.lib"),
        format!(
            "EESchema-LIBRARY Version 2.4\n#encoding utf-8\n{}#\n#End Library\n",
            legacy_def
        ),
    )
    .expect("write legacy lib");
    fs::write(
        dir.join("sym-lib-table"),
        "(sym_lib_table (lib (name \"testlib\")(type Legacy)(uri ${KIPRJMOD}/test.lib)(options \"\")(descr \"\")))",
    )
    .expect("write sym lib table");

    let schematic_for = |second_number: &str| {
        format!(
            r#"(kicad_sch
  (version 20230121)
  (generator "eeschema")
  (uuid "22222222-2222-2222-2222-222222222222")
  (paper "A4")
  (lib_symbols
    (symbol "testlib:SD" (pin_numbers hide)
      (property "Reference" "SD" (id 0) (at 0 4 0) (effects (font (size 1.27 1.27))))
      (property "Value" "SD" (id 1) (at 0 -4 0) (effects (font (size 1.27 1.27))))
      (symbol "SD_0_1"
        (rectangle (start -1.016 -2.54) (end 1.016 2.54)
          (stroke (width 0.254) (type solid)) (fill (type none))))
      (symbol "SD_1_1"
        (pin passive line (at 0 3.81 270) (length 1.27)
          (name "~" (effects (font (size 1.524 1.524))))
          (number "[1-3]" (effects (font (size 1.524 1.524)))))
        (pin passive line (at 0 -3.81 90) (length 1.27)
          (name "~" (effects (font (size 1.524 1.524))))
          (number "{second_number}" (effects (font (size 1.524 1.524))))))))
  (symbol (lib_id "testlib:SD") (at 20 50 0) (unit 1)
    (property "Reference" "SD1" (at 20 48 0) (effects (font (size 1 1))))
    (property "Value" "SD" (at 20 52 0) (effects (font (size 1 1)))))
  (sheet_instances
    (path "/" (page "1"))))
"#
        )
    };

    // Stacked "[1-3]" expanded contains "2": upstream finds duplicate logical
    // pin 2 and skips the library comparison entirely.
    let stacked_path = dir.join("stacked.kicad_sch");
    fs::write(&stacked_path, schematic_for("2")).expect("write stacked schematic");
    let loaded = load_schematic_tree(&stacked_path).expect("load stacked schematic");
    let project = SchematicProject::from_load_result(loaded);
    let mismatches: Vec<_> = erc::run(&project)
        .into_iter()
        .filter(|diagnostic| diagnostic.code == "erc-lib-symbol-mismatch")
        .collect();
    assert!(
        mismatches.is_empty(),
        "stacked duplicate numbers must skip the library comparison: {mismatches:#?}"
    );

    // Control: "[1-3]" + "4" has no duplicate logical pin, so the comparison
    // runs and the mismatch is reported.
    let disjoint_path = dir.join("disjoint.kicad_sch");
    fs::write(&disjoint_path, schematic_for("4")).expect("write disjoint schematic");
    let loaded = load_schematic_tree(&disjoint_path).expect("load disjoint schematic");
    let project = SchematicProject::from_load_result(loaded);
    let mismatches: Vec<_> = erc::run(&project)
        .into_iter()
        .filter(|diagnostic| diagnostic.code == "erc-lib-symbol-mismatch")
        .collect();
    assert_eq!(mismatches.len(), 1, "{mismatches:#?}");

    let _ = fs::remove_dir_all(&dir);
}
