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
fn cli_netlist_defaults_to_kicad_output() {
    let path = temp_schematic(
        "cli_netlist_default_kicad",
        r#"(kicad_sch
  (version 20260306)
  (generator "ki2")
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
    (uuid "73000000-0000-0000-0000-000000000010")
    (at 0 0 0)
    (property "Reference" "R1" (at 0 0 0) (effects (font (size 1 1))))
    (property "Value" "10k" (at 0 0 0) (effects (font (size 1 1))))))"#,
    );
    let report_path = path.with_extension("net");

    let output = ki2_command()
        .args(["netlist", path.to_str().expect("path string")])
        .output()
        .expect("run ki2 netlist");

    assert!(output.status.success(), "netlist must succeed");
    let stdout = String::from_utf8(output.stdout).expect("utf8 stdout");
    assert!(stdout.contains(report_path.to_str().expect("report path")));

    let report = fs::read_to_string(&report_path).expect("read netlist");
    assert!(
        report.starts_with("(export\n\t(version \"E\")\n"),
        "{report}"
    );
    assert!(report.contains("(groups"), "{report}");
    assert!(report.contains("(variants"), "{report}");
    assert!(report.contains("(libraries"), "{report}");

    let _ = fs::remove_file(path);
    let _ = fs::remove_file(report_path);
}

#[test]
fn cli_netlist_accepts_kicad_format_aliases() {
    let path = temp_schematic(
        "cli_netlist_format_aliases",
        r#"(kicad_sch
  (version 20260306)
  (generator "ki2")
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
    (uuid "73000000-0000-0000-0000-000000000010")
    (at 0 0 0)
    (property "Reference" "R1" (at 0 0 0) (effects (font (size 1 1))))
    (property "Value" "10k" (at 0 0 0) (effects (font (size 1 1))))))"#,
    );
    let xml_path = path.with_extension("xml");
    let net_path = path.with_extension("net");

    let xml_output = ki2_command()
        .args([
            "netlist",
            path.to_str().expect("path string"),
            "--format",
            "kicadxml",
            "--output",
            xml_path.to_str().expect("xml path"),
        ])
        .output()
        .expect("run ki2 xml alias netlist");
    assert!(
        xml_output.status.success(),
        "xml alias netlist must succeed: {}",
        String::from_utf8_lossy(&xml_output.stderr)
    );

    let net_output = ki2_command()
        .args([
            "netlist",
            path.to_str().expect("path string"),
            "--format",
            "kicadsexpr",
            "--output",
            net_path.to_str().expect("net path"),
        ])
        .output()
        .expect("run ki2 kicad alias netlist");
    assert!(
        net_output.status.success(),
        "kicad alias netlist must succeed: {}",
        String::from_utf8_lossy(&net_output.stderr)
    );

    let xml_report = fs::read_to_string(&xml_path).expect("read xml alias netlist");
    let net_report = fs::read_to_string(&net_path).expect("read kicad alias netlist");
    assert!(xml_report.contains("<design>"), "{xml_report}");
    assert!(net_report.contains("(groups"), "{net_report}");

    let _ = fs::remove_file(path);
    let _ = fs::remove_file(xml_path);
    let _ = fs::remove_file(net_path);
}

#[test]
fn cli_netlist_applies_selected_variant() {
    let dir = env::temp_dir().join(format!(
        "ki2_netlist_variant_{}",
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("clock")
            .as_nanos()
    ));
    fs::create_dir_all(&dir).expect("mkdir");
    let root_path = dir.join("root.kicad_sch");
    let child_path = dir.join("child.kicad_sch");
    let report_path = root_path.with_extension("xml");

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
    (property "MPN" "seed-mpn")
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
            (exclude_from_sim yes)
            (in_bom no)
            (on_board no)
            (in_pos_files no)
            (field (name "MPN") (value "ALT-MPN")))))))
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
        .args([
            "netlist",
            root_path.to_str().expect("path string"),
            "--format",
            "xml",
            "--variant",
            "ALT",
        ])
        .output()
        .expect("run ki2 netlist");

    assert!(
        output.status.success(),
        "netlist must succeed: {}",
        String::from_utf8_lossy(&output.stderr)
    );

    let report = fs::read_to_string(&report_path).expect("read xml netlist");
    assert!(
        report.contains("<property name=\"exclude_from_bom\"/>"),
        "{report}"
    );
    assert!(
        report.contains("<property name=\"exclude_from_board\"/>"),
        "{report}"
    );
    assert!(report.contains("<property name=\"dnp\"/>"), "{report}");
    assert!(
        report.contains("<field name=\"MPN\">ALT-MPN</field>"),
        "{report}"
    );

    let _ = fs::remove_file(root_path);
    let _ = fs::remove_file(child_path);
    let _ = fs::remove_file(report_path);
    let _ = fs::remove_dir_all(dir);
}

#[test]
fn cli_netlist_warns_on_duplicate_sheet_names() {
    let dir = env::temp_dir().join(format!(
        "ki2_netlist_duplicate_sheet_names_{}",
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("clock")
            .as_nanos()
    ));
    fs::create_dir_all(&dir).expect("mkdir");
    let root_path = dir.join("root.kicad_sch");
    let child_path = dir.join("child.kicad_sch");
    let report_path = root_path.with_extension("net");

    let root_src = r#"(kicad_sch
  (version 20260306)
  (generator "eeschema")
  (uuid "74000000-0000-0000-0000-000000000001")
  (paper "A4")
  (sheet
    (at 0 0)
    (size 10 10)
    (uuid "74000000-0000-0000-0000-000000000010")
    (property "Sheetname" "Child")
    (property "Sheetfile" "child.kicad_sch"))
  (sheet
    (at 20 0)
    (size 10 10)
    (uuid "74000000-0000-0000-0000-000000000011")
    (property "Sheetname" "child")
    (property "Sheetfile" "child.kicad_sch"))
  (sheet_instances
    (path "" (page "1"))
    (path "/74000000-0000-0000-0000-000000000010" (page "2"))
    (path "/74000000-0000-0000-0000-000000000011" (page "3")))
)"#;
    let child_src = r#"(kicad_sch
  (version 20260306)
  (generator "eeschema")
  (uuid "74000000-0000-0000-0000-000000000101")
  (paper "A4")
)"#;

    fs::write(&root_path, root_src).expect("write root");
    fs::write(&child_path, child_src).expect("write child");

    let output = ki2_command()
        .args(["netlist", root_path.to_str().expect("path string")])
        .output()
        .expect("run ki2 netlist");

    assert!(
        output.status.success(),
        "netlist must succeed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let stderr = String::from_utf8(output.stderr).expect("utf8 stderr");
    assert!(
        stderr.contains("Warning: duplicate sheet names."),
        "{stderr}"
    );
    assert!(report_path.exists(), "expected netlist output");

    let _ = fs::remove_file(root_path);
    let _ = fs::remove_file(child_path);
    let _ = fs::remove_file(report_path);
    let _ = fs::remove_dir_all(dir);
}

#[test]
fn cli_netlist_warns_on_annotation_errors() {
    let path = temp_schematic(
        "cli_netlist_annotation_warning",
        r#"(kicad_sch
  (version 20260306)
  (generator "ki2")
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
    (at 0 0 0)
    (property "Reference" "R?" (at 0 0 0) (effects (font (size 1 1))))
    (property "Value" "10k" (at 0 0 0) (effects (font (size 1 1))))))"#,
    );
    let report_path = path.with_extension("net");

    let output = ki2_command()
        .args(["netlist", path.to_str().expect("path string")])
        .output()
        .expect("run ki2 netlist");

    assert!(
        output.status.success(),
        "netlist must succeed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let stderr = String::from_utf8(output.stderr).expect("utf8 stderr");
    assert!(
        stderr.contains(
            "Warning: schematic has annotation errors, please use the schematic editor to fix them"
        ),
        "{stderr}"
    );
    assert!(report_path.exists(), "expected netlist output");

    let _ = fs::remove_file(path);
    let _ = fs::remove_file(report_path);
}

#[test]
fn cli_netlist_annotation_warning_uses_selected_variant_values() {
    let path = temp_schematic(
        "cli_netlist_annotation_variant_values",
        r#"(kicad_sch
  (version 20260306)
  (generator "eeschema")
  (uuid "76000000-0000-0000-0000-000000000001")
  (paper "A4")
  (lib_symbols
    (symbol "Device:U"
      (property "Reference" "U" (id 0) (at 0 0 0) (effects (font (size 1 1))))
      (property "Value" "U" (id 1) (at 0 0 0) (effects (font (size 1 1))))
      (symbol "U_1_1" (text "A" (at 0 0 0)))
      (symbol "U_2_1" (text "B" (at 0 0 0)))))
  (symbol
    (lib_id "Device:U")
    (uuid "76000000-0000-0000-0000-000000000010")
    (at 0 0 0)
    (unit 1)
    (property "Reference" "U?" (at 0 0 0) (effects (font (size 1 1))))
    (property "Value" "seed" (at 0 2 0) (effects (font (size 1 1))))
    (instances
      (project "demo"
        (path ""
          (reference "U1")
          (unit 1)
          (value "AMP")
          (variant
            (name "ALT")
            (field (name "Value") (value "AMP")))))))
  (symbol
    (lib_id "Device:U")
    (uuid "76000000-0000-0000-0000-000000000011")
    (at 20 0 0)
    (unit 2)
    (property "Reference" "U?" (at 20 0 0) (effects (font (size 1 1))))
    (property "Value" "seed" (at 20 2 0) (effects (font (size 1 1))))
    (instances
      (project "demo"
        (path ""
          (reference "U1")
          (unit 2)
          (value "AMP")
          (variant
            (name "ALT")
            (field (name "Value") (value "COMP"))))))))
"#,
    );
    let report_path = path.with_extension("xml");

    let base_output = ki2_command()
        .args([
            "netlist",
            path.to_str().expect("path string"),
            "--format",
            "xml",
        ])
        .output()
        .expect("run base ki2 netlist");
    assert!(
        base_output.status.success(),
        "base netlist must succeed: {}",
        String::from_utf8_lossy(&base_output.stderr)
    );
    let base_stderr = String::from_utf8_lossy(&base_output.stderr);
    assert!(
        !base_stderr.contains("Warning: schematic has annotation errors"),
        "{base_stderr}"
    );

    let variant_output = ki2_command()
        .args([
            "netlist",
            path.to_str().expect("path string"),
            "--format",
            "xml",
            "--variant",
            "ALT",
        ])
        .output()
        .expect("run variant ki2 netlist");
    assert!(
        variant_output.status.success(),
        "variant netlist must succeed: {}",
        String::from_utf8_lossy(&variant_output.stderr)
    );
    let variant_stderr = String::from_utf8_lossy(&variant_output.stderr);
    assert!(
        variant_stderr.contains(
            "Warning: schematic has annotation errors, please use the schematic editor to fix them"
        ),
        "{variant_stderr}"
    );

    let _ = fs::remove_file(path);
    let _ = fs::remove_file(report_path);
}

#[test]
fn cli_netlist_writes_reduced_xml_when_requested() {
    let dir = std::env::temp_dir().join(format!("ki2-cli-netlist-xml-{}", uuid::Uuid::new_v4()));
    fs::create_dir_all(&dir).expect("create temp dir");
    let path = dir.join("cli_netlist_xml.kicad_sch");
    fs::write(
        &path,
        r#"(kicad_sch
  (version 20260306)
  (generator "ki2")
  (title_block
    (title "Main ${PROJECTNAME}")
    (company "OpenAI")
    (rev "A")
    (date "2026-04-07")
    (comment 1 "Build ${PROJECTNAME}"))
  (paper "A4")
  (lib_symbols
    (symbol "Device:R"
      (property "Reference" "R" (id 0) (at 0 0 0) (effects (font (size 1 1))))
      (property "Value" "R" (id 1) (at 0 0 0) (effects (font (size 1 1))))
      (symbol "R_1_1"
        (pin passive line (at 0 0 180) (length 2.54)
          (name "~" (effects (font (size 1 1))))
          (number "1" (effects (font (size 1 1)))))
        (pin passive line (at 10 0 0) (length 2.54)
          (name "~" (effects (font (size 1 1))))
          (number "2" (effects (font (size 1 1))))))))
  (symbol
    (lib_id "Device:R")
    (at 0 0 0)
    (unit 1)
    (property "Reference" "R1" (at 0 0 0) (effects (font (size 1 1))))
    (property "Value" "10k" (at 0 0 0) (effects (font (size 1 1))))
    (property "Footprint" "Resistor_SMD:R_0603" (at 0 0 0) (effects (font (size 1 1)))))
  (wire (pts (xy 0 0) (xy -10 0)))
  (global_label "NET_IN" (shape input) (at -10 0 0) (effects (font (size 1 1))))
  (wire (pts (xy 10 0) (xy 20 0)))
  (global_label "NET_OUT" (shape input) (at 20 0 0) (effects (font (size 1 1)))))"#,
    )
    .expect("write schematic");
    fs::write(
        dir.join("Device.kicad_sym"),
        r#"(kicad_symbol_lib (version 20231120) (generator "ki2")
  (symbol "R"
    (property "Reference" "R" (at 0 0 0) (effects (font (size 1 1))))
    (property "Value" "R" (at 0 0 0) (effects (font (size 1 1))))))"#,
    )
    .expect("write local symbol library");
    fs::write(
        dir.join("sym-lib-table"),
        r#"(sym_lib_table (lib (name "Device")(type "KiCad")(uri "${KIPRJMOD}/Device.kicad_sym")(options "")(descr "")))"#,
    )
    .expect("write sym-lib-table");
    let report_path = path.with_extension("xml");
    let project_path = path.with_extension("kicad_pro");
    fs::write(
        &project_path,
        r#"{
  "meta": { "version": 1 },
  "text_variables": { "PROJECTNAME": "CliNetlist" }
}"#,
    )
    .expect("write project");

    let output = ki2_command()
        .args([
            "netlist",
            path.to_str().expect("path string"),
            "--format",
            "xml",
        ])
        .output()
        .expect("run ki2 netlist");

    assert!(output.status.success(), "netlist must succeed");
    let stdout = String::from_utf8(output.stdout).expect("utf8 stdout");
    assert!(stdout.contains(report_path.to_str().expect("report path")));

    let report = fs::read_to_string(&report_path).expect("read netlist");
    let expected_project_name = path
        .file_stem()
        .and_then(|stem| stem.to_str())
        .expect("project stem");
    assert!(report.contains("<export version=\"E\">"), "{report}");
    assert!(report.contains("<design>"), "{report}");
    let expected_source_name = path
        .file_name()
        .and_then(|name| name.to_str())
        .expect("source file name");
    assert!(
        report.contains(&format!("<source>/")) && report.contains(expected_source_name),
        "{report}"
    );
    assert!(report.contains("<tool>Eeschema 0.1.0</tool>"), "{report}");
    assert!(
        report.contains("<textvar name=\"PROJECTNAME\">CliNetlist</textvar>"),
        "{report}"
    );
    assert!(
        report.contains("<sheet number=\"1\" name=\"/\" tstamps=\"/\">"),
        "{report}"
    );
    assert!(
        report.contains(&format!("<title>Main {expected_project_name}</title>")),
        "{report}"
    );
    assert!(report.contains("<company>OpenAI</company>"), "{report}");
    assert!(report.contains("<rev>A</rev>"), "{report}");
    assert!(report.contains("<date>2026-04-07</date>"), "{report}");
    assert!(
        report.contains(&format!(
            "<comment number=\"1\" value=\"Build {expected_project_name}\"/>"
        )),
        "{report}"
    );
    assert!(report.contains("<components>"), "{report}");
    assert!(report.contains("<comp ref=\"R1\">"), "{report}");
    assert!(report.contains("<value>10k</value>"), "{report}");
    assert!(
        report.contains("<footprint>Resistor_SMD:R_0603</footprint>"),
        "{report}"
    );
    assert!(report.contains("lib=\"Device\""), "{report}");
    assert!(report.contains("part=\"R\""), "{report}");
    assert!(report.contains("description=\"\""), "{report}");
    assert!(report.contains("<libparts>"), "{report}");
    assert!(report.contains("<libraries>"), "{report}");
    assert!(
        report.contains("<libpart lib=\"Device\" part=\"R\">"),
        "{report}"
    );
    assert!(
        report.contains("<field name=\"Reference\">R</field>"),
        "{report}"
    );
    assert!(
        report.contains("<field name=\"Value\">R</field>"),
        "{report}"
    );
    let reference_field = report
        .find("<field name=\"Reference\">R</field>")
        .expect("reference field");
    let value_field = report
        .find("<field name=\"Value\">R</field>")
        .expect("value field");
    let footprint_field = report
        .find("<field name=\"Footprint\"/>")
        .expect("footprint field");
    assert!(
        reference_field < value_field && value_field < footprint_field,
        "{report}"
    );
    assert!(report.contains("<pins>"), "{report}");
    assert!(
        report.contains("<pin num=\"1\" name=\"~\" type=\"passive\"/>"),
        "{report}"
    );
    assert!(
        report.contains("<pin num=\"2\" name=\"~\" type=\"passive\"/>"),
        "{report}"
    );
    assert!(
        report.contains("<field name=\"Footprint\">Resistor_SMD:R_0603</field>"),
        "{report}"
    );
    assert!(
        report.contains("<field name=\"Datasheet\"/>"),
        "{report}"
    );
    assert!(
        report.contains("<field name=\"Description\"/>"),
        "{report}"
    );
    assert!(report.contains("<nets>"), "{report}");
    assert!(report.contains("name=\"NET_IN\""), "{report}");
    assert!(report.contains("name=\"NET_OUT\""), "{report}");
    assert!(report.contains("<node ref=\"R1\" pin=\"1\""), "{report}");
    assert!(report.contains("<node ref=\"R1\" pin=\"2\""), "{report}");

    let _ = fs::remove_dir_all(dir);
}

#[test]
fn cli_netlist_uses_schematic_lib_name_in_libsource() {
    let path = temp_schematic(
        "cli_netlist_lib_name_libsource",
        r#"(kicad_sch
  (version 20260306)
  (generator "ki2")
  (paper "A4")
  (lib_symbols
    (symbol "LOCAL"
      (property "Reference" "R" (id 0) (at 0 0 0) (effects (font (size 1 1))))
      (property "Value" "R" (id 1) (at 0 0 0) (effects (font (size 1 1))))
      (symbol "LOCAL_1_1"
        (pin passive line (at 0 0 180) (length 2.54)
          (name "~" (effects (font (size 1 1))))
          (number "1" (effects (font (size 1 1)))))
        (pin passive line (at 10 0 0) (length 2.54)
          (name "~" (effects (font (size 1 1))))
          (number "2" (effects (font (size 1 1))))))))
  (wire (pts (xy -5 0) (xy 0 0)))
  (wire (pts (xy 10 0) (xy 15 0)))
  (label "NET_IN" (at -5 0 0) (effects (font (size 1 1))))
  (label "NET_OUT" (at 15 0 0) (effects (font (size 1 1))))
  (symbol
    (lib_id "Device:R")
    (lib_name "LOCAL")
    (at 5 0 0)
    (property "Reference" "R1" (at 5 -2 0) (effects (font (size 1 1))))
    (property "Value" "10k" (at 5 2 0) (effects (font (size 1 1))))))"#,
    );
    let report_path = path.with_extension("xml");

    let output = ki2_command()
        .args([
            "netlist",
            path.to_str().expect("path string"),
            "--format",
            "xml",
        ])
        .output()
        .expect("run ki2 netlist");

    assert!(output.status.success(), "netlist must succeed");
    let report = fs::read_to_string(&report_path).expect("read netlist");
    assert!(
        report.contains("<libsource lib=\"\" part=\"LOCAL\""),
        "{report}"
    );
    // upstream: makeLibParts names the part from the linked LIB_SYMBOL
    //   (embedded copy: empty lib nickname, part = its name), matching
    //   the libsource naming — native-verified
    assert!(
        report.contains("<libpart lib=\"\" part=\"LOCAL\">"),
        "{report}"
    );

    let _ = fs::remove_file(path);
    let _ = fs::remove_file(report_path);
}

#[test]
fn cli_netlist_writes_tilde_for_blank_component_value() {
    let path = temp_schematic(
        "cli_netlist_blank_component_value",
        r#"(kicad_sch
  (version 20260306)
  (generator "ki2")
  (paper "A4")
  (lib_symbols
    (symbol "Device:R"
      (property "Reference" "R" (id 0) (at 0 0 0) (effects (font (size 1 1))))
      (property "Value" "R" (id 1) (at 0 0 0) (effects (font (size 1 1))))
      (symbol "R_1_1"
        (pin passive line (at 0 0 180) (length 2.54)
          (name "~" (effects (font (size 1 1))))
          (number "1" (effects (font (size 1 1)))))
        (pin passive line (at 10 0 0) (length 2.54)
          (name "~" (effects (font (size 1 1))))
          (number "2" (effects (font (size 1 1))))))))
  (wire (pts (xy -5 0) (xy 0 0)))
  (label "NET" (at -5 0 0) (effects (font (size 1 1))))
  (symbol
    (lib_id "Device:R")
    (at 5 0 0)
    (property "Reference" "R1" (at 5 -2 0) (effects (font (size 1 1))))
    (property "Value" "" (at 5 2 0) (effects (font (size 1 1))))))"#,
    );
    let report_path = path.with_extension("xml");

    let output = ki2_command()
        .args([
            "netlist",
            path.to_str().expect("path string"),
            "--format",
            "xml",
        ])
        .output()
        .expect("run ki2 netlist");

    assert!(output.status.success(), "netlist must succeed");
    let report = fs::read_to_string(&report_path).expect("read netlist");
    assert!(report.contains("<value>~</value>"), "{report}");

    let _ = fs::remove_file(path);
    let _ = fs::remove_file(report_path);
}

#[test]
fn cli_netlist_sorts_libpart_pins_by_str_num_cmp() {
    let path = temp_schematic(
        "cli_netlist_libpart_pin_order",
        r#"(kicad_sch
  (version 20260306)
  (generator "ki2")
  (paper "A4")
  (lib_symbols
    (symbol "Device:ODD"
      (property "Reference" "U" (id 0) (at 0 0 0) (effects (font (size 1 1))))
      (property "Value" "ODD" (id 1) (at 0 0 0) (effects (font (size 1 1))))
      (symbol "ODD_1_1"
        (pin passive line (at 0 0 180) (length 2.54)
          (name "P2" (effects (font (size 1 1))))
          (number "2" (effects (font (size 1 1)))))
        (pin passive line (at 10 0 0) (length 2.54)
          (name "P10" (effects (font (size 1 1))))
          (number "10" (effects (font (size 1 1))))))))
  (symbol
    (lib_id "Device:ODD")
    (at 0 0 0)
    (property "Reference" "U1" (at 0 0 0) (effects (font (size 1 1))))
    (property "Value" "ODD" (at 0 0 0) (effects (font (size 1 1))))))"#,
    );
    let report_path = path.with_extension("xml");

    let output = ki2_command()
        .args([
            "netlist",
            path.to_str().expect("path string"),
            "--format",
            "xml",
        ])
        .output()
        .expect("run ki2 netlist");

    assert!(output.status.success(), "netlist must succeed");
    let report = fs::read_to_string(&report_path).expect("read netlist");
    let pin_two = report
        .find("<pin num=\"2\" name=\"P2\" type=\"passive\"/>")
        .expect("pin 2");
    let pin_ten = report
        .find("<pin num=\"10\" name=\"P10\" type=\"passive\"/>")
        .expect("pin 10");
    assert!(pin_two < pin_ten, "{report}");

    let _ = fs::remove_file(path);
    let _ = fs::remove_file(report_path);
}

#[test]
fn cli_netlist_prefers_sorted_connected_label_name() {
    let path = temp_schematic(
        "cli_netlist_label_driver_order",
        r#"(kicad_sch
  (version 20260306)
  (generator "ki2")
  (paper "A4")
  (lib_symbols
    (symbol "Device:R"
      (property "Reference" "R" (id 0) (at 0 0 0) (effects (font (size 1 1))))
      (property "Value" "R" (id 1) (at 0 0 0) (effects (font (size 1 1))))
      (symbol "R_1_1"
        (pin passive line (at 0 0 180) (length 2.54)
          (name "~" (effects (font (size 1 1))))
          (number "1" (effects (font (size 1 1)))))
        (pin passive line (at 10 0 0) (length 2.54)
          (name "~" (effects (font (size 1 1))))
          (number "2" (effects (font (size 1 1))))))))
  (symbol
    (lib_id "Device:R")
    (at 0 0 0)
    (unit 1)
    (property "Reference" "R1" (at 0 0 0) (effects (font (size 1 1))))
    (property "Value" "10k" (at 0 0 0) (effects (font (size 1 1)))))
  (wire (pts (xy 0 0) (xy -10 0)))
  (label "B_NET" (at -5 0 0))
  (label "A_NET" (at -10 0 0))
  (wire (pts (xy 10 0) (xy 20 0)))
  (label "OUT" (at 20 0 0)))"#,
    );
    let report_path = path.with_extension("xml");

    let output = ki2_command()
        .args([
            "netlist",
            path.to_str().expect("path string"),
            "--format",
            "xml",
        ])
        .output()
        .expect("run ki2 netlist");

    assert!(output.status.success(), "netlist must succeed");
    let report = fs::read_to_string(&report_path).expect("read netlist");
    assert!(report.contains("name=\"/A_NET\""), "{report}");
    assert!(!report.contains("name=\"/B_NET\""), "{report}");
    assert!(report.contains("name=\"/OUT\""), "{report}");

    let _ = fs::remove_file(path);
    let _ = fs::remove_file(report_path);
}

#[test]
fn cli_netlist_uses_power_symbol_value_as_net_name() {
    let path = temp_schematic(
        "cli_netlist_power_symbol_driver",
        r##"(kicad_sch
  (version 20260306)
  (generator "ki2")
  (paper "A4")
  (lib_symbols
    (symbol "Device:R"
      (property "Reference" "R" (id 0) (at 0 0 0) (effects (font (size 1 1))))
      (property "Value" "R" (id 1) (at 0 0 0) (effects (font (size 1 1))))
      (symbol "R_1_1"
        (pin passive line (at 0 0 180) (length 2.54)
          (name "~" (effects (font (size 1 1))))
          (number "1" (effects (font (size 1 1)))))
        (pin passive line (at 10 0 0) (length 2.54)
          (name "~" (effects (font (size 1 1))))
          (number "2" (effects (font (size 1 1)))))))
    (symbol "power:VCC"
      (power)
      (property "Reference" "#PWR" (id 0) (at 0 0 0) (effects (font (size 1 1))))
      (property "Value" "VCC" (id 1) (at 0 0 0) (effects (font (size 1 1))))
      (symbol "VCC_1_1"
        (pin power_in line (at 0 0 180) (length 2.54)
          (name "VCC" (effects (font (size 1 1))))
          (number "1" (effects (font (size 1 1))))))))
  (symbol
    (lib_id "Device:R")
    (at 0 0 0)
    (unit 1)
    (property "Reference" "R1" (at 0 0 0) (effects (font (size 1 1))))
    (property "Value" "10k" (at 0 0 0) (effects (font (size 1 1)))))
  (symbol
    (lib_id "power:VCC")
    (at -10 0 0)
    (unit 1)
    (property "Reference" "#PWR1" (at -10 0 0) (effects (font (size 1 1))))
    (property "Value" "VCC" (at -10 0 0) (effects (font (size 1 1)))))
  (wire (pts (xy -10 0) (xy 0 0)))
  (wire (pts (xy 10 0) (xy 20 0)))
  (label "OUT" (at 20 0 0)))"##,
    );
    let report_path = path.with_extension("xml");

    let output = ki2_command()
        .args([
            "netlist",
            path.to_str().expect("path string"),
            "--format",
            "xml",
        ])
        .output()
        .expect("run ki2 netlist");

    assert!(output.status.success(), "netlist must succeed");
    let report = fs::read_to_string(&report_path).expect("read netlist");
    assert!(report.contains("name=\"VCC\""), "{report}");
    assert!(report.contains("name=\"/OUT\""), "{report}");
    assert!(report.contains("<node ref=\"R1\" pin=\"1\""), "{report}");
    assert!(!report.contains("<node ref=\"#PWR1\""), "{report}");

    let _ = fs::remove_file(path);
    let _ = fs::remove_file(report_path);
}

#[test]
fn cli_netlist_skips_power_only_nets_without_renumbering_remaining_codes() {
    let path = temp_schematic(
        "cli_netlist_skip_power_only_net",
        r##"(kicad_sch
  (version 20260306)
  (generator "ki2")
  (paper "A4")
  (lib_symbols
    (symbol "Device:R"
      (property "Reference" "R" (id 0) (at 0 0 0) (effects (font (size 1 1))))
      (property "Value" "R" (id 1) (at 0 0 0) (effects (font (size 1 1))))
      (symbol "R_1_1"
        (pin passive line (at 0 0 180) (length 2.54)
          (name "~" (effects (font (size 1 1))))
          (number "1" (effects (font (size 1 1)))))
        (pin passive line (at 10 0 0) (length 2.54)
          (name "~" (effects (font (size 1 1))))
          (number "2" (effects (font (size 1 1)))))))
    (symbol "power:VCC"
      (power)
      (property "Reference" "#PWR" (id 0) (at 0 0 0) (effects (font (size 1 1))))
      (property "Value" "VCC" (id 1) (at 0 0 0) (effects (font (size 1 1))))
      (symbol "VCC_1_1"
        (pin power_in line (at 0 0 180) (length 2.54)
          (name "VCC" (effects (font (size 1 1))))
          (number "1" (effects (font (size 1 1))))))))
  (symbol
    (lib_id "power:VCC")
    (at -10 0 0)
    (unit 1)
    (property "Reference" "#PWR1" (at -10 0 0) (effects (font (size 1 1))))
    (property "Value" "VCC" (at -10 0 0) (effects (font (size 1 1)))))
  (symbol
    (lib_id "Device:R")
    (at 0 20 0)
    (unit 1)
    (property "Reference" "R1" (at 0 20 0) (effects (font (size 1 1))))
    (property "Value" "10k" (at 0 20 0) (effects (font (size 1 1)))))
  (wire (pts (xy -10 0) (xy -5 0)))
  (wire (pts (xy -5 0) (xy 0 0)))
  (wire (pts (xy 0 20) (xy -10 20)))
  (wire (pts (xy 10 20) (xy 20 20)))
  (label "USER_NET" (at -10 20 0))
  (label "OUT" (at 20 20 0)))"##,
    );
    let report_path = path.with_extension("xml");

    let output = ki2_command()
        .args([
            "netlist",
            path.to_str().expect("path string"),
            "--format",
            "xml",
        ])
        .output()
        .expect("run ki2 netlist");

    assert!(output.status.success(), "netlist must succeed");
    let report = fs::read_to_string(&report_path).expect("read netlist");
    assert!(!report.contains("<node ref=\"#PWR1\""), "{report}");
    assert!(!report.contains("<net code=\"1\" name=\"VCC\""), "{report}");
    assert!(
        report.contains("<net code=\"2\" name=\"/USER_NET\""),
        "{report}"
    );

    let _ = fs::remove_file(path);
    let _ = fs::remove_file(report_path);
}

#[test]
fn cli_netlist_omits_unannotated_pin_nets_without_consuming_codes() {
    let path = temp_schematic(
        "cli_netlist_skip_unannotated_pin_nets",
        r#"(kicad_sch
  (version 20260306)
  (generator "ki2")
  (paper "A4")
  (lib_symbols
    (symbol "Device:TP"
      (property "Reference" "TP" (id 0) (at 0 0 0) (effects (font (size 1 1))))
      (property "Value" "TP" (id 1) (at 0 0 0) (effects (font (size 1 1))))
      (symbol "TP_1_1"
        (pin passive line (at 0 0 180) (length 2.54)
          (name "~" (effects (font (size 1 1))))
          (number "1" (effects (font (size 1 1))))))))
  (symbol
    (lib_id "Device:TP")
    (at 0 0 0)
    (unit 1)
    (property "Reference" "TP?" (at 0 0 0) (effects (font (size 1 1))))
    (property "Value" "TP" (at 0 0 0) (effects (font (size 1 1)))))
  (symbol
    (lib_id "Device:TP")
    (at 20 0 0)
    (unit 1)
    (property "Reference" "TP1" (at 20 0 0) (effects (font (size 1 1))))
    (property "Value" "TP" (at 20 0 0) (effects (font (size 1 1)))))
  (global_label "zzz" (shape input) (at 20 0 0) (effects (font (size 1 1))))
  (sheet_instances
    (path "/" (page "1"))))"#,
    );
    let report_path = path.with_extension("xml");

    let output = ki2_command()
        .args([
            "netlist",
            path.to_str().expect("path string"),
            "--format",
            "xml",
        ])
        .output()
        .expect("run ki2 netlist");

    assert!(output.status.success(), "netlist must succeed");
    let report = fs::read_to_string(&report_path).expect("read netlist");
    assert!(!report.contains("unconnected-("), "{report}");
    assert!(report.contains("<net code=\"1\" name=\"zzz\""), "{report}");
    assert!(report.contains("<node ref=\"TP1\" pin=\"1\""), "{report}");

    let _ = fs::remove_file(path);
    let _ = fs::remove_file(report_path);
}

#[test]
fn cli_netlist_counts_implicit_bus_member_nets_without_emitting_them() {
    let path = temp_schematic(
        "cli_netlist_implicit_bus_member_codes",
        r##"(kicad_sch (version 20230121) (generator eeschema)

  (uuid 11111111-1111-1111-1111-111111111111)

  (paper "A4")

  (lib_symbols
    (symbol "Device:R" (pin_numbers hide) (pin_names (offset 0)) (in_bom yes) (on_board yes)
      (property "Reference" "R" (at 2.032 0 90)
        (effects (font (size 1.27 1.27)))
      )
      (property "Value" "R" (at 0 0 90)
        (effects (font (size 1.27 1.27)))
      )
      (property "Footprint" "" (at -1.778 0 90)
        (effects (font (size 1.27 1.27)) hide)
      )
      (property "Datasheet" "~" (at 0 0 0)
        (effects (font (size 1.27 1.27)) hide)
      )
      (symbol "R_0_1"
        (rectangle (start -1.016 -2.54) (end 1.016 2.54)
          (stroke (width 0.254) (type default))
          (fill (type none))
        )
      )
      (symbol "R_1_1"
        (pin passive line (at 0 3.81 270) (length 1.27)
          (name "~" (effects (font (size 1.27 1.27))))
          (number "1" (effects (font (size 1.27 1.27))))
        )
        (pin passive line (at 0 -3.81 90) (length 1.27)
          (name "~" (effects (font (size 1.27 1.27))))
          (number "2" (effects (font (size 1.27 1.27))))
        )
      )
    )
  )

  (bus (pts (xy 100 100) (xy 120 100))
    (stroke (width 0) (type default))
    (uuid 22222222-2222-2222-2222-222222222222)
  )
  (label "{SCL SDA}" (at 110 100 0)
    (effects (font (size 1.27 1.27)) (justify left bottom))
    (uuid 33333333-3333-3333-3333-333333333333)
  )

  (wire (pts (xy 100 120) (xy 110 120))
    (stroke (width 0) (type default))
    (uuid 44444444-4444-4444-4444-444444444444)
  )
  (label "zzz" (at 110 120 0)
    (effects (font (size 1.27 1.27)) (justify left bottom))
    (uuid 55555555-5555-5555-5555-555555555555)
  )
  (symbol (lib_id "Device:R") (at 100 123.81 0) (unit 1)
    (in_bom yes) (on_board yes) (dnp no)
    (uuid 66666666-6666-6666-6666-666666666666)
    (property "Reference" "R1" (at 102 122 0)
      (effects (font (size 1.27 1.27)))
    )
    (property "Value" "R" (at 102 124.5 0)
      (effects (font (size 1.27 1.27)))
    )
    (property "Footprint" "" (at 100 123.81 0)
      (effects (font (size 1.27 1.27)) hide)
    )
    (property "Datasheet" "~" (at 100 123.81 0)
      (effects (font (size 1.27 1.27)) hide)
    )
    (pin "1" (uuid 77777777-7777-7777-7777-777777777777))
    (pin "2" (uuid 88888888-8888-8888-8888-888888888888))
  )

  (sheet_instances
    (path "/" (page "1"))
  )
)"##,
    );
    let report_path = path.with_extension("xml");

    let output = ki2_command()
        .args([
            "netlist",
            path.to_str().expect("path string"),
            "--format",
            "xml",
        ])
        .output()
        .expect("run ki2 netlist");

    assert!(
        output.status.success(),
        "netlist must succeed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let report = fs::read_to_string(&report_path).expect("read netlist");
    // CONNECTION_SUBGRAPH::GetNetName() returns "" for the implicit `generateBusAliasMembers()`
    // subgraphs created for the two group-bus members, so they consume codes 1 and 2 without
    // emitting a net.  The user label after them therefore keeps code 3.
    assert!(report.contains("<net code=\"3\" name=\"/zzz\""), "{report}");

    let _ = fs::remove_file(path);
    let _ = fs::remove_file(report_path);
}

#[test]
fn cli_netlist_uses_default_symbol_pin_net_name() {
    let path = temp_schematic(
        "cli_netlist_default_pin_driver",
        r#"(kicad_sch
  (version 20260306)
  (generator "ki2")
  (uuid "aaaaaaaa-bbbb-cccc-dddd-eeeeeeeeeeee")
  (paper "A4")
  (lib_symbols
    (symbol "Device:R"
      (property "Reference" "R" (id 0) (at 0 0 0) (effects (font (size 1 1))))
      (property "Value" "R" (id 1) (at 0 0 0) (effects (font (size 1 1))))
      (symbol "R_1_1"
        (pin passive line (at 0 0 180) (length 2.54)
          (name "~" (effects (font (size 1 1))))
          (number "1" (effects (font (size 1 1)))))
        (pin passive line (at 10 0 0) (length 2.54)
          (name "~" (effects (font (size 1 1))))
          (number "2" (effects (font (size 1 1))))))))
  (symbol
    (lib_id "Device:R")
    (at 0 0 0)
    (unit 1)
    (property "Reference" "R1" (at 0 0 0) (effects (font (size 1 1))))
    (instances (project "ki2" (path "/aaaaaaaa-bbbb-cccc-dddd-eeeeeeeeeeee" (reference "R1") (unit 1))))
    (property "Value" "10k" (at 0 0 0) (effects (font (size 1 1)))))
  (symbol
    (lib_id "Device:R")
    (at 20 0 180)
    (unit 1)
    (property "Reference" "R2" (at 20 0 0) (effects (font (size 1 1))))
    (instances (project "ki2" (path "/aaaaaaaa-bbbb-cccc-dddd-eeeeeeeeeeee" (reference "R2") (unit 1))))
    (property "Value" "10k" (at 20 0 0) (effects (font (size 1 1)))))
  (wire (pts (xy 10 0) (xy 20 0)))  (sheet_instances (path "/aaaaaaaa-bbbb-cccc-dddd-eeeeeeeeeeee" (page "1")))
)"#,
    );
    let report_path = path.with_extension("xml");

    let output = ki2_command()
        .args([
            "netlist",
            path.to_str().expect("path string"),
            "--format",
            "xml",
        ])
        .output()
        .expect("run ki2 netlist");

    assert!(output.status.success(), "netlist must succeed");
    let report = fs::read_to_string(&report_path).expect("read netlist");
    assert!(report.contains("name=\"Net-(R1-Pad2)\""), "{report}");
    assert!(report.contains("<node ref=\"R1\" pin=\"2\""), "{report}");
    assert!(report.contains("<node ref=\"R2\" pin=\"1\""), "{report}");

    let _ = fs::remove_file(path);
    let _ = fs::remove_file(report_path);
}

#[test]
fn cli_netlist_prefers_user_net_for_duplicate_pin_numbers() {
    let path = temp_schematic(
        "cli_netlist_duplicate_pin_preference",
        r#"(kicad_sch
  (version 20260306)
  (generator "ki2")
  (paper "A4")
  (lib_symbols
    (symbol "Device:DUP"
      (property "Reference" "U" (id 0) (at 0 0 0) (effects (font (size 1 1))))
      (property "Value" "DUP" (id 1) (at 0 0 0) (effects (font (size 1 1))))
      (symbol "DUP_1_1"
        (pin passive line (at 0 0 180) (length 2.54)
          (name "A" (effects (font (size 1 1))))
          (number "1" (effects (font (size 1 1)))))
        (pin passive line (at 0 10 180) (length 2.54)
          (name "B" (effects (font (size 1 1))))
          (number "1" (effects (font (size 1 1))))))))
  (symbol
    (lib_id "Device:DUP")
    (at 0 0 0)
    (property "Reference" "U1" (at 0 0 0) (effects (font (size 1 1))))
    (property "Value" "DUP" (at 0 0 0) (effects (font (size 1 1)))))
  (wire (pts (xy -10 0) (xy 0 0)))
  (global_label "USER_NET" (shape input) (at -10 0 0) (effects (font (size 1 1))))
  (wire (pts (xy -10 10) (xy 0 10))))"#,
    );
    let report_path = path.with_extension("xml");

    let output = ki2_command()
        .args([
            "netlist",
            path.to_str().expect("path string"),
            "--format",
            "xml",
        ])
        .output()
        .expect("run ki2 netlist");

    assert!(output.status.success(), "netlist must succeed");
    let report = fs::read_to_string(&report_path).expect("read netlist");
    assert!(
        report.contains("<net code=\"1\" name=\"USER_NET\""),
        "{report}"
    );
    assert!(
        report.contains("<node ref=\"U1\" pin=\"1\" pinfunction=\"A_1\""),
        "{report}"
    );
    assert!(!report.contains("Net-(U1-Pad1)"), "{report}");

    let _ = fs::remove_file(path);
    let _ = fs::remove_file(report_path);
}

#[test]
fn cli_netlist_expands_stacked_pin_notation() {
    let path = temp_schematic(
        "cli_netlist_stacked_pins",
        r#"(kicad_sch
  (version 20260306)
  (generator "ki2")
  (paper "A4")
  (lib_symbols
    (symbol "Device:STACK"
      (property "Reference" "U" (id 0) (at 0 0 0) (effects (font (size 1 1))))
      (property "Value" "STACK" (id 1) (at 0 0 0) (effects (font (size 1 1))))
      (symbol "STACK_1_1"
        (pin passive line (at 0 0 180) (length 2.54)
          (name "IO" (effects (font (size 1 1))))
          (number "[1,2]" (effects (font (size 1 1))))))))
  (symbol
    (lib_id "Device:STACK")
    (at 0 0 0)
    (property "Reference" "U1" (at 0 0 0) (effects (font (size 1 1))))
    (property "Value" "STACK" (at 0 0 0) (effects (font (size 1 1)))))
  (wire (pts (xy -10 0) (xy 0 0)))
  (global_label "STACKED" (shape input) (at -10 0 0) (effects (font (size 1 1)))))"#,
    );
    let report_path = path.with_extension("xml");

    let output = ki2_command()
        .args([
            "netlist",
            path.to_str().expect("path string"),
            "--format",
            "xml",
        ])
        .output()
        .expect("run ki2 netlist");

    assert!(output.status.success(), "netlist must succeed");
    let report = fs::read_to_string(&report_path).expect("read netlist");

    assert!(
        report.contains("<pin num=\"1\" name=\"IO\" type=\"passive\"/>"),
        "{report}"
    );
    assert!(
        report.contains("<pin num=\"2\" name=\"IO\" type=\"passive\"/>"),
        "{report}"
    );
    assert!(
        report.contains("<node ref=\"U1\" pin=\"1\" pinfunction=\"IO_1\""),
        "{report}"
    );
    assert!(
        report.contains("<node ref=\"U1\" pin=\"2\" pinfunction=\"IO_2\""),
        "{report}"
    );

    let _ = fs::remove_file(path);
    let _ = fs::remove_file(report_path);
}

#[test]
fn cli_netlist_marks_single_no_connect_nodes() {
    let path = temp_schematic(
        "cli_netlist_no_connect",
        r#"(kicad_sch
  (version 20260306)
  (generator "ki2")
  (uuid "aaaaaaaa-bbbb-cccc-dddd-eeeeeeeeeeee")
  (paper "A4")
  (lib_symbols
    (symbol "Device:IN"
      (property "Reference" "U" (id 0) (at 0 0 0) (effects (font (size 1 1))))
      (property "Value" "IN" (id 1) (at 0 0 0) (effects (font (size 1 1))))
      (symbol "IN_1_1"
        (pin input line (at 0 0 180) (length 2.54)
          (name "IN" (effects (font (size 1 1))))
          (number "1" (effects (font (size 1 1))))))))
  (symbol
    (lib_id "Device:IN")
    (at 0 0 0)
    (property "Reference" "U1" (at 0 0 0) (effects (font (size 1 1))))
    (instances (project "ki2" (path "/aaaaaaaa-bbbb-cccc-dddd-eeeeeeeeeeee" (reference "U1") (unit 1))))
    (property "Value" "IN" (at 0 0 0) (effects (font (size 1 1)))))
  (no_connect (at 0 0))  (sheet_instances (path "/aaaaaaaa-bbbb-cccc-dddd-eeeeeeeeeeee" (page "1")))
)"#,
    );
    let report_path = path.with_extension("xml");

    let output = ki2_command()
        .args([
            "netlist",
            path.to_str().expect("path string"),
            "--format",
            "xml",
        ])
        .output()
        .expect("run ki2 netlist");

    assert!(output.status.success(), "netlist must succeed");
    let report = fs::read_to_string(&report_path).expect("read netlist");
    assert!(report.contains("pintype=\"input+no_connect\""), "{report}");

    let _ = fs::remove_file(path);
    let _ = fs::remove_file(report_path);
}

#[test]
fn cli_netlist_keeps_interior_bus_pin_unconnected_without_junction() {
    // A pin at a bus segment interior point with a bus entry there (no
    // junction) stays unconnected upstream: bus_connection_ok blocks
    // entry-pin pairing when a bus is present at the point. The DSU
    // geometric assignment merges it into the bus component; the
    // cache-derived (Level D) adoption must win here.
    let path = temp_schematic(
        "cli_netlist_interior_bus_pin",
        r#"(kicad_sch
  (version 20260306)
  (generator "ki2")
  (uuid "aaaaaaaa-bbbb-cccc-dddd-eeeeeeeeeeee")
  (paper "A4")
  (lib_symbols
    (symbol "Device:R"
      (property "Reference" "R" (id 0) (at 0 0 0) (effects (font (size 1 1))))
      (property "Value" "R" (id 1) (at 0 0 0) (effects (font (size 1 1))))
      (symbol "R_1_1"
        (pin passive line (at 0 0 180) (length 2.54)
          (name "~" (effects (font (size 1 1))))
          (number "1" (effects (font (size 1 1)))))
        (pin passive line (at 10 0 0) (length 2.54)
          (name "~" (effects (font (size 1 1))))
          (number "2" (effects (font (size 1 1))))))))
  (symbol
    (lib_id "Device:R")
    (at 0 0 0)
    (unit 1)
    (uuid "11111111-2222-3333-4444-555555555501")
    (property "Reference" "R1" (at 0 0 0) (effects (font (size 1 1))))
    (property "Value" "10k" (at 0 0 0) (effects (font (size 1 1))))
    (instances (project "ki2" (path "/aaaaaaaa-bbbb-cccc-dddd-eeeeeeeeeeee" (reference "R1") (unit 1))))
  )
  (symbol
    (lib_id "Device:R")
    (at 0 20 0)
    (unit 1)
    (uuid "11111111-2222-3333-4444-555555555502")
    (property "Reference" "R2" (at 0 20 0) (effects (font (size 1 1))))
    (property "Value" "10k" (at 0 20 0) (effects (font (size 1 1))))
    (instances (project "ki2" (path "/aaaaaaaa-bbbb-cccc-dddd-eeeeeeeeeeee" (reference "R2") (unit 1))))
  )
  (bus (pts (xy 0 0) (xy 50 0)))
  (bus (pts (xy 0 20) (xy 50 20)))
  (bus_entry (at 10 0) (size 10 10))
  (label "BUSX" (at 25 0 0) (effects (font (size 1 1))))
  (label "BUSY" (at 25 20 0) (effects (font (size 1 1))))
  (sheet_instances (path "/aaaaaaaa-bbbb-cccc-dddd-eeeeeeeeeeee" (page "1")))
)
"#,
    );
    let report_path = path.with_extension("xml");

    let output = ki2_command()
        .args([
            "netlist",
            path.to_str().expect("path string"),
            "--format",
            "xml",
        ])
        .output()
        .expect("run ki2 netlist");

    assert!(output.status.success(), "netlist must succeed");
    let report = fs::read_to_string(&report_path).expect("read netlist");
    assert!(report.contains("name=\"/BUSX\"") && report.contains("<node ref=\"R1\" pin=\"1\""));
    // R1 pin 2 is its own unconnected net, not part of /BUSX.
    let busx_section = report
        .split("name=\"/BUSX\"")
        .nth(1)
        .and_then(|rest| rest.split("</net>").next())
        .expect("BUSX net");
    assert!(!busx_section.contains("<node ref=\"R1\" pin=\"2\""));

    let _ = fs::remove_file(path);
    let _ = fs::remove_file(report_path);
}
#[test]
fn cli_netlist_marks_stacked_no_connect_nodes() {
    let path = temp_schematic(
        "cli_netlist_stacked_no_connect",
        r#"(kicad_sch
  (version 20260306)
  (generator "ki2")
  (uuid "aaaaaaaa-bbbb-cccc-dddd-eeeeeeeeeeee")
  (paper "A4")
  (lib_symbols
    (symbol "Device:STACK"
      (property "Reference" "U" (id 0) (at 0 0 0) (effects (font (size 1 1))))
      (property "Value" "STACK" (id 1) (at 0 0 0) (effects (font (size 1 1))))
      (symbol "STACK_1_1"
        (pin input line (at 0 0 180) (length 2.54)
          (name "IN" (effects (font (size 1 1))))
          (number "[1,2]" (effects (font (size 1 1))))))))
  (symbol
    (lib_id "Device:STACK")
    (at 0 0 0)
    (property "Reference" "U1" (at 0 0 0) (effects (font (size 1 1))))
    (instances (project "ki2" (path "/aaaaaaaa-bbbb-cccc-dddd-eeeeeeeeeeee" (reference "U1") (unit 1))))
    (property "Value" "STACK" (at 0 0 0) (effects (font (size 1 1)))))
  (no_connect (at 0 0))  (sheet_instances (path "/aaaaaaaa-bbbb-cccc-dddd-eeeeeeeeeeee" (page "1")))
)"#,
    );
    let report_path = path.with_extension("xml");

    let output = ki2_command()
        .args([
            "netlist",
            path.to_str().expect("path string"),
            "--format",
            "xml",
        ])
        .output()
        .expect("run ki2 netlist");

    assert!(output.status.success(), "netlist must succeed");
    let report = fs::read_to_string(&report_path).expect("read netlist");
    assert!(
        report.contains(
            "<node ref=\"U1\" pin=\"1\" pinfunction=\"IN_1\" pintype=\"input+no_connect\"/>"
        ),
        "{report}"
    );
    assert!(
        report.contains(
            "<node ref=\"U1\" pin=\"2\" pinfunction=\"IN_2\" pintype=\"input+no_connect\"/>"
        ),
        "{report}"
    );

    let _ = fs::remove_file(path);
    let _ = fs::remove_file(report_path);
}

#[test]
fn cli_netlist_emits_pinfunction_for_tilde_named_pins() {
    let path = temp_schematic(
        "cli_netlist_unnamed_pinfunction",
        r#"(kicad_sch
  (version 20260306)
  (generator "ki2")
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
    (at 0 0 0)
    (property "Reference" "R1" (at 0 0 0) (effects (font (size 1 1))))
    (property "Value" "10k" (at 0 0 0) (effects (font (size 1 1)))))
  (wire (pts (xy 0 0) (xy -10 0)))
  (global_label "NET_A" (shape input) (at -10 0 0) (effects (font (size 1 1)))))"#,
    );
    let report_path = path.with_extension("xml");

    let output = ki2_command()
        .args([
            "netlist",
            path.to_str().expect("path string"),
            "--format",
            "xml",
        ])
        .output()
        .expect("run ki2 netlist");

    assert!(output.status.success(), "netlist must succeed");
    let report = fs::read_to_string(&report_path).expect("read netlist");
    assert!(
        report.contains("<node ref=\"R1\" pin=\"1\" pinfunction=\"~_1\" pintype=\"passive\"/>"),
        "{report}"
    );

    let _ = fs::remove_file(path);
    let _ = fs::remove_file(report_path);
}

#[test]
fn cli_netlist_sorts_components_and_nets_with_strnumcmp_ordering() {
    let path = temp_schematic(
        "cli_netlist_strnumcmp_ordering",
        r#"(kicad_sch
  (version 20260306)
  (generator "ki2")
  (paper "A4")
  (lib_symbols
    (symbol "Device:R"
      (property "Reference" "R" (id 0) (at 0 0 0) (effects (font (size 1 1))))
      (property "Value" "R" (id 1) (at 0 0 0) (effects (font (size 1 1))))
      (symbol "R_1_1"
        (pin passive line (at 0 0 180) (length 2.54)
          (name "~" (effects (font (size 1 1))))
          (number "1" (effects (font (size 1 1)))))
        (pin passive line (at 10 0 0) (length 2.54)
          (name "~" (effects (font (size 1 1))))
          (number "2" (effects (font (size 1 1))))))))
  (symbol
    (lib_id "Device:R")
    (at 0 0 0)
    (property "Reference" "R10" (at 0 0 0) (effects (font (size 1 1))))
    (property "Value" "10k" (at 0 0 0) (effects (font (size 1 1)))))
  (symbol
    (lib_id "Device:R")
    (at 30 0 0)
    (property "Reference" "R2" (at 30 0 0) (effects (font (size 1 1))))
    (property "Value" "10k" (at 30 0 0) (effects (font (size 1 1)))))
  (wire (pts (xy -10 0) (xy 0 0)))
  (global_label "NET10" (shape input) (at -10 0 0) (effects (font (size 1 1))))
  (wire (pts (xy 10 0) (xy 20 0)))
  (wire (pts (xy 20 0) (xy 30 0)))
  (wire (pts (xy 40 0) (xy 50 0)))
  (global_label "NET2" (shape input) (at 50 0 180) (effects (font (size 1 1)))))"#,
    );
    let report_path = path.with_extension("xml");

    let output = ki2_command()
        .args([
            "netlist",
            path.to_str().expect("path string"),
            "--format",
            "xml",
        ])
        .output()
        .expect("run ki2 netlist");

    assert!(output.status.success(), "netlist must succeed");
    let report = fs::read_to_string(&report_path).expect("read netlist");

    let r2_component = report
        .find("<comp ref=\"R2\">")
        .expect("R2 component in xml");
    let r10_component = report
        .find("<comp ref=\"R10\">")
        .expect("R10 component in xml");
    assert!(r2_component < r10_component, "{report}");

    let net2 = report
        .find("<net code=\"1\" name=\"NET2\"")
        .expect("NET2 in xml");
    let net10 = report
        .find("<net code=\"2\" name=\"NET10\"")
        .expect("NET10 in xml");
    assert!(net2 < net10, "{report}");

    let _ = fs::remove_file(path);
    let _ = fs::remove_file(report_path);
}

#[test]
fn cli_netlist_exports_component_metadata_properties() {
    let path = temp_schematic(
        "cli_netlist_component_metadata",
        r#"(kicad_sch
  (version 20260306)
  (generator "ki2")
  (paper "A4")
  (lib_symbols
    (symbol "Device:JUMPER"
      (duplicate_pin_numbers_are_jumpers yes)
      (jumper_pin_groups ("1" "2") ("3" "4"))
      (property "Reference" "JP" (id 0) (at 0 0 0) (effects (font (size 1 1))))
      (property "Value" "JUMPER" (id 1) (at 0 0 0) (effects (font (size 1 1))))
      (property "ki_keywords" "analog precision")
      (property "ki_fp_filters" "R_* 0603")
      (symbol "JUMPER_1_1"
        (pin passive line (at 0 0 180) (length 2.54)
          (name "A" (effects (font (size 1 1))))
          (number "1" (effects (font (size 1 1))))))))
  (symbol
    (lib_id "Device:JUMPER")
    (at 0 0 0)
    (in_bom no)
    (on_board no)
    (dnp yes)
    (property "MPN" "ABC123" (at 0 0 0) (effects (font (size 1 1))))
    (property "Reference" "JP1" (at 0 0 0) (effects (font (size 1 1))))
    (property "Value" "JUMPER" (at 0 0 0) (effects (font (size 1 1))))))"#,
    );
    let report_path = path.with_extension("xml");

    let output = ki2_command()
        .args([
            "netlist",
            path.to_str().expect("path string"),
            "--format",
            "xml",
        ])
        .output()
        .expect("run ki2 netlist");

    assert!(output.status.success(), "netlist must succeed");
    let report = fs::read_to_string(&report_path).expect("read netlist");
    assert!(
        report.contains("<property name=\"exclude_from_bom\"/>"),
        "{report}"
    );
    assert!(
        report.contains("<property name=\"exclude_from_board\"/>"),
        "{report}"
    );
    assert!(report.contains("<property name=\"dnp\"/>"), "{report}");
    assert!(
        report.contains("<property name=\"ki_keywords\" value=\"analog precision\"/>"),
        "{report}"
    );
    assert!(
        report.contains("<property name=\"ki_fp_filters\" value=\"R_* 0603\"/>"),
        "{report}"
    );
    assert!(
        report.contains("<property name=\"MPN\" value=\"ABC123\"/>"),
        "{report}"
    );
    let mpn = report
        .find("<property name=\"MPN\" value=\"ABC123\"/>")
        .expect("component user property");
    let exclude_from_bom = report
        .find("<property name=\"exclude_from_bom\"/>")
        .expect("exclude_from_bom property");
    let exclude_from_board = report
        .find("<property name=\"exclude_from_board\"/>")
        .expect("exclude_from_board property");
    let dnp = report
        .find("<property name=\"dnp\"/>")
        .expect("dnp property");
    let ki_keywords = report
        .find("<property name=\"ki_keywords\" value=\"analog precision\"/>")
        .expect("ki_keywords property");
    let ki_fp_filters = report
        .find("<property name=\"ki_fp_filters\" value=\"R_* 0603\"/>")
        .expect("ki_fp_filters property");
    let duplicate_pin_numbers = report
        .find("<duplicate_pin_numbers_are_jumpers>1</duplicate_pin_numbers_are_jumpers>")
        .expect("duplicate_pin_numbers_are_jumpers");
    let jumper_pin_groups = report
        .find("<jumper_pin_groups>")
        .expect("jumper_pin_groups");
    let fields = report.find("      <fields>\n").expect("component fields");
    let libsource = report.find("<libsource ").expect("libsource");
    let sheetpath = report.find("<sheetpath ").expect("sheetpath");
    let units = report.find("<units>").expect("units");
    assert!(fields < libsource, "{report}");
    assert!(mpn < exclude_from_bom, "{report}");
    assert!(exclude_from_bom < exclude_from_board, "{report}");
    assert!(exclude_from_board < dnp, "{report}");
    assert!(dnp < ki_keywords, "{report}");
    assert!(ki_keywords < ki_fp_filters, "{report}");
    assert!(ki_fp_filters < duplicate_pin_numbers, "{report}");
    assert!(duplicate_pin_numbers < jumper_pin_groups, "{report}");
    assert!(jumper_pin_groups < sheetpath, "{report}");
    assert!(sheetpath < units, "{report}");
    assert!(
        report.contains("<duplicate_pin_numbers_are_jumpers>1</duplicate_pin_numbers_are_jumpers>"),
        "{report}"
    );
    assert!(report.contains("<jumper_pin_groups>"), "{report}");
    assert!(report.contains("<group>"), "{report}");
    assert!(report.contains("<pin>1</pin>"), "{report}");
    assert!(report.contains("<pin>4</pin>"), "{report}");
    assert!(
        report.contains("<field name=\"MPN\">ABC123</field>"),
        "{report}"
    );

    let _ = fs::remove_file(path);
    let _ = fs::remove_file(report_path);
}

#[test]
fn cli_netlist_skips_blank_footprint_filters() {
    let path = temp_schematic(
        "cli_netlist_blank_fp_filters",
        r#"(kicad_sch
  (version 20260306)
  (generator "ki2")
  (paper "A4")
  (lib_symbols
    (symbol "Device:JUMPER"
      (property "Reference" "JP" (id 0) (at 0 0 0) (effects (font (size 1 1))))
      (property "Value" "JUMPER" (id 1) (at 0 0 0) (effects (font (size 1 1))))
      (symbol "JUMPER_1_1"
        (pin passive line (at 0 0 180) (length 2.54)
          (name "A" (effects (font (size 1 1))))
          (number "1" (effects (font (size 1 1))))))))
  (symbol
    (lib_id "Device:JUMPER")
    (at 0 0 0)
    (property "Reference" "JP1" (at 0 0 0) (effects (font (size 1 1))))
    (property "Value" "JUMPER" (at 0 0 0) (effects (font (size 1 1))))))"#,
    );
    let loaded = load_schematic_tree(&path).expect("load tree");
    let mut project = SchematicProject::from_load_result(loaded);
    project.schematics[0]
        .screen
        .lib_symbols
        .iter_mut()
        .find(|lib_symbol| lib_symbol.lib_id == "Device:JUMPER")
        .expect("linked lib symbol")
        .fp_filters = vec!["SOIC*".to_string(), String::new()];
    let placed_symbol = project.schematics[0]
        .screen
        .items
        .iter_mut()
        .find_map(|item| match item {
            SchItem::Symbol(symbol) => Some(symbol),
            _ => None,
        })
        .expect("placed symbol");
    placed_symbol
        .lib_symbol
        .as_mut()
        .expect("placed linked lib symbol")
        .fp_filters = vec!["SOIC*".to_string(), String::new()];

    let report = render_reduced_xml_netlist(&project);
    assert!(
        report.contains("<property name=\"ki_fp_filters\" value=\"SOIC*\"/>"),
        "{report}"
    );
    assert!(!report.contains("value=\"SOIC* \""), "{report}");
    assert!(!report.contains("<fp></fp>"), "{report}");

    let _ = fs::remove_file(path);
}

#[test]
fn cli_netlist_sorts_jumper_group_pins() {
    let path = temp_schematic(
        "cli_netlist_jumper_group_pin_order",
        r#"(kicad_sch
  (version 20260306)
  (generator "ki2")
  (paper "A4")
  (lib_symbols
    (symbol "Device:JUMPER"
      (duplicate_pin_numbers_are_jumpers yes)
      (jumper_pin_groups ("B" "A"))
      (property "Reference" "JP" (id 0) (at 0 0 0) (effects (font (size 1 1))))
      (property "Value" "JUMPER" (id 1) (at 0 0 0) (effects (font (size 1 1))))
      (symbol "JUMPER_1_1"
        (pin passive line (at 0 0 180) (length 2.54)
          (name "A" (effects (font (size 1 1))))
          (number "1" (effects (font (size 1 1)))))
        (pin passive line (at 10 0 0) (length 2.54)
          (name "B" (effects (font (size 1 1))))
          (number "2" (effects (font (size 1 1))))))))
  (symbol
    (lib_id "Device:JUMPER")
    (at 0 0 0)
    (property "Reference" "JP1" (at 0 0 0) (effects (font (size 1 1))))
    (property "Value" "JUMPER" (at 0 0 0) (effects (font (size 1 1))))))"#,
    );
    let report_path = path.with_extension("xml");

    let output = ki2_command()
        .args([
            "netlist",
            path.to_str().expect("path string"),
            "--format",
            "xml",
        ])
        .output()
        .expect("run ki2 netlist");

    assert!(output.status.success(), "netlist must succeed");
    let report = fs::read_to_string(&report_path).expect("read netlist");
    let pin_a = report.find("<pin>A</pin>").expect("group pin A");
    let pin_b = report.find("<pin>B</pin>").expect("group pin B");
    assert!(pin_a < pin_b, "{report}");

    let _ = fs::remove_file(path);
    let _ = fs::remove_file(report_path);
}

#[test]
fn cli_netlist_collapses_multi_unit_components() {
    let path = temp_schematic(
        "cli_netlist_multi_unit_component",
        r#"(kicad_sch
  (version 20260306)
  (generator "ki2")
  (paper "A4")
  (lib_symbols
    (symbol "Device:DUAL"
      (property "Reference" "U" (id 0) (at 0 0 0) (effects (font (size 1 1))))
      (property "Value" "DUAL" (id 1) (at 0 0 0) (effects (font (size 1 1))))
      (symbol "DUAL_1_1"
        (pin passive line (at 0 0 180) (length 2.54)
          (name "A" (effects (font (size 1 1))))
          (number "1" (effects (font (size 1 1))))))
      (symbol "DUAL_2_1"
        (pin passive line (at 0 0 180) (length 2.54)
          (name "B" (effects (font (size 1 1))))
          (number "2" (effects (font (size 1 1))))))))
  (symbol
    (lib_id "Device:DUAL")
    (uuid "73000000-0000-0000-0000-000000000010")
    (unit 1)
    (at 0 0 0)
    (property "Reference" "U1" (at 0 0 0) (effects (font (size 1 1))))
    (property "Value" "DUAL" (at 0 0 0) (effects (font (size 1 1)))))
  (symbol
    (lib_id "Device:DUAL")
    (uuid "73000000-0000-0000-0000-000000000001")
    (unit 2)
    (at 10 0 0)
    (property "Reference" "U1" (at 10 0 0) (effects (font (size 1 1))))
    (property "Value" "DUAL" (at 10 0 0) (effects (font (size 1 1))))))"#,
    );
    let report_path = path.with_extension("xml");

    let output = ki2_command()
        .args([
            "netlist",
            path.to_str().expect("path string"),
            "--format",
            "xml",
        ])
        .output()
        .expect("run ki2 netlist");

    assert!(output.status.success(), "netlist must succeed");
    let report = fs::read_to_string(&report_path).expect("read netlist");
    assert_eq!(report.matches("<comp ref=\"U1\">").count(), 1, "{report}");
    assert!(
        report.contains(
            "<tstamps>73000000-0000-0000-0000-000000000010 73000000-0000-0000-0000-000000000001</tstamps>"
        ),
        "{report}"
    );
    // LIB_SYMBOL::GetUnitPinInfo names units with GetUnitDisplayName(), not sub-symbol names.
    assert!(report.contains("<unit name=\"A\">"), "{report}");
    assert!(report.contains("<unit name=\"B\">"), "{report}");
    assert!(report.contains("<pin num=\"1\"/>"), "{report}");
    assert!(report.contains("<pin num=\"2\"/>"), "{report}");

    let _ = fs::remove_file(path);
    let _ = fs::remove_file(report_path);
}

#[test]
fn cli_netlist_exports_component_variant_diffs() {
    let dir = env::temp_dir().join(format!(
        "ki2_netlist_component_variants_{}",
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("clock")
            .as_nanos()
    ));
    fs::create_dir_all(&dir).expect("mkdir");
    let schematic_path = dir.join("root.kicad_sch");
    let project_path = dir.join("root.kicad_pro");
    let report_path = schematic_path.with_extension("xml");

    fs::write(
        &project_path,
        r#"{
  "meta": { "filename": "root.kicad_pro", "version": 1 },
  "schematic": {
    "variants": [
      { "name": "ALT", "description": "Alt build" }
    ]
  }
}"#,
    )
    .expect("write project");

    fs::write(
        &schematic_path,
        r#"(kicad_sch
  (version 20260306)
  (generator "ki2")
  (uuid "73000000-0000-0000-0000-000000000001")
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
    (uuid "73000000-0000-0000-0000-000000000010")
    (at 0 0 0)
    (property "Reference" "R1" (at 0 0 0) (effects (font (size 1 1))))
    (property "Value" "10k" (at 0 0 0) (effects (font (size 1 1))))
    (instances
      (project "root"
        (path ""
          (reference "R1")
          (variant
            (name "ALT")
            (dnp yes)
            (exclude_from_sim yes)
            (in_bom no)
            (in_pos_files no)
            (field (name "Value") (value "22k"))
            (field (name "Tolerance") (value "1%"))))))))"#,
    )
    .expect("write schematic");

    let output = ki2_command()
        .args([
            "netlist",
            schematic_path.to_str().expect("path string"),
            "--format",
            "xml",
        ])
        .output()
        .expect("run ki2 netlist");

    assert!(
        output.status.success(),
        "netlist must succeed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let report = fs::read_to_string(&report_path).expect("read netlist");
    assert!(report.contains("<variants>"), "{report}");
    assert!(report.contains("<variant name=\"ALT\">"), "{report}");
    assert!(
        report.contains("<property name=\"dnp\" value=\"1\"/>"),
        "{report}"
    );
    assert!(
        report.contains("<property name=\"exclude_from_bom\" value=\"1\"/>"),
        "{report}"
    );
    assert!(
        report.contains("<property name=\"exclude_from_sim\" value=\"1\"/>"),
        "{report}"
    );
    assert!(
        report.contains("<property name=\"exclude_from_pos_files\" value=\"1\"/>"),
        "{report}"
    );
    assert!(
        report.contains("<field name=\"Tolerance\">1%</field>"),
        "{report}"
    );
    assert!(
        report.contains("<field name=\"Value\">22k</field>"),
        "{report}"
    );

    let _ = fs::remove_file(schematic_path);
    let _ = fs::remove_file(project_path);
    let _ = fs::remove_file(report_path);
    let _ = fs::remove_dir_all(dir);
}

#[test]
fn cli_netlist_preserves_library_unit_order_on_components() {
    let path = temp_schematic(
        "cli_netlist_component_unit_order",
        r#"(kicad_sch
  (version 20260306)
  (generator "ki2")
  (paper "A4")
  (lib_symbols
    (symbol "Device:DUAL"
      (property "Reference" "U" (id 0) (at 0 0 0) (effects (font (size 1 1))))
      (property "Value" "DUAL" (id 1) (at 0 0 0) (effects (font (size 1 1))))
      (symbol "DUAL_1_1"
        (unit_name "Zeta")
        (pin passive line (at 0 0 180) (length 2.54)
          (name "A" (effects (font (size 1 1))))
          (number "1" (effects (font (size 1 1))))))
      (symbol "DUAL_2_1"
        (unit_name "Alpha")
        (pin passive line (at 0 0 180) (length 2.54)
          (name "B" (effects (font (size 1 1))))
          (number "2" (effects (font (size 1 1))))))))
  (symbol
    (lib_id "Device:DUAL")
    (uuid "73000000-0000-0000-0000-000000000010")
    (unit 1)
    (at 0 0 0)
    (property "Reference" "U1" (at 0 0 0) (effects (font (size 1 1))))
    (property "Value" "DUAL" (at 0 0 0) (effects (font (size 1 1)))))
  (symbol
    (lib_id "Device:DUAL")
    (uuid "73000000-0000-0000-0000-000000000001")
    (unit 2)
    (at 10 0 0)
    (property "Reference" "U1" (at 10 0 0) (effects (font (size 1 1))))
    (property "Value" "DUAL" (at 10 0 0) (effects (font (size 1 1))))))"#,
    );
    let report_path = path.with_extension("xml");

    let output = ki2_command()
        .args([
            "netlist",
            path.to_str().expect("path string"),
            "--format",
            "xml",
        ])
        .output()
        .expect("run ki2 netlist");

    assert!(output.status.success(), "netlist must succeed");
    let report = fs::read_to_string(&report_path).expect("read netlist");
    let zeta = report.find("<unit name=\"Zeta\">").expect("zeta unit");
    let alpha = report.find("<unit name=\"Alpha\">").expect("alpha unit");
    assert!(zeta < alpha, "{report}");

    let _ = fs::remove_file(path);
    let _ = fs::remove_file(report_path);
}

#[test]
fn cli_netlist_rejects_unknown_formats() {
    let path = temp_schematic(
        "cli_netlist_bad_format",
        r#"(kicad_sch
  (version 20260306)
  (generator "ki2")
  (paper "A4"))"#,
    );

    let output = ki2_command()
        .args([
            "netlist",
            path.to_str().expect("path string"),
            "--format",
            "bogus",
        ])
        .output()
        .expect("run ki2 netlist");

    assert!(
        !output.status.success(),
        "netlist must reject unsupported formats"
    );
    // upstream: SCH_EXPORT_NETLIST_COMMAND prints "Invalid format" and
    //   returns CLI::EXIT_CODES::ERR_ARGS (1)
    assert_eq!(output.status.code(), Some(1));
    let stderr = String::from_utf8(output.stderr).expect("utf8 stderr");
    assert!(stderr.contains("Invalid format"), "{stderr}");

    let _ = fs::remove_file(path);
}

#[test]
fn cli_netlist_supports_reduced_kicad_format() {
    let dir = env::temp_dir().join(format!(
        "ki2_netlist_kicad_format_{}",
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("clock")
            .as_nanos()
    ));
    fs::create_dir_all(&dir).expect("mkdir");
    let schematic_path = dir.join("root.kicad_sch");
    let project_path = dir.join("root.kicad_pro");
    let report_path = schematic_path.with_extension("net");

    fs::write(
        &project_path,
        r#"{
  "meta": { "filename": "root.kicad_pro", "version": 1 },
  "schematic": {
    "variants": [
      { "name": "ALT", "description": "Alt build" }
    ]
  }
}"#,
    )
    .expect("write project");

    fs::write(
        &schematic_path,
        r#"(kicad_sch
  (version 20260306)
  (generator "ki2")
  (uuid "73000000-0000-0000-0000-000000000001")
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
    (uuid "73000000-0000-0000-0000-000000000010")
    (at 0 0 0)
    (property "Reference" "R1" (at 0 0 0) (effects (font (size 1 1))))
    (property "Value" "10k" (at 0 0 0) (effects (font (size 1 1)))))
  (group "DesignBlock" (uuid "74000000-0000-0000-0000-000000000020")
    (members "73000000-0000-0000-0000-000000000010")))"#,
    )
    .expect("write schematic");

    let output = ki2_command()
        .args([
            "netlist",
            schematic_path.to_str().expect("path string"),
            "--format",
            "kicad",
        ])
        .output()
        .expect("run ki2 netlist");

    assert!(
        output.status.success(),
        "netlist must succeed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let report = fs::read_to_string(&report_path).expect("read netlist");
    let components = report.find("(components").expect("components");
    let groups = report.find("(groups").expect("groups");
    let variants = report.find("(variants").expect("variants");
    let libparts = report.find("(libparts").expect("libparts");
    let libraries = report.find("(libraries").expect("libraries");
    assert!(
        components < groups && groups < variants && variants < libparts && libparts < libraries,
        "{report}"
    );
    assert!(
        report.contains(
            "\t\t(group\n\t\t\t(name \"DesignBlock\")\n\t\t\t(uuid \"74000000-0000-0000-0000-000000000020\")\n\t\t\t(lib_id \"\")\n"
        ),
        "{report}"
    );
    assert!(
        report.contains(
            "\t\t\t\t(member\n\t\t\t\t\t(uuid \"73000000-0000-0000-0000-000000000010\")\n\t\t\t\t)\n"
        ),
        "{report}"
    );
    assert!(
        report.contains(
            "\t\t(variant\n\t\t\t(name \"ALT\")\n\t\t\t(description \"Alt build\")\n\t\t)\n"
        ),
        "{report}"
    );

    let _ = fs::remove_file(schematic_path);
    let _ = fs::remove_file(project_path);
    let _ = fs::remove_file(report_path);
    let _ = fs::remove_dir_all(dir);
}

#[test]
fn cli_netlist_exports_component_classes() {
    let path = temp_schematic(
        "cli_netlist_component_classes",
        r#"(kicad_sch
  (version 20260306)
  (generator "ki2")
  (uuid "73000000-0000-0000-0000-000000000001")
  (paper "A4")
  (lib_symbols
    (symbol "Device:U"
      (property "Reference" "U" (id 0) (at 0 0 0) (effects (font (size 1 1))))
      (property "Value" "U" (id 1) (at 0 0 0) (effects (font (size 1 1))))
      (symbol "U_1_1"
        (pin passive line (at 0 0 180) (length 2.54)
          (name "~" (effects (font (size 1 1))))
          (number "1" (effects (font (size 1 1))))))))
  (symbol
    (lib_id "Device:U")
    (uuid "73000000-0000-0000-0000-000000000010")
    (at 2 2 0)
    (property "Reference" "U1" (at 2 2 0) (effects (font (size 1 1))))
    (property "Value" "IC" (at 2 2 0) (effects (font (size 1 1))))
    (property "Component Class" "SymbolClass" (at 2 2 0) (effects (font (size 1 1)))))
  (rule_area
    (polyline
      (pts (xy 0 0) (xy 5 0) (xy 5 5) (xy 0 5))
      (stroke (width 0.2))
      (fill (type background))
      (uuid "74000000-0000-0000-0000-000000000020")))
  (directive_label "D" (shape dot) (at 1 0 0)
    (property "Component Class" "RuleAreaClass" (at 1 0 0) (effects (font (size 1 1))))
    (effects (font (size 1 1)))))"#,
    );

    let report_path = path.with_extension("xml");
    let output = ki2_command()
        .args([
            "netlist",
            path.to_str().expect("path string"),
            "--format",
            "xml",
        ])
        .output()
        .expect("run ki2 netlist");

    assert!(
        output.status.success(),
        "netlist must succeed: {}",
        String::from_utf8_lossy(&output.stderr)
    );

    let report = fs::read_to_string(&report_path).expect("read netlist");
    let start = report
        .find("<component_classes>")
        .expect("component classes start");
    let end = report
        .find("</component_classes>")
        .expect("component classes end");
    let classes = &report[start..end];
    let sheetpath = report.find("<sheetpath ").expect("sheetpath");
    let tstamps = report.find("<tstamps>").expect("tstamps");
    let units = report.find("<units>").expect("units");

    assert!(classes.contains("<class>RuleAreaClass</class>"), "{report}");
    assert!(classes.contains("<class>SymbolClass</class>"), "{report}");
    assert!(
        classes.find("RuleAreaClass") < classes.find("SymbolClass"),
        "{report}"
    );
    // makeSymbols() order: sheetpath, component_classes, tstamps, units.
    assert!(sheetpath < start, "{report}");
    assert!(end < tstamps, "{report}");
    assert!(tstamps < units, "{report}");

    let _ = fs::remove_file(path);
    let _ = fs::remove_file(report_path);
}

#[test]
fn cli_netlist_ignores_symbol_child_netclass_field() {
    // upstream: CONNECTION_GRAPH::updateSymbolConnectivity() emplaces only
    //   SCH_PIN children into m_items, never the SCH_SYMBOL itself, so the
    //   Recalculate sweep's GetNetclassesForDriver() never reads a symbol's
    //   own Netclass field. Verified against kicad-cli 10.0.0: the SIG net
    //   exports class="Default" despite the symbol field.
    let path = temp_schematic(
        "cli_netlist_symbol_netclass",
        r#"(kicad_sch
  (version 20260306)
  (generator "ki2")
  (uuid "73000000-0000-0000-0000-000000000101")
  (paper "A4")
  (lib_symbols
    (symbol "Device:U"
      (property "Reference" "U" (id 0) (at 0 0 0) (effects (font (size 1 1))))
      (property "Value" "U" (id 1) (at 0 0 0) (effects (font (size 1 1))))
      (symbol "U_1_1"
        (pin passive line (at 0 0 180) (length 2.54)
          (name "~" (effects (font (size 1 1))))
          (number "1" (effects (font (size 1 1))))))))
  (symbol
    (lib_id "Device:U")
    (uuid "73000000-0000-0000-0000-000000000110")
    (at 2 2 0)
    (property "Reference" "U1" (at 2 2 0) (effects (font (size 1 1))))
    (property "Value" "IC" (at 2 2 0) (effects (font (size 1 1))))
    (property "Netclass" "SymbolClass" (at 2 2 0) (effects (font (size 1 1)))))
  (wire (pts (xy 2 2) (xy 5 2)))
  (global_label "SIG" (shape input) (at 5 2 0) (effects (font (size 1 1)))))"#,
    );

    let report_path = path.with_extension("xml");
    let output = ki2_command()
        .args([
            "netlist",
            path.to_str().expect("path string"),
            "--format",
            "xml",
        ])
        .output()
        .expect("run ki2 netlist");

    assert!(
        output.status.success(),
        "netlist must succeed: {}",
        String::from_utf8_lossy(&output.stderr)
    );

    let report = fs::read_to_string(&report_path).expect("read netlist");
    assert!(
        report.contains("name=\"SIG\" class=\"Default\""),
        "symbol child Netclass field must not reach the exported net class:\n{report}"
    );

    let _ = fs::remove_file(path);
    let _ = fs::remove_file(report_path);
}

#[test]
fn cli_kicad_netlist_filters_excluded_board_symbols() {
    let dir = env::temp_dir().join(format!(
        "ki2_netlist_kicad_board_filter_{}",
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("clock")
            .as_nanos()
    ));
    fs::create_dir_all(&dir).expect("mkdir");
    let schematic_path = dir.join("root.kicad_sch");
    let xml_path = schematic_path.with_extension("xml");
    let kicad_path = schematic_path.with_extension("net");

    fs::write(
        &schematic_path,
        r#"(kicad_sch
  (version 20260306)
  (generator "ki2")
  (uuid "73000000-0000-0000-0000-000000000001")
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
    (uuid "73000000-0000-0000-0000-000000000010")
    (at 0 0 0)
    (property "Reference" "R1" (at 0 0 0) (effects (font (size 1 1))))
    (instances (project "ki2" (path "/73000000-0000-0000-0000-000000000001" (reference "R1") (unit 1))))
    (property "Value" "10k" (at 0 0 0) (effects (font (size 1 1)))))
  (symbol
    (lib_id "Device:R")
    (uuid "73000000-0000-0000-0000-000000000011")
    (at 5 0 0)
    (on_board no)
    (property "Reference" "R2" (at 5 0 0) (effects (font (size 1 1))))
    (instances (project "ki2" (path "/73000000-0000-0000-0000-000000000001" (reference "R2") (unit 1))))
    (property "Value" "22k" (at 5 0 0) (effects (font (size 1 1)))))
  (wire (pts (xy 0 0) (xy 5 0)) (stroke (width 0.2)) (uuid "73000000-0000-0000-0000-000000000020"))  (sheet_instances (path "/73000000-0000-0000-0000-000000000001" (page "1")))
)"#,
    )
    .expect("write schematic");

    let xml_output = ki2_command()
        .args([
            "netlist",
            schematic_path.to_str().expect("path string"),
            "--format",
            "xml",
        ])
        .output()
        .expect("run ki2 xml netlist");
    assert!(
        xml_output.status.success(),
        "xml netlist must succeed: {}",
        String::from_utf8_lossy(&xml_output.stderr)
    );

    let kicad_output = ki2_command()
        .args([
            "netlist",
            schematic_path.to_str().expect("path string"),
            "--format",
            "kicad",
        ])
        .output()
        .expect("run ki2 kicad netlist");
    assert!(
        kicad_output.status.success(),
        "kicad netlist must succeed: {}",
        String::from_utf8_lossy(&kicad_output.stderr)
    );

    let xml_report = fs::read_to_string(&xml_path).expect("read xml report");
    let kicad_report = fs::read_to_string(&kicad_path).expect("read kicad report");

    assert!(xml_report.contains("<comp ref=\"R2\">"), "{xml_report}");
    assert!(
        xml_report.contains("<node ref=\"R2\" pin=\"1\""),
        "{xml_report}"
    );
    assert!(
        !kicad_report.contains("<comp ref=\"R2\">"),
        "{kicad_report}"
    );
    assert!(
        !kicad_report.contains("<node ref=\"R2\" pin=\"1\""),
        "{kicad_report}"
    );

    let _ = fs::remove_file(schematic_path);
    let _ = fs::remove_file(xml_path);
    let _ = fs::remove_file(kicad_path);
    let _ = fs::remove_dir_all(dir);
}

#[test]
fn cli_netlist_uses_human_readable_component_sheet_paths() {
    let dir = env::temp_dir().join(format!(
        "ki2_netlist_sheetpath_names_{}",
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("clock")
            .as_nanos()
    ));
    fs::create_dir_all(&dir).expect("mkdir");
    let root_path = dir.join("root.kicad_sch");
    let child_path = dir.join("child.kicad_sch");
    let report_path = root_path.with_extension("xml");

    fs::write(
        &root_path,
        r#"(kicad_sch
  (version 20260306)
  (generator "ki2")
  (uuid "73000000-0000-0000-0000-000000000001")
  (paper "A4")
  (sheet
    (at 0 0)
    (size 20 20)
    (uuid "73000000-0000-0000-0000-000000000010")
    (property "Sheetname" "Child" (at 0 0 0) (effects (font (size 1 1))))
    (property "Sheetfile" "child.kicad_sch" (at 0 1 0) (effects (font (size 1 1))))))"#,
    )
    .expect("write root schematic");

    fs::write(
        &child_path,
        r#"(kicad_sch
  (version 20260306)
  (generator "ki2")
  (uuid "73100000-0000-0000-0000-000000000001")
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
    (uuid "73100000-0000-0000-0000-000000000010")
    (at 0 0 0)
    (property "Reference" "R1" (at 0 0 0) (effects (font (size 1 1))))
    (property "Value" "10k" (at 0 0 0) (effects (font (size 1 1))))))"#,
    )
    .expect("write child schematic");

    let output = ki2_command()
        .args([
            "netlist",
            root_path.to_str().expect("path string"),
            "--format",
            "xml",
        ])
        .output()
        .expect("run ki2 netlist");

    assert!(
        output.status.success(),
        "netlist must succeed: {}",
        String::from_utf8_lossy(&output.stderr)
    );

    let report = fs::read_to_string(&report_path).expect("read netlist");
    assert!(
        // PathHumanReadable() keeps the trailing separator; PathAsString() skips the root UUID.
        report.contains(
            "<sheetpath names=\"/Child/\" tstamps=\"/73000000-0000-0000-0000-000000000010/\"/>"
        ),
        "{report}"
    );

    let _ = fs::remove_file(root_path);
    let _ = fs::remove_file(child_path);
    let _ = fs::remove_file(report_path);
    let _ = fs::remove_dir_all(dir);
}

#[test]
fn cli_netlist_exports_parent_sheet_properties_on_components() {
    let dir = env::temp_dir().join(format!(
        "ki2_netlist_sheet_properties_{}",
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("clock")
            .as_nanos()
    ));
    fs::create_dir_all(&dir).expect("mkdir");
    let root_path = dir.join("root.kicad_sch");
    let child_path = dir.join("child.kicad_sch");
    let report_path = root_path.with_extension("xml");

    fs::write(
        &root_path,
        r#"(kicad_sch
  (version 20260306)
  (generator "ki2")
  (uuid "73000000-0000-0000-0000-000000000001")
  (paper "A4")
  (sheet
    (at 0 0)
    (size 20 20)
    (uuid "73000000-0000-0000-0000-000000000010")
    (property "Sheetname" "Child" (at 0 0 0) (effects (font (size 1 1))))
    (property "Sheetfile" "child.kicad_sch" (at 0 1 0) (effects (font (size 1 1))))
    (property "Assembly" "MainBoard" (at 0 2 0) (effects (font (size 1 1))))))"#,
    )
    .expect("write root schematic");

    fs::write(
        &child_path,
        r#"(kicad_sch
  (version 20260306)
  (generator "ki2")
  (uuid "73100000-0000-0000-0000-000000000001")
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
    (uuid "73100000-0000-0000-0000-000000000010")
    (at 0 0 0)
    (property "Reference" "R1" (at 0 0 0) (effects (font (size 1 1))))
    (property "Value" "10k" (at 0 0 0) (effects (font (size 1 1))))))"#,
    )
    .expect("write child schematic");

    let output = ki2_command()
        .args([
            "netlist",
            root_path.to_str().expect("path string"),
            "--format",
            "xml",
        ])
        .output()
        .expect("run ki2 netlist");

    assert!(
        output.status.success(),
        "netlist must succeed: {}",
        String::from_utf8_lossy(&output.stderr)
    );

    let report = fs::read_to_string(&report_path).expect("read netlist");
    assert!(
        report.contains("<property name=\"Assembly\" value=\"MainBoard\"/>"),
        "{report}"
    );
    assert!(
        report.contains("<property name=\"Sheetname\" value=\"Child\"/>"),
        "{report}"
    );
    assert!(
        report.contains("<property name=\"Sheetfile\" value=\"child.kicad_sch\"/>"),
        "{report}"
    );

    let _ = fs::remove_file(root_path);
    let _ = fs::remove_file(child_path);
    let _ = fs::remove_file(report_path);
    let _ = fs::remove_dir_all(dir);
}

#[test]
fn cli_netlist_merges_multi_unit_fields_by_unit_order() {
    let path = temp_schematic(
        "cli_netlist_multi_unit_field_merge",
        r#"(kicad_sch
  (version 20260306)
  (generator "ki2")
  (uuid "73000000-0000-0000-0000-000000000001")
  (paper "A4")
  (lib_symbols
    (symbol "Device:DUAL"
      (property "Reference" "U" (id 0) (at 0 0 0) (effects (font (size 1 1))))
      (property "Value" "DUAL" (id 1) (at 0 0 0) (effects (font (size 1 1))))
      (symbol "DUAL_1_1"
        (pin passive line (at 0 0 180) (length 2.54)
          (name "~" (effects (font (size 1 1))))
          (number "1" (effects (font (size 1 1))))))
      (symbol "DUAL_2_1"
        (pin passive line (at 0 0 180) (length 2.54)
          (name "~" (effects (font (size 1 1))))
          (number "2" (effects (font (size 1 1))))))))
  (symbol
    (lib_id "Device:DUAL")
    (unit 2)
    (uuid "73000000-0000-0000-0000-000000000020")
    (at 5 0 0)
    (property "Reference" "U1" (at 5 0 0) (effects (font (size 1 1))))
    (property "Value" "" (at 5 0 0) (effects (font (size 1 1))))
    (property "Datasheet" "unit2.pdf" (at 5 0 0) (effects (font (size 1 1))))
    (property "Manufacturer" "OtherCorp" (at 5 0 0) (effects (font (size 1 1)))))
  (symbol
    (lib_id "Device:DUAL")
    (unit 1)
    (uuid "73000000-0000-0000-0000-000000000010")
    (at 0 0 0)
    (property "Reference" "U1" (at 0 0 0) (effects (font (size 1 1))))
    (property "Value" "PrimaryValue" (at 0 0 0) (effects (font (size 1 1))))
    (property "Manufacturer" "Acme" (at 0 0 0) (effects (font (size 1 1))))))"#,
    );

    let report_path = path.with_extension("xml");
    let output = ki2_command()
        .args([
            "netlist",
            path.to_str().expect("path string"),
            "--format",
            "xml",
        ])
        .output()
        .expect("run ki2 netlist");

    assert!(
        output.status.success(),
        "netlist must succeed: {}",
        String::from_utf8_lossy(&output.stderr)
    );

    let report = fs::read_to_string(&report_path).expect("read netlist");
    assert!(report.contains("<comp ref=\"U1\">"), "{report}");
    assert!(report.contains("<value>PrimaryValue</value>"), "{report}");
    assert!(
        report.contains("<datasheet>unit2.pdf</datasheet>"),
        "{report}"
    );
    assert!(
        report.contains("<field name=\"Manufacturer\">Acme</field>"),
        "{report}"
    );
    assert!(!report.contains("OtherCorp"), "{report}");

    let _ = fs::remove_file(path);
    let _ = fs::remove_file(report_path);
}

#[test]
fn cli_netlist_keeps_lowest_unit_empty_user_field() {
    let path = temp_schematic(
        "cli_netlist_multi_unit_empty_field",
        r#"(kicad_sch
  (version 20260306)
  (generator "ki2")
  (paper "A4")
  (lib_symbols
    (symbol "Device:DUAL"
      (property "Reference" "U" (id 0) (at 0 0 0) (effects (font (size 1 1))))
      (property "Value" "DUAL" (id 1) (at 0 0 0) (effects (font (size 1 1))))
      (symbol "DUAL_1_1"
        (pin passive line (at 0 0 180) (length 2.54)
          (name "A" (effects (font (size 1 1))))
          (number "1" (effects (font (size 1 1))))))
      (symbol "DUAL_2_1"
        (pin passive line (at 0 0 180) (length 2.54)
          (name "B" (effects (font (size 1 1))))
          (number "2" (effects (font (size 1 1))))))))
  (symbol
    (lib_id "Device:DUAL")
    (unit 1)
    (at 0 0 0)
    (property "Reference" "U1" (at 0 0 0) (effects (font (size 1 1))))
    (property "Value" "DUAL" (at 0 0 0) (effects (font (size 1 1))))
    (property "MPN" "" (at 0 0 0) (effects (font (size 1 1)))))
  (symbol
    (lib_id "Device:DUAL")
    (unit 2)
    (at 10 0 0)
    (property "Reference" "U1" (at 10 0 0) (effects (font (size 1 1))))
    (property "Value" "DUAL" (at 10 0 0) (effects (font (size 1 1))))
    (property "MPN" "SHOULD_NOT_WIN" (at 10 0 0) (effects (font (size 1 1))))))"#,
    );
    let report_path = path.with_extension("xml");

    let output = ki2_command()
        .args([
            "netlist",
            path.to_str().expect("path string"),
            "--format",
            "xml",
        ])
        .output()
        .expect("run ki2 netlist");

    assert!(output.status.success(), "netlist must succeed");
    let report = fs::read_to_string(&report_path).expect("read netlist");
    assert!(report.contains("<field name=\"MPN\"/>"), "{report}");
    assert!(!report.contains("SHOULD_NOT_WIN"), "{report}");

    let _ = fs::remove_file(path);
    let _ = fs::remove_file(report_path);
}

#[test]
fn cli_netlist_prefers_non_pad_default_driver_names() {
    let path = temp_schematic(
        "cli_netlist_prefers_non_pad_driver",
        r#"(kicad_sch
  (version 20260306)
  (generator "ki2")
  (uuid "aaaaaaaa-bbbb-cccc-dddd-eeeeeeeeeeee")
  (paper "A4")
  (lib_symbols
    (symbol "Device:A"
      (property "Reference" "A" (id 0) (at 0 0 0) (effects (font (size 1 1))))
      (property "Value" "A" (id 1) (at 0 0 0) (effects (font (size 1 1))))
      (symbol "A_1_1"
        (pin passive line (at 0 0 180) (length 2.54)
          (name "~" (effects (font (size 1 1))))
          (number "1" (effects (font (size 1 1)))))))
    (symbol "Device:Z"
      (property "Reference" "Z" (id 0) (at 0 0 0) (effects (font (size 1 1))))
      (property "Value" "Z" (id 1) (at 0 0 0) (effects (font (size 1 1))))
      (symbol "Z_1_1"
        (pin passive line (at 0 0 180) (length 2.54)
          (name "OUT" (effects (font (size 1 1))))
          (number "1" (effects (font (size 1 1))))))))
  (symbol
    (lib_id "Device:A")
    (uuid "73000000-0000-0000-0000-000000000010")
    (at 0 0 0)
    (property "Reference" "A1" (at 0 0 0) (effects (font (size 1 1))))
    (instances (project "ki2" (path "/aaaaaaaa-bbbb-cccc-dddd-eeeeeeeeeeee" (reference "A1") (unit 1))))
    (property "Value" "A" (at 0 0 0) (effects (font (size 1 1)))))
  (symbol
    (lib_id "Device:Z")
    (uuid "73000000-0000-0000-0000-000000000011")
    (at 10 0 0)
    (property "Reference" "Z1" (at 10 0 0) (effects (font (size 1 1))))
    (instances (project "ki2" (path "/aaaaaaaa-bbbb-cccc-dddd-eeeeeeeeeeee" (reference "Z1") (unit 1))))
    (property "Value" "Z" (at 10 0 0) (effects (font (size 1 1)))))
  (wire (pts (xy 0 0) (xy 10 0)) (stroke (width 0.2)) (uuid "73000000-0000-0000-0000-000000000020"))  (sheet_instances (path "/aaaaaaaa-bbbb-cccc-dddd-eeeeeeeeeeee" (page "1")))
)"#,
    );

    let report_path = path.with_extension("xml");
    let output = ki2_command()
        .args([
            "netlist",
            path.to_str().expect("path string"),
            "--format",
            "xml",
        ])
        .output()
        .expect("run ki2 netlist");

    assert!(
        output.status.success(),
        "netlist must succeed: {}",
        String::from_utf8_lossy(&output.stderr)
    );

    let report = fs::read_to_string(&report_path).expect("read netlist");
    assert!(report.contains("name=\"Net-(Z1-OUT)\""), "{report}");
    assert!(!report.contains("name=\"Net-(A1-Pad1)\""), "{report}");

    let _ = fs::remove_file(path);
    let _ = fs::remove_file(report_path);
}

#[test]
fn cli_netlist_groups_same_named_subgraphs_under_one_net() {
    let path = temp_schematic(
        "cli_netlist_same_named_subgraphs",
        r#"(kicad_sch
  (version 20260306)
  (generator "ki2")
  (paper "A4")
  (lib_symbols
    (symbol "Device:IN"
      (property "Reference" "U" (id 0) (at 0 0 0) (effects (font (size 1 1))))
      (property "Value" "IN" (id 1) (at 0 0 0) (effects (font (size 1 1))))
      (symbol "IN_1_1"
        (pin input line (at 0 0 180) (length 2.54)
          (name "IN" (effects (font (size 1 1))))
          (number "1" (effects (font (size 1 1))))))))
  (symbol
    (lib_id "Device:IN")
    (at 0 0 0)
    (property "Reference" "U1" (at 0 0 0) (effects (font (size 1 1))))
    (property "Value" "IN" (at 0 0 0) (effects (font (size 1 1)))))
  (symbol
    (lib_id "Device:IN")
    (at 50 0 0)
    (property "Reference" "U2" (at 50 0 0) (effects (font (size 1 1))))
    (property "Value" "IN" (at 50 0 0) (effects (font (size 1 1)))))
  (wire (pts (xy -10 0) (xy 0 0)))
  (global_label "SHARED" (shape input) (at -10 0 0) (effects (font (size 1 1))))
  (wire (pts (xy 40 0) (xy 50 0)))
  (global_label "SHARED" (shape input) (at 40 0 0) (effects (font (size 1 1)))))"#,
    );
    let report_path = path.with_extension("xml");

    let output = ki2_command()
        .args([
            "netlist",
            path.to_str().expect("path string"),
            "--format",
            "xml",
        ])
        .output()
        .expect("run ki2 netlist");

    assert!(output.status.success(), "netlist must succeed");
    let report = fs::read_to_string(&report_path).expect("read netlist");
    assert_eq!(report.matches("<net code=").count(), 1, "{report}");
    assert!(
        report.contains("<net code=\"1\" name=\"SHARED\""),
        "{report}"
    );
    assert!(report.contains("<node ref=\"U1\" pin=\"1\""), "{report}");
    assert!(report.contains("<node ref=\"U2\" pin=\"1\""), "{report}");

    let _ = fs::remove_file(path);
    let _ = fs::remove_file(report_path);
}

#[test]
fn netlist_libpart_includes_lib_user_fields() {
    // upstream: NETLIST_EXPORTER_XML::makeLibPart emits every
    //   LIB_SYMBOL field (mandatory fields first, then user fields in
    //   file order) with library default values
    let path = temp_schematic(
        "libpart_user_fields",
        r#"(kicad_sch
  (version 20260306)
  (generator "eeschema")
  (uuid "74000000-0000-0000-0000-000000000001")
  (paper "A4")
  (lib_symbols
    (symbol "TEST:R"
      (property "Reference" "R" (id 0) (at 0 0 0) (effects (font (size 1 1))))
      (property "Value" "R" (id 1) (at 0 0 0) (effects (font (size 1 1))))
      (property "LOCATION" "Front" (id 2) (at 0 0 0) (hide yes) (effects (font (size 1 1))))
      (property "FUNCTION" "Panel" (id 3) (at 0 0 0) (hide yes) (effects (font (size 1 1))))
      (symbol "R_1_1"
        (pin passive line (at 5.08 0 0) (length 2.54) (name "1" (effects (font (size 1 1)))) (number "1" (effects (font (size 1 1))))))))
  (symbol (lib_id "TEST:R") (at 20 20 0) (unit 1) (uuid "74000000-0000-0000-0000-0000000000a1")
    (property "Reference" "R1" (id 0) (at 20 18 0) (effects (font (size 1 1))))
    (property "Value" "10k" (id 1) (at 20 22 0) (effects (font (size 1 1))))
    (instances (project "probe" (path "/74000000-0000-0000-0000-000000000001/74000000-0000-0000-0000-0000000000a1" (reference "R1") (unit 1)))))
)"#,
    );
    let output_path = Path::new(&path).with_extension("xml");
    let output = ki2_command()
        .args([
            "netlist",
            "--format",
            "xml",
            "--output",
            output_path.to_str().expect("path string"),
            path.to_str().expect("path string"),
        ])
        .output()
        .expect("run ki2 netlist");
    assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
    let report = fs::read_to_string(&output_path).expect("read netlist");
    let libparts_at = report.find("<libparts>").expect("libparts section");
    let libpart_fields = &report[libparts_at..];
    assert!(
        libpart_fields.contains("<field name=\"LOCATION\">Front</field>"),
        "{report}"
    );
    assert!(
        libpart_fields.contains("<field name=\"FUNCTION\">Panel</field>"),
        "{report}"
    );
    let _ = fs::remove_file(&path);
    let _ = fs::remove_file(&output_path);
}

// upstream: qa/tests/eeschema/test_netlist_exporter_xml_stacked.cpp
//   (bundled stacked_pin_nomenclature fixture): makeListOfNets sorts
//   nodes by ref, then shown number; stacked expansions of one pin
//   share the shown notation and keep expanded-number order
#[test]
fn netlist_stacked_pin_nodes_keep_expanded_number_order() {
    let schematic = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests/upstream/kicad/qa/data/eeschema/stacked_pin_nomenclature.kicad_sch");
    let output_path = env::temp_dir().join(format!(
        "ki2_stacked_nodes_{}.xml",
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("clock")
            .as_nanos()
    ));
    let output = ki2_command()
        .args([
            "netlist",
            "--format",
            "xml",
            "--output",
            output_path.to_str().expect("path string"),
            schematic.to_str().expect("path string"),
        ])
        .output()
        .expect("run ki2 netlist");
    assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
    let xml = fs::read_to_string(&output_path).expect("read netlist");
    let vcc_at = xml.find("name=\"VCC\"").expect("VCC net");
    let vcc_section = &xml[vcc_at..];
    let expected_order = [
        "<node ref=\"R1\" pin=\"6\"",
        "<node ref=\"R1\" pin=\"7\"",
        "<node ref=\"R1\" pin=\"9\"",
        "<node ref=\"R1\" pin=\"10\"",
        "<node ref=\"R1\" pin=\"11\"",
    ];
    let mut previous = 0;
    for expected in expected_order {
        let at = vcc_section.find(expected).expect(expected);
        assert!(at > previous, "{xml}");
        previous = at;
    }
    let _ = fs::remove_file(&output_path);
}

// upstream: qa/tests/eeschema/test_resolve_drivers.cpp
//   NameQualityHeuristic — between same-tier labels, a plain name
//   beats a "-Pad" quality name even when alphabetical order differs
#[test]
fn netlist_driver_name_quality_prefers_plain_name_over_pad_name() {
    let path = temp_schematic(
        "driver_name_quality",
        r#"(kicad_sch
  (version 20260306)
  (generator "eeschema")
  (uuid "74000000-0000-0000-0000-000000000001")
  (paper "A4")
  (lib_symbols
    (symbol "TEST:R"
      (property "Reference" "R" (id 0) (at 0 0 0) (effects (font (size 1 1))))
      (property "Value" "R" (id 1) (at 0 0 0) (effects (font (size 1 1))))
      (symbol "R_1_1"
        (pin passive line (at 0 0 180) (length 2.54) (name "1" (effects (font (size 1 1)))) (number "1" (effects (font (size 1 1)))))
        (pin passive line (at 10 0 0) (length 2.54) (name "2" (effects (font (size 1 1)))) (number "2" (effects (font (size 1 1))))))))
  (wire (pts (xy 20 0) (xy 30 0)) (stroke (width 0) (type default)) (uuid "74000000-0000-0000-0000-0000000000aa"))
  (global_label "Net-Pad1" (shape bidirectional) (at 22 0 0) (effects (font (size 1 1))))
  (global_label "VCC" (shape bidirectional) (at 26 0 0) (effects (font (size 1 1))))
  (symbol (lib_id "TEST:R") (at 30 0 0) (unit 1) (uuid "74000000-0000-0000-0000-0000000000a1")
    (property "Reference" "R1" (id 0) (at 30 -2 0) (effects (font (size 1 1))))
    (property "Value" "10k" (id 1) (at 30 2 0) (effects (font (size 1 1))))
    (instances (project "probe" (path "/74000000-0000-0000-0000-000000000001/74000000-0000-0000-0000-0000000000a1" (reference "R1") (unit 1)))))
)"#,
    );
    let output_path = Path::new(&path).with_extension("xml");
    let output = ki2_command()
        .args([
            "netlist",
            "--format",
            "xml",
            "--output",
            output_path.to_str().expect("path string"),
            path.to_str().expect("path string"),
        ])
        .output()
        .expect("run ki2 netlist");
    assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
    let xml = fs::read_to_string(&output_path).expect("read netlist");
    assert!(xml.contains(r#"<net code="1" name="VCC" class="Default">"#), "{xml}");
    let _ = fs::remove_file(&path);
    let _ = fs::remove_file(&output_path);
}

// upstream: qa/tests/eeschema/test_issue22938_local_power.cpp — local
//   power +48V nets on different sheets stay separate (native-verified
//   XML byte-identical modulo date/tool on the bundled fixture); the
//   wx XML writer self-closes empty <pins/>/<nets/> elements
#[test]
fn netlist_xml_self_closes_empty_unit_pins() {
    let schematic = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests/upstream/kicad/qa/data/eeschema/issue22938/issue22938.kicad_sch");
    let output_path = env::temp_dir().join(format!(
        "ki2_issue22938_{}.xml",
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("clock")
            .as_nanos()
    ));
    let output = ki2_command()
        .args([
            "netlist",
            "--format",
            "xml",
            "--output",
            output_path.to_str().expect("path string"),
            schematic.to_str().expect("path string"),
        ])
        .output()
        .expect("run ki2 netlist");
    assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
    let xml = fs::read_to_string(&output_path).expect("read netlist");
    assert!(xml.contains(r#"<net code="3" name="/+48V" class="Default">"#), "{xml}");
    assert!(
        xml.contains(r#"<net code="5" name="/Spannungsversorgung/+48V" class="Default">"#),
        "{xml}"
    );
    assert!(xml.contains("<pins/>"), "{xml}");
    assert!(!xml.contains("<pins>\n          </pins>"), "{xml}");
    let _ = fs::remove_file(&output_path);
}

#[test]
fn netlist_xml_self_closes_empty_sections() {
    // upstream: wxXmlNode output self-closes empty elements
    //   (<components/>, <libparts/>, <nets/>) — native-verified on an
    //   empty schematic and on the corrupt-library probe210 fixture
    let path = temp_schematic(
        "empty_netlist_sections",
        r#"(kicad_sch
  (version 20260306)
  (generator "eeschema")
  (uuid "74000000-0000-0000-0000-000000000001")
  (paper "A4")
)"#,
    );
    let output_path = Path::new(&path).with_extension("xml");
    let output = ki2_command()
        .args([
            "netlist",
            "--format",
            "xml",
            "--output",
            output_path.to_str().expect("path string"),
            path.to_str().expect("path string"),
        ])
        .output()
        .expect("run ki2 netlist");
    assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
    let xml = fs::read_to_string(&output_path).expect("read netlist");
    assert!(xml.contains("<components/>"), "{xml}");
    assert!(xml.contains("<libparts/>"), "{xml}");
    assert!(xml.contains("<nets/>"), "{xml}");
    let _ = fs::remove_file(&path);
    let _ = fs::remove_file(&output_path);
}

// upstream: LIB_SYMBOL::GetUnitPinInfo position sort (std::sort by
//   VECTOR2I) — equal-position (stacked) pin ties are upstream std::sort
//   instability (determinism.md #2, retired); ki2 breaks them
//   deterministically by pin number. Bundled test1243 fixture (100 pins).
#[test]
fn netlist_component_unit_pins_follow_deterministic_position_sort() {
    let schematic = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests/upstream/kicad/qa/data/eeschema/test1243/test1243.kicad_sch");

    // Owning routine (LIB_SYMBOL::GetUnitPinInfo): the sorted pin sequence
    // must be strictly ordered between distinct positions, break
    // equal-position ties deterministically by pin number, and preserve the
    // full pin multiset.
    let loaded = load_schematic_tree(&schematic).expect("load test1243");
    let project = SchematicProject::from_load_result(loaded);
    let schematic_file = project
        .schematic(&project.root_path)
        .expect("root schematic")
        .clone();
    let symbol = schematic_file.screen.items.iter().find_map(|item| {
        let SchItem::Symbol(symbol) = item else {
            return None;
        };
        let reference = symbol
            .properties
            .iter()
            .find(|property| property.kind == PropertyKind::SymbolReference)
            .map(|property| property.value.as_str())
            .unwrap_or_default();
        (reference == "U1").then_some(symbol)
    })
    .expect("U1 symbol");
    let lib_symbol = symbol.lib_symbol.as_ref().expect("lib symbol");

    let unsorted_pins: Vec<(i32, i32, String)> = lib_symbol
        .graphical_pins(1, 0)
        .into_iter()
        .map(|pin| {
            let at = pin.at.unwrap_or([0.0, 0.0]);
            (
                (at[0] * 10_000.0).round() as i32,
                (at[1] * 10_000.0).round() as i32,
                pin.number.clone().unwrap_or_default(),
            )
        })
        .collect();

    let info = lib_symbol.unit_pin_info();
    assert_eq!(info.len(), 1, "test1243 U1 carries one unit");
    let unit_a = &info[0];
    assert_eq!(unit_a.unit_name, "A");

    // Multiset preservation: no pin lost or duplicated by the sort.
    let mut info_numbers = unit_a.pin_numbers.clone();
    info_numbers.sort();
    let mut expected_numbers: Vec<String> = unsorted_pins.iter().map(|pin| pin.2.clone()).collect();
    expected_numbers.sort();
    assert_eq!(info_numbers, expected_numbers, "unit A pin multiset");

    // Semantic order: positions strictly non-decreasing across the sorted
    // sequence, and equal-position (stacked) ties ordered by pin number.
    let position_of = |number: &str| -> (i32, i32) {
        unsorted_pins
            .iter()
            .find(|pin| pin.2 == number)
            .map(|pin| (pin.0, pin.1))
            .expect("pin position")
    };
    let positions: Vec<(i32, i32)> = unit_a
        .pin_numbers
        .iter()
        .map(|number| position_of(number))
        .collect();
    for pair in positions.windows(2) {
        assert!(
            (pair[0].0 < pair[1].0)
                || (pair[0].0 == pair[1].0 && pair[0].1 < pair[1].1)
                || (pair[0] == pair[1]),
            "positions must be non-decreasing: {positions:?}"
        );
    }
    for pair in unit_a.pin_numbers.windows(2) {
        if position_of(&pair[0]) == position_of(&pair[1]) {
            assert!(
                pair[0] <= pair[1],
                "equal-position ties must be ordered by pin number: {} then {}",
                pair[0],
                pair[1]
            );
        }
    }

    // CLI surface: the exported netlist reproduces the owning routine's
    // deterministic unit-A pin sequence (order and multiset).
    let output_path = env::temp_dir().join(format!(
        "ki2_test1243_units_{}",
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("clock")
            .as_nanos()
    ));
    let output_path = output_path.with_extension("net");
    let output = ki2_command()
        .args([
            "netlist",
            "--format",
            "kicadsexpr",
            "--output",
            output_path.to_str().expect("path string"),
            schematic.to_str().expect("path string"),
        ])
        .output()
        .expect("run ki2 netlist");
    assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
    let report = fs::read_to_string(&output_path).expect("read netlist");
    let comp_at = report.find("(ref \"U1\")").expect("U1 comp");
    let units_at = report[comp_at..].find("(units").expect("units section") + comp_at;
    let units_end = report[units_at..]
        .find("(libparts")
        .map(|index| units_at + index)
        .unwrap_or(report.len());
    let exported_pins: Vec<String> = report[units_at..units_end]
        .lines()
        .filter_map(|line| {
            let line = line.trim();
            line.strip_prefix("(num \"")
                .map(|rest| rest.trim_end_matches("\")").to_string())
        })
        .collect();
    assert_eq!(exported_pins, unit_a.pin_numbers, "exported unit A pins");
    let _ = fs::remove_file(&output_path);
}

// upstream: SIM_MODEL::MigrateSimModel legacy V/I sources — params
//   convert SPICE->SI notation (10meg -> 10M), source-model pins are
//   named +/-, PWL falls back to raw SPICE; bundled
//   spice_netlists/legacy_sources fixture is byte-identical
#[test]
fn netlist_legacy_source_migration_formats_params_and_pins() {
    let schematic = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests/upstream/kicad/qa/data/eeschema/spice_netlists/legacy_sources/legacy_sources.kicad_sch");
    let output_path = env::temp_dir().join(format!(
        "ki2_legacy_sources_{}.net",
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("clock")
            .as_nanos()
    ));
    let output = ki2_command()
        .args([
            "netlist",
            "--format",
            "kicadsexpr",
            "--output",
            output_path.to_str().expect("path string"),
            schematic.to_str().expect("path string"),
        ])
        .output()
        .expect("run ki2 netlist");
    assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
    let report = fs::read_to_string(&output_path).expect("read netlist");
    assert!(report.contains("vma=10M fm=50M fc=20n"), "{report}");
    assert!(!report.contains("10meg"), "{report}");
    assert!(report.contains("(name \"Sim.Pins\") \"1=+ 2=-\")"), "{report}");
    assert!(report.contains("type=\\\"I\\\" model=\\\"pwl("), "{report}");
    let _ = fs::remove_file(&output_path);
}

// upstream: SIM_MODEL_NGSPICE BJT pin template {C B E <S>} — legacy
//   Spice_Model migration with a resolvable library generates
//   Sim.Pins from the .model device type (bundled
//   spice_netlists/legacy_laser_driver fixture, byte-identical)
#[test]
fn netlist_legacy_bjt_migration_uses_model_type_pin_names() {
    let schematic = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests/upstream/kicad/qa/data/eeschema/spice_netlists/legacy_laser_driver/legacy_laser_driver.kicad_sch");
    let output_path = env::temp_dir().join(format!(
        "ki2_legacy_laser_{}.net",
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("clock")
            .as_nanos()
    ));
    let output = ki2_command()
        .args([
            "netlist",
            "--format",
            "kicadsexpr",
            "--output",
            output_path.to_str().expect("path string"),
            schematic.to_str().expect("path string"),
        ])
        .output()
        .expect("run ki2 netlist");
    assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
    let report = fs::read_to_string(&output_path).expect("read netlist");
    assert!(report.contains("(name \"Sim.Pins\") \"1=C 2=B 3=E\")"), "{report}");
    let _ = fs::remove_file(&output_path);
}

// upstream: NETLIST_EXPORTER_CADSTAR::WriteNetlist — UUID-ordered
//   components, .ADD_TER/.TER terminal blocks (single-terminal nets
//   never flush), byte-identical to kicad-cli modulo date/version
#[test]
fn cli_netlist_cadstar_format_matches_upstream_layout() {
    let path = temp_schematic(
        "cli_netlist_cadstar",
        r#"(kicad_sch
  (version 20260306)
  (generator "eeschema")
  (uuid "74000000-0000-0000-0000-000000000001")
  (paper "A4")
  (lib_symbols
    (symbol "TEST:R"
      (property "Reference" "R" (id 0) (at 0 0 0) (effects (font (size 1 1))))
      (property "Value" "R" (id 1) (at 0 0 0) (effects (font (size 1 1))))
      (symbol "R_1_1"
        (pin passive line (at 0 0 180) (length 2.54) (name "1" (effects (font (size 1 1)))) (number "1" (effects (font (size 1 1)))))
        (pin passive line (at 10 0 0) (length 2.54) (name "2" (effects (font (size 1 1)))) (number "2" (effects (font (size 1 1))))))))
  (wire (pts (xy 20 10) (xy 50 10)) (stroke (width 0) (type default)) (uuid "74000000-0000-0000-0000-0000000000aa"))
  (label "SIG1" (at 35 10 0) (effects (font (size 1 1))))
  (symbol (lib_id "TEST:R") (at 20 10 180) (unit 1) (uuid "74000000-0000-0000-0000-0000000000a2")
    (property "Reference" "R2" (id 0) (at 20 8 0) (effects (font (size 1 1))))
    (property "Value" "10k" (id 1) (at 20 12 0) (effects (font (size 1 1))))
    (instances (project "probe" (path "/74000000-0000-0000-0000-000000000001/74000000-0000-0000-0000-0000000000a2" (reference "R2") (unit 1)))))
  (symbol (lib_id "TEST:R") (at 50 10 180) (unit 1) (uuid "74000000-0000-0000-0000-0000000000a1")
    (property "Reference" "R1" (id 0) (at 50 8 0) (effects (font (size 1 1))))
    (property "Value" "4k7" (id 1) (at 50 12 0) (effects (font (size 1 1))))
    (instances (project "probe" (path "/74000000-0000-0000-0000-000000000001/74000000-0000-0000-0000-0000000000a1" (reference "R1") (unit 1)))))
)"#,
    );
    let output_path = Path::new(&path).with_extension("frp");
    let output = ki2_command()
        .args([
            "netlist",
            "--format",
            "cadstar",
            "--output",
            output_path.to_str().expect("path string"),
            path.to_str().expect("path string"),
        ])
        .output()
        .expect("run ki2 netlist");
    assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
    let report = fs::read_to_string(&output_path).expect("read netlist");
    assert!(report.starts_with(".HEA\n.TIM "), "{report}");
    assert!(report.contains(".TYP FULL\n"), "{report}");
    // UUID order: R1 (a1) before R2 (a2) despite file order
    let r1_at = report.find(".ADD_COM     R1").expect("R1 comp");
    let r2_at = report.find(".ADD_COM     R2").expect("R2 comp");
    assert!(r1_at < r2_at, "{report}");
    assert!(report.contains(".ADD_COM     R1     \"4k7\"     \"$noname\""), "{report}");
    assert!(report.contains(".ADD_TER   R1   1     \"/SIG1\""), "{report}");
    assert!(report.contains(".TER       R2   1"), "{report}");
    assert!(report.trim_end().ends_with(".END"), "{report}");
    let _ = fs::remove_file(&path);
    let _ = fs::remove_file(&output_path);
}

// upstream: NETLIST_EXPORTER_PADS::WriteNetlist — UUID-ordered
//   .PART lines (footprint or value fallback), *SIGNAL* blocks with
//   six-per-line wrapping; byte-identical to kicad-cli --format pads
#[test]
fn cli_netlist_pads_format_matches_upstream_layout() {
    let path = temp_schematic(
        "cli_netlist_pads",
        r#"(kicad_sch
  (version 20260306)
  (generator "eeschema")
  (uuid "74000000-0000-0000-0000-000000000001")
  (paper "A4")
  (lib_symbols
    (symbol "TEST:R"
      (property "Reference" "R" (id 0) (at 0 0 0) (effects (font (size 1 1))))
      (property "Value" "R" (id 1) (at 0 0 0) (effects (font (size 1 1))))
      (symbol "R_1_1"
        (pin passive line (at 0 0 180) (length 2.54) (name "1" (effects (font (size 1 1)))) (number "1" (effects (font (size 1 1)))))
        (pin passive line (at 10 0 0) (length 2.54) (name "2" (effects (font (size 1 1)))) (number "2" (effects (font (size 1 1))))))))
  (wire (pts (xy 20 10) (xy 50 10)) (stroke (width 0) (type default)) (uuid "74000000-0000-0000-0000-0000000000aa"))
  (label "SIG1" (at 35 10 0) (effects (font (size 1 1))))
  (symbol (lib_id "TEST:R") (at 20 10 180) (unit 1) (uuid "74000000-0000-0000-0000-0000000000a2")
    (property "Reference" "R2" (id 0) (at 20 8 0) (effects (font (size 1 1))))
    (property "Value" "10k" (id 1) (at 20 12 0) (effects (font (size 1 1))))
    (instances (project "probe" (path "/74000000-0000-0000-0000-000000000001/74000000-0000-0000-0000-0000000000a2" (reference "R2") (unit 1)))))
  (symbol (lib_id "TEST:R") (at 50 10 180) (unit 1) (uuid "74000000-0000-0000-0000-0000000000a1")
    (property "Reference" "R1" (id 0) (at 50 8 0) (effects (font (size 1 1))))
    (property "Value" "4k7" (id 1) (at 50 12 0) (effects (font (size 1 1))))
    (instances (project "probe" (path "/74000000-0000-0000-0000-000000000001/74000000-0000-0000-0000-0000000000a1" (reference "R1") (unit 1)))))
)"#,
    );
    let output_path = Path::new(&path).with_extension("asc");
    let output = ki2_command()
        .args([
            "netlist",
            "--format",
            "pads",
            "--output",
            output_path.to_str().expect("path string"),
            path.to_str().expect("path string"),
        ])
        .output()
        .expect("run ki2 netlist");
    assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
    let report = fs::read_to_string(&output_path).expect("read netlist");
    assert!(report.starts_with("*PADS-PCB*\n*PART*\n"), "{report}");
    let r1_at = report.find("R1").expect("R1 part");
    let r2_at = report.find("R2").expect("R2 part");
    assert!(r1_at < r2_at, "{report}");
    assert!(report.contains("R1               4k7"), "{report}");
    assert!(report.contains("*SIGNAL* /SIG1\nR1.1 R2.1 \n"), "{report}");
    assert!(report.trim_end().ends_with("*END*"), "{report}");
    let _ = fs::remove_file(&path);
    let _ = fs::remove_file(&output_path);
}

// upstream: NETLIST_EXPORTER_ORCADPCB2::WriteNetlist — UUID-ordered
//   components with (pathuuid footprint ref value) headers and
//   CreatePinList pin lines; unconnected pins read /<NO_NET>
#[test]
fn cli_netlist_orcadpcb2_format_matches_upstream_layout() {
    let path = temp_schematic(
        "cli_netlist_orcadpcb2",
        r#"(kicad_sch
  (version 20260306)
  (generator "eeschema")
  (uuid "74000000-0000-0000-0000-000000000001")
  (paper "A4")
  (lib_symbols
    (symbol "TEST:R"
      (property "Reference" "R" (id 0) (at 0 0 0) (effects (font (size 1 1))))
      (property "Value" "R" (id 1) (at 0 0 0) (effects (font (size 1 1))))
      (symbol "R_1_1"
        (pin passive line (at 0 0 180) (length 2.54) (name "1" (effects (font (size 1 1)))) (number "1" (effects (font (size 1 1)))))
        (pin passive line (at 10 0 0) (length 2.54) (name "2" (effects (font (size 1 1)))) (number "2" (effects (font (size 1 1))))))))
  (wire (pts (xy 20 10) (xy 50 10)) (stroke (width 0) (type default)) (uuid "74000000-0000-0000-0000-0000000000aa"))
  (label "SIG1" (at 35 10 0) (effects (font (size 1 1))))
  (symbol (lib_id "TEST:R") (at 20 10 180) (unit 1) (uuid "74000000-0000-0000-0000-0000000000a2")
    (property "Reference" "R2" (id 0) (at 20 8 0) (effects (font (size 1 1))))
    (property "Value" "10k" (id 1) (at 20 12 0) (effects (font (size 1 1))))
    (instances (project "probe" (path "/74000000-0000-0000-0000-000000000001/74000000-0000-0000-0000-0000000000a2" (reference "R2") (unit 1)))))
  (symbol (lib_id "TEST:R") (at 50 10 180) (unit 1) (uuid "74000000-0000-0000-0000-0000000000a1")
    (property "Reference" "R1" (id 0) (at 50 8 0) (effects (font (size 1 1))))
    (property "Value" "4k7" (id 1) (at 50 12 0) (effects (font (size 1 1))))
    (instances (project "probe" (path "/74000000-0000-0000-0000-000000000001/74000000-0000-0000-0000-0000000000a1" (reference "R1") (unit 1)))))
)"#,
    );
    let output_path = Path::new(&path).with_extension("net");
    let output = ki2_command()
        .args([
            "netlist",
            "--format",
            "orcadpcb2",
            "--output",
            output_path.to_str().expect("path string"),
            path.to_str().expect("path string"),
        ])
        .output()
        .expect("run ki2 netlist");
    assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
    let report = fs::read_to_string(&output_path).expect("read netlist");
    assert!(
        report.starts_with("( { EESchema Netlist Version 1.1 created  "),
        "{report}"
    );
    assert!(
        report.contains("( /74000000-0000-0000-0000-0000000000a1 $noname  R1 4k7\n"),
        "{report}"
    );
    assert!(report.contains("  (    1 /SIG1 )\n"), "{report}");
    assert!(report.contains("  (    2 /<NO_NET> )\n"), "{report}");
    assert!(report.trim_end().ends_with(")\n*"), "{report}");
    let _ = fs::remove_file(&path);
    let _ = fs::remove_file(&output_path);
}

#[test]
fn cli_netlist_allegro_format_matches_upstream_layout() {
    // upstream: NETLIST_EXPORTER_ALLEGRO (packages from value/
    //   footprint device types, devices/*.txt per group, ROOM
    //   properties, upper-cased formatted net names); verified
    //   byte-identical modulo (Date:) against kicad-cli 10.0.0
    //   on this fixture and the qa corpus
    let path = temp_schematic(
        "cli_netlist_allegro",
        r#"(kicad_sch
  (version 20260306)
  (generator "eeschema")
  (uuid "40000000-0000-0000-0000-00000000091d")
  (paper "A4")
  (lib_symbols
    (symbol "TEST:R"
      (symbol "R_1_1"
        (pin passive line (at 0 2.54 0) (length 2.54)
          (name "1" (effects (font (size 1.27 1.27))))
          (number "1" (effects (font (size 1.27 1.27)))))
        (pin passive line (at 0 -2.54 0) (length 2.54)
          (name "2" (effects (font (size 1.27 1.27))))
          (number "2" (effects (font (size 1.27 1.27)))))))
    (symbol "TEST:V"
      (symbol "V_1_1"
        (pin passive line (at 0 2.54 0) (length 2.54)
          (name "+" (effects (font (size 1.27 1.27))))
          (number "1" (effects (font (size 1.27 1.27)))))
        (pin passive line (at 0 -2.54 0) (length 2.54)
          (name "-" (effects (font (size 1.27 1.27))))
          (number "2" (effects (font (size 1.27 1.27))))))))
  (symbol
    (lib_id "TEST:V")
    (property "Reference" "V1")
    (property "Value" "V1")
    (property "Sim.Device" "V")
    (property "Sim.Type" "PULSE")
    (property "Sim.Params" "y2=1 tw=1u")
    (at 50 50 0)
    (uuid "40000000-0000-0000-0000-00000000092d")
    (pin "1" (uuid "40000000-0000-0000-0000-00000000093d"))
    (pin "2" (uuid "40000000-0000-0000-0000-00000000094d")))
  (symbol
    (lib_id "TEST:R")
    (property "Reference" "R1")
    (property "Value" "1k")
    (property "Sim.Device" "R")
    (at 80 50 0)
    (uuid "40000000-0000-0000-0000-00000000192d")
    (pin "1" (uuid "40000000-0000-0000-0000-00000000193d"))
    (pin "2" (uuid "40000000-0000-0000-0000-00000000194d")))
  (label "/in" (at 60 52.54 0) (fields_autoplaced) (effects (font (size 1.27 1.27)) (justify left bottom))
    (uuid "40000000-0000-0000-0000-00000000095d")
    (property "Intersheet References" "${INTERFACE}" (at 60 52.54 0)))
  (label "GND" (at 60 47.46 0) (fields_autoplaced) (effects (font (size 1.27 1.27)) (justify left bottom))
    (uuid "40000000-0000-0000-0000-00000000096d")
    (property "Intersheet References" "${INTERFACE}" (at 60 47.46 0)))
  (wire (pts (xy 50 52.54) (xy 80 52.54)) (stroke (width 0) (type default)) (uuid "40000000-0000-0000-0000-00000000097d"))
  (wire (pts (xy 50 47.46) (xy 60 47.46)) (stroke (width 0) (type default)) (uuid "40000000-0000-0000-0000-00000000098d"))
  (wire (pts (xy 50 47.46) (xy 80 47.46)) (stroke (width 0) (type default)) (uuid "40000000-0000-0000-0000-00000000099d"))
)"#,
    );
    let output_path = Path::new(&path).with_extension("txt");
    let output = ki2_command()
        .args([
            "netlist",
            "--format",
            "allegro",
            "--output",
            output_path.to_str().expect("path string"),
            path.to_str().expect("path string"),
        ])
        .output()
        .expect("run ki2 netlist");
    assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
    let report = fs::read_to_string(&output_path).expect("read netlist");
    assert!(report.starts_with("(NETLIST)\n(Source: "), "{report}");
    assert!(
        report.contains("$PACKAGES\n! '1k' ! '1k' ; R1\n! 'v1' ! 'V1' ; V1\n"),
        "{report}"
    );
    assert!(
        report.contains("$A_PROPERTIES\n'ROOM' '/' ; R1,\n\tV1\n"),
        "{report}"
    );
    assert!(
        report.contains("$NETS\n/GND; R1.1,\n\tV1.1\n'/{SLASH}IN'; R1.2,\n\tV1.2\n$END\n"),
        "{report}"
    );
    let device_r = fs::read_to_string(
        output_path
            .parent()
            .expect("parent")
            .join("devices")
            .join("1k.txt"),
    )
    .expect("read device file");
    assert_eq!(
        device_r,
        "PACKAGE '1k'\nCLASS IC\nPINCOUNT 2\nPINORDER MAIN ,\n\t1__1,\n\t2__2\nFUNCTION MAIN MAIN ,\n\t1,\n\t2\nPACKAGEPROP VALUE 1k\nEND\n"
    );
    let device_v = fs::read_to_string(
        output_path
            .parent()
            .expect("parent")
            .join("devices")
            .join("v1.txt"),
    )
    .expect("read device file");
    assert_eq!(
        device_v,
        "PACKAGE 'v1'\nCLASS IC\nPINCOUNT 2\nPINORDER MAIN ,\n\t+__1,\n\t-__2\nFUNCTION MAIN MAIN ,\n\t1,\n\t2\nPACKAGEPROP VALUE V1\nEND\n"
    );
    let _ = fs::remove_file(&path);
    let _ = fs::remove_file(&output_path);
    let _ = fs::remove_dir_all(
        output_path
            .parent()
            .expect("parent")
            .join("devices"),
    );
}

// upstream: SCH_SYMBOL::GetPins(aPath) filters by GetUnitSelection(aPath)
//   (instance unit for the sheet path), and SCHEMATIC::ResolveCrossReference
//   miss forms — a reference found in a reused child sheet resolves its pin
//   functions against that occurrence's unit (U1 on sheet A is unit 2 ->
//   pin name A2), while a reference the hierarchy search does not surface
//   shows "<Unresolved: REF>". Verified against kicad-cli 10.0.0 netlist
//   export on the same fixture shape.
#[test]
fn netlist_cross_reference_uses_instance_unit_selection_on_reused_sheets() {
    let dir = env::temp_dir().join(format!(
        "ki2_xref_unit_selection_{}",
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("clock")
            .as_nanos()
    ));
    fs::create_dir_all(&dir).expect("mkdir");
    let root_path = dir.join("root.kicad_sch");
    let child_path = dir.join("child.kicad_sch");
    let project_path = dir.join("root.kicad_pro");
    let report_path = dir.join("root.xml");

    let lib_symbols = r#"  (lib_symbols
    (symbol "Device:DUAL"
      (property "Reference" "U" (id 0) (at 0 0 0) (effects (font (size 1 1))))
      (property "Value" "DUAL" (id 1) (at 0 0 0) (effects (font (size 1 1))))
      (symbol "DUAL_1_1"
        (pin passive line (at 0 0 180) (length 2.54)
          (name "A1" (effects (font (size 1 1))))
          (number "1" (effects (font (size 1 1))))))
      (symbol "DUAL_2_1"
        (pin passive line (at 0 0 180) (length 2.54)
          (name "A2" (effects (font (size 1 1))))
          (number "1" (effects (font (size 1 1))))))))"#;
    fs::write(
        &child_path,
        format!(
            r#"(kicad_sch
  (version 20260306)
  (generator "eeschema")
  (uuid "73820000-0000-0000-0000-000000000009")
  (paper "A4")
{lib_symbols}
  (symbol
    (lib_id "Device:DUAL")
    (at 5 0 0)
    (unit 1)
    (uuid "73820000-0000-0000-0000-000000000004")
    (property "Reference" "U?" (at 5 -2 0) (effects (font (size 1 1))))
    (property "Value" "DUAL" (at 5 2 0) (effects (font (size 1 1))))
    (instances
      (project "probe"
        (path "/73820000-0000-0000-0000-000000000002/73820000-0000-0000-0000-000000000004" (reference "U1") (unit 2))
        (path "/73820000-0000-0000-0000-000000000003/73820000-0000-0000-0000-000000000004" (reference "U2") (unit 1))))))
"#
        ),
    )
    .expect("write child");
    fs::write(
        &root_path,
        format!(
            r#"(kicad_sch
  (version 20260306)
  (generator "eeschema")
  (uuid "73820000-0000-0000-0000-000000000001")
  (paper "A4")
{lib_symbols}
  (wire (pts (xy 25 0) (xy 30 0)))
  (global_label "ROOTSIG" (shape bidirectional) (at 25 0 0))
  (symbol
    (lib_id "Device:DUAL")
    (at 30 0 0)
    (unit 1)
    (uuid "73820000-0000-0000-0000-000000000005")
    (property "Reference" "R9" (at 30 -2 0) (effects (font (size 1 1))))
    (property "Value" "${{U1:PIN_NAME(1)}}" (at 30 2 0) (effects (font (size 1 1))))
    (property "Datasheet" "${{U2:PIN_NAME(1)}}" (at 30 4 0) (effects (font (size 1 1))))
    (instances
      (project "probe"
        (path "/73820000-0000-0000-0000-000000000005" (reference "R9") (unit 1)))))
  (sheet
    (at 0 10)
    (size 10 10)
    (uuid "73820000-0000-0000-0000-000000000002")
    (property "Sheetname" "A")
    (property "Sheetfile" "child.kicad_sch"))
  (sheet
    (at 20 10)
    (size 10 10)
    (uuid "73820000-0000-0000-0000-000000000003")
    (property "Sheetname" "B")
    (property "Sheetfile" "child.kicad_sch"))
  (sheet_instances
    (path "" (page "1"))
    (path "/73820000-0000-0000-0000-000000000002" (page "2"))
    (path "/73820000-0000-0000-0000-000000000003" (page "3"))))
"#
        ),
    )
    .expect("write root");
    fs::write(
        &project_path,
        r#"{
  "meta": { "filename": "root.kicad_pro", "version": 1 },
  "net_settings": {
    "classes": [{ "name": "Default", "priority": 2147483647 }],
    "meta": { "version": 3 },
    "netclass_assignments": {},
    "netclass_patterns": []
  },
  "sheets": [["73820000-0000-0000-0000-000000000001", "root"]]
}"#,
    )
    .expect("write project");

    let output = ki2_command()
        .args([
            "netlist",
            "--format",
            "xml",
            "--output",
            report_path.to_str().expect("path string"),
            root_path.to_str().expect("path string"),
        ])
        .output()
        .expect("run ki2 netlist");
    assert!(output.status.success(), "netlist must succeed");
    let xml = fs::read_to_string(&report_path).expect("read netlist");
    // U1 sits on reused sheet A as unit 2: PIN_NAME(1) resolves against
    // the unit-2 lib pin. U2 (sheet B) is not surfaced by the hierarchy
    // reference search upstream and shows the unresolved form.
    assert!(xml.contains("<value>A2</value>"), "{xml}");
    assert!(
        xml.contains("<datasheet>&lt;Unresolved: U2&gt;</datasheet>"),
        "{xml}"
    );

    let _ = fs::remove_dir_all(dir);
}

// upstream: SCH_CONNECTION::Name() recacheName prepend rule read through
//   NET_NAME(pin) — local-power pin drivers prepend the sheet path
//   ("/LGND" root, "/A/LGND" child), global-power drivers return the bare
//   local name ("VCC"). Verified against kicad-cli 10.0.0 netlist export:
//   value "/LGND|VCC|/A/LGND|LGND" in both.
#[test]
fn netlist_net_name_pin_function_distinguishes_local_and_global_power() {
    let dir = env::temp_dir().join(format!(
        "ki2_net_name_power_prepend_{}",
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("clock")
            .as_nanos()
    ));
    fs::create_dir_all(&dir).expect("mkdir");
    let root_path = dir.join("root.kicad_sch");
    let child_path = dir.join("child.kicad_sch");
    let project_path = dir.join("root.kicad_pro");
    let report_path = dir.join("root.xml");

    fs::write(&child_path, r##"(kicad_sch (version 20260306) (generator "eeschema") (uuid "73910000-0000-0000-0000-000000000009") (paper "A4")
  (lib_symbols (symbol "Device:R" (property "Reference" "R" (id 0) (at 0 0 0) (effects (font (size 1 1)))) (property "Value" "R" (id 1) (at 0 0 0) (effects (font (size 1 1)))) (symbol "R_1_1" (pin passive line (at 0 0 180) (length 2.54) (name "1" (effects (font (size 1 1)))) (number "1" (effects (font (size 1 1))))) (pin passive line (at 10 0 0) (length 2.54) (name "2" (effects (font (size 1 1)))) (number "2" (effects (font (size 1 1))))))) (symbol "Device:LPWR" (power local) (property "Reference" "#PWR" (id 0) (at 0 0 0) (effects (font (size 1 1)))) (property "Value" "LGND" (id 1) (at 0 0 0) (effects (font (size 1 1)))) (symbol "LPWR_1_1" (pin power_in line (at 0 0 0) (length 2.54) (name "LGND" (effects (font (size 1 1)))) (number "1" (effects (font (size 1 1))))))))
  (wire (pts (xy 0 0) (xy 5 0)))
  (symbol (lib_id "Device:R") (at 5 0 0) (uuid "73910000-0000-0000-0000-000000000004") (property "Reference" "U1" (at 5 -2 0) (effects (font (size 1 1)))) (property "Value" "10k" (at 5 2 0) (effects (font (size 1 1)))) (instances (project "probe" (path "/73910000-0000-0000-0000-000000000002/73910000-0000-0000-0000-000000000004" (reference "U1") (unit 1)))))
  (symbol (lib_id "Device:LPWR") (at 0 0 0) (uuid "73910000-0000-0000-0000-000000000008") (property "Reference" "#PWR01" (at 0 -2 0) (effects (font (size 1 1)))) (property "Value" "LGND" (at 0 2 0) (effects (font (size 1 1)))))
)"##).expect("write child");
    fs::write(&root_path, r##"(kicad_sch (version 20260306) (generator "eeschema") (uuid "73910000-0000-0000-0000-000000000001") (paper "A4")
  (lib_symbols (symbol "Device:R" (property "Reference" "R" (id 0) (at 0 0 0) (effects (font (size 1 1)))) (property "Value" "R" (id 1) (at 0 0 0) (effects (font (size 1 1)))) (symbol "R_1_1" (pin passive line (at 0 0 180) (length 2.54) (name "1" (effects (font (size 1 1)))) (number "1" (effects (font (size 1 1))))) (pin passive line (at 10 0 0) (length 2.54) (name "2" (effects (font (size 1 1)))) (number "2" (effects (font (size 1 1))))))) (symbol "Device:LPWR" (power local) (property "Reference" "#PWR" (id 0) (at 0 0 0) (effects (font (size 1 1)))) (property "Value" "LGND" (id 1) (at 0 0 0) (effects (font (size 1 1)))) (symbol "LPWR_1_1" (pin power_in line (at 0 0 0) (length 2.54) (name "LGND" (effects (font (size 1 1)))) (number "1" (effects (font (size 1 1))))))) (symbol "Device:GPWR" (power global) (property "Reference" "#PWR" (id 0) (at 0 0 0) (effects (font (size 1 1)))) (property "Value" "VCC" (id 1) (at 0 0 0) (effects (font (size 1 1)))) (symbol "GPWR_1_1" (pin power_in line (at 0 0 0) (length 2.54) (name "VCC" (effects (font (size 1 1)))) (number "1" (effects (font (size 1 1))))))))
  (wire (pts (xy 20 0) (xy 30 0)))
  (wire (pts (xy 40 0) (xy 50 0)))
  (symbol (lib_id "Device:LPWR") (at 20 0 0) (uuid "73910000-0000-0000-0000-000000000006") (property "Reference" "#PWR02" (at 20 -2 0) (effects (font (size 1 1)))) (property "Value" "LGND" (at 20 2 0) (effects (font (size 1 1)))))
  (symbol (lib_id "Device:GPWR") (at 50 0 0) (uuid "73910000-0000-0000-0000-000000000007") (property "Reference" "#PWR03" (at 50 -2 0) (effects (font (size 1 1)))) (property "Value" "VCC" (at 50 2 0) (effects (font (size 1 1)))))
  (symbol (lib_id "Device:R") (at 30 0 0) (uuid "73910000-0000-0000-0000-000000000005") (property "Reference" "R9" (at 30 -2 0) (effects (font (size 1 1)))) (property "Value" "${NET_NAME(1)}|${NET_NAME(2)}|${U1:NET_NAME(1)}|${U1:SHORT_NET_NAME(1)}" (at 30 2 0) (effects (font (size 1 1)))) (instances (project "probe" (path "/73910000-0000-0000-0000-000000000005" (reference "R9") (unit 1)))))
  (sheet (at 0 10) (size 10 10) (uuid "73910000-0000-0000-0000-000000000002") (property "Sheetname" "A") (property "Sheetfile" "child.kicad_sch"))
  (sheet_instances (path "" (page "1")) (path "/73910000-0000-0000-0000-000000000002" (page "2"))))"##).expect("write root");
    fs::write(&project_path, r##"{ "meta": { "filename": "root.kicad_pro", "version": 1 }, "net_settings": { "classes": [{ "name": "Default", "priority": 2147483647 }], "meta": { "version": 3 }, "netclass_assignments": {}, "netclass_patterns": [] }, "sheets": [["73910000-0000-0000-0000-000000000001", "root"]] }"##).expect("write project");

    let output = ki2_command()
        .args([
            "netlist",
            "--format",
            "xml",
            "--output",
            report_path.to_str().expect("path string"),
            root_path.to_str().expect("path string"),
        ])
        .output()
        .expect("run ki2 netlist");
    assert!(output.status.success(), "netlist must succeed");
    let xml = fs::read_to_string(&report_path).expect("read netlist");
    assert!(
        xml.contains("<value>/LGND|VCC|/A/LGND|LGND</value>"),
        "{xml}"
    );

    let _ = fs::remove_dir_all(dir);
}

// upstream: SCH_ITEM::ResolveExcludedFromBOM() rule-area half and
//   SCH_SYMBOL::ResolveTextVar EXCLUDE_* tokens — a symbol contained in a
//   rule area carrying (in_bom no) / (exclude_from_sim yes) resolves its
//   EXCLUDE_FROM_* tokens through the area flags; a symbol outside does
//   not. Verified against kicad-cli 10.0.0 netlist export:
//   inside "Excluded from BOM||Excluded from simulation|", outside "|||".
#[test]
fn netlist_exclude_tokens_resolve_through_containing_rule_area() {
    let dir = env::temp_dir().join(format!(
        "ki2_rule_area_exclude_tokens_{}",
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("clock")
            .as_nanos()
    ));
    fs::create_dir_all(&dir).expect("mkdir");
    let root_path = dir.join("root.kicad_sch");
    let project_path = dir.join("root.kicad_pro");
    let report_path = dir.join("root.xml");

    fs::write(&root_path, r##"(kicad_sch (version 20260306) (generator "eeschema") (uuid "73a00000-0000-0000-0000-000000000001") (paper "A4")
  (lib_symbols (symbol "Device:R" (property "Reference" "R" (id 0) (at 0 0 0) (effects (font (size 1 1)))) (property "Value" "R" (id 1) (at 0 0 0) (effects (font (size 1 1)))) (symbol "R_1_1" (pin passive line (at 0 0 180) (length 2.54) (name "1" (effects (font (size 1 1)))) (number "1" (effects (font (size 1 1))))) (pin passive line (at 10 0 0) (length 2.54) (name "2" (effects (font (size 1 1)))) (number "2" (effects (font (size 1 1))))))))
  (rule_area (polyline (pts (xy 0 0) (xy 30 0) (xy 30 30) (xy 0 30)) (uuid "73a00000-0000-0000-0000-000000000009")) (in_bom no) (exclude_from_sim yes))
  (symbol (lib_id "Device:R") (at 10 0 0) (uuid "73a00000-0000-0000-0000-000000000002") (property "Reference" "U1" (at 10 -2 0) (effects (font (size 1 1)))) (property "Value" "${EXCLUDE_FROM_BOM}|${EXCLUDE_FROM_BOARD}|${EXCLUDE_FROM_SIM}|${DNP}" (at 10 2 0) (effects (font (size 1 1)))) (instances (project "probe" (path "/73a00000-0000-0000-0000-000000000002" (reference "U1") (unit 1)))))
  (symbol (lib_id "Device:R") (at 500 0 0) (uuid "73a00000-0000-0000-0000-000000000003") (property "Reference" "U2" (at 500 -2 0) (effects (font (size 1 1)))) (property "Value" "${EXCLUDE_FROM_BOM}|${EXCLUDE_FROM_BOARD}|${EXCLUDE_FROM_SIM}|${DNP}" (at 500 2 0) (effects (font (size 1 1)))) (instances (project "probe" (path "/73a00000-0000-0000-0000-000000000003" (reference "U2") (unit 1)))))
)"##).expect("write root");
    fs::write(&project_path, r##"{ "meta": { "filename": "root.kicad_pro", "version": 1 }, "net_settings": { "classes": [{ "name": "Default", "priority": 2147483647 }], "meta": { "version": 3 }, "netclass_assignments": {}, "netclass_patterns": [] }, "sheets": [["73a00000-0000-0000-0000-000000000001", "root"]] }"##).expect("write project");

    let output = ki2_command()
        .args([
            "netlist",
            "--format",
            "xml",
            "--output",
            report_path.to_str().expect("path string"),
            root_path.to_str().expect("path string"),
        ])
        .output()
        .expect("run ki2 netlist");
    assert!(output.status.success(), "netlist must succeed");
    let xml = fs::read_to_string(&report_path).expect("read netlist");
    assert_eq!(
        xml.matches("<value>Excluded from BOM||Excluded from simulation|</value>")
            .count(),
        1,
        "{xml}"
    );
    assert_eq!(xml.matches("<value>|||</value>").count(), 1, "{xml}");

    let _ = fs::remove_dir_all(dir);
}

// upstream: SCH_LABEL_BASE::ResolveTextVar NET_CLASS on a child sheet —
//   Connection() with no sheet argument misses (current sheet is the root
//   during CLI load), so the token resolves empty, the global label still
//   drives naming in ResolveDrivers, and the net is named "<NO NET>"
//   (recacheName) instead of being dropped or pin-named. Verified against
//   kicad-cli 10.0.0 netlist export: net "<NO NET>" class Default, value
//   "<NO NET>|Default". When a local or hierarchical label also drives
//   the net, the empty-name global still wins (GLOBAL is the highest
//   ResolveDrivers priority) and same-name subgraphs merge project-wide;
//   see netlist_child_sheet_net_class_global_merges_over_local_labels.
#[test]
fn netlist_child_sheet_net_class_label_names_net_no_net() {
    let dir = env::temp_dir().join(format!(
        "ki2_child_net_class_no_net_{}",
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("clock")
            .as_nanos()
    ));
    fs::create_dir_all(&dir).expect("mkdir");
    let root_path = dir.join("root.kicad_sch");
    let child_path = dir.join("child.kicad_sch");
    let project_path = dir.join("root.kicad_pro");
    let report_path = dir.join("root.xml");

    fs::write(&child_path, r##"(kicad_sch (version 20260306) (generator "eeschema") (uuid "73b00000-0000-0000-0000-000000000009") (paper "A4")
  (lib_symbols (symbol "Device:R" (property "Reference" "R" (id 0) (at 0 0 0) (effects (font (size 1 1)))) (property "Value" "R" (id 1) (at 0 0 0) (effects (font (size 1 1)))) (symbol "R_1_1" (pin passive line (at 0 0 180) (length 2.54) (name "1" (effects (font (size 1 1)))) (number "1" (effects (font (size 1 1))))) (pin passive line (at 10 0 0) (length 2.54) (name "2" (effects (font (size 1 1)))) (number "2" (effects (font (size 1 1))))))))
  (wire (pts (xy 0 0) (xy 5 0)))
  (global_label "${NET_CLASS}" (shape bidirectional) (at 0 0 0))
  (wire (pts (xy 15 0) (xy 20 0)))
  (global_label "OTHER" (shape bidirectional) (at 20 0 0))
  (symbol (lib_id "Device:R") (at 5 0 0) (uuid "73b00000-0000-0000-0000-000000000004") (property "Reference" "U1" (at 5 -2 0) (effects (font (size 1 1)))) (property "Value" "${NET_NAME(1)}|${NET_CLASS(1)}" (at 5 2 0) (effects (font (size 1 1)))) (instances (project "probe" (path "/73b00000-0000-0000-0000-000000000002/73b00000-0000-0000-0000-000000000004" (reference "U1") (unit 1)))))
)"##).expect("write child");
    fs::write(&root_path, r##"(kicad_sch (version 20260306) (generator "eeschema") (uuid "73b00000-0000-0000-0000-000000000001") (paper "A4")
  (sheet (at 0 10) (size 10 10) (uuid "73b00000-0000-0000-0000-000000000002") (property "Sheetname" "A") (property "Sheetfile" "child.kicad_sch"))
  (sheet_instances (path "" (page "1")) (path "/73b00000-0000-0000-0000-000000000002" (page "2"))))"##).expect("write root");
    fs::write(&project_path, r##"{ "meta": { "filename": "root.kicad_pro", "version": 1 }, "net_settings": { "classes": [{ "name": "Default", "priority": 2147483647 }], "meta": { "version": 3 }, "netclass_assignments": {}, "netclass_patterns": [] }, "sheets": [["73b00000-0000-0000-0000-000000000001", "root"]] }"##).expect("write project");

    let output = ki2_command()
        .args([
            "netlist",
            "--format",
            "xml",
            "--output",
            report_path.to_str().expect("path string"),
            root_path.to_str().expect("path string"),
        ])
        .output()
        .expect("run ki2 netlist");
    assert!(output.status.success(), "netlist must succeed");
    let xml = fs::read_to_string(&report_path).expect("read netlist");
    assert!(
        xml.contains(r#"<net code="1" name="&lt;NO NET&gt;" class="Default">"#),
        "{xml}"
    );
    assert!(
        xml.contains("<value>&lt;NO NET&gt;|Default</value>"),
        "{xml}"
    );

    let _ = fs::remove_dir_all(dir);
}

// upstream: CONNECTION_SUBGRAPH::ResolveDrivers() GLOBAL priority — a
//   child-sheet ${NET_CLASS} global label resolves empty (current-sheet
//   Connection() miss) but still outranks local labels, and the resulting
//   "<NO NET>"-named subgraphs absorb into one project-wide net. Verified
//   against kicad-cli 10.0.0 netlist export: one "<NO NET>" net carrying
//   U1.1, U2.1 (same child, SIG1/SIG2 wires) and U3.1 (second child, SIGB
//   wire), each symbol value "<NO NET>|Default"; a hierarchical-label
//   variant likewise names "<NO NET>".
#[test]
fn netlist_child_sheet_net_class_global_merges_over_local_labels() {
    let dir = env::temp_dir().join(format!(
        "ki2_child_net_class_merge_{}",
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("clock")
            .as_nanos()
    ));
    fs::create_dir_all(&dir).expect("mkdir");
    let root_path = dir.join("root.kicad_sch");
    let child_path = dir.join("child.kicad_sch");
    let child2_path = dir.join("child2.kicad_sch");
    let project_path = dir.join("root.kicad_pro");
    let report_path = dir.join("root.xml");

    let lib_symbols = r#"(lib_symbols (symbol "Device:R" (property "Reference" "R" (id 0) (at 0 0 0) (effects (font (size 1 1)))) (property "Value" "R" (id 1) (at 0 0 0) (effects (font (size 1 1)))) (symbol "R_1_1" (pin passive line (at 0 0 180) (length 2.54) (name "1" (effects (font (size 1 1)))) (number "1" (effects (font (size 1 1))))) (pin passive line (at 10 0 0) (length 2.54) (name "2" (effects (font (size 1 1)))) (number "2" (effects (font (size 1 1))))))))"#;
    let symbol = |at: i64, uuid: &str, reference: &str, path: &str| {
        format!(
            r#"(symbol (lib_id "Device:R") (at {at} 0 0) (uuid "{uuid}") (property "Reference" "{reference}" (at {at} -2 0) (effects (font (size 1 1)))) (property "Value" "${{NET_NAME(1)}}|${{NET_CLASS(1)}}" (at {at} 2 0) (effects (font (size 1 1)))) (instances (project "probe" (path "{path}" (reference "{reference}") (unit 1)))))"#
        )
    };
    fs::write(
        &child_path,
        format!(
            r##"(kicad_sch (version 20260306) (generator "eeschema") (uuid "73d00000-0000-0000-0000-000000000009") (paper "A4")
  {lib_symbols}
  (wire (pts (xy 0 0) (xy 5 0)))
  (label "SIG1" (at 0 0 0))
  (global_label "${{NET_CLASS}}" (shape bidirectional) (at 0 0 0))
  (wire (pts (xy 15 0) (xy 20 0)))
  (global_label "OTHER" (shape bidirectional) (at 20 0 0))
  (wire (pts (xy 25 0) (xy 30 0)))
  (global_label "${{NET_CLASS}}" (shape bidirectional) (at 25 0 0))
  (label "SIG2" (at 25 0 0))
  {}
  {}
)"##,
            symbol(
                5,
                "73d00000-0000-0000-0000-000000000004",
                "U1",
                "/73d00000-0000-0000-0000-000000000002/73d00000-0000-0000-0000-000000000004"
            ),
            symbol(
                30,
                "73d00000-0000-0000-0000-000000000005",
                "U2",
                "/73d00000-0000-0000-0000-000000000002/73d00000-0000-0000-0000-000000000005"
            ),
        ),
    )
    .expect("write child");
    fs::write(
        &child2_path,
        format!(
            r##"(kicad_sch (version 20260306) (generator "eeschema") (uuid "73d00000-0000-0000-0000-00000000000a") (paper "A4")
  {lib_symbols}
  (wire (pts (xy 0 0) (xy 5 0)))
  (hierarchical_label "SIGB" (shape bidirectional) (at 0 0 0))
  (global_label "${{NET_CLASS}}" (shape bidirectional) (at 0 0 0))
  {}
)"##,
            symbol(
                5,
                "73d00000-0000-0000-0000-000000000004",
                "U3",
                "/73d00000-0000-0000-0000-000000000007/73d00000-0000-0000-0000-000000000004"
            ),
        ),
    )
    .expect("write child2");
    fs::write(&root_path, r##"(kicad_sch (version 20260306) (generator "eeschema") (uuid "73d00000-0000-0000-0000-000000000001") (paper "A4")
  (sheet (at 0 10) (size 10 10) (uuid "73d00000-0000-0000-0000-000000000002") (property "Sheetname" "A") (property "Sheetfile" "child.kicad_sch"))
  (sheet (at 30 10) (size 10 10) (uuid "73d00000-0000-0000-0000-000000000007") (property "Sheetname" "B") (property "Sheetfile" "child2.kicad_sch") (pin "SIGB" bidirectional (at 30 10 180) (effects (font (size 1 1)))))
  (sheet_instances (path "" (page "1")) (path "/73d00000-0000-0000-0000-000000000002" (page "2")) (path "/73d00000-0000-0000-0000-000000000007" (page "3"))))"##).expect("write root");
    fs::write(&project_path, r##"{ "meta": { "filename": "root.kicad_pro", "version": 1 }, "net_settings": { "classes": [{ "name": "Default", "priority": 2147483647 }], "meta": { "version": 3 }, "netclass_assignments": {}, "netclass_patterns": [] }, "sheets": [["73d00000-0000-0000-0000-000000000001", "root"]] }"##).expect("write project");

    let output = ki2_command()
        .args([
            "netlist",
            "--format",
            "xml",
            "--output",
            report_path.to_str().expect("path string"),
            root_path.to_str().expect("path string"),
        ])
        .output()
        .expect("run ki2 netlist");
    assert!(output.status.success(), "netlist must succeed");
    let xml = fs::read_to_string(&report_path).expect("read netlist");
    assert!(
        xml.contains(r#"<net code="1" name="&lt;NO NET&gt;" class="Default">"#),
        "{xml}"
    );
    for reference in ["U1", "U2", "U3"] {
        assert!(
            xml.lines().any(|line| {
                line.contains(&format!(r#"<node ref="{reference}" pin="1""#))
            }),
            "{xml}"
        );
    }
    assert_eq!(
        xml.matches("<value>&lt;NO NET&gt;|Default</value>").count(),
        3,
        "{xml}"
    );
    assert!(!xml.contains("SIG1"), "{xml}");
    assert!(!xml.contains("SIG2"), "{xml}");
    assert!(!xml.contains("SIGB"), "{xml}");

    let _ = fs::remove_dir_all(dir);
}

// upstream: SCH_SYMBOL::ResolveTextVar() operating-point branch with no
//   simulation data loaded — GetOperatingPoint returns "--" for found
//   signals (empty operating-points map), "?" for a pin the model does
//   not have, and the token grammar is the anchored OP regex (so
//   ${OPACITY} and ${OPX} also resolve, lowercase ${op} does not).
//   Verified against kicad-cli 10.0.0: netlist value
//   "--|--|?|--|--|--|--|${op}|?" and exactly one ERC unresolved marker.
#[test]
fn netlist_op_tokens_resolve_to_no_data_placeholders() {
    let dir = env::temp_dir().join(format!(
        "ki2_op_tokens_{}",
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("clock")
            .as_nanos()
    ));
    fs::create_dir_all(&dir).expect("mkdir");
    let root_path = dir.join("root.kicad_sch");
    let project_path = dir.join("root.kicad_pro");
    let report_path = dir.join("root.xml");

    fs::write(&root_path, r##"(kicad_sch (version 20260306) (generator "eeschema") (uuid "73c00000-0000-0000-0000-000000000001") (paper "A4")
  (lib_symbols (symbol "Device:R" (property "Reference" "R" (id 0) (at 0 0 0) (effects (font (size 1 1)))) (property "Value" "R" (id 1) (at 0 0 0) (effects (font (size 1 1)))) (symbol "R_1_1" (pin passive line (at 0 0 180) (length 2.54) (name "1" (effects (font (size 1 1)))) (number "1" (effects (font (size 1 1))))) (pin passive line (at 10 0 0) (length 2.54) (name "2" (effects (font (size 1 1)))) (number "2" (effects (font (size 1 1))))))))
  (symbol (lib_id "Device:R") (at 5 0 0) (uuid "73c00000-0000-0000-0000-000000000002") (property "Reference" "R1" (at 5 -2 0) (effects (font (size 1 1)))) (property "Value" "${OP}|${OP:1}|${OP:9}|${OP:power}|${OPACITY}|${OP:1.2V}|${OPX}|${op}|${OP:A}" (at 5 2 0) (effects (font (size 1 1)))) (instances (project "probe" (path "/73c00000-0000-0000-0000-000000000002" (reference "R1") (unit 1)))))
)"##).expect("write root");
    fs::write(&project_path, r##"{ "meta": { "filename": "root.kicad_pro", "version": 1 }, "net_settings": { "classes": [{ "name": "Default", "priority": 2147483647 }], "meta": { "version": 3 }, "netclass_assignments": {}, "netclass_patterns": [] }, "sheets": [["73c00000-0000-0000-0000-000000000001", "root"]] }"##).expect("write project");

    let output = ki2_command()
        .args([
            "netlist",
            "--format",
            "xml",
            "--output",
            report_path.to_str().expect("path string"),
            root_path.to_str().expect("path string"),
        ])
        .output()
        .expect("run ki2 netlist");
    assert!(output.status.success(), "netlist must succeed");
    let xml = fs::read_to_string(&report_path).expect("read netlist");
    assert!(
        xml.contains("<value>--|--|?|--|--|--|--|${op}|?</value>"),
        "{xml}"
    );

    let load = load_schematic_tree(&root_path).expect("load tree");
    let project = SchematicProject::from_load_result(load);
    let unresolved = erc::run(&project)
        .into_iter()
        .filter(|diagnostic| diagnostic.code == "erc-unresolved-variable")
        .count();
    assert_eq!(unresolved, 1);

    let _ = fs::remove_dir_all(dir);
}

// upstream: SCH_LABEL_BASE::ResolveTextVar operating-point branch —
//   Connection() with no sheet argument finds the label connection only
//   on the current (root) sheet during CLI load, so a root ${OP} driver
//   label names its net "--" (empty operating-points map) while a child
//   sheet ${OP} driver label names its net "?". Verified against
//   kicad-cli 10.0.0 netlist export (nets "--", "?", OTHER).
#[test]
fn netlist_label_op_tokens_resolve_by_current_sheet_lookup() {
    let dir = env::temp_dir().join(format!(
        "ki2_label_op_tokens_{}",
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("clock")
            .as_nanos()
    ));
    fs::create_dir_all(&dir).expect("mkdir");
    let root_path = dir.join("root.kicad_sch");
    let child_path = dir.join("child.kicad_sch");
    let project_path = dir.join("root.kicad_pro");
    let report_path = dir.join("root.xml");

    fs::write(&child_path, r##"(kicad_sch (version 20260306) (generator "eeschema") (uuid "73d00000-0000-0000-0000-000000000009") (paper "A4")
  (lib_symbols (symbol "Device:R" (property "Reference" "R" (id 0) (at 0 0 0) (effects (font (size 1 1)))) (property "Value" "R" (id 1) (at 0 0 0) (effects (font (size 1 1)))) (symbol "R_1_1" (pin passive line (at 0 0 180) (length 2.54) (name "1" (effects (font (size 1 1)))) (number "1" (effects (font (size 1 1))))) (pin passive line (at 10 0 0) (length 2.54) (name "2" (effects (font (size 1 1)))) (number "2" (effects (font (size 1 1))))))))
  (wire (pts (xy 0 0) (xy 5 0)))
  (global_label "${OP}" (shape bidirectional) (at 0 0 0))
  (wire (pts (xy 15 0) (xy 20 0)))
  (global_label "OTHER" (shape bidirectional) (at 20 0 0))
  (symbol (lib_id "Device:R") (at 5 0 0) (uuid "73d00000-0000-0000-0000-000000000004") (property "Reference" "U1" (at 5 -2 0) (effects (font (size 1 1)))) (property "Value" "10k" (at 5 2 0) (effects (font (size 1 1)))) (instances (project "probe" (path "/73d00000-0000-0000-0000-000000000002/73d00000-0000-0000-0000-000000000004" (reference "U1") (unit 1)))))
)"##).expect("write child");
    fs::write(&root_path, r##"(kicad_sch (version 20260306) (generator "eeschema") (uuid "73d00000-0000-0000-0000-000000000001") (paper "A4")
  (lib_symbols (symbol "Device:R" (property "Reference" "R" (id 0) (at 0 0 0) (effects (font (size 1 1)))) (property "Value" "R" (id 1) (at 0 0 0) (effects (font (size 1 1)))) (symbol "R_1_1" (pin passive line (at 0 0 180) (length 2.54) (name "1" (effects (font (size 1 1)))) (number "1" (effects (font (size 1 1))))) (pin passive line (at 10 0 0) (length 2.54) (name "2" (effects (font (size 1 1)))) (number "2" (effects (font (size 1 1))))))))
  (wire (pts (xy 0 0) (xy 5 0)))
  (global_label "${OP}" (shape bidirectional) (at 0 0 0))
  (wire (pts (xy 15 0) (xy 20 0)))
  (global_label "OTHER" (shape bidirectional) (at 20 0 0))
  (symbol (lib_id "Device:R") (at 5 0 0) (uuid "73d00000-0000-0000-0000-000000000005") (property "Reference" "R1" (at 5 -2 0) (effects (font (size 1 1)))) (property "Value" "10k" (at 5 2 0) (effects (font (size 1 1)))) (instances (project "probe" (path "/73d00000-0000-0000-0000-000000000005" (reference "R1") (unit 1)))))
  (sheet (at 0 10) (size 10 10) (uuid "73d00000-0000-0000-0000-000000000002") (property "Sheetname" "A") (property "Sheetfile" "child.kicad_sch"))
  (sheet_instances (path "" (page "1")) (path "/73d00000-0000-0000-0000-000000000002" (page "2"))))"##).expect("write root");
    fs::write(&project_path, r##"{ "meta": { "filename": "root.kicad_pro", "version": 1 }, "net_settings": { "classes": [{ "name": "Default", "priority": 2147483647 }], "meta": { "version": 3 }, "netclass_assignments": {}, "netclass_patterns": [] }, "sheets": [["73d00000-0000-0000-0000-000000000001", "root"]] }"##).expect("write project");

    let output = ki2_command()
        .args([
            "netlist",
            "--format",
            "xml",
            "--output",
            report_path.to_str().expect("path string"),
            root_path.to_str().expect("path string"),
        ])
        .output()
        .expect("run ki2 netlist");
    assert!(output.status.success(), "netlist must succeed");
    let xml = fs::read_to_string(&report_path).expect("read netlist");
    assert!(
        xml.contains(r#"<net code="1" name="--" class="Default">"#),
        "{xml}"
    );
    assert!(
        xml.contains(r#"<net code="2" name="?" class="Default">"#),
        "{xml}"
    );
    assert!(
        xml.contains(r#"<net code="3" name="OTHER" class="Default">"#),
        "{xml}"
    );

    let _ = fs::remove_dir_all(dir);
}

// upstream: checkNetclassDrivers sweep field reads resolve ${NET_CLASS}
//   through GetEffectiveNetClass(final connection name) with label
//   assignments cleared (patterns only), and that lookup caches the
//   patterns-only effective class for the name, which later exporter
//   reads reuse verbatim — so a Netclass field "X${NET_CLASS}" on net
//   SIG1 with pattern SIG*->FAST collects "XFAST,Default" yet the exported
//   class stays "FAST,Default". Verified against kicad-cli 10.0.0 netlist
//   export (both SIG* and /SIG* pattern variants).
#[test]
fn netlist_sweep_net_class_token_resolves_against_final_net_name() {
    let dir = env::temp_dir().join(format!(
        "ki2_sweep_net_class_token_{}",
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("clock")
            .as_nanos()
    ));
    fs::create_dir_all(&dir).expect("mkdir");
    let root_path = dir.join("root.kicad_sch");
    let project_path = dir.join("root.kicad_pro");
    let report_path = dir.join("root.xml");

    fs::write(&root_path, r##"(kicad_sch (version 20260306) (generator "eeschema") (uuid "73e00000-0000-0000-0000-000000000001") (paper "A4")
  (lib_symbols (symbol "Device:R" (property "Reference" "R" (id 0) (at 0 0 0) (effects (font (size 1 1)))) (property "Value" "R" (id 1) (at 0 0 0) (effects (font (size 1 1)))) (symbol "R_1_1" (pin passive line (at 0 0 180) (length 2.54) (name "1" (effects (font (size 1 1)))) (number "1" (effects (font (size 1 1))))) (pin passive line (at 10 0 0) (length 2.54) (name "2" (effects (font (size 1 1)))) (number "2" (effects (font (size 1 1))))))))
  (wire (pts (xy 0 0) (xy 5 0)))
  (global_label "SIG1" (shape bidirectional) (at 0 0 0))
  (label "SIG1" (at 2.5 0 0) (property "Netclass" "X${NET_CLASS}"))
  (wire (pts (xy 15 0) (xy 20 0)))
  (global_label "OTHER" (shape bidirectional) (at 20 0 0))
  (symbol (lib_id "Device:R") (at 5 0 0) (uuid "73e00000-0000-0000-0000-000000000002") (property "Reference" "R1" (at 5 -2 0) (effects (font (size 1 1)))) (property "Value" "10k" (at 5 2 0) (effects (font (size 1 1)))) (instances (project "probe" (path "/73e00000-0000-0000-0000-000000000002" (reference "R1") (unit 1)))))
)"##).expect("write root");
    fs::write(&project_path, r##"{"meta": {"filename": "root.kicad_pro", "version": 1}, "net_settings": {"classes": [{"name": "Default", "priority": 2147483647}, {"name": "FAST", "priority": 1}], "meta": {"version": 3}, "netclass_assignments": {}, "netclass_patterns": [{"netclass": "FAST", "pattern": "SIG*"}]}, "sheets": [["73e00000-0000-0000-0000-000000000001", "root"]]}"##).expect("write project");

    let output = ki2_command()
        .args([
            "netlist",
            "--format",
            "xml",
            "--output",
            report_path.to_str().expect("path string"),
            root_path.to_str().expect("path string"),
        ])
        .output()
        .expect("run ki2 netlist");
    assert!(output.status.success(), "netlist must succeed");
    let xml = fs::read_to_string(&report_path).expect("read netlist");
    assert!(
        xml.contains(r#"<net code="2" name="SIG1" class="FAST,Default">"#),
        "{xml}"
    );

    let _ = fs::remove_dir_all(dir);
}

// upstream: sweep-time cross-reference ${REF:NET_CLASS(pin)} reads
//   resolve through the pin connection's final name with assignments
//   cleared (patterns only), populating the effective-class cache for
//   that name exactly like the direct-token read — so a Netclass field
//   "X${R1:NET_CLASS(1)}" on net SIG1 (pattern SIG*->FAST) collects
//   "XFAST,Default" yet the exported class stays "FAST,Default".
//   Verified against kicad-cli 10.0.0 netlist export.
#[test]
fn netlist_sweep_cross_reference_net_class_token_resolves_patterns_only() {
    let run_case = |dir: &std::path::Path, field: &str| -> String {
        fs::write(
            dir.join("root.kicad_sch"),
            format!(
                r##"(kicad_sch (version 20260306) (generator "eeschema") (uuid "73e00000-0000-0000-0000-000000000001") (paper "A4")
  (lib_symbols (symbol "Device:R" (property "Reference" "R" (id 0) (at 0 0 0) (effects (font (size 1 1)))) (property "Value" "R" (id 1) (at 0 0 0) (effects (font (size 1 1)))) (symbol "R_1_1" (pin passive line (at 0 0 180) (length 2.54) (name "1" (effects (font (size 1 1)))) (number "1" (effects (font (size 1 1))))) (pin passive line (at 10 0 0) (length 2.54) (name "2" (effects (font (size 1 1)))) (number "2" (effects (font (size 1 1))))))))
  (wire (pts (xy 0 0) (xy 5 0)))
  (global_label "SIG1" (shape bidirectional) (at 0 0 0))
  (label "SIG1" (at 2.5 0 0) (property "Netclass" "{field}"))
  (symbol (lib_id "Device:R") (at 5 0 0) (uuid "73e00000-0000-0000-0000-000000000002") (property "Reference" "R1" (at 5 -2 0) (effects (font (size 1 1)))) (property "Value" "${{NET_NAME(1)}}|${{NET_CLASS(1)}}" (at 5 2 0) (effects (font (size 1 1)))) (instances (project "probe" (path "/73e00000-0000-0000-0000-000000000002" (reference "R1") (unit 1)))))
)"##
            ),
        )
        .expect("write root");
        fs::write(
            dir.join("root.kicad_pro"),
            r##"{"meta": {"filename": "root.kicad_pro", "version": 1}, "net_settings": {"classes": [{"name": "Default", "priority": 2147483647}, {"name": "FAST", "priority": 1}], "meta": {"version": 3}, "netclass_assignments": {}, "netclass_patterns": [{"netclass": "FAST", "pattern": "SIG*"}]}, "sheets": [["73e00000-0000-0000-0000-000000000001", "root"]]}"##,
        )
        .expect("write project");
        let report_path = dir.join("root.xml");
        let output = ki2_command()
            .args([
                "netlist",
                "--format",
                "xml",
                "--output",
                report_path.to_str().expect("path string"),
                dir.join("root.kicad_sch").to_str().expect("path string"),
            ])
            .output()
            .expect("run ki2 netlist");
        assert!(output.status.success(), "netlist must succeed");
        fs::read_to_string(&report_path).expect("read netlist")
    };
    let fresh_dir = |tag: &str| {
        let dir = env::temp_dir().join(format!(
            "ki2_sweep_xref_net_class_{tag}_{}",
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .expect("clock")
                .as_nanos()
        ));
        fs::create_dir_all(&dir).expect("mkdir");
        dir
    };

    for (tag, field) in [
        ("bare", "${R1:NET_CLASS(1)}"),
        ("prefixed", "X${R1:NET_CLASS(1)}"),
    ] {
        let dir = fresh_dir(tag);
        let xml = run_case(&dir, field);
        assert!(
            xml.contains(r#"<net code="1" name="SIG1" class="FAST,Default">"#),
            "{xml}"
        );
        assert!(xml.contains("<value>SIG1|FAST,Default</value>"), "{xml}");
        let _ = fs::remove_dir_all(&dir);
    }
}

// upstream: checkNetclassDrivers runs per net in m_net_name_to_subgraphs_map
//   (unordered_map) order — platform non-determinism (determinism.md #1,
//   retired). ki2 sweeps nets in deterministic sorted driver-name order, so
//   OTHER1 (sorted before SIG1) is swept first and its own SPECIAL label
//   assignment is appended before SIG1's cross-reference
//   ${R2:NET_CLASS(1)} read resolves OTHER1's effective class; SIG1's
//   collected netclass becomes "XSLOW,SPECIAL,Default" (an implicit class)
//   and SIG1 exports "FAST,XSLOW,SPECIAL,Default,Default" while OTHER1
//   exports "SLOW,SPECIAL,Default". The pre-retirement macOS libc++ hash
//   order swept SIG1 first (native-verified stale-cache variant
//   "SLOW,Default" / "FAST,XSLOW,Default,Default"); both variants are
//   upstream hash-order equivalence classes.
#[test]
fn netlist_sweep_cross_reference_net_class_other_net_populates_cache() {
    let dir = env::temp_dir().join(format!(
        "ki2_sweep_xref_other_net_{}",
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("clock")
            .as_nanos()
    ));
    fs::create_dir_all(&dir).expect("mkdir");
    fs::write(
        dir.join("root.kicad_sch"),
        r##"(kicad_sch (version 20260306) (generator "eeschema") (uuid "73e00000-0000-0000-0000-000000000001") (paper "A4")
  (lib_symbols (symbol "Device:R" (property "Reference" "R" (id 0) (at 0 0 0) (effects (font (size 1 1)))) (property "Value" "R" (id 1) (at 0 0 0) (effects (font (size 1 1)))) (symbol "R_1_1" (pin passive line (at 0 0 180) (length 2.54) (name "1" (effects (font (size 1 1)))) (number "1" (effects (font (size 1 1))))) (pin passive line (at 10 0 0) (length 2.54) (name "2" (effects (font (size 1 1)))) (number "2" (effects (font (size 1 1))))))))
  (wire (pts (xy 0 0) (xy 5 0)))
  (global_label "OTHER1" (shape bidirectional) (at 0 0 0))
  (label "OTHER1" (at 2.5 0 0) (property "Netclass" "SPECIAL"))
  (wire (pts (xy 20 0) (xy 25 0)))
  (global_label "SIG1" (shape bidirectional) (at 20 0 0))
  (label "SIG1" (at 22.5 0 0) (property "Netclass" "X${R2:NET_CLASS(1)}"))
  (symbol (lib_id "Device:R") (at 0 0 0) (uuid "73e00000-0000-0000-0000-000000000002") (property "Reference" "R2" (at 0 -2 0) (effects (font (size 1 1)))) (property "Value" "R2" (at 0 2 0) (effects (font (size 1 1)))) (instances (project "probe" (path "/73e00000-0000-0000-0000-000000000002" (reference "R2") (unit 1)))))
  (symbol (lib_id "Device:R") (at 20 0 0) (uuid "73e00000-0000-0000-0000-000000000003") (property "Reference" "R1" (at 20 -2 0) (effects (font (size 1 1)))) (property "Value" "R1" (at 20 2 0) (effects (font (size 1 1)))) (instances (project "probe" (path "/73e00000-0000-0000-0000-000000000003" (reference "R1") (unit 1)))))
)"##,
    )
    .expect("write root");
    fs::write(
        dir.join("root.kicad_pro"),
        r##"{"meta": {"filename": "root.kicad_pro", "version": 1}, "net_settings": {"classes": [{"name": "Default", "priority": 2147483647}, {"name": "FAST", "priority": 1}, {"name": "SLOW", "priority": 2}, {"name": "SPECIAL", "priority": 3}], "meta": {"version": 3}, "netclass_assignments": {}, "netclass_patterns": [{"netclass": "FAST", "pattern": "SIG*"}, {"netclass": "SLOW", "pattern": "OTHER*"}]}, "sheets": [["73e00000-0000-0000-0000-000000000001", "root"]]}"##,
    )
    .expect("write project");
    let report_path = dir.join("root.xml");
    let output = ki2_command()
        .args([
            "netlist",
            "--format",
            "xml",
            "--output",
            report_path.to_str().expect("path string"),
            dir.join("root.kicad_sch").to_str().expect("path string"),
        ])
        .output()
        .expect("run ki2 netlist");
    assert!(output.status.success(), "netlist must succeed");
    let xml = fs::read_to_string(&report_path).expect("read netlist");
    assert!(
        xml.contains(r#"<net code="1" name="OTHER1" class="SLOW,SPECIAL,Default">"#),
        "{xml}"
    );
    assert!(
        xml.contains(r#"<net code="2" name="SIG1" class="FAST,XSLOW,SPECIAL,Default,Default">"#),
        "{xml}"
    );
    let _ = fs::remove_dir_all(&dir);
}

// upstream: driverName() cross-reference pin-function resolution runs
//   against the just-Reset pin connection (cached Name() ""), so a
//   found ${REF:NET_CLASS(pin)} resolves to the default netclass alone
//   (no pattern merge), a pin miss resolves "<Unresolved: pin N>", and
//   a symbol miss resolves "<Unresolved: REF>" — all outranking local
//   labels as GLOBAL drivers. Verified against kicad-cli 10.0.0
//   netlist export on child-sheet variants with a "<NO NET>"->FAST
//   pattern present (found case still names "Default").
#[test]
fn netlist_cross_reference_net_class_driver_naming() {
    let lib_symbols = r#"(lib_symbols (symbol "Device:R" (property "Reference" "R" (id 0) (at 0 0 0) (effects (font (size 1 1)))) (property "Value" "R" (id 1) (at 0 0 0) (effects (font (size 1 1)))) (symbol "R_1_1" (pin passive line (at 0 0 180) (length 2.54) (name "1" (effects (font (size 1 1)))) (number "1" (effects (font (size 1 1))))) (pin passive line (at 10 0 0) (length 2.54) (name "2" (effects (font (size 1 1)))) (number "2" (effects (font (size 1 1))))))))"#;
    let run_case = |dir: &std::path::Path, global_text: &str| -> String {
        fs::write(
            dir.join("child.kicad_sch"),
            format!(
                r##"(kicad_sch (version 20260306) (generator "eeschema") (uuid "73f00000-0000-0000-0000-000000000009") (paper "A4")
  {lib_symbols}
  (wire (pts (xy 0 0) (xy 5 0)))
  (label "SIG1" (at 0 0 0))
  (global_label "{global_text}" (shape bidirectional) (at 0 0 0))
  (symbol (lib_id "Device:R") (at 5 0 0) (uuid "73f00000-0000-0000-0000-000000000004") (property "Reference" "U1" (at 5 -2 0) (effects (font (size 1 1)))) (property "Value" "${{NET_NAME(1)}}|${{NET_CLASS(1)}}" (at 5 2 0) (effects (font (size 1 1)))) (instances (project "probe" (path "/73f00000-0000-0000-0000-000000000002/73f00000-0000-0000-0000-000000000004" (reference "U1") (unit 1)))))
)"##
            ),
        )
        .expect("write child");
        fs::write(
            dir.join("root.kicad_sch"),
            r##"(kicad_sch (version 20260306) (generator "eeschema") (uuid "73f00000-0000-0000-0000-000000000001") (paper "A4")
  (sheet (at 0 10) (size 10 10) (uuid "73f00000-0000-0000-0000-000000000002") (property "Sheetname" "A") (property "Sheetfile" "child.kicad_sch"))
  (sheet_instances (path "" (page "1")) (path "/73f00000-0000-0000-0000-000000000002" (page "2"))))"##,
        )
        .expect("write root");
        fs::write(
            dir.join("root.kicad_pro"),
            r##"{ "meta": { "filename": "root.kicad_pro", "version": 1 }, "net_settings": { "classes": [{ "name": "Default", "priority": 2147483647 }, { "name": "FAST", "priority": 10 }], "meta": { "version": 3 }, "netclass_assignments": {}, "netclass_patterns": [{ "pattern": "<NO NET>", "netclass": "FAST" }] }, "sheets": [["73f00000-0000-0000-0000-000000000001", "root"]] }"##,
        )
        .expect("write project");
        let report_path = dir.join("root.xml");
        let output = ki2_command()
            .args([
                "netlist",
                "--format",
                "xml",
                "--output",
                report_path.to_str().expect("path string"),
                dir.join("root.kicad_sch").to_str().expect("path string"),
            ])
            .output()
            .expect("run ki2 netlist");
        assert!(output.status.success(), "netlist must succeed");
        fs::read_to_string(&report_path).expect("read netlist")
    };
    let fresh_dir = |tag: &str| {
        let dir = env::temp_dir().join(format!(
            "ki2_xref_net_class_{tag}_{}",
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .expect("clock")
                .as_nanos()
        ));
        fs::create_dir_all(&dir).expect("mkdir");
        dir
    };

    let dir = fresh_dir("found");
    let xml = run_case(&dir, "${U1:NET_CLASS(1)}");
    assert!(xml.contains(r#"name="Default" class="Default""#), "{xml}");
    assert!(xml.contains("<value>Default|Default</value>"), "{xml}");
    assert!(!xml.contains("SIG1"), "{xml}");
    let _ = fs::remove_dir_all(&dir);

    let dir = fresh_dir("pinmiss");
    let xml = run_case(&dir, "${U1:NET_CLASS(9)}");
    assert!(
        xml.contains(r#"name="&lt;Unresolved: pin 9&gt;" class="Default""#),
        "{xml}"
    );
    assert!(!xml.contains("SIG1"), "{xml}");
    let _ = fs::remove_dir_all(&dir);

    let dir = fresh_dir("symmiss");
    let xml = run_case(&dir, "${R1:NET_CLASS(1)}");
    assert!(
        xml.contains(r#"name="&lt;Unresolved: R1&gt;" class="Default""#),
        "{xml}"
    );
    assert!(!xml.contains("SIG1"), "{xml}");
    let _ = fs::remove_dir_all(&dir);
}

// upstream: driverName() NET_NAME/SHORT_NET_NAME resolution at
//   ResolveDrivers time — direct ${NET_NAME} reads the label's
//   just-Reset connection Name() ("<NO NET>" on root, "" on child via
//   the current-sheet miss), ${SHORT_NET_NAME} reads LocalName() "",
//   and ${REF:NET_NAME(pin)} reads the pin connection's cached
//   Name() ("<sheetpath><NO NET>", or the global-power value). All
//   outrank local labels as GLOBAL drivers. Verified against
//   kicad-cli 10.0.0 netlist export; the XML <value> assertions also
//   cover the exporter's UnescapeString of field values.
#[test]
fn netlist_net_name_driver_tokens_resolve_at_driver_time() {
    let lib_symbols = r#"(lib_symbols (symbol "Device:R" (property "Reference" "R" (id 0) (at 0 0 0) (effects (font (size 1 1)))) (property "Value" "R" (id 1) (at 0 0 0) (effects (font (size 1 1)))) (symbol "R_1_1" (pin passive line (at 0 0 180) (length 2.54) (name "1" (effects (font (size 1 1)))) (number "1" (effects (font (size 1 1))))) (pin passive line (at 10 0 0) (length 2.54) (name "2" (effects (font (size 1 1)))) (number "2" (effects (font (size 1 1))))))))"#;
    let symbol = |at: i64, uuid: &str, reference: &str, path: &str| {
        format!(
            r#"(symbol (lib_id "Device:R") (at {at} 0 0) (uuid "{uuid}") (property "Reference" "{reference}" (at {at} -2 0) (effects (font (size 1 1)))) (property "Value" "${{NET_NAME(1)}}" (at {at} 2 0) (effects (font (size 1 1)))) (instances (project "probe" (path "{path}" (reference "{reference}") (unit 1)))))"#
        )
    };
    let export = |dir: &std::path::Path| -> String {
        let report_path = dir.join("root.xml");
        let output = ki2_command()
            .args([
                "netlist",
                "--format",
                "xml",
                "--output",
                report_path.to_str().expect("path string"),
                dir.join("root.kicad_sch").to_str().expect("path string"),
            ])
            .output()
            .expect("run ki2 netlist");
        assert!(output.status.success(), "netlist must succeed");
        fs::read_to_string(&report_path).expect("read netlist")
    };
    let fresh_dir = |tag: &str| {
        let dir = env::temp_dir().join(format!(
            "ki2_net_name_driver_{tag}_{}",
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .expect("clock")
                .as_nanos()
        ));
        fs::create_dir_all(&dir).expect("mkdir");
        dir
    };
    let project = |dir: &std::path::Path, root_uuid: &str| {
        fs::write(
            dir.join("root.kicad_pro"),
            format!(
                r##"{{ "meta": {{ "filename": "root.kicad_pro", "version": 1 }}, "net_settings": {{ "classes": [{{ "name": "Default", "priority": 2147483647 }}], "meta": {{ "version": 3 }}, "netclass_assignments": {{}}, "netclass_patterns": [] }}, "sheets": [["{root_uuid}", "root"]] }}"##
            ),
        )
        .expect("write project");
    };

    // Child-sheet direct ${NET_NAME}: resolves "" and merges under
    // "<NO NET>" over the local label.
    let dir = fresh_dir("child_direct");
    fs::write(
        dir.join("child.kicad_sch"),
        format!(
            r##"(kicad_sch (version 20260306) (generator "eeschema") (uuid "73f10000-0000-0000-0000-000000000009") (paper "A4")
  {lib_symbols}
  (wire (pts (xy 0 0) (xy 5 0)))
  (label "SIG1" (at 0 0 0))
  (global_label "${{NET_NAME}}" (shape bidirectional) (at 0 0 0))
  {}
)"##,
            symbol(
                5,
                "73f10000-0000-0000-0000-000000000004",
                "U1",
                "/73f10000-0000-0000-0000-000000000002/73f10000-0000-0000-0000-000000000004"
            )
        ),
    )
    .expect("write child");
    fs::write(
        dir.join("root.kicad_sch"),
        r##"(kicad_sch (version 20260306) (generator "eeschema") (uuid "73f10000-0000-0000-0000-000000000001") (paper "A4")
  (sheet (at 0 10) (size 10 10) (uuid "73f10000-0000-0000-0000-000000000002") (property "Sheetname" "A") (property "Sheetfile" "child.kicad_sch"))
  (sheet_instances (path "" (page "1")) (path "/73f10000-0000-0000-0000-000000000002" (page "2"))))"##,
    )
    .expect("write root");
    project(&dir, "73f10000-0000-0000-0000-000000000001");
    let xml = export(&dir);
    assert!(
        xml.contains(r#"name="&lt;NO NET&gt;" class="Default""#),
        "{xml}"
    );
    assert!(!xml.contains("SIG1"), "{xml}");
    let _ = fs::remove_dir_all(&dir);

    // Root-sheet cross-reference ${R1:NET_NAME(1)}: pin connection
    // cached name "/<NO NET>" wins over the local label; the symbol
    // value resolves through the final net and the XML exporter
    // unescapes it.
    let dir = fresh_dir("root_xref");
    fs::write(
        dir.join("root.kicad_sch"),
        format!(
            r##"(kicad_sch (version 20260306) (generator "eeschema") (uuid "73f10000-0000-0000-0000-000000000001") (paper "A4")
  {lib_symbols}
  (wire (pts (xy 0 0) (xy 5 0)))
  (label "SIG1" (at 0 0 0))
  (global_label "${{R1:NET_NAME(1)}}" (shape bidirectional) (at 0 0 0))
  {}
)"##,
            symbol(
                5,
                "73f10000-0000-0000-0000-000000000004",
                "R1",
                "/73f10000-0000-0000-0000-000000000004"
            )
        ),
    )
    .expect("write root");
    project(&dir, "73f10000-0000-0000-0000-000000000001");
    let xml = export(&dir);
    assert!(
        xml.contains(r#"name="/&lt;NO NET&gt;" class="Default""#),
        "{xml}"
    );
    assert!(xml.contains("<value>/&lt;NO NET&gt;</value>"), "{xml}");
    assert!(!xml.contains("SIG1"), "{xml}");
    let _ = fs::remove_dir_all(&dir);
}

// upstream: CONNECTION_SUBGRAPH::ResolveDrivers() GLOBAL priority on
//   bus-entry components — a wire-side ${NET_CLASS} global label
//   outranks the local label and the bus-member rename: on a child
//   sheet it resolves empty and names the net "<NO NET>"; on the root
//   sheet of a named vector bus it resolves the reset-connection
//   class and names the net "Default". Verified against kicad-cli
//   10.0.0 netlist export on both variants (bus named BUS1 / DATA[0..3]
//   with a Netclass FAST field, entry wire carrying the local label).
#[test]
fn netlist_net_class_global_wins_on_bus_entry_wire_side() {
    let lib_symbols = r#"(lib_symbols (symbol "Device:R" (property "Reference" "R" (id 0) (at 0 0 0) (effects (font (size 1 1)))) (property "Value" "R" (id 1) (at 0 0 0) (effects (font (size 1 1)))) (symbol "R_1_1" (pin passive line (at 0 0 180) (length 2.54) (name "1" (effects (font (size 1 1)))) (number "1" (effects (font (size 1 1))))) (pin passive line (at 10 0 0) (length 2.54) (name "2" (effects (font (size 1 1)))) (number "2" (effects (font (size 1 1))))))))"#;
    let symbol = |x: i64, y: i64, uuid: &str, reference: &str, path: &str| {
        format!(
            r#"(symbol (lib_id "Device:R") (at {x} {y} 0) (uuid "{uuid}") (property "Reference" "{reference}" (at {x} {} 0) (effects (font (size 1 1)))) (property "Value" "${{NET_NAME(1)}}|${{NET_CLASS(1)}}" (at {x} {} 0) (effects (font (size 1 1)))) (instances (project "probe" (path "{path}" (reference "{reference}") (unit 1)))))"#,
            y - 2,
            y + 2
        )
    };
    let run = |dir: &std::path::Path| -> String {
        let root_path = dir.join("root.kicad_sch");
        let report_path = dir.join("root.xml");
        let output = ki2_command()
            .args([
                "netlist",
                "--format",
                "xml",
                "--output",
                report_path.to_str().expect("path string"),
                root_path.to_str().expect("path string"),
            ])
            .output()
            .expect("run ki2 netlist");
        assert!(output.status.success(), "netlist must succeed");
        fs::read_to_string(&report_path).expect("read netlist")
    };

    // Child-sheet variant: named bus, wire-side ${NET_CLASS} global.
    let dir = env::temp_dir().join(format!(
        "ki2_net_class_bus_child_{}",
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("clock")
            .as_nanos()
    ));
    fs::create_dir_all(&dir).expect("mkdir");
    fs::write(
        dir.join("child.kicad_sch"),
        format!(
            r##"(kicad_sch (version 20260306) (generator "eeschema") (uuid "73e00000-0000-0000-0000-000000000009") (paper "A4")
  {lib_symbols}
  (bus (pts (xy 0 0) (xy 20 0)))
  (global_label "BUS1" (shape bidirectional) (at 0 0 0))
  (bus_entry (at 10 0) (size 0 3))
  (wire (pts (xy 10 3) (xy 15 3)))
  (label "SIG1" (at 15 3 0))
  (global_label "${{NET_CLASS}}" (shape bidirectional) (at 15 3 0))
  {}
)"##,
            symbol(
                15,
                3,
                "73e00000-0000-0000-0000-000000000004",
                "U1",
                "/73e00000-0000-0000-0000-000000000002/73e00000-0000-0000-0000-000000000004"
            )
        ),
    )
    .expect("write child");
    fs::write(
        dir.join("root.kicad_sch"),
        r##"(kicad_sch (version 20260306) (generator "eeschema") (uuid "73e00000-0000-0000-0000-000000000001") (paper "A4")
  (sheet (at 0 10) (size 10 10) (uuid "73e00000-0000-0000-0000-000000000002") (property "Sheetname" "A") (property "Sheetfile" "child.kicad_sch"))
  (sheet_instances (path "" (page "1")) (path "/73e00000-0000-0000-0000-000000000002" (page "2"))))"##,
    )
    .expect("write root");
    fs::write(
        dir.join("root.kicad_pro"),
        r##"{ "meta": { "filename": "root.kicad_pro", "version": 1 }, "net_settings": { "classes": [{ "name": "Default", "priority": 2147483647 }], "meta": { "version": 3 }, "netclass_assignments": {}, "netclass_patterns": [] }, "sheets": [["73e00000-0000-0000-0000-000000000001", "root"]] }"##,
    )
    .expect("write project");
    let xml = run(&dir);
    assert!(
        xml.contains(r#"name="&lt;NO NET&gt;" class="Default""#),
        "{xml}"
    );
    assert!(!xml.contains("SIG1"), "{xml}");
    let _ = fs::remove_dir_all(&dir);

    // Root-sheet variant: named vector bus with Netclass FAST field.
    let dir = env::temp_dir().join(format!(
        "ki2_net_class_bus_root_{}",
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("clock")
            .as_nanos()
    ));
    fs::create_dir_all(&dir).expect("mkdir");
    fs::write(
        dir.join("root.kicad_sch"),
        format!(
            r##"(kicad_sch (version 20260306) (generator "eeschema") (uuid "71615000-0000-0000-0000-000000000331") (paper "A4")
  {lib_symbols}
  (bus (pts (xy 0 0) (xy 10 0)))
  (global_label "DATA[0..3]" (shape input) (at 10 0 0) (property "Netclass" "FAST"))
  (bus_entry (at 0 0) (size -5 5))
  (wire (pts (xy -5 5) (xy -10 5)))
  (global_label "${{NET_CLASS}}" (shape input) (at -10 5 0))
  {}
  (sheet_instances (path "" (page "1"))))"##,
            symbol(
                -10,
                5,
                "71615000-0000-0000-0000-000000000005",
                "R1",
                "/71615000-0000-0000-0000-000000000005"
            )
        ),
    )
    .expect("write root");
    fs::write(
        dir.join("root.kicad_pro"),
        r##"{ "meta": { "filename": "root.kicad_pro", "version": 1 }, "net_settings": { "classes": [{ "name": "Default", "priority": 2147483647 }, { "name": "FAST", "priority": 10 }], "meta": { "version": 3 }, "netclass_assignments": {}, "netclass_patterns": [] }, "sheets": [["71615000-0000-0000-0000-000000000331", "root"]] }"##,
    )
    .expect("write project");
    let xml = run(&dir);
    assert!(xml.contains(r#"name="Default" class="Default""#), "{xml}");
    assert!(xml.contains("<value>Default|Default</value>"), "{xml}");
    let _ = fs::remove_dir_all(&dir);
}

// upstream: NETLIST_EXPORTER_XML::makeNets() reads the net record class
//   from the first driver-bearing subgraph's driver item via
//   SCH_ITEM::GetEffectiveNetClass() with no sheet argument, resolving
//   Connection() on the current sheet (root during CLI export). A
//   child-sheet driver therefore exports class "Default" even when the
//   sweep assigned a class (pin NET_CLASS values still read the sweep
//   class through their own sheet path); a root+child global net takes
//   the root driver's effective class. Verified against kicad-cli
//   10.0.0 netlist export (xml and kicadsexpr probes).
#[test]
fn netlist_export_class_falls_back_to_default_for_child_sheet_driver() {
    let dir = env::temp_dir().join(format!(
        "ki2_export_class_child_driver_{}",
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("clock")
            .as_nanos()
    ));
    fs::create_dir_all(&dir).expect("mkdir");
    let root_path = dir.join("root.kicad_sch");
    let child_path = dir.join("child.kicad_sch");
    let project_path = dir.join("root.kicad_pro");
    let report_path = dir.join("root.xml");

    let lib_symbols = r#"(lib_symbols (symbol "Device:R" (property "Reference" "R" (id 0) (at 0 0 0) (effects (font (size 1 1)))) (property "Value" "R" (id 1) (at 0 0 0) (effects (font (size 1 1)))) (symbol "R_1_1" (pin passive line (at 0 0 180) (length 2.54) (name "1" (effects (font (size 1 1)))) (number "1" (effects (font (size 1 1))))) (pin passive line (at 10 0 0) (length 2.54) (name "2" (effects (font (size 1 1)))) (number "2" (effects (font (size 1 1))))))))"#;
    let symbol = |at: i64, uuid: &str, reference: &str, path: &str| {
        format!(
            r#"(symbol (lib_id "Device:R") (at {at} 0 0) (uuid "{uuid}") (property "Reference" "{reference}" (at {at} -2 0) (effects (font (size 1 1)))) (property "Value" "${{NET_NAME(1)}}|${{NET_CLASS(1)}}" (at {at} 2 0) (effects (font (size 1 1)))) (instances (project "probe" (path "{path}" (reference "{reference}") (unit 1)))))"#
        )
    };
    fs::write(
        &child_path,
        format!(
            r##"(kicad_sch (version 20260306) (generator "eeschema") (uuid "71600000-0000-0000-0000-000000000333") (paper "A4")
  {lib_symbols}
  (wire (pts (xy 0 0) (xy 10 0)))
  (directive_label "D" (shape dot) (at 5 0 0) (property "Netclass" "SLOW"))
  (label "SIGC" (at 0 0 0))
  (wire (pts (xy 20 0) (xy 30 0)))
  (global_label "G1" (shape bidirectional) (at 20 0 0))
  {}
  {}
)"##,
            symbol(
                10,
                "71600000-0000-0000-0000-000000000005",
                "U1",
                "/71600000-0000-0000-0000-000000000332/71600000-0000-0000-0000-000000000005"
            ),
            symbol(
                30,
                "71600000-0000-0000-0000-000000000007",
                "U2",
                "/71600000-0000-0000-0000-000000000332/71600000-0000-0000-0000-000000000007"
            ),
        ),
    )
    .expect("write child");
    fs::write(
        &root_path,
        format!(
            r##"(kicad_sch (version 20260306) (generator "eeschema") (uuid "71600000-0000-0000-0000-000000000331") (paper "A4")
  {lib_symbols}
  (wire (pts (xy 0 0) (xy 5 0)))
  (directive_label "D" (shape dot) (at 2 0 0) (property "Netclass" "FAST"))
  (global_label "G1" (shape bidirectional) (at 0 0 0))
  {}
  (wire (pts (xy 20 0) (xy 30 0)))
  (label "SIGR" (at 20 0 0))
  (directive_label "D" (shape dot) (at 25 0 0) (property "Netclass" "FAST"))
  {}
  (sheet (at 0 10) (size 10 10) (uuid "71600000-0000-0000-0000-000000000332") (property "Sheetname" "A") (property "Sheetfile" "child.kicad_sch"))
  (sheet_instances (path "" (page "1")) (path "/71600000-0000-0000-0000-000000000332" (page "2"))))"##,
            symbol(
                5,
                "71600000-0000-0000-0000-000000000006",
                "R1",
                "/71600000-0000-0000-0000-000000000006"
            ),
            symbol(
                30,
                "71600000-0000-0000-0000-000000000008",
                "R2",
                "/71600000-0000-0000-0000-000000000008"
            ),
        ),
    )
    .expect("write root");
    fs::write(&project_path, r##"{ "meta": { "filename": "root.kicad_pro", "version": 1 }, "net_settings": { "classes": [{ "name": "Default", "priority": 2147483647 }, { "name": "FAST", "priority": 10 }, { "name": "SLOW", "priority": 11 }], "meta": { "version": 3 }, "netclass_assignments": {}, "netclass_patterns": [] }, "sheets": [["71600000-0000-0000-0000-000000000331", "root"]] }"##).expect("write project");

    let output = ki2_command()
        .args([
            "netlist",
            "--format",
            "xml",
            "--output",
            report_path.to_str().expect("path string"),
            root_path.to_str().expect("path string"),
        ])
        .output()
        .expect("run ki2 netlist");
    assert!(output.status.success(), "netlist must succeed");
    let xml = fs::read_to_string(&report_path).expect("read netlist");
    // Root+child global net: the root subgraph's driver resolves on the
    // current (root) sheet, so the record carries the sweep union from
    // the root directive (the child G1 wire carries no directive).
    assert!(
        xml.contains(r#"name="G1" class="FAST,Default""#),
        "{xml}"
    );
    assert!(xml.contains("<value>G1|FAST,Default</value>"), "{xml}");
    // Root local net: driver on the root sheet, effective class applies.
    assert!(
        xml.contains(r#"name="/SIGR" class="FAST,Default""#),
        "{xml}"
    );
    // Child local net: the first driver-bearing subgraph is on the
    // child sheet, so the exporter class falls back to the default
    // netclass alone even though the sweep assigned SLOW (the pin
    // NET_CLASS value still reads SLOW,Default via its sheet path).
    assert!(
        xml.contains(r#"name="/A/SIGC" class="Default""#),
        "{xml}"
    );
    assert!(
        xml.contains("<value>/A/SIGC|SLOW,Default</value>"),
        "{xml}"
    );

    let _ = fs::remove_dir_all(dir);
}

// upstream: CONNECTION_SUBGRAPH::driverName() during ResolveDrivers —
//   a driver label whose text contains ${NET_CLASS} resolves the token
//   against its just-Reset connection (cached Name() "<NO NET>"), so the
//   net is named after the "<NO NET>" effective class (pattern matches
//   plus Default) BEFORE the checkNetclassDrivers sweep assigns the
//   field-derived FAST class. Verified against kicad-cli 10.0.0 netlist
//   export: field variant -> name "Default", class "FAST,Default";
//   wildcard-pattern variant -> name "FAST,Default".
#[test]
fn netlist_netclass_token_in_driver_label_names_net_before_sweep() {
    let dir = env::temp_dir().join(format!(
        "ki2_netclass_driver_name_{}",
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("clock")
            .as_nanos()
    ));
    fs::create_dir_all(&dir).expect("mkdir");
    let root_path = dir.join("root.kicad_sch");
    let project_path = dir.join("root.kicad_pro");
    let report_path = dir.join("root.xml");

    let schematic = r#"(kicad_sch
  (version 20260306)
  (generator "eeschema")
  (uuid "73610000-0000-0000-0000-000000000001")
  (paper "A4")
  (lib_symbols
    (symbol "Device:R"
      (property "Reference" "R" (id 0) (at 0 0 0) (effects (font (size 1 1))))
      (property "Value" "R" (id 1) (at 0 0 0) (effects (font (size 1 1))))
      (symbol "R_1_1"
        (pin passive line (at 0 0 180) (length 2.54)
          (name "~" (effects (font (size 1 1))))
          (number "1" (effects (font (size 1 1)))))
        (pin passive line (at 10 0 0) (length 2.54)
          (name "~" (effects (font (size 1 1))))
          (number "2" (effects (font (size 1 1))))))))
  (wire (pts (xy 0 0) (xy 5 0)))
  (global_label "${NET_CLASS}" (shape bidirectional) (at 0 0 0))
  (label "SIG" (at 2.5 0 0)
    (property "Netclass" "FAST"))
  (wire (pts (xy 15 0) (xy 20 0)))
  (global_label "OTHER" (shape bidirectional) (at 20 0 0))
  (symbol
    (lib_id "Device:R")
    (at 5 0 0)
    (property "Reference" "R1" (at 5 -2 0) (effects (font (size 1 1))))
    (property "Value" "10k" (at 5 2 0) (effects (font (size 1 1)))))
)"#;
    fs::write(&root_path, schematic).expect("write root");

    let run_netlist = |patterns: &str| -> String {
        fs::write(
            &project_path,
            format!(
                r#"{{
  "meta": {{ "filename": "root.kicad_pro", "version": 1 }},
  "net_settings": {{
    "classes": [
      {{ "name": "Default", "priority": 2147483647 }},
      {{ "name": "FAST", "priority": 1 }}
    ],
    "meta": {{ "version": 3 }},
    "netclass_assignments": {{}},
    "netclass_patterns": {patterns}
  }},
  "sheets": [["73610000-0000-0000-0000-000000000001", "root"]]
}}"#
            ),
        )
        .expect("write project");
        let output = ki2_command()
            .args([
                "netlist",
                "--format",
                "xml",
                "--output",
                report_path.to_str().expect("path string"),
                root_path.to_str().expect("path string"),
            ])
            .output()
            .expect("run ki2 netlist");
        assert!(output.status.success(), "netlist must succeed");
        fs::read_to_string(&report_path).expect("read netlist")
    };

    // Field-assigned FAST: naming sees only the default class; the sweep
    // still assigns FAST to the resulting "/Default" net.
    let xml = run_netlist("[]");
    assert!(
        xml.contains(r#"<net code="1" name="Default" class="FAST,Default">"#),
        "{xml}"
    );
    assert!(
        xml.contains(r#"<net code="2" name="OTHER" class="Default">"#),
        "{xml}"
    );

    // Wildcard pattern assignment: the "<NO NET>" effective class is
    // FAST+Default, so the net is named after the combined class.
    let xml = run_netlist(r#"[{"netclass": "FAST", "pattern": "*"}]"#);
    assert!(
        xml.contains(r#"<net code="1" name="FAST,Default" class="FAST,Default">"#),
        "{xml}"
    );
    assert!(
        xml.contains(r#"<net code="2" name="OTHER" class="FAST,Default">"#),
        "{xml}"
    );

    let _ = fs::remove_dir_all(dir);
}

#[test]
fn power_style_reference_updates_symbol_netlist_state() {
    let src = r##"(kicad_sch
  (version 20260306)
  (generator "eeschema")
  (uuid "62000000-0000-0000-0000-000000000006")
  (symbol
    (lib_id "power:GND")
    (property "Reference" "#PWR01")))"##;
    let path = temp_schematic("symbol_in_netlist_from_reference", src);
    let schematic = parse_schematic_file(Path::new(&path)).expect("must parse");
    let symbol = schematic
        .screen
        .items
        .iter()
        .find_map(|item| match item {
            SchItem::Symbol(symbol) => Some(symbol),
            _ => None,
        })
        .expect("symbol");

    assert_eq!(symbol.prefix, "#PWR");
    assert!(!symbol.in_netlist);

    let _ = fs::remove_file(path);
}

#[test]
fn netlist_reused_sheet_values_use_shared_last_instance_text() {
    // upstream: SCH_SYMBOL_INSTANCE::m_Value is legacy do-not-use; the
    //   shown Value is the shared field text, set by the parser from
    //   per-symbol instance tokens in file order (last wins), so both
    //   occurrences of a reused screen export the last instance value
    //   even though their instance values differ. Native-verified with
    //   kicad-cli 10.0.0 netlist export (probe190 both orders) and BOM
    //   rule-area exclusion (both occurrences excluded when the shared
    //   long value's field box enters the area).
    let dir = env::temp_dir().join(format!(
        "ki2_reused_shared_value_{}",
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("clock")
            .as_nanos()
    ));
    fs::create_dir_all(&dir).expect("mkdir");
    let root_path = dir.join("root.kicad_sch");
    let output_path = dir.join("root.xml");
    let child_src = r#"(kicad_sch
  (version 20260306)
  (generator "eeschema")
  (uuid "74000000-0000-0000-0000-000000000002")
  (paper "A4")
  (lib_symbols
    (symbol "TEST:R"
      (property "Reference" "R" (id 0) (at 0 0 0) (effects (font (size 1 1))))
      (property "Value" "R" (id 1) (at 0 0 0) (effects (font (size 1 1))))
      (symbol "R_1_1"
        (pin passive line (at 5.08 0 0) (length 2.54) (name "1" (effects (font (size 1 1)))) (number "1" (effects (font (size 1 1))))))))
  (symbol (lib_id "TEST:R") (at 42 10 0) (unit 1) (uuid "74000000-0000-0000-0000-0000000000a1")
    (property "Reference" "R?" (id 0) (at 42 8 0) (effects (font (size 1 1))))
    (property "Value" "x" (id 1) (at 45 10 0) (effects (font (size 1.27 1.27)) (justify right)))
    (instances (project "probe" (path "/74000000-0000-0000-0000-000000000001/74000000-0000-0000-0000-0000000000b1" (reference "R1") (unit 1) (value "y")) (path "/74000000-0000-0000-0000-000000000001/74000000-0000-0000-0000-0000000000b2" (reference "R2") (unit 1) (value "VERYLONGVALUESTRINGGGGGGGGG")))))
)"#;
    let root_src = r#"(kicad_sch
  (version 20260306)
  (generator "eeschema")
  (uuid "74000000-0000-0000-0000-000000000001")
  (paper "A4")
  (sheet (at 10 10) (size 15 15) (uuid "74000000-0000-0000-0000-0000000000b1")
    (property "Sheetname" "A" (at 10 10 0) (effects (font (size 1 1))))
    (property "Sheetfile" "child.kicad_sch" (at 10 10 0) (effects (font (size 1 1)))))
  (sheet (at 40 10) (size 15 15) (uuid "74000000-0000-0000-0000-0000000000b2")
    (property "Sheetname" "B" (at 40 10 0) (effects (font (size 1 1))))
    (property "Sheetfile" "child.kicad_sch" (at 40 10 0) (effects (font (size 1 1)))))
  (sheet_instances (path "" (page "1")) (path "/74000000-0000-0000-0000-0000000000b1" (page "2")) (path "/74000000-0000-0000-0000-0000000000b2" (page "3")))
)"#;
    fs::write(dir.join("child.kicad_sch"), child_src).expect("write child");
    fs::write(&root_path, root_src).expect("write root");

    let output = ki2_command()
        .args([
            "netlist",
            "--format",
            "xml",
            "--output",
            output_path.to_str().expect("path string"),
            root_path.to_str().expect("path string"),
        ])
        .output()
        .expect("run ki2 netlist");
    assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
    let xml = fs::read_to_string(&output_path).expect("read netlist");
    assert_eq!(
        xml.matches("<value>VERYLONGVALUESTRINGGGGGGGGG</value>").count(),
        2,
        "{xml}"
    );
    assert!(xml.contains(r#"<comp ref="R1">"#), "{xml}");
    assert!(xml.contains(r#"<comp ref="R2">"#), "{xml}");

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn cli_netlist_root_sheetfile_is_relative_to_cwd_without_project() {
    let path = temp_schematic(
        "cli_netlist_root_sheetfile",
        r#"(kicad_sch
  (version 20260306)
  (generator "ki2")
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
    (at 0 0 0)
    (property "Reference" "R1" (at 0 0 0) (effects (font (size 1 1))))
    (property "Value" "10k" (at 0 0 0) (effects (font (size 1 1))))))"#,
    );
    let report_path = path.with_extension("xml");
    let output = ki2_command()
        .args([
            "netlist",
            path.to_str().expect("path string"),
            "--format",
            "xml",
        ])
        .output()
        .expect("run ki2 netlist");
    assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
    let report = fs::read_to_string(&report_path).expect("read netlist");

    fn components(path: &Path) -> Vec<String> {
        path.components()
            .map(|c| c.as_os_str().to_string_lossy().into_owned())
            .collect()
    }
    let target = components(&fs::canonicalize(&path).expect("canonical schematic"));
    let cwd = components(&env::current_dir().expect("cwd"));
    let mut common = 0;
    while common < target.len().min(cwd.len()) && target[common] == cwd[common] {
        common += 1;
    }
    let mut expected: Vec<String> = vec!["..".to_string(); cwd.len() - common];
    expected.extend(target[common..].iter().cloned());
    let expected = expected.join("/");
    assert!(
        report.contains(&format!("<property name=\"Sheetfile\" value=\"{expected}\"/>")),
        "expected Sheetfile={expected} in:\n{report}"
    );

    let _ = fs::remove_file(path);
    let _ = fs::remove_file(report_path);
}

#[test]
fn netlist_explicit_jumper_selects_first_pin_by_number() {
    // upstream CONNECTION_GRAPH::updateSymbolConnectivity(): explicit jumper
    // groups resolve each number through SCH_SYMBOL::GetPin(number), the first
    // child in m_pins across all units. With duplicate numbers across units 1/2
    // and a unit-2 placement, the group links the unit-1-bound pins (unexported),
    // so the unit-2 pins keep separate nets. Verified against kicad-cli netlist.
    let dir = env::temp_dir().join(format!(
        "ki2_jumper_first_pin_{}",
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("clock")
            .as_nanos()
    ));
    fs::create_dir_all(&dir).expect("mkdir");
    let pin = |at: &str, ang: i32, name: &str, num: &str| {
        format!(
            "(pin passive line (at {at} {ang}) (length 1.27) (name \"{name}\" (effects (font (size 1.27 1.27)))) (number \"{num}\" (effects (font (size 1.27 1.27)))))"
        )
    };
    fs::write(
        dir.join("up.kicad_sym"),
        format!(
            "(kicad_symbol_lib\n\t(version 20251024)\n\t(generator \"kicad_symbol_editor\")\n\t(generator_version \"10.0\")\n\t(symbol \"DUP2\"\n\t\t(duplicate_pin_numbers_are_jumpers no)\n\t\t(jumper_pin_groups (\"1\" \"2\"))\n\t\t(property \"Reference\" \"U\" (id 0) (at -2.54 2.54 0) (effects (font (size 1.27 1.27))))\n\t\t(property \"Value\" \"DUP2\" (id 1) (at -2.54 -2.54 0) (effects (font (size 1.27 1.27))))\n\t\t(property \"Footprint\" \"\" (id 2) (at 0 0 0) (hide yes) (effects (font (size 1.27 1.27))))\n\t\t(property \"Datasheet\" \"\" (id 3) (at 0 0 0) (hide yes) (effects (font (size 1.27 1.27))))\n\t\t(symbol \"DUP2_1_1\"\n\t\t\t{}\n\t\t\t{}\n\t\t)\n\t\t(symbol \"DUP2_2_1\"\n\t\t\t{}\n\t\t\t{}\n\t\t)\n\t)\n)\n",
            pin("-5.08 -3.81", 90, "A", "1"),
            pin("-5.08 3.81", 270, "B", "2"),
            pin("5.08 -3.81", 90, "C", "1"),
            pin("5.08 3.81", 270, "D", "2"),
        ),
    )
    .expect("write lib");
    fs::write(
        dir.join("sym-lib-table"),
        "(sym_lib_table (lib (name \"testlib\")(type KiCad)(uri ${KIPRJMOD}/up.kicad_sym)(options \"\")(descr \"\")))",
    )
    .expect("write sym lib table");
    fs::write(dir.join("root.kicad_pro"), "{\"meta\":{\"version\":1}}").expect("write pro");
    let sch_path = dir.join("root.kicad_sch");
    let output_path = dir.join("out.net");
    fs::write(
        &sch_path,
        format!(
            "(kicad_sch\n  (version 20230121)\n  (generator \"eeschema\")\n  (uuid \"11111111-1111-1111-1111-111111111111\")\n  (paper \"A4\")\n  (lib_symbols\n    (symbol \"testlib:DUP2\" (pin_numbers hide) (pin_names (offset 0))\n      (property \"Reference\" \"U\" (id 0) (at 17.78 22.86 0) (effects (font (size 1.27 1.27))))\n      (property \"Value\" \"DUP2\" (id 1) (at 17.78 27.94 0) (effects (font (size 1.27 1.27))))\n      (property \"Footprint\" \"\" (id 2) (at 20.32 25.4 0) (hide yes) (effects (font (size 1.27 1.27))))\n      (property \"Datasheet\" \"\" (id 3) (at 20.32 25.4 0) (hide yes) (effects (font (size 1.27 1.27))))\n      (duplicate_pin_numbers_are_jumpers no)\n      (jumper_pin_groups (\"1\" \"2\"))\n      (symbol \"DUP2_1_1\"\n        {}\n        {})\n      (symbol \"DUP2_2_1\"\n        {}\n        {})))\n  (wire (pts (xy 25.4 21.59) (xy 27.94 21.59)) (stroke (width 0) (type default)) (uuid \"10000000-0000-4000-8000-000000000003\"))\n  (wire (pts (xy 25.4 29.21) (xy 27.94 29.21)) (stroke (width 0) (type default)) (uuid \"10000000-0000-4000-8000-000000000004\"))\n  (label \"NETBOT1\" (at 27.94 21.59 0) (effects (font (size 1.27 1.27)) (justify left)) (uuid \"20000000-0000-4000-8000-000000000003\"))\n  (label \"NETBOT2\" (at 27.94 29.21 0) (effects (font (size 1.27 1.27)) (justify left)) (uuid \"20000000-0000-4000-8000-000000000004\"))\n  (symbol (lib_id \"testlib:DUP2\") (at 20.32 25.4 0) (unit 2)\n    (uuid \"33333333-3333-3333-3333-333333333333\")\n    (property \"Reference\" \"U1\" (at 20.32 22.86 0) (effects (font (size 1.27 1.27))))\n    (property \"Value\" \"DUP2\" (at 20.32 27.94 0) (effects (font (size 1.27 1.27))))\n    (pin \"1\" (uuid \"aaaaaaaa-aaaa-4aaa-8aaa-aaaaaaaaaaa1\"))\n    (pin \"1\" (uuid \"bbbbbbbb-bbbb-4bbb-8bbb-bbbbbbbbbbb2\"))\n    (pin \"2\" (uuid \"cccccccc-cccc-4ccc-8ccc-ccccccccccc3\"))\n    (pin \"2\" (uuid \"dddddddd-dddd-4ddd-8ddd-ddddddddddd4\")))\n  (sheet_instances (path \"/\" (page \"1\"))))",
            pin("-5.08 -3.81", 90, "A", "1"),
            pin("-5.08 3.81", 270, "B", "2"),
            pin("5.08 -3.81", 90, "C", "1"),
            pin("5.08 3.81", 270, "D", "2"),
        ),
    )
    .expect("write schematic");

    let output = ki2_command()
        .args([
            "netlist",
            sch_path.to_str().expect("path string"),
            "--format",
            "kicadsexpr",
            "--output",
            output_path.to_str().expect("output string"),
        ])
        .output()
        .expect("run ki2 netlist");
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let report = fs::read_to_string(&output_path).expect("read netlist");
    // Unit-2 pins C ("1") and D ("2") stay in separate nets: the jumper group
    // selected the first-by-number (unit-1-bound) pins, not these.
    let net_block = |name: &str| -> String {
        let start = report
            .find(&format!("(name \"/{name}\")"))
            .unwrap_or_else(|| panic!("{name} present in {report}"));
        let end = report[start + 1..]
            .find("(net\n")
            .map(|offset| start + 1 + offset)
            .unwrap_or(report.len());
        report[start..end].to_string()
    };
    let bot1 = net_block("NETBOT1");
    let bot2 = net_block("NETBOT2");
    assert!(bot1.contains("(pinfunction \"D_2\")"), "{bot1}");
    assert!(!bot1.contains("(pinfunction \"C_1\")"), "{bot1}");
    assert!(bot2.contains("(pinfunction \"C_1\")"), "{bot2}");
    assert!(!bot2.contains("(pinfunction \"D_2\")"), "{bot2}");

    let _ = fs::remove_dir_all(&dir);
}

// upstream: qa/tests/eeschema/test_sch_symbol.cpp
//   ::VariantFieldUnicodeAndSpecialChars — variant field values are raw
//   quoted-atom strings and must export verbatim under --variant.
#[test]
fn cli_netlist_variant_field_values_export_verbatim_with_unicode() {
    let dir = env::temp_dir().join(format!(
        "ki2_netlist_variant_unicode_{}",
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("clock")
            .as_nanos()
    ));
    fs::create_dir_all(&dir).expect("mkdir");
    let root_path = dir.join("root.kicad_sch");
    let report_path = root_path.with_extension("xml");

    let root_src = r#"(kicad_sch
  (version 20260306)
  (generator "eeschema")
  (uuid "73000000-0000-0000-0000-000000000111")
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
    (uuid "73000000-0000-0000-0000-000000000112")
    (property "Reference" "R1")
    (property "Value" "seed")
    (property "MPN" "seed-mpn")
    (instances
      (project "demo"
        (path "/73000000-0000-0000-0000-000000000111"
          (reference "R1")
          (unit 1)
          (variant
            (name "ALT")
            (field (name "MPN") (value "Ω-μC 10% [1-3]")))))))
)"#;

    fs::write(&root_path, root_src).expect("write root");

    let output = ki2_command()
        .args([
            "netlist",
            root_path.to_str().expect("path string"),
            "--format",
            "xml",
            "--variant",
            "ALT",
            "--output",
            report_path.to_str().expect("path string"),
        ])
        .output()
        .expect("run ki2 netlist");
    assert!(output.status.success(), "{output:#?}");

    let xml = fs::read_to_string(&report_path).expect("read report");
    assert!(
        xml.contains("Ω-μC 10% [1-3]"),
        "variant field value must export verbatim: {xml}"
    );

    let _ = fs::remove_dir_all(&dir);
}

// upstream: qa/tests/eeschema/test_sch_symbol.cpp
//   ::VariantSpecificFieldDereferencing — ${REF:FIELD:VARIANT} resolves the
//   field value as seen under the named variant, falling back to the base
//   value for unknown variants.
#[test]
fn cli_netlist_cross_reference_with_explicit_variant_resolves_variant_value() {
    let dir = env::temp_dir().join(format!(
        "ki2_netlist_xref_variant_{}",
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("clock")
            .as_nanos()
    ));
    fs::create_dir_all(&dir).expect("mkdir");
    let root_path = dir.join("root.kicad_sch");
    let report_path = root_path.with_extension("xml");

    let root_src = r#"(kicad_sch
  (version 20260306)
  (generator "eeschema")
  (uuid "74000000-0000-0000-0000-000000000111")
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
    (uuid "74000000-0000-0000-0000-000000000112")
    (property "Reference" "R1")
    (property "Value" "seed")
    (property "MPN" "seed-mpn")
    (instances
      (project "demo"
        (path "/74000000-0000-0000-0000-000000000111"
          (reference "R1")
          (unit 1)
          (value "10k")
          (variant
            (name "ALT")
            (field (name "MPN") (value "ALT-MPN")))))))
  (symbol
    (lib_id "Device:R")
    (uuid "74000000-0000-0000-0000-000000000113")
    (property "Reference" "R2")
    (property "Value" "${R1:MPN:ALT}")
    (property "MPN" "${R1:MPN:NOPE}")
    (instances
      (project "demo"
        (path "/74000000-0000-0000-0000-000000000111"
          (reference "R2")
          (unit 1)))))
)"#;

    fs::write(&root_path, root_src).expect("write root");

    let output = ki2_command()
        .args([
            "netlist",
            root_path.to_str().expect("path string"),
            "--format",
            "xml",
            "--variant",
            "ALT",
            "--output",
            report_path.to_str().expect("path string"),
        ])
        .output()
        .expect("run ki2 netlist");
    assert!(output.status.success(), "{output:#?}");

    let xml = fs::read_to_string(&report_path).expect("read report");
    // Explicit-variant suffix resolves the variant value; unknown variant
    // names fall back to the base field value.
    assert!(
        xml.contains("ALT-MPN"),
        "explicit-variant cross reference must resolve the variant value: {xml}"
    );
    assert!(
        xml.contains("seed-mpn"),
        "unknown-variant cross reference must fall back to the base value: {xml}"
    );

    let _ = fs::remove_dir_all(&dir);
}
