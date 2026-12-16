#![allow(clippy::approx_constant)]
#![allow(unused_imports)]

mod support;
#[path = "support/integration.rs"]
mod integration;

use integration::{
    bom_fixture, env_lock, fixture, init_git_repo_with_head, ki2_binary, temp_dir_path,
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

// probe230 fixture helper: fixtures live under CARGO_TARGET_TMPDIR
// (workspace-local, gitignored, wiped by cargo clean) and are not
// deleted by the tests themselves
struct IncludeProbe {
    #[allow(dead_code)]
    root: PathBuf,
    messages: Vec<String>,
}

impl IncludeProbe {
    fn build(schematic_name: &str, library_field: &str, library_text: &str) -> Self {
        Self::build_with_extra_files(schematic_name, "rmod", library_field, library_text, &[])
    }

    fn build_with_extra_files(
        schematic_name: &str,
        sim_name: &str,
        library_field: &str,
        library_text: &str,
        extra_files: &[(&str, &str)],
    ) -> Self {
        let lib_symbol = r#"(symbol "Device:R"
      (symbol "R_1_1"
        (pin passive line (at 0 3.81 270) (length 1.27)
          (name "~" (effects (font (size 1.27 1.27)))) (number "1" (effects (font (size 1.27 1.27)))))
        (pin passive line (at 0 -3.81 90) (length 1.27)
          (name "~" (effects (font (size 1.27 1.27)))) (number "2" (effects (font (size 1.27 1.27)))))))"#;
        let src = format!(
            r#"(kicad_sch
  (version 20260306)
  (generator "eeschema")
  (uuid "40000000-0000-0000-0000-0000000000d1")
  (paper "A4")
  (lib_symbols
    {lib_symbol})
  (symbol (lib_id "Device:R") (at 100 50 0) (unit 1)
    (uuid "40000000-0000-0000-0000-0000000000d2")
    (property "Reference" "R1" (at 100 45 0) (effects (font (size 1.27 1.27))))
    (property "Value" "R" (at 100 55 0) (effects (font (size 1.27 1.27))))
    (property "Sim.Device" "SPICE" (at 100 50 0) (effects (font (size 1.27 1.27)) hide))
    (property "Sim.Library" "{library_field}" (at 100 50 0) (effects (font (size 1.27 1.27)) hide))
    (property "Sim.Name" "{sim_name}" (at 100 50 0) (effects (font (size 1.27 1.27)) hide))
    (pin "1" (uuid "40000000-0000-0000-0000-0000000000d3"))
    (pin "2" (uuid "40000000-0000-0000-0000-0000000000d4")))
)"#
        );
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("clock")
            .as_nanos();
        let root = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("{schematic_name}_{nanos}"));
        fs::create_dir_all(&root).expect("create probe root");
        let path = root.join("probe.kicad_sch");
        fs::write(&path, &src).expect("write schematic");
        fs::write(
            root.join("probe.kicad_pro"),
            r#"{"meta": {"filename": "x.kicad_pro", "version": 1}, "erc": {"rule_severities": {"simulation_model_issue": "error"}}, "sheets": [["40000000-0000-0000-0000-0000000000d1", "root"]]}"#,
        )
        .expect("write companion project");
        let library_path = root.join(library_field);
        fs::create_dir_all(library_path.parent().expect("library dir"))
            .expect("create library dir");
        fs::write(&library_path, library_text).expect("write library");
        for (extra_path, extra_text) in extra_files {
            let extra_full = root.join(extra_path);
            fs::create_dir_all(extra_full.parent().expect("extra dir"))
                .expect("create extra dir");
            fs::write(&extra_full, extra_text).expect("write extra file");
        }
        let loaded = load_schematic_tree(Path::new(&path)).expect("must load");
        let project = SchematicProject::from_load_result(loaded);
        let messages: Vec<String> = erc::run(&project)
            .iter()
            .filter(|diagnostic| diagnostic.code == "erc-simulation-model-issue")
            .map(|diagnostic| diagnostic.message.clone())
            .collect();
        Self { root, messages }
    }
}

// upstream: SIM_MODEL::MigrateSimModel reuses an existing Sim.Pins
//   field as-is; bundled spice_netlists/chirp fixture exports it once
//   per section (bare-index value preserved)
#[test]
fn netlist_keeps_existing_sim_pins_field_without_duplicating() {
    let schematic = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests/upstream/kicad/qa/data/eeschema/spice_netlists/chirp/chirp.kicad_sch");
    let output_path = env::temp_dir().join(format!(
        "ki2_chirp_sim_pins_{}.net",
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("clock")
            .as_nanos()
    ));
    let output = Command::new(ki2_binary())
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
    assert_eq!(report.matches("(name \"Sim.Pins\")").count(), 2, "{report}");
    assert!(report.contains("(name \"Sim.Pins\") \"1 2\")"), "{report}");
    let _ = fs::remove_file(&output_path);
}

#[test]
fn cli_netlist_spice_format_matches_upstream_layout() {
    // upstream: NETLIST_EXPORTER_SPICE + SPICE_GENERATOR_SOURCE
    //   (directives, PULSE autofill with "( {}) " spacing and
    //   trailing-space model names); verified byte-identical
    //   against kicad-cli 10.0.0 on this fixture
    let path = temp_schematic(
        "cli_netlist_spice",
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
  (text ".tran 1u 10m" (at 20 20 0) (effects (font (size 1.27 1.27)))
    (uuid "40000000-0000-0000-0000-000000000a0d"))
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
    let output_path = Path::new(&path).with_extension("cir");
    let output = Command::new(ki2_binary())
        .args([
            "netlist",
            "--format",
            "spice",
            "--output",
            output_path.to_str().expect("path string"),
            path.to_str().expect("path string"),
        ])
        .output()
        .expect("run ki2 netlist");
    assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
    let report = fs::read_to_string(&output_path).expect("read netlist");
    assert_eq!(
        report,
        ".title KiCad schematic\n.tran 1u 10m\nV1 /GND /root/in PULSE( 0 1 0 0 0 1u ) \nR1 /GND /root/in 1k\n.end\n"
    );
    let _ = fs::remove_file(&path);
    let _ = fs::remove_file(&output_path);
}

#[test]
fn erc_simulation_model_issues_report_create_model_messages() {
    // env_lock: the sim resolution reads SPICE_LIB_DIR/env vars that
    //   env-mutating tests set and restore under the same lock
    let _env_lock = env_lock();
    // upstream: ERC_TESTER::TestSimModelIssues() (rule
    //   simulation_model_issue, default IGNORE) — library
    //   resolution failures and Sim.Pins grammar failures surface;
    //   unknown params/pins are swallowed by the raw fallback.
    //   Messages verified against kicad-cli 10.0.0 ERC reports.
    let path = temp_schematic(
        "erc_sim_model_issues",
        r#"(kicad_sch
  (version 20260306)
  (generator "eeschema")
  (uuid "40000000-0000-0000-0000-000000000001")
  (paper "A4")
  (lib_symbols
    (symbol "Device:R"
      (symbol "R_1_1"
        (pin passive line (at 0 2.54 0) (length 2.54) (name "1" (effects (font (size 1.27 1.27)))) (number "1" (effects (font (size 1.27 1.27)))))
        (pin passive line (at 0 -2.54 0) (length 2.54) (name "2" (effects (font (size 1.27 1.27)))) (number "2" (effects (font (size 1.27 1.27))))))))
  (symbol (lib_id "Device:R") (at 30 50 0) (unit 1)
    (uuid "40000000-0000-0000-0000-000000000010")
    (property "Reference" "U1" (at 30 48 0) (effects (font (size 1.27 1.27))))
    (property "Value" "10k" (at 30 52 0) (effects (font (size 1.27 1.27))))
    (property "Sim.Library" "missing.lib.spice" (at 30 50 0) (effects (font (size 1.27 1.27)) hide))
    (property "Sim.Name" "foo" (at 30 50 0) (effects (font (size 1.27 1.27)) hide))
    (pin "1" (uuid "40000000-0000-0000-0000-000000000110"))
    (pin "2" (uuid "40000000-0000-0000-0000-000000000210"))
  )
  (symbol (lib_id "Device:R") (at 50 50 0) (unit 1)
    (uuid "40000000-0000-0000-0000-000000000020")
    (property "Reference" "U2" (at 50 48 0) (effects (font (size 1.27 1.27))))
    (property "Value" "10k" (at 50 52 0) (effects (font (size 1.27 1.27))))
    (property "Sim.Library" "missing2.lib.spice" (at 50 50 0) (effects (font (size 1.27 1.27)) hide))
    (pin "1" (uuid "40000000-0000-0000-0000-000000000120"))
    (pin "2" (uuid "40000000-0000-0000-0000-000000000220"))
  )
  (symbol (lib_id "Device:R") (at 70 50 0) (unit 1)
    (uuid "40000000-0000-0000-0000-000000000030")
    (property "Reference" "U3" (at 70 48 0) (effects (font (size 1.27 1.27))))
    (property "Value" "10k" (at 70 52 0) (effects (font (size 1.27 1.27))))
    (property "Sim.Device" "R" (at 70 50 0) (effects (font (size 1.27 1.27)) hide))
    (property "Sim.Pins" "1 2" (at 70 50 0) (effects (font (size 1.27 1.27)) hide))
    (pin "1" (uuid "40000000-0000-0000-0000-000000000130"))
    (pin "2" (uuid "40000000-0000-0000-0000-000000000230"))
  )
  (symbol (lib_id "Device:R") (at 90 50 0) (unit 1)
    (uuid "40000000-0000-0000-0000-000000000040")
    (property "Reference" "U4" (at 90 48 0) (effects (font (size 1.27 1.27))))
    (property "Value" "10k" (at 90 52 0) (effects (font (size 1.27 1.27))))
    (property "Sim.Device" "R" (at 90 50 0) (effects (font (size 1.27 1.27)) hide))
    (property "Sim.Pins" "1=+ 2" (at 90 50 0) (effects (font (size 1.27 1.27)) hide))
    (pin "1" (uuid "40000000-0000-0000-0000-000000000140"))
    (pin "2" (uuid "40000000-0000-0000-0000-000000000240"))
  )
  (symbol (lib_id "Device:R") (at 110 50 0) (unit 1)
    (uuid "40000000-0000-0000-0000-000000000050")
    (property "Reference" "U5" (at 110 48 0) (effects (font (size 1.27 1.27))))
    (property "Value" "10k" (at 110 52 0) (effects (font (size 1.27 1.27))))
    (property "Sim.Library" "bad.lib.spice" (at 110 50 0) (effects (font (size 1.27 1.27)) hide))
    (property "Sim.Name" "foo" (at 110 50 0) (effects (font (size 1.27 1.27)) hide))
    (pin "1" (uuid "40000000-0000-0000-0000-000000000150"))
    (pin "2" (uuid "40000000-0000-0000-0000-000000000250"))
  )
)"#,
    );
    let pro_path = path.with_extension("kicad_pro");
    fs::write(
        &pro_path,
        r#"{"meta": {"filename": "x.kicad_pro", "version": 1}, "erc": {"rule_severities": {"simulation_model_issue": "error"}}, "sheets": [["40000000-0000-0000-0000-000000000001", "root"]]}"#,
    )
    .expect("write companion project");
    // malformed library: upstream parseFile reports the first
    //   grammar error and registers no models from the file
    let bad_lib = path
        .parent()
        .expect("temp dir")
        .join("bad.lib.spice");
    fs::write(&bad_lib, ".model foo R(1)\n").expect("write bad library");
    let loaded = load_schematic_tree(Path::new(&path)).expect("must load");
    let project = SchematicProject::from_load_result(loaded);
    let diagnostics = erc::run(&project);
    let messages: Vec<String> = diagnostics
        .iter()
        .filter(|diagnostic| diagnostic.code == "erc-simulation-model-issue")
        .map(|diagnostic| diagnostic.message.clone())
        .collect();
    let dir = path
        .parent()
        .expect("temp dir")
        .canonicalize()
        .expect("canonical temp dir")
        .to_string_lossy()
        .to_string();
    // generation order follows screen R-tree traversal (upstream
    //   OfType order), not symbol position order
    assert_eq!(
        messages,
        vec![
            format!(
                "Simulation model library not found at '{dir}/missing2.lib.spice'\nFile 'missing2.lib.spice' does not exist.\nError loading simulation model: no 'Sim.Name' field"
            ),
            "Error reading simulation model from symbol '':\nSim.Pins field:1:1: expected end of string"
                .to_string(),
            "Error reading simulation model from symbol '':\nSim.Pins field:1:5: expected end of string"
                .to_string(),
            format!(
                "Simulation model library not found at '{dir}/missing.lib.spice'\nFile 'missing.lib.spice' does not exist.\nError loading simulation model: could not find base model 'foo' in library 'missing.lib.spice'"
            ),
            format!(
                "{dir}/bad.lib.spice:1:14: expected newline\nError loading simulation model: could not find base model 'foo' in library '{dir}/bad.lib.spice'"
            ),
        ]
    );
    let _ = fs::remove_file(&path);
    let _ = fs::remove_file(&pro_path);
    let _ = fs::remove_file(&bad_lib);
}

#[test]
fn erc_simulation_model_issues_report_library_reading_errors() {
    // env_lock: the sim resolution reads SPICE_LIB_DIR/env vars that
    //   env-mutating tests set and restore under the same lock
    let _env_lock = env_lock();
    // upstream: with a base model present, ReadDataFields throws
    //   for unknown pins/params and malformed Sim.Params are
    //   reported (Create(baseModel) catch); without a library the
    //   raw fallback swallows them. Verified vs kicad-cli probe225.
    let lib_symbol = r#"(symbol "Device:NMOS"
      (symbol "NMOS_1_1"
        (pin passive line (at 0 5.08 0) (length 2.54) (name "D" (effects (font (size 1.27 1.27)))) (number "1" (effects (font (size 1.27 1.27)))))
        (pin passive line (at -2.54 0 0) (length 2.54) (name "G" (effects (font (size 1.27 1.27)))) (number "2" (effects (font (size 1.27 1.27)))))
        (pin passive line (at 0 -5.08 0) (length 2.54) (name "S" (effects (font (size 1.27 1.27)))) (number "3" (effects (font (size 1.27 1.27)))))
        (pin passive line (at 2.54 0 0) (length 2.54) (name "B" (effects (font (size 1.27 1.27)))) (number "4" (effects (font (size 1.27 1.27))))))))"#;
    let symbol = |reference: &str, x: i32, extra: &str| {
        format!(
            r#"  (symbol (lib_id "Device:NMOS") (at {x} 50 0) (unit 1)
    (uuid "40000000-0000-0000-0000-0000000000{reference}0")
    (property "Reference" "{reference}" (at {x} 48 0) (effects (font (size 1.27 1.27))))
    (property "Value" "NMOS" (at {x} 52 0) (effects (font (size 1.27 1.27))))
    (property "Sim.Library" "good.lib.spice" (at {x} 50 0) (effects (font (size 1.27 1.27)) hide))
    (property "Sim.Name" "nmos1" (at {x} 50 0) (effects (font (size 1.27 1.27)) hide))
{extra}    (pin "1" (uuid "40000000-0000-0000-0000-0000000001{reference}0"))
    (pin "2" (uuid "40000000-0000-0000-0000-0000000002{reference}0"))
    (pin "3" (uuid "40000000-0000-0000-0000-0000000003{reference}0"))
    (pin "4" (uuid "40000000-0000-0000-0000-0000000004{reference}0"))
  )"#
        )
    };
    let src = format!(
        r#"(kicad_sch
  (version 20260306)
  (generator "eeschema")
  (uuid "40000000-0000-0000-0000-000000000001")
  (paper "A4")
  (lib_symbols
    {lib_symbol}
{symbol_v1}
{symbol_v2}
{symbol_v3}
)"#,
        symbol_v1 = symbol(
            "V1",
            30,
            "    (property \"Sim.Device\" \"NMOS\" (at 30 50 0) (effects (font (size 1.27 1.27)) hide))\n    (property \"Sim.Pins\" \"1=Foo 2=G 3=S 4=B\" (at 30 50 0) (effects (font (size 1.27 1.27)) hide))\n"
        ),
        symbol_v2 = symbol(
            "V2",
            50,
            "    (property \"Sim.Device\" \"NMOS\" (at 50 50 0) (effects (font (size 1.27 1.27)) hide))\n    (property \"Sim.Params\" \"bogus=1\" (at 50 50 0) (effects (font (size 1.27 1.27)) hide))\n"
        ),
        symbol_v3 = symbol(
            "V3",
            70,
            "    (property \"Sim.Device\" \"NMOS\" (at 70 50 0) (effects (font (size 1.27 1.27)) hide))\n    (property \"Sim.Params\" \"vto\" (at 70 50 0) (effects (font (size 1.27 1.27)) hide))\n"
        ),
    );
    let path = temp_schematic("erc_sim_model_reading_errors", &src);
    let good_lib = path.parent().expect("temp dir").join("good.lib.spice");
    fs::write(
        &good_lib,
        ".model nmos1 NMOS(level=1 vto=0.5 kp=1e-4)\n",
    )
    .expect("write good library");
    let pro_path = path.with_extension("kicad_pro");
    fs::write(
        &pro_path,
        r#"{"meta": {"filename": "x.kicad_pro", "version": 1}, "erc": {"rule_severities": {"simulation_model_issue": "error"}}, "sheets": [["40000000-0000-0000-0000-000000000001", "root"]]}"#,
    )
    .expect("write companion project");
    let loaded = load_schematic_tree(Path::new(&path)).expect("must load");
    let project = SchematicProject::from_load_result(loaded);
    let diagnostics = erc::run(&project);
    let mut messages: Vec<String> = diagnostics
        .iter()
        .filter(|diagnostic| diagnostic.code == "erc-simulation-model-issue")
        .map(|diagnostic| diagnostic.message.clone())
        .collect();
    messages.sort();
    let mut expected = vec![
        "Error reading simulation model from symbol '':\nSim.Params field:1:4: expected '='"
            .to_string(),
        "Error reading simulation model from symbol '':\nUnknown simulation model parameter 'bogus'"
            .to_string(),
        "Error reading simulation model from symbol '':\nUnknown simulation model pin 'Foo'"
            .to_string(),
    ];
    expected.sort();
    assert_eq!(messages, expected);
    let _ = fs::remove_file(&path);
    let _ = fs::remove_file(&pro_path);
    let _ = fs::remove_file(&good_lib);
}

#[test]
fn erc_simulation_model_reports_missing_include_file() {
    // env_lock: the sim resolution reads SPICE_LIB_DIR/env vars that
    //   env-mutating tests set and restore under the same lock
    let _env_lock = env_lock();
    // upstream: SPICE_LIBRARY_PARSER::parseFile visits root-level
    //   .include nodes even when the wanted model resolves from the
    //   top file (probe228: ResolveEmbeddedLibraryPath's not-found
    //   report followed by the SafeReadFile IO_ERROR report; no
    //   could-not-find-base line because the model still enqueues)
    let lib_symbol = r#"(symbol "Device:R"
      (symbol "R_1_1"
        (pin passive line (at 0 3.81 270) (length 1.27)
          (name "~" (effects (font (size 1.27 1.27)))) (number "1" (effects (font (size 1.27 1.27)))))
        (pin passive line (at 0 -3.81 90) (length 1.27)
          (name "~" (effects (font (size 1.27 1.27)))) (number "2" (effects (font (size 1.27 1.27)))))))"#;
    let src = format!(
        r#"(kicad_sch
  (version 20260306)
  (generator "eeschema")
  (uuid "40000000-0000-0000-0000-0000000000a1")
  (paper "A4")
  (lib_symbols
    {lib_symbol})
  (symbol (lib_id "Device:R") (at 100 50 0) (unit 1)
    (uuid "40000000-0000-0000-0000-0000000000a2")
    (property "Reference" "R1" (at 100 45 0) (effects (font (size 1.27 1.27))))
    (property "Value" "R" (at 100 55 0) (effects (font (size 1.27 1.27))))
    (property "Sim.Device" "SPICE" (at 100 50 0) (effects (font (size 1.27 1.27)) hide))
    (property "Sim.Library" "top228.lib.spice" (at 100 50 0) (effects (font (size 1.27 1.27)) hide))
    (property "Sim.Name" "rmod" (at 100 50 0) (effects (font (size 1.27 1.27)) hide))
    (pin "1" (uuid "40000000-0000-0000-0000-0000000000a3"))
    (pin "2" (uuid "40000000-0000-0000-0000-0000000000a4")))
)"#
    );
    let path = temp_schematic("erc_sim_missing_include", &src);
    let dir = path.parent().expect("temp dir").to_path_buf();
    fs::write(
        dir.join("top228.lib.spice"),
        ".include \"missing228.inc\"\n.model rmod R(r=1)\n",
    )
    .expect("write top library");
    let pro_path = path.with_extension("kicad_pro");
    fs::write(
        &pro_path,
        r#"{"meta": {"filename": "x.kicad_pro", "version": 1}, "erc": {"rule_severities": {"simulation_model_issue": "error"}}, "sheets": [["40000000-0000-0000-0000-0000000000a1", "root"]]}"#,
    )
    .expect("write companion project");
    let loaded = load_schematic_tree(Path::new(&path)).expect("must load");
    let project = SchematicProject::from_load_result(loaded);
    let messages: Vec<String> = erc::run(&project)
        .iter()
        .filter(|diagnostic| diagnostic.code == "erc-simulation-model-issue")
        .map(|diagnostic| diagnostic.message.clone())
        .collect();

    assert_eq!(messages.len(), 1);
    assert!(messages[0].contains("Simulation model library not found at '"));
    assert!(messages[0].contains("missing228.inc'"));
    assert!(messages[0].contains("File 'missing228.inc' does not exist."));
    assert!(!messages[0].contains("could not find base model"));

    let _ = fs::remove_file(&path);
    let _ = fs::remove_file(&pro_path);
    let _ = fs::remove_file(dir.join("top228.lib.spice"));
}

#[test]
fn erc_simulation_model_reports_include_grammar_error() {
    // env_lock: the sim resolution reads SPICE_LIB_DIR/env vars that
    //   env-mutating tests set and restore under the same lock
    let _env_lock = env_lock();
    // upstream: a nested parseFile catches its own parse_error and
    //   reports '<resolved abs path>:line:col: message' (probe228b);
    //   the outer file's models still enqueue and no base-model
    //   error is reported
    let lib_symbol = r#"(symbol "Device:R"
      (symbol "R_1_1"
        (pin passive line (at 0 3.81 270) (length 1.27)
          (name "~" (effects (font (size 1.27 1.27)))) (number "1" (effects (font (size 1.27 1.27)))))
        (pin passive line (at 0 -3.81 90) (length 1.27)
          (name "~" (effects (font (size 1.27 1.27)))) (number "2" (effects (font (size 1.27 1.27)))))))"#;
    let src = format!(
        r#"(kicad_sch
  (version 20260306)
  (generator "eeschema")
  (uuid "40000000-0000-0000-0000-0000000000b1")
  (paper "A4")
  (lib_symbols
    {lib_symbol})
  (symbol (lib_id "Device:R") (at 100 50 0) (unit 1)
    (uuid "40000000-0000-0000-0000-0000000000b2")
    (property "Reference" "R1" (at 100 45 0) (effects (font (size 1.27 1.27))))
    (property "Value" "R" (at 100 55 0) (effects (font (size 1.27 1.27))))
    (property "Sim.Device" "SPICE" (at 100 50 0) (effects (font (size 1.27 1.27)) hide))
    (property "Sim.Library" "top228b.lib.spice" (at 100 50 0) (effects (font (size 1.27 1.27)) hide))
    (property "Sim.Name" "rmod" (at 100 50 0) (effects (font (size 1.27 1.27)) hide))
    (pin "1" (uuid "40000000-0000-0000-0000-0000000000b3"))
    (pin "2" (uuid "40000000-0000-0000-0000-0000000000b4")))
)"#
    );
    let path = temp_schematic("erc_sim_include_grammar_error", &src);
    let dir = path.parent().expect("temp dir").to_path_buf();
    fs::write(
        dir.join("top228b.lib.spice"),
        ".include \"broken228.inc\"\n.model rmod R(r=1)\n",
    )
    .expect("write top library");
    fs::write(
        dir.join("broken228.inc"),
        ".model good R(r=1)\n.model bad R(1)\n",
    )
    .expect("write broken include");
    let pro_path = path.with_extension("kicad_pro");
    fs::write(
        &pro_path,
        r#"{"meta": {"filename": "x.kicad_pro", "version": 1}, "erc": {"rule_severities": {"simulation_model_issue": "error"}}, "sheets": [["40000000-0000-0000-0000-0000000000b1", "root"]]}"#,
    )
    .expect("write companion project");
    let loaded = load_schematic_tree(Path::new(&path)).expect("must load");
    let project = SchematicProject::from_load_result(loaded);
    let messages: Vec<String> = erc::run(&project)
        .iter()
        .filter(|diagnostic| diagnostic.code == "erc-simulation-model-issue")
        .map(|diagnostic| diagnostic.message.clone())
        .collect();

    assert_eq!(messages.len(), 1);
    assert!(
        messages[0]
            .contains("broken228.inc:2:14: expected newline")
    );
    assert!(!messages[0].contains("could not find base model"));

    let _ = fs::remove_file(&path);
    let _ = fs::remove_file(&pro_path);
    let _ = fs::remove_file(dir.join("top228b.lib.spice"));
    let _ = fs::remove_file(dir.join("broken228.inc"));
}



// upstream: SIM_LIB_MGR::ResolveLibraryPath resolves includes through
//   FILENAME_RESOLVER::ResolvePath, which env-expands the name first
//   (probe230a: an .include "${VAR}/inc.spice" with VAR set resolves and
//   produces no simulation-model messages)
#[test]
fn erc_simulation_model_include_resolves_through_env_var() {
    let _env_lock = env_lock();
    let old = env::var_os("PROBE230DIR");
    let probe_root = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!(
        "erc_sim_include_env_var_probe_{}",
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("clock")
            .as_nanos()
    ));
    let env_dir = probe_root.join("envdir");
    fs::create_dir_all(&env_dir).expect("create env dir");
    fs::write(env_dir.join("inc230a.spice"), ".model rmod R(r=4)\n").expect("write include");
    // SAFETY: tests run in-process and we restore the environment before returning.
    unsafe {
        env::set_var("PROBE230DIR", &env_dir);
    }
    let probe = IncludeProbe::build(
        "erc_sim_include_env_var",
        "top230a.lib.spice",
        ".include \"${PROBE230DIR}/inc230a.spice\"\n.model rmod R(r=1)\n",
    );
    match old {
        Some(value) => unsafe { env::set_var("PROBE230DIR", value) },
        None => unsafe { env::remove_var("PROBE230DIR") },
    }

    assert!(probe.messages.is_empty(), "unexpected messages: {:?}", probe.messages);
}

// upstream: ResolveLibraryPath's SPICE_LIB_DIR fallback joins the
//   env-expanded include path against SPICE_LIB_DIR (probe230b: an
//   .include "models/inc.spice" found only under SPICE_LIB_DIR resolves
//   and produces no simulation-model messages)
#[test]
fn erc_simulation_model_include_resolves_through_spice_lib_dir() {
    let _env_lock = env_lock();
    let old = env::var_os("SPICE_LIB_DIR");
    let probe_root = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!(
        "erc_sim_include_spice_lib_dir_probe_{}",
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("clock")
            .as_nanos()
    ));
    let spice_root = probe_root.join("spice_root");
    fs::create_dir_all(spice_root.join("models")).expect("create spice root");
    fs::write(
        spice_root.join("models/inc230b.spice"),
        ".model rmod R(r=3)\n",
    )
    .expect("write include");
    // SAFETY: tests run in-process and we restore the environment before returning.
    unsafe {
        env::set_var("SPICE_LIB_DIR", &spice_root);
    }
    let probe = IncludeProbe::build(
        "erc_sim_include_spice_lib_dir",
        "top230b.lib.spice",
        ".include \"models/inc230b.spice\"\n.model rmod R(r=1)\n",
    );
    match old {
        Some(value) => unsafe { env::set_var("SPICE_LIB_DIR", value) },
        None => unsafe { env::remove_var("SPICE_LIB_DIR") },
    }

    assert!(probe.messages.is_empty(), "unexpected messages: {:?}", probe.messages);
}

// upstream: with the env var set but the file missing, ResolveLibraryPath
//   reports the expanded absolute path (probe230c) while SafeReadFile
//   reports the raw include path returned by the failed resolution
#[test]
fn erc_simulation_model_include_not_found_reports_expanded_path() {
    let _env_lock = env_lock();
    let old = env::var_os("PROBE230DIR");
    let probe_root = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!(
        "erc_sim_include_env_missing_probe_{}",
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("clock")
            .as_nanos()
    ));
    let env_dir = probe_root.join("envdir");
    fs::create_dir_all(&env_dir).expect("create env dir");
    // SAFETY: tests run in-process and we restore the environment before returning.
    unsafe {
        env::set_var("PROBE230DIR", &env_dir);
    }
    let probe = IncludeProbe::build(
        "erc_sim_include_env_missing",
        "top230c.lib.spice",
        ".include \"${PROBE230DIR}/missing230.spice\"\n.model rmod R(r=1)\n",
    );
    match old {
        Some(value) => unsafe { env::set_var("PROBE230DIR", value) },
        None => unsafe { env::remove_var("PROBE230DIR") },
    }

    assert_eq!(probe.messages.len(), 1);
    assert!(probe.messages[0].contains(&format!(
        "Simulation model library not found at '{}'",
        env_dir.join("missing230.spice").display()
    )));
    assert!(probe.messages[0].contains("File '${PROBE230DIR}/missing230.spice' does not exist."));
}

// upstream: PROJECT::AbsolutePath returns paths starting with an
//   unresolved "${" reference unchanged, so the not-found report keeps
//   the raw variable form while the SPICE_LIB_DIR alternative joins it
//   (probe230d)
#[test]
fn erc_simulation_model_include_not_found_keeps_unset_var_form() {
    let _env_lock = env_lock();
    let old = env::var_os("SPICE_LIB_DIR");
    let probe_root = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!(
        "erc_sim_include_unset_var_probe_{}",
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("clock")
            .as_nanos()
    ));
    let spice_root = probe_root.join("spice_root");
    fs::create_dir_all(&spice_root).expect("create spice root");
    // SAFETY: tests run in-process and we restore the environment before returning.
    unsafe {
        env::set_var("SPICE_LIB_DIR", &spice_root);
    }
    let probe = IncludeProbe::build(
        "erc_sim_include_unset_var",
        "top230d.lib.spice",
        ".include \"${PROBE_UNSET_230}/missing230.spice\"\n.model rmod R(r=1)\n",
    );
    match old {
        Some(value) => unsafe { env::set_var("SPICE_LIB_DIR", value) },
        None => unsafe { env::remove_var("SPICE_LIB_DIR") },
    }

    assert_eq!(probe.messages.len(), 1);
    assert!(probe.messages[0].contains(
        "Simulation model library not found at '${PROBE_UNSET_230}/missing230.spice' or '"
    ));
    assert!(probe.messages[0].contains("/${PROBE_UNSET_230}/missing230.spice'"));
    assert!(probe.messages[0].contains("File '${PROBE_UNSET_230}/missing230.spice' does not exist."));
}

// upstream: SIM_LIB_MGR::ResolveEmbeddedLibraryPath makes a relative
//   include absolute against the resolved including library's directory
//   (probe230e: a library inside a subdirectory includes a file beside
//   itself, not beside the schematic, and produces no messages)
#[test]
fn erc_simulation_model_include_resolves_beside_including_library() {
    // env_lock: the resolution reads SPICE_LIB_DIR, which env-mutating
    //   tests set and restore under the same lock
    let _env_lock = env_lock();
    let probe = IncludeProbe::build_with_extra_files(
        "erc_sim_include_beside_library",
        "rmod",
        "sub/top230e.lib.spice",
        ".include \"inc230e.spice\"\n.model rmod R(r=1)\n",
        &[("sub/inc230e.spice", ".model rmod R(r=2)\n")],
    );
    assert!(probe.messages.is_empty(), "unexpected messages: {:?}", probe.messages);
}

#[test]
fn erc_simulation_model_level_selects_bjt_pin_template() {
    // env_lock: the sim resolution reads SPICE_LIB_DIR/env vars that
    //   env-mutating tests set and restore under the same lock
    let _env_lock = env_lock();
    // upstream: SPICE_MODEL_PARSER::ReadTypeFromSpiceStrings maps the
    //   .model token NPN + level to the NGSPICE MODEL_TYPE whose
    //   pinNames are the known model pins — level 8 is HICUM2
    //   (C B E S TJ) so Sim.Pins "5=S" is valid (probe229: no
    //   marker), while level 1/default is GUMMELPOON (C B E <S>) so
    //   "S" is unknown (probe229b)
    let lib_symbol = r#"(symbol "Device:Q"
      (symbol "Q_1_1"
        (pin input line (at -5.08 0 0) (length 2.54)
          (name "B" (effects (font (size 1.27 1.27)))) (number "1" (effects (font (size 1.27 1.27)))))
        (pin passive line (at 5.08 2.54 180) (length 2.54)
          (name "C" (effects (font (size 1.27 1.27)))) (number "3" (effects (font (size 1.27 1.27)))))
        (pin passive line (at 5.08 -2.54 180) (length 2.54)
          (name "E" (effects (font (size 1.27 1.27)))) (number "2" (effects (font (size 1.27 1.27)))))))"#;
    let symbol = |uuid_suffix: &str| {
        format!(
            r#"  (symbol (lib_id "Device:Q") (at 100 50 0) (unit 1)
    (uuid "40000000-0000-0000-0000-0000000000{uuid_suffix}")
    (property "Reference" "Q1" (at 100 44 0) (effects (font (size 1.27 1.27))))
    (property "Value" "Q" (at 100 56 0) (effects (font (size 1.27 1.27))))
    (property "Sim.Device" "NPN" (at 100 50 0) (effects (font (size 1.27 1.27)) hide))
    (property "Sim.Library" "q229.lib.spice" (at 100 50 0) (effects (font (size 1.27 1.27)) hide))
    (property "Sim.Name" "qn" (at 100 50 0) (effects (font (size 1.27 1.27)) hide))
    (property "Sim.Pins" "1=B 3=C 2=E 5=S" (at 100 50 0) (effects (font (size 1.27 1.27)) hide))
    (pin "1" (uuid "40000000-0000-0000-0000-0000000000{uuid_suffix}1"))
    (pin "2" (uuid "40000000-0000-0000-0000-0000000000{uuid_suffix}2"))
    (pin "3" (uuid "40000000-0000-0000-0000-0000000000{uuid_suffix}3")))
"#
        )
    };
    let src = format!(
        r#"(kicad_sch
  (version 20260306)
  (generator "eeschema")
  (uuid "40000000-0000-0000-0000-0000000000c1")
  (paper "A4")
  (lib_symbols
    {lib_symbol})
{symbol_v1}
)"#,
        symbol_v1 = symbol("c2"),
    );
    let path = temp_schematic("erc_sim_level_bjt_pins", &src);
    let dir = path.parent().expect("temp dir").to_path_buf();
    let lib = dir.join("q229.lib.spice");
    let pro_path = path.with_extension("kicad_pro");
    fs::write(
        &pro_path,
        r#"{"meta": {"filename": "x.kicad_pro", "version": 1}, "erc": {"rule_severities": {"simulation_model_issue": "error"}}, "sheets": [["40000000-0000-0000-0000-0000000000c1", "root"]]}"#,
    )
    .expect("write companion project");

    let run = |model_line: &str| {
        fs::write(&lib, format!("{model_line}\n")).expect("write library");
        let loaded = load_schematic_tree(Path::new(&path)).expect("must load");
        let project = SchematicProject::from_load_result(loaded);
        erc::run(&project)
            .into_iter()
            .filter(|diagnostic| diagnostic.code == "erc-simulation-model-issue")
            .map(|diagnostic| diagnostic.message.clone())
            .collect::<Vec<_>>()
    };

    let messages = run(".model qn NPN(level=8)");
    assert!(messages.is_empty(), "level 8 HICUM2 accepts pin S");

    let messages = run(".model qn NPN(level=1)");
    assert_eq!(messages.len(), 1);
    assert!(messages[0].contains("Unknown simulation model pin 'S'"));

    let messages = run(".model qn NPN");
    assert_eq!(messages.len(), 1);
    assert!(messages[0].contains("Unknown simulation model pin 'S'"));

    let _ = fs::remove_file(&path);
    let _ = fs::remove_file(&pro_path);
    let _ = fs::remove_file(&lib);
}

#[test]
fn erc_simulation_model_subckt_pin_names_match_before_index_fallback() {
    // env_lock: the sim resolution reads SPICE_LIB_DIR/env vars that
    //   env-mutating tests set and restore under the same lock
    let _env_lock = env_lock();
    // upstream: SIM_MODEL::AssignSymbolPinNumberToModelPin matches
    //   the exact model pin name first ("99" is a subckt formal pin
    //   name, not an out-of-range index) and only then falls back
    //   to a 1-based strtol index; verified against native fixtures
    //   legacy_sallen_key/legacy_laser_driver (0 unknown-pin markers)
    let lib_symbol = r#"(symbol "Device:NMOS"
      (symbol "NMOS_1_1"
        (pin passive line (at 0 5.08 0) (length 2.54) (name "D" (effects (font (size 1.27 1.27)))) (number "1" (effects (font (size 1.27 1.27)))))
        (pin passive line (at -2.54 0 0) (length 2.54) (name "G" (effects (font (size 1.27 1.27)))) (number "2" (effects (font (size 1.27 1.27)))))
        (pin passive line (at 0 -5.08 0) (length 2.54) (name "S" (effects (font (size 1.27 1.27)))) (number "3" (effects (font (size 1.27 1.27)))))
        (pin passive line (at 2.54 0 0) (length 2.54) (name "B" (effects (font (size 1.27 1.27)))) (number "4" (effects (font (size 1.27 1.27))))))))"#;
    let symbol = |reference: &str, x: i32, pins: &str| {
        format!(
            r#"  (symbol (lib_id "Device:NMOS") (at {x} 50 0) (unit 1)
    (uuid "40000000-0000-0000-0000-0000000000{reference}0")
    (property "Reference" "{reference}" (at {x} 48 0) (effects (font (size 1.27 1.27))))
    (property "Value" "NMOS" (at {x} 52 0) (effects (font (size 1.27 1.27))))
    (property "Sim.Library" "pins.lib.spice" (at {x} 50 0) (effects (font (size 1.27 1.27)) hide))
    (property "Sim.Name" "q" (at {x} 50 0) (effects (font (size 1.27 1.27)) hide))
    (property "Sim.Device" "NMOS" (at {x} 50 0) (effects (font (size 1.27 1.27)) hide))
    (property "Sim.Pins" "{pins}" (at {x} 50 0) (effects (font (size 1.27 1.27)) hide))
    (pin "1" (uuid "40000000-0000-0000-0000-0000000001{reference}0"))
    (pin "2" (uuid "40000000-0000-0000-0000-0000000002{reference}0"))
    (pin "3" (uuid "40000000-0000-0000-0000-0000000003{reference}0"))
    (pin "4" (uuid "40000000-0000-0000-0000-0000000004{reference}0"))
  )"#
        )
    };
    let src = format!(
        r#"(kicad_sch
  (version 20260306)
  (generator "eeschema")
  (uuid "40000000-0000-0000-0000-000000000001")
  (paper "A4")
  (lib_symbols
    {lib_symbol}
{symbol_u1}
{symbol_u2}
)"#,
        symbol_u1 = symbol("U1", 30, "1=1 2=2 3=99 4=45"),
        symbol_u2 = symbol("U2", 50, "1=1 2=foo 3=3 4=4"),
    );
    let path = temp_schematic("erc_sim_model_subckt_pin_names", &src);
    let lib_path = path.parent().expect("temp dir").join("pins.lib.spice");
    fs::write(
        &lib_path,
        ".subckt q 1 2 99 45\nR1 1 2 1\n.ends\n",
    )
    .expect("write subckt library");
    let pro_path = path.with_extension("kicad_pro");
    fs::write(
        &pro_path,
        r#"{"meta": {"filename": "x.kicad_pro", "version": 1}, "erc": {"rule_severities": {"simulation_model_issue": "error"}}, "sheets": [["40000000-0000-0000-0000-000000000001", "root"]]}"#,
    )
    .expect("write companion project");
    let loaded = load_schematic_tree(Path::new(&path)).expect("must load");
    let project = SchematicProject::from_load_result(loaded);
    let diagnostics = erc::run(&project);
    let mut messages: Vec<String> = diagnostics
        .iter()
        .filter(|diagnostic| diagnostic.code == "erc-simulation-model-issue")
        .map(|diagnostic| diagnostic.message.clone())
        .collect();
    messages.sort();
    assert_eq!(
        messages,
        vec![
            "Error reading simulation model from symbol '':\nUnknown simulation model pin 'foo'".to_string()
        ]
    );
    let _ = fs::remove_file(&path);
    let _ = fs::remove_file(&pro_path);
    let _ = fs::remove_file(&lib_path);
}

#[test]
fn erc_simulation_model_reports_unknown_type_definition() {
    // env_lock: the sim resolution reads SPICE_LIB_DIR/env vars that
    //   env-mutating tests set and restore under the same lock
    let _env_lock = env_lock();
    // upstream: SIM_MODEL::ReadTypeFromFields reports when a
    //   non-empty Sim.Type matches no (Sim.Device, Sim.Type) pair;
    //   a Sim.Library path routes through CreateModel(libraryPath)
    //   instead, whose missing-library branch still reports the
    //   missing Sim.Name. Verified against kicad-cli probe226.
    let lib_symbol = r#"(symbol "Device:R"
      (symbol "R_1_1"
        (pin passive line (at 0 3.81 270) (length 1.27) (name "~" (effects (font (size 1.27 1.27)))) (number "1" (effects (font (size 1.27 1.27)))))
        (pin passive line (at 0 -3.81 90) (length 1.27) (name "~" (effects (font (size 1.27 1.27)))) (number "2" (effects (font (size 1.27 1.27)))))))"#;
    let symbol = |reference: &str, x: i32, fields: &[(&str, &str)]| {
        let props = fields
            .iter()
            .map(|(key, value)| {
                format!(
                    "    (property \"{key}\" \"{value}\" (at {x} 50 0) (effects (font (size 1.27 1.27)) hide))\n"
                )
            })
            .collect::<Vec<_>>()
            .join("");
        let tag = format!("{:02x}", x);
        format!(
            r#"  (symbol (lib_id "Device:R") (at {x} 50 0) (unit 1)
    (uuid "40000000-0000-0000-0000-0000000000{tag}")
    (property "Reference" "{reference}" (at {x} 48 0) (effects (font (size 1.27 1.27))))
    (property "Value" "1k" (at {x} 52 0) (effects (font (size 1.27 1.27))))
{props}    (pin "1" (uuid "40000000-0000-0000-0000-00000001{tag}00"))
    (pin "2" (uuid "40000000-0000-0000-0000-00000002{tag}00"))
  )"#
        )
    };
    let s1 = symbol("S1", 30, &[("Sim.Type", "Foobar")]);
    let s2 = symbol("S2", 50, &[("Sim.Device", "R"), ("Sim.Type", "Foobar")]);
    let s3 = symbol(
        "S3",
        70,
        &[("Sim.Device", "V"), ("Sim.Type", "DC"), ("Sim.Params", "dc=1")],
    );
    let s4 = symbol("S4", 90, &[("Sim.Device", "Foo")]);
    let s5 = symbol("S5", 110, &[("Sim.Type", "DC")]);
    let s6 = symbol("S6", 130, &[("Sim.Library", "missing.spice")]);
    let src = format!(
        r#"(kicad_sch
  (version 20260306)
  (generator "eeschema")
  (uuid "40000000-0000-0000-0000-000000000001")
  (paper "A4")
  (lib_symbols
    {lib_symbol})
{s1}
{s2}
{s3}
{s4}
{s5}
{s6}
)"#
    );
    let path = temp_schematic("erc_sim_model_unknown_type", &src);
    let pro_path = path.with_extension("kicad_pro");
    fs::write(
        &pro_path,
        r#"{"meta": {"filename": "x.kicad_pro", "version": 1}, "erc": {"rule_severities": {"simulation_model_issue": "error"}}, "sheets": [["40000000-0000-0000-0000-000000000001", "root"]]}"#,
    )
    .expect("write companion project");
    let loaded = load_schematic_tree(Path::new(&path)).expect("must load");
    let project = SchematicProject::from_load_result(loaded);
    let diagnostics = erc::run(&project);
    let mut messages: Vec<String> = diagnostics
        .iter()
        .filter(|diagnostic| diagnostic.code == "erc-simulation-model-issue")
        .map(|diagnostic| diagnostic.message.clone())
        .collect();
    messages.sort();
    let dir = fs::canonicalize(path.parent().expect("temp dir"))
        .expect("canonical temp dir")
        .to_string_lossy()
        .to_string();
    let mut expected = vec![
        format!(
            "Simulation model library not found at '{dir}/missing.spice'\nFile 'missing.spice' does not exist.\nError loading simulation model: no 'Sim.Name' field"
        ),
        "No simulation model definition found.".to_string(),
        "No simulation model definition found.".to_string(),
        "No simulation model definition found.".to_string(),
    ];
    expected.sort();
    assert_eq!(messages, expected);
    let _ = fs::remove_file(&path);
    let _ = fs::remove_file(&pro_path);
}

#[test]
fn cli_netlist_spice_ngspice_model_lines_use_definition_order() {
    // upstream: SPICE_GENERATOR::ModelLine emits field-created
    //   NGSPICE model params in ModelInfo definition order with
    //   SpiceInfo type/level (MOS1 default level elided, BSIM3
    //   level=8); verified byte-identical to kicad-cli 10.0.0
    let path = temp_schematic(
        "cli_netlist_spice_ngspice",
        r#"(kicad_sch
  (version 20260306)
  (generator "eeschema")
  (uuid "40000000-0000-0000-0000-000000000001")
  (paper "A4")
  (lib_symbols
    (symbol "Device:NMOS"
      (symbol "NMOS_1_1"
        (pin passive line (at 0 5.08 0) (length 2.54) (name "D" (effects (font (size 1.27 1.27)))) (number "1" (effects (font (size 1.27 1.27)))))
        (pin passive line (at -2.54 0 0) (length 2.54) (name "G" (effects (font (size 1.27 1.27)))) (number "2" (effects (font (size 1.27 1.27)))))
        (pin passive line (at 0 -5.08 0) (length 2.54) (name "S" (effects (font (size 1.27 1.27)))) (number "3" (effects (font (size 1.27 1.27)))))
        (pin passive line (at 2.54 0 0) (length 2.54) (name "B" (effects (font (size 1.27 1.27)))) (number "4" (effects (font (size 1.27 1.27))))))))
  (symbol (lib_id "Device:NMOS") (at 50 50 0) (unit 1)
    (uuid "40000000-0000-0000-0000-000000000010")
    (property "Reference" "M1" (at 50 48 0) (effects (font (size 1.27 1.27))))
    (property "Value" "NMOS" (at 50 52 0) (effects (font (size 1.27 1.27))))
    (property "Sim.Device" "NMOS" (at 50 50 0) (effects (font (size 1.27 1.27)) hide))
    (property "Sim.Type" "MOS1" (at 50 50 0) (effects (font (size 1.27 1.27)) hide))
    (property "Sim.Params" "lambda=0.1 w=2u kp=1e-4 vto=0.7 l=3u gamma=0.5" (at 50 50 0) (effects (font (size 1.27 1.27)) hide))
    (pin "1" (uuid "40000000-0000-0000-0000-000000000110"))
    (pin "2" (uuid "40000000-0000-0000-0000-000000000210"))
    (pin "3" (uuid "40000000-0000-0000-0000-000000000310"))
    (pin "4" (uuid "40000000-0000-0000-0000-000000000410"))
  )
  (symbol (lib_id "Device:NMOS") (at 90 50 0) (unit 1)
    (uuid "40000000-0000-0000-0000-000000000020")
    (property "Reference" "M2" (at 90 48 0) (effects (font (size 1.27 1.27))))
    (property "Value" "NMOS" (at 90 52 0) (effects (font (size 1.27 1.27))))
    (property "Sim.Device" "NMOS" (at 90 50 0) (effects (font (size 1.27 1.27)) hide))
    (property "Sim.Type" "BSIM3" (at 90 50 0) (effects (font (size 1.27 1.27)) hide))
    (property "Sim.Params" "tox=2e-8 vth0=0.5 capmod=2 w=1u" (at 90 50 0) (effects (font (size 1.27 1.27)) hide))
    (pin "1" (uuid "40000000-0000-0000-0000-000000000120"))
    (pin "2" (uuid "40000000-0000-0000-0000-000000000220"))
    (pin "3" (uuid "40000000-0000-0000-0000-000000000320"))
    (pin "4" (uuid "40000000-0000-0000-0000-000000000420"))
  )
)"#,
    );
    let output_path = Path::new(&path).with_extension("cir");
    let output = Command::new(ki2_binary())
        .args([
            "netlist",
            "--format",
            "spice",
            "--output",
            output_path.to_str().expect("path string"),
            path.to_str().expect("path string"),
        ])
        .output()
        .expect("run ki2 netlist");
    assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
    let report = fs::read_to_string(&output_path).expect("read netlist");
    assert_eq!(
        report,
        ".title KiCad schematic\n.model __M1 NMOS\n+           vto=0.7\n+           kp=100u\n+           gamma=0.5\n+           lambda=0.1\n.model __M2 NMOS level=8\n+           capmod=2\n+           tox=20n\n+           vth0=0.5\nM1 /_NO_NET_ /_NO_NET_ /_NO_NET_ /_NO_NET_ __M1 l=3u w=2u\nM2 /_NO_NET_ /_NO_NET_ /_NO_NET_ /_NO_NET_ __M2 w=1u\n.end\n"
    );
    let _ = fs::remove_file(&path);
    let _ = fs::remove_file(&output_path);
}

#[test]
fn maps_legacy_sim_enable_fields_to_exclude_from_sim() {
    let src = r#"(kicad_sch
  (version 20231120)
  (generator "eeschema")
  (uuid "40000000-0000-0000-0000-000000000003")
  (paper "A4")
  (symbol (lib_id "Device:R") (at 1 2 0) (property "Sim.Enable" "0"))
  (symbol (lib_id "Device:R") (at 3 4 0) (property "Sim.Enable" "false"))
  (symbol (lib_id "Device:R") (at 5 6 0) (property "Sim.Enable" "no"))
  (symbol (lib_id "Device:R") (at 7 8 0) (property "Spice_Netlist_Enabled" "N"))
)"#;
    let path = temp_schematic("legacy_sim_enable", src);
    let schematic = parse_schematic_file(Path::new(&path)).expect("must parse");
    let symbols = schematic
        .screen
        .items
        .iter()
        .filter_map(|item| match item {
            SchItem::Symbol(symbol) => Some(symbol),
            _ => None,
        })
        .collect::<Vec<_>>();
    assert_eq!(symbols.len(), 4);
    assert!(symbols[0].excluded_from_sim);
    assert!(symbols[1].excluded_from_sim);
    assert!(symbols[2].excluded_from_sim);
    assert!(symbols[3].excluded_from_sim);
    assert_eq!(symbols[0].properties.len(), 5);
    assert_eq!(symbols[1].properties.len(), 5);
    assert_eq!(symbols[2].properties.len(), 5);
    assert_eq!(symbols[3].properties.len(), 5);
    assert!(
        symbols[0]
            .properties
            .iter()
            .all(|property| property.value.is_empty())
    );
    assert!(
        symbols[1]
            .properties
            .iter()
            .all(|property| property.value.is_empty())
    );
    assert!(
        symbols[2]
            .properties
            .iter()
            .all(|property| property.value.is_empty())
    );
    assert!(
        symbols[3]
            .properties
            .iter()
            .all(|property| property.value.is_empty())
    );
    let _ = fs::remove_file(path);
}

#[test]
fn load_tree_migrates_mid_v7_sim_field_names() {
    let src = r#"(kicad_sch
  (version 20260306)
  (generator "eeschema")
  (uuid "40000000-0000-0000-0000-000000000004")
  (paper "A4")
  (lib_symbols
    (symbol "Device:R"
      (symbol "R_1_1"
        (pin passive line (at 0 0 180) (length 2.54) (name "A") (number "1"))
        (pin passive line (at 10 0 0) (length 2.54) (name "B") (number "2")))))
  (symbol
    (lib_id "Device:R")
    (property "Reference" "R?")
    (property "Sim_Device" "R")
    (property "Sim_Type" "R")
    (property "Sim_Params" "r=10k")
    (property "Sim_Pins" "2 1")
    (at 1 2 0))
)"#;
    let path = temp_schematic("loader_migrates_mid_v7_sim_fields", src);
    let loaded = load_schematic_tree(Path::new(&path)).expect("must load");
    let schematic = loaded
        .schematics
        .iter()
        .find(|schematic| schematic.path == path.canonicalize().unwrap_or(path.clone()))
        .expect("loaded schematic");
    let symbol = schematic
        .screen
        .items
        .iter()
        .find_map(|item| match item {
            SchItem::Symbol(symbol) => Some(symbol),
            _ => None,
        })
        .expect("symbol");

    assert!(schematic.screen.content_modified);
    assert!(
        symbol
            .properties
            .iter()
            .any(|property| property.key == "Sim.Device")
    );
    assert!(
        symbol
            .properties
            .iter()
            .any(|property| property.key == "Sim.Type")
    );
    assert!(
        symbol
            .properties
            .iter()
            .any(|property| property.key == "Sim.Params")
    );
    assert!(
        symbol
            .properties
            .iter()
            .any(|property| property.key == "Sim.Pins")
    );
    assert!(
        !symbol
            .properties
            .iter()
            .any(|property| property.key == "Sim_Device")
    );
    assert!(
        !symbol
            .properties
            .iter()
            .any(|property| property.key == "Sim_Type")
    );
    assert!(
        !symbol
            .properties
            .iter()
            .any(|property| property.key == "Sim_Params")
    );
    assert!(
        !symbol
            .properties
            .iter()
            .any(|property| property.key == "Sim_Pins")
    );
    assert_eq!(
        symbol
            .properties
            .iter()
            .find(|property| property.key == "Sim.Pins")
            .map(|property| property.value.as_str()),
        Some("1=- 2=+")
    );
    assert_eq!(
        symbol
            .sim_model
            .as_ref()
            .and_then(|sim_model| sim_model.device.as_deref()),
        Some("R")
    );
    assert_eq!(
        symbol
            .sim_model
            .as_ref()
            .and_then(|sim_model| sim_model.model_type.as_deref()),
        Some("R")
    );
    assert_eq!(
        symbol
            .sim_model
            .as_ref()
            .and_then(|sim_model| sim_model.params.as_deref()),
        Some("r=10k")
    );

    let _ = fs::remove_file(path);
}

#[test]
fn load_tree_hydrates_structured_sim_enable_state() {
    let src = r#"(kicad_sch
  (version 20260306)
  (generator "eeschema")
  (uuid "40000000-0000-0000-0000-00000000030f")
  (paper "A4")
  (symbol
    (lib_id "Device:R")
    (property "Reference" "R?")
    (property "Sim.Device" "SPICE")
    (property "Sim.Params" "type=\"R\" model=\"10k\" lib=\"\"")
    (property "Sim.Enable" "0")
    (at 1 2 0))
)"#;
    let path = temp_schematic("loader_hydrates_structured_sim_enable", src);
    let loaded = load_schematic_tree(Path::new(&path)).expect("must load");
    let schematic = loaded
        .schematics
        .iter()
        .find(|schematic| schematic.path == path.canonicalize().unwrap_or(path.clone()))
        .expect("loaded schematic");
    let symbol = schematic
        .screen
        .items
        .iter()
        .find_map(|item| match item {
            SchItem::Symbol(symbol) => Some(symbol),
            _ => None,
        })
        .expect("symbol");

    assert!(symbol.excluded_from_sim);
    assert_eq!(
        symbol.sim_model.as_ref().map(|sim_model| sim_model.enabled),
        Some(false)
    );
    assert_eq!(
        symbol
            .sim_model
            .as_ref()
            .and_then(|sim_model| sim_model.origin),
        Some(SimModelOrigin::RawSpice)
    );

    let _ = fs::remove_file(path);
}

#[test]
fn load_tree_preserves_serializer_style_sim_field_payloads() {
    let src = r#"(kicad_sch
  (version 20260306)
  (generator "eeschema")
  (uuid "40000000-0000-0000-0000-00000000032a")
  (paper "A4")
  (symbol
    (lib_id "Device:R")
    (property "Reference" "R?")
    (property "Sim.Device" "SPICE")
    (property "Sim.Params" "flag gain=2 model=\"BC\\\"547\" extra=\"x y\"")
    (property "Sim.Pins" "1=\"PIN A\" 2=B")
    (at 1 2 0))
)"#;
    let path = temp_schematic("loader_preserves_serializer_style_sim_fields", src);
    let loaded = load_schematic_tree(Path::new(&path)).expect("must load");
    let schematic = loaded
        .schematics
        .iter()
        .find(|schematic| schematic.path == path.canonicalize().unwrap_or(path.clone()))
        .expect("loaded schematic");
    let symbol = schematic
        .screen
        .items
        .iter()
        .find_map(|item| match item {
            SchItem::Symbol(symbol) => Some(symbol),
            _ => None,
        })
        .expect("symbol");

    assert_eq!(
        symbol
            .sim_model
            .as_ref()
            .map(|sim_model| sim_model.param_pairs.clone()),
        Some(vec![
            ("flag".to_string(), "1".to_string()),
            ("gain".to_string(), "2".to_string()),
            ("model".to_string(), "BC\"547".to_string()),
            ("extra".to_string(), "x y".to_string()),
        ])
    );
    assert_eq!(
        symbol
            .sim_model
            .as_ref()
            .map(|sim_model| sim_model.pin_pairs.clone()),
        Some(vec![
            ("1".to_string(), "PIN A".to_string()),
            ("2".to_string(), "B".to_string()),
        ])
    );

    let _ = fs::remove_file(path);
}

#[test]
fn load_tree_normalizes_explicit_sim_param_field_values() {
    let src = r#"(kicad_sch
  (version 20260306)
  (generator "eeschema")
  (uuid "40000000-0000-0000-0000-00000000032b")
  (paper "A4")
  (symbol
    (lib_id "Device:R")
    (property "Reference" "R?")
    (property "Sim.Device" "SPICE")
    (property "Sim.Params" "gain=1Meg bias=3,300u extra=\"x y\"")
    (at 1 2 0))
)"#;
    let path = temp_schematic("loader_normalizes_explicit_sim_param_field_values", src);
    let loaded = load_schematic_tree(Path::new(&path)).expect("must load");
    let schematic = loaded
        .schematics
        .iter()
        .find(|schematic| schematic.path == path.canonicalize().unwrap_or(path.clone()))
        .expect("loaded schematic");
    let symbol = schematic
        .screen
        .items
        .iter()
        .find_map(|item| match item {
            SchItem::Symbol(symbol) => Some(symbol),
            _ => None,
        })
        .expect("symbol");

    assert_eq!(
        symbol
            .properties
            .iter()
            .find(|property| property.key == "Sim.Params")
            .map(|property| property.value.as_str()),
        Some(r#"gain=1Meg bias=3,300u extra="x y""#)
    );
    assert_eq!(
        symbol
            .sim_model
            .as_ref()
            .map(|sim_model| sim_model.param_pairs.clone()),
        Some(vec![
            // upstream: "1Meg" fails the SI grammar and is stored
            //   verbatim (kicad-cli spice export probe218: roff=1MEG
            //   and roff=1meg round-trip unchanged)
            ("gain".to_string(), "1Meg".to_string()),
            ("bias".to_string(), "3300u".to_string()),
            ("extra".to_string(), "x y".to_string()),
        ])
    );
    assert_eq!(
        symbol
            .sim_model
            .as_ref()
            .map(|sim_model| sim_model.param_values.clone()),
        Some(BTreeMap::from([
            ("bias".to_string(), "3300u".to_string()),
            ("extra".to_string(), "x y".to_string()),
            ("gain".to_string(), "1Meg".to_string()),
        ]))
    );

    let _ = fs::remove_file(path);
}

#[test]
fn load_tree_defaults_current_noise_sim_pins_from_explicit_fields() {
    let src = r#"(kicad_sch
  (version 20260306)
  (generator "eeschema")
  (uuid "40000000-0000-0000-0000-00000000032c")
  (paper "A4")
  (lib_symbols
    (symbol "Device:V"
      (symbol "V_1_1"
        (pin passive line (at 0 0 0) (length 2.54)
          (name "+" (effects (font (size 1.27 1.27))))
          (number "1" (effects (font (size 1.27 1.27)))))
        (pin passive line (at 0 0 0) (length 2.54)
          (name "-" (effects (font (size 1.27 1.27))))
          (number "2" (effects (font (size 1.27 1.27))))))))
  (symbol
    (lib_id "Device:V")
    (property "Reference" "V?")
    (property "Sim.Device" "V")
    (property "Sim.Type" "WHITENOISE")
    (property "Sim.Params" "rms=1 dt=2n")
    (at 1 2 0))
)"#;
    let path = temp_schematic(
        "loader_defaults_current_noise_sim_pins_from_explicit_fields",
        src,
    );
    let loaded = load_schematic_tree(Path::new(&path)).expect("must load");
    let schematic = loaded
        .schematics
        .iter()
        .find(|schematic| schematic.path == path.canonicalize().unwrap_or(path.clone()))
        .expect("loaded schematic");
    let symbol = schematic
        .screen
        .items
        .iter()
        .find_map(|item| match item {
            SchItem::Symbol(symbol) => Some(symbol),
            _ => None,
        })
        .expect("symbol");

    assert!(schematic.screen.parse_warnings.is_empty());
    assert_eq!(
        symbol
            .sim_model
            .as_ref()
            .and_then(|sim_model| sim_model.origin),
        Some(SimModelOrigin::BuiltIn)
    );
    assert_eq!(
        symbol
            .sim_model
            .as_ref()
            .map(|sim_model| sim_model.pin_pairs.clone()),
        Some(vec![
            ("1".to_string(), "1".to_string()),
            ("2".to_string(), "2".to_string()),
        ])
    );

    let _ = fs::remove_file(path);
}

#[test]
fn load_tree_accepts_explicit_random_sim_type_fields() {
    let src = r#"(kicad_sch
  (version 20260306)
  (generator "eeschema")
  (uuid "40000000-0000-0000-0000-00000000032d")
  (paper "A4")
  (lib_symbols
    (symbol "Device:I"
      (symbol "I_1_1"
        (pin passive line (at 0 0 0) (length 2.54)
          (name "+" (effects (font (size 1.27 1.27))))
          (number "1" (effects (font (size 1.27 1.27)))))
        (pin passive line (at 0 0 0) (length 2.54)
          (name "-" (effects (font (size 1.27 1.27))))
          (number "2" (effects (font (size 1.27 1.27))))))))
  (symbol
    (lib_id "Device:I")
    (property "Reference" "I?")
    (property "Sim.Device" "I")
    (property "Sim.Type" "RANDGAUSSIAN")
    (property "Sim.Params" "ts=1n td=2n stddev=3 mean=4")
    (at 1 2 0))
)"#;
    let path = temp_schematic("loader_accepts_explicit_random_sim_type_fields", src);
    let loaded = load_schematic_tree(Path::new(&path)).expect("must load");
    let schematic = loaded
        .schematics
        .iter()
        .find(|schematic| schematic.path == path.canonicalize().unwrap_or(path.clone()))
        .expect("loaded schematic");
    let symbol = schematic
        .screen
        .items
        .iter()
        .find_map(|item| match item {
            SchItem::Symbol(symbol) => Some(symbol),
            _ => None,
        })
        .expect("symbol");

    assert!(schematic.screen.parse_warnings.is_empty());
    assert_eq!(
        symbol
            .sim_model
            .as_ref()
            .and_then(|sim_model| sim_model.origin),
        Some(SimModelOrigin::BuiltIn)
    );
    assert_eq!(
        symbol
            .sim_model
            .as_ref()
            .map(|sim_model| sim_model.pin_pairs.clone()),
        Some(vec![
            ("1".to_string(), "1".to_string()),
            ("2".to_string(), "2".to_string()),
        ])
    );

    let _ = fs::remove_file(path);
}

#[test]
fn resolves_symbol_sim_library_sources_from_embedded_stack_before_filesystem() {
    let src = r#"(kicad_sch
  (version 20260306)
  (generator "eeschema")
  (uuid "40000000-0000-0000-0000-000000000310")
  (paper "A4")
  (embedded_files
    (file (name "top.kicad_sim") (type model) (data |aaa|)))
  (lib_symbols
    (symbol "Device:Q"
      (embedded_files
        (file (name "lib.kicad_sim") (type model) (data |bbb|)))))
  (symbol
    (lib_id "Device:Q")
    (property "Reference" "Q?")
    (property "Sim.Device" "SPICE")
    (property "Sim.Library" "lib.kicad_sim")
    (property "Sim.Name" "MODEL")
    (at 1 2 0))
)"#;
    let path = temp_schematic("resolver_embedded_sim_library_stack", src);
    let loaded = load_schematic_tree(Path::new(&path)).expect("must load");
    let schematic = loaded
        .schematics
        .iter()
        .find(|schematic| schematic.path == path.canonicalize().unwrap_or(path.clone()))
        .expect("loaded schematic");
    let symbol = schematic
        .screen
        .items
        .iter()
        .find_map(|item| match item {
            SchItem::Symbol(symbol) => Some(symbol),
            _ => None,
        })
        .expect("symbol");

    let sources = collect_symbol_sim_library_sources(&schematic.path, &schematic.screen, symbol);
    assert_eq!(
        sources,
        vec![
            SimLibrarySource::SchematicEmbedded {
                name: "top.kicad_sim".to_string()
            },
            SimLibrarySource::SymbolEmbedded {
                name: "lib.kicad_sim".to_string()
            },
            SimLibrarySource::Filesystem(
                schematic
                    .path
                    .parent()
                    .unwrap_or_else(|| Path::new("."))
                    .join("lib.kicad_sim")
            ),
        ]
    );
    assert_eq!(
        resolve_symbol_sim_library_source(&schematic.path, &schematic.screen, symbol),
        Some(SimLibrarySource::SymbolEmbedded {
            name: "lib.kicad_sim".to_string()
        })
    );

    let _ = fs::remove_file(path);
}

#[test]
fn resolves_symbol_sim_library_source_to_filesystem_when_not_embedded() {
    let src = r#"(kicad_sch
  (version 20260306)
  (generator "eeschema")
  (uuid "40000000-0000-0000-0000-000000000311")
  (paper "A4")
  (symbol
    (lib_id "Device:R")
    (property "Reference" "R?")
    (property "Sim.Device" "SPICE")
    (property "Sim.Library" "models/model.kicad_sim")
    (property "Sim.Name" "MODEL")
    (at 1 2 0))
)"#;
    let path = temp_schematic("resolver_filesystem_sim_library", src);
    let loaded = load_schematic_tree(Path::new(&path)).expect("must load");
    let schematic = loaded
        .schematics
        .iter()
        .find(|schematic| schematic.path == path.canonicalize().unwrap_or(path.clone()))
        .expect("loaded schematic");
    let symbol = schematic
        .screen
        .items
        .iter()
        .find_map(|item| match item {
            SchItem::Symbol(symbol) => Some(symbol),
            _ => None,
        })
        .expect("symbol");

    assert_eq!(
        resolve_symbol_sim_library_source(&schematic.path, &schematic.screen, symbol),
        Some(SimLibrarySource::Filesystem(
            schematic
                .path
                .parent()
                .unwrap_or_else(|| Path::new("."))
                .join("models/model.kicad_sim")
        ))
    );

    let _ = fs::remove_file(path);
}

#[test]
fn loads_symbol_sim_library_content_from_embedded_source() {
    let src = r#"(kicad_sch
  (version 20260306)
  (generator "eeschema")
  (uuid "40000000-0000-0000-0000-000000000312")
  (paper "A4")
  (embedded_files
    (file (name "top.kicad_sim") (type model) (data |model-text|)))
  (symbol
    (lib_id "Device:R")
    (property "Reference" "R?")
    (property "Sim.Device" "SPICE")
    (property "Sim.Library" "top.kicad_sim")
    (property "Sim.Name" "MODEL")
    (at 1 2 0))
)"#;
    let path = temp_schematic("resolver_embedded_sim_library_content", src);
    let loaded = load_schematic_tree(Path::new(&path)).expect("must load");
    let schematic = loaded
        .schematics
        .iter()
        .find(|schematic| schematic.path == path.canonicalize().unwrap_or(path.clone()))
        .expect("loaded schematic");
    let symbol = schematic
        .screen
        .items
        .iter()
        .find_map(|item| match item {
            SchItem::Symbol(symbol) => Some(symbol),
            _ => None,
        })
        .expect("symbol");

    assert_eq!(
        load_symbol_sim_library_content(&schematic.path, &schematic.screen, symbol),
        Some(SimLibraryContent {
            source: SimLibrarySource::SchematicEmbedded {
                name: "top.kicad_sim".to_string(),
            },
            text: "model-text".to_string(),
        })
    );

    let _ = fs::remove_file(path);
}

#[test]
fn loads_symbol_sim_library_content_from_filesystem() {
    let dir = env::temp_dir().join(format!(
        "sim_lib_content_{}",
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("clock")
            .as_nanos()
    ));
    fs::create_dir_all(dir.join("models")).expect("create dir");
    fs::write(dir.join("models/model.kicad_sim"), "file-model").expect("write sim lib");
    let path = dir.join("content_loader.kicad_sch");
    fs::write(
        &path,
        r#"(kicad_sch
  (version 20260306)
  (generator "eeschema")
  (uuid "40000000-0000-0000-0000-000000000313")
  (paper "A4")
  (symbol
    (lib_id "Device:R")
    (property "Reference" "R?")
    (property "Sim.Device" "SPICE")
    (property "Sim.Library" "models/model.kicad_sim")
    (property "Sim.Name" "MODEL")
    (at 1 2 0))
)"#,
    )
    .expect("write schematic");

    let loaded = load_schematic_tree(Path::new(&path)).expect("must load");
    let schematic = loaded
        .schematics
        .iter()
        .find(|schematic| schematic.path == path.canonicalize().unwrap_or(path.clone()))
        .expect("loaded schematic");
    let symbol = schematic
        .screen
        .items
        .iter()
        .find_map(|item| match item {
            SchItem::Symbol(symbol) => Some(symbol),
            _ => None,
        })
        .expect("symbol");

    assert_eq!(
        load_symbol_sim_library_content(&schematic.path, &schematic.screen, symbol),
        Some(SimLibraryContent {
            source: SimLibrarySource::Filesystem(
                schematic
                    .path
                    .parent()
                    .unwrap_or_else(|| Path::new("."))
                    .join("models/model.kicad_sim"),
            ),
            text: "file-model".to_string(),
        })
    );

    let _ = fs::remove_file(path);
    let _ = fs::remove_file(dir.join("models/model.kicad_sim"));
    let _ = fs::remove_dir(dir.join("models"));
    let _ = fs::remove_dir(dir);
}

#[test]
fn loads_symbol_sim_library_content_from_spice_lib_dir() {
    let _env_lock = env_lock();
    let dir = env::temp_dir().join(format!(
        "sim_lib_dir_{}",
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("clock")
            .as_nanos()
    ));
    fs::create_dir_all(dir.join("models")).expect("create dir");
    fs::write(dir.join("models/model.kicad_sim"), "env-model").expect("write sim lib");
    let old_spice_lib_dir = env::var_os("SPICE_LIB_DIR");
    // SAFETY: tests run in-process and we restore the environment before returning.
    unsafe {
        env::set_var("SPICE_LIB_DIR", &dir);
    }
    let path = dir.join("outside/content_loader.kicad_sch");
    fs::create_dir_all(path.parent().expect("parent")).expect("create schematic dir");
    fs::write(
        &path,
        r#"(kicad_sch
  (version 20260306)
  (generator "eeschema")
  (uuid "40000000-0000-0000-0000-000000000314")
  (paper "A4")
  (symbol
    (lib_id "Device:R")
    (property "Reference" "R?")
    (property "Sim.Device" "SPICE")
    (property "Sim.Library" "models/model.kicad_sim")
    (property "Sim.Name" "MODEL")
    (at 1 2 0))
)"#,
    )
    .expect("write schematic");

    let loaded = load_schematic_tree(Path::new(&path)).expect("must load");
    let schematic = loaded
        .schematics
        .iter()
        .find(|schematic| schematic.path == path.canonicalize().unwrap_or(path.clone()))
        .expect("loaded schematic");
    let symbol = schematic
        .screen
        .items
        .iter()
        .find_map(|item| match item {
            SchItem::Symbol(symbol) => Some(symbol),
            _ => None,
        })
        .expect("symbol");

    assert_eq!(
        load_symbol_sim_library_content(&schematic.path, &schematic.screen, symbol),
        Some(SimLibraryContent {
            source: SimLibrarySource::Filesystem(dir.join("models/model.kicad_sim")),
            text: "env-model".to_string(),
        })
    );

    match old_spice_lib_dir {
        Some(value) => {
            // SAFETY: restore previous process environment after the test mutation above.
            unsafe { env::set_var("SPICE_LIB_DIR", value) }
        }
        None => {
            // SAFETY: restore previous process environment after the test mutation above.
            unsafe { env::remove_var("SPICE_LIB_DIR") }
        }
    }
    let _ = fs::remove_file(path);
    let _ = fs::remove_file(dir.join("models/model.kicad_sim"));
    let _ = fs::remove_dir_all(dir);
}

#[test]
fn loads_symbol_sim_library_content_from_env_expanded_path() {
    let _env_lock = env_lock();
    let dir = env::temp_dir().join(format!(
        "sim_lib_env_path_{}",
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("clock")
            .as_nanos()
    ));
    fs::create_dir_all(dir.join("models")).expect("create dir");
    fs::write(dir.join("models/model.kicad_sim"), "env-expanded-model").expect("write sim lib");
    let old_sim_models_dir = env::var_os("KI2_SIM_MODELS");
    // SAFETY: tests run in-process and we restore the environment before returning.
    unsafe {
        env::set_var("KI2_SIM_MODELS", dir.join("models"));
    }
    let path = dir.join("env_path_loader.kicad_sch");
    fs::write(
        &path,
        r#"(kicad_sch
  (version 20260306)
  (generator "eeschema")
  (uuid "40000000-0000-0000-0000-000000000314")
  (paper "A4")
  (symbol
    (lib_id "Device:R")
    (property "Reference" "R?")
    (property "Sim.Device" "SPICE")
    (property "Sim.Library" "$KI2_SIM_MODELS/model.kicad_sim")
    (property "Sim.Name" "MODEL")
    (at 1 2 0))
)"#,
    )
    .expect("write schematic");

    let loaded = load_schematic_tree(Path::new(&path)).expect("must load");
    let schematic = loaded
        .schematics
        .iter()
        .find(|schematic| schematic.path == path.canonicalize().unwrap_or(path.clone()))
        .expect("loaded schematic");
    let symbol = schematic
        .screen
        .items
        .iter()
        .find_map(|item| match item {
            SchItem::Symbol(symbol) => Some(symbol),
            _ => None,
        })
        .expect("symbol");

    assert_eq!(
        load_symbol_sim_library_content(&schematic.path, &schematic.screen, symbol),
        Some(SimLibraryContent {
            source: SimLibrarySource::Filesystem(dir.join("models/model.kicad_sim")),
            text: "env-expanded-model".to_string(),
        })
    );

    match old_sim_models_dir {
        Some(value) => {
            // SAFETY: restore previous process environment after the test mutation above.
            unsafe { env::set_var("KI2_SIM_MODELS", value) }
        }
        None => {
            // SAFETY: restore previous process environment after the test mutation above.
            unsafe { env::remove_var("KI2_SIM_MODELS") }
        }
    }
    let _ = fs::remove_file(path);
    let _ = fs::remove_file(dir.join("models/model.kicad_sim"));
    let _ = fs::remove_dir_all(dir);
}

#[test]
fn loads_symbol_sim_library_content_from_braced_env_expanded_path() {
    let _env_lock = env_lock();
    let dir = env::temp_dir().join(format!(
        "sim_lib_braced_env_path_{}",
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("clock")
            .as_nanos()
    ));
    fs::create_dir_all(dir.join("models")).expect("create dir");
    fs::write(
        dir.join("models/model.kicad_sim"),
        "braced-env-expanded-model",
    )
    .expect("write sim lib");
    let old_sim_models_dir = env::var_os("KI2_SIM_MODELS_BRACED");
    // SAFETY: tests run in-process and we restore the environment before returning.
    unsafe {
        env::set_var("KI2_SIM_MODELS_BRACED", dir.join("models"));
    }
    let path = dir.join("braced_env_path_loader.kicad_sch");
    fs::write(
        &path,
        r#"(kicad_sch
  (version 20260306)
  (generator "eeschema")
  (uuid "40000000-0000-0000-0000-000000000315")
  (paper "A4")
  (symbol
    (lib_id "Device:R")
    (property "Reference" "R?")
    (property "Sim.Device" "SPICE")
    (property "Sim.Library" "${KI2_SIM_MODELS_BRACED}/model.kicad_sim")
    (property "Sim.Name" "MODEL")
    (at 1 2 0))
)"#,
    )
    .expect("write schematic");

    let loaded = load_schematic_tree(Path::new(&path)).expect("must load");
    let schematic = loaded
        .schematics
        .iter()
        .find(|schematic| schematic.path == path.canonicalize().unwrap_or(path.clone()))
        .expect("loaded schematic");
    let symbol = schematic
        .screen
        .items
        .iter()
        .find_map(|item| match item {
            SchItem::Symbol(symbol) => Some(symbol),
            _ => None,
        })
        .expect("symbol");

    assert_eq!(
        load_symbol_sim_library_content(&schematic.path, &schematic.screen, symbol),
        Some(SimLibraryContent {
            source: SimLibrarySource::Filesystem(dir.join("models/model.kicad_sim")),
            text: "braced-env-expanded-model".to_string(),
        })
    );

    match old_sim_models_dir {
        Some(value) => {
            // SAFETY: restore previous process environment after the test mutation above.
            unsafe { env::set_var("KI2_SIM_MODELS_BRACED", value) }
        }
        None => {
            // SAFETY: restore previous process environment after the test mutation above.
            unsafe { env::remove_var("KI2_SIM_MODELS_BRACED") }
        }
    }
    let _ = fs::remove_file(path);
    let _ = fs::remove_file(dir.join("models/model.kicad_sim"));
    let _ = fs::remove_dir_all(dir);
}

#[test]
fn loads_symbol_sim_library_content_from_windows_style_relative_path() {
    let dir = env::temp_dir().join(format!(
        "sim_lib_windows_path_{}",
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("clock")
            .as_nanos()
    ));
    fs::create_dir_all(dir.join("models")).expect("create dir");
    fs::write(dir.join("models/model.kicad_sim"), "windows-style-model").expect("write sim lib");
    let path = dir.join("windows_path_loader.kicad_sch");
    fs::write(
        &path,
        r#"(kicad_sch
  (version 20260306)
  (generator "eeschema")
  (uuid "40000000-0000-0000-0000-000000000316")
  (paper "A4")
  (symbol
    (lib_id "Device:R")
    (property "Reference" "R?")
    (property "Sim.Device" "SPICE")
    (property "Sim.Library" "models\\model.kicad_sim")
    (property "Sim.Name" "MODEL")
    (at 1 2 0))
)"#,
    )
    .expect("write schematic");

    let loaded = load_schematic_tree(Path::new(&path)).expect("must load");
    let schematic = loaded
        .schematics
        .iter()
        .find(|schematic| schematic.path == path.canonicalize().unwrap_or(path.clone()))
        .expect("loaded schematic");
    let symbol = schematic
        .screen
        .items
        .iter()
        .find_map(|item| match item {
            SchItem::Symbol(symbol) => Some(symbol),
            _ => None,
        })
        .expect("symbol");
    let resolved_path = dir
        .join("models/model.kicad_sim")
        .canonicalize()
        .unwrap_or(dir.join("models/model.kicad_sim"));

    assert_eq!(
        load_symbol_sim_library_content(&schematic.path, &schematic.screen, symbol),
        Some(SimLibraryContent {
            source: SimLibrarySource::Filesystem(resolved_path),
            text: "windows-style-model".to_string(),
        })
    );

    let _ = fs::remove_file(path);
    let _ = fs::remove_file(dir.join("models/model.kicad_sim"));
    let _ = fs::remove_dir_all(dir);
}

#[test]
fn classifies_symbol_sim_library_kind_from_embedded_sources() {
    let src = r#"(kicad_sch
  (version 20260306)
  (generator "eeschema")
  (uuid "40000000-0000-0000-0000-000000000315")
  (paper "A4")
  (embedded_files
    (file (name "driver.ibs") (type model) (data |ibis-model|)))
  (symbol
    (lib_id "Device:R")
    (property "Reference" "R?")
    (property "Sim.Device" "SPICE")
    (property "Sim.Library" "driver.ibs")
    (property "Sim.Name" "MODEL")
    (at 1 2 0))
)"#;
    let path = temp_schematic("resolver_embedded_sim_library_kind", src);
    let loaded = load_schematic_tree(Path::new(&path)).expect("must load");
    let schematic = loaded
        .schematics
        .iter()
        .find(|schematic| schematic.path == path.canonicalize().unwrap_or(path.clone()))
        .expect("loaded schematic");
    let symbol = schematic
        .screen
        .items
        .iter()
        .find_map(|item| match item {
            SchItem::Symbol(symbol) => Some(symbol),
            _ => None,
        })
        .expect("symbol");

    assert_eq!(
        classify_symbol_sim_library_kind(&schematic.path, &schematic.screen, symbol),
        Some(SimLibraryKind::Ibis)
    );
    assert_eq!(
        resolve_symbol_sim_library(&schematic.path, &schematic.screen, symbol),
        Some(ResolvedSimLibrary {
            source: SimLibrarySource::SchematicEmbedded {
                name: "driver.ibs".to_string(),
            },
            kind: SimLibraryKind::Ibis,
        })
    );

    let _ = fs::remove_file(path);
}

#[test]
fn classifies_uppercase_ibs_extension_as_spice_library_kind() {
    let src = r#"(kicad_sch
  (version 20260306)
  (generator "eeschema")
  (uuid "40000000-0000-0000-0000-000000000315")
  (paper "A4")
  (embedded_files
    (file (name "driver.IBS") (type model) (data |ibis-model|)))
  (symbol
    (lib_id "Device:R")
    (property "Reference" "R?")
    (property "Sim.Device" "SPICE")
    (property "Sim.Library" "driver.IBS")
    (property "Sim.Name" "MODEL")
    (at 1 2 0))
)"#;
    let path = temp_schematic("resolver_uppercase_ibs_library_kind", src);
    let loaded = load_schematic_tree(Path::new(&path)).expect("must load");
    let schematic = loaded
        .schematics
        .iter()
        .find(|schematic| schematic.path == path.canonicalize().unwrap_or(path.clone()))
        .expect("loaded schematic");
    let symbol = schematic
        .screen
        .items
        .iter()
        .find_map(|item| match item {
            SchItem::Symbol(symbol) => Some(symbol),
            _ => None,
        })
        .expect("symbol");

    assert_eq!(
        classify_symbol_sim_library_kind(&schematic.path, &schematic.screen, symbol),
        Some(SimLibraryKind::Spice)
    );
    assert_eq!(
        resolve_symbol_sim_library(&schematic.path, &schematic.screen, symbol),
        Some(ResolvedSimLibrary {
            source: SimLibrarySource::SchematicEmbedded {
                name: "driver.IBS".to_string(),
            },
            kind: SimLibraryKind::Spice,
        })
    );

    let _ = fs::remove_file(path);
}

#[test]
fn load_tree_hydrates_resolved_sim_library_on_symbol() {
    let src = r#"(kicad_sch
  (version 20260306)
  (generator "eeschema")
  (uuid "40000000-0000-0000-0000-000000000316")
  (paper "A4")
  (embedded_files
    (file (name "top.kicad_sim") (type model) (data |model-text|)))
  (symbol
    (lib_id "Device:R")
    (property "Reference" "R?")
    (property "Sim.Device" "SPICE")
    (property "Sim.Library" "top.kicad_sim")
    (property "Sim.Name" "MODEL")
    (at 1 2 0))
)"#;
    let path = temp_schematic("loader_hydrates_resolved_sim_library", src);
    let loaded = load_schematic_tree(Path::new(&path)).expect("must load");
    let schematic = loaded
        .schematics
        .iter()
        .find(|schematic| schematic.path == path.canonicalize().unwrap_or(path.clone()))
        .expect("loaded schematic");
    let symbol = schematic
        .screen
        .items
        .iter()
        .find_map(|item| match item {
            SchItem::Symbol(symbol) => Some(symbol),
            _ => None,
        })
        .expect("symbol");

    assert_eq!(
        symbol
            .sim_model
            .as_ref()
            .and_then(|sim_model| sim_model.resolved_library.clone()),
        Some(ResolvedSimLibrary {
            source: SimLibrarySource::SchematicEmbedded {
                name: "top.kicad_sim".to_string(),
            },
            kind: SimLibraryKind::Spice,
        })
    );

    let _ = fs::remove_file(path);
}

#[test]
fn resolves_symbol_sim_model_from_embedded_spice_subckt() {
    let src = r#"(kicad_sch
  (version 20260306)
  (generator "eeschema")
  (uuid "40000000-0000-0000-0000-000000000317")
  (paper "A4")
  (embedded_files
    (file
      (name "top.kicad_sim")
      (type model)
      (data |* comment
.subckt MODEL IN OUT VSS PARAMS: RVAL=1k
+ EXTRA=1
.ends MODEL|)))
  (symbol
    (lib_id "Device:R")
    (property "Reference" "R?")
    (property "Sim.Device" "SPICE")
    (property "Sim.Library" "top.kicad_sim")
    (property "Sim.Name" "MODEL")
    (at 1 2 0))
)"#;
    let path = temp_schematic("resolver_embedded_spice_subckt", src);
    let loaded = load_schematic_tree(Path::new(&path)).expect("must load");
    let schematic = loaded
        .schematics
        .iter()
        .find(|schematic| schematic.path == path.canonicalize().unwrap_or(path.clone()))
        .expect("loaded schematic");
    let symbol = schematic
        .screen
        .items
        .iter()
        .find_map(|item| match item {
            SchItem::Symbol(symbol) => Some(symbol),
            _ => None,
        })
        .expect("symbol");

    assert_eq!(
        resolve_symbol_sim_model(&schematic.path, &schematic.screen, symbol),
        Some(ki2::sim::ResolvedSimModel {
            library: ResolvedSimLibrary {
                source: SimLibrarySource::SchematicEmbedded {
                    name: "top.kicad_sim".to_string(),
                },
                kind: SimLibraryKind::Spice,
            },
            name: "MODEL".to_string(),
            kind: ResolvedSimModelKind::SpiceSubckt,
            model_type: None,
            ibis_model_type: None,
            diff_pin: None,
            pins: vec!["IN".to_string(), "OUT".to_string(), "VSS".to_string()],
            params: vec![
                ("RVAL".to_string(), Some("1k".to_string())),
                ("EXTRA".to_string(), Some("1".to_string())),
            ],
        })
    );

    let _ = fs::remove_file(path);
}

#[test]
fn resolves_symbol_sim_model_from_embedded_spice_include_chain() {
    let src = r#"(kicad_sch
  (version 20260306)
  (generator "eeschema")
  (uuid "40000000-0000-0000-0000-000000000321")
  (paper "A4")
  (embedded_files
    (file
      (name "models/top.kicad_sim")
      (type model)
      (data |.include "child.lib"|))
    (file
      (name "models/child.lib")
      (type model)
      (data |.subckt MODEL IN OUT
.ends MODEL|)))
  (symbol
    (lib_id "Device:R")
    (property "Reference" "R?")
    (property "Sim.Device" "SPICE")
    (property "Sim.Library" "models/top.kicad_sim")
    (property "Sim.Name" "MODEL")
    (at 1 2 0))
)"#;
    let path = temp_schematic("resolver_embedded_spice_include_chain", src);
    let loaded = load_schematic_tree(Path::new(&path)).expect("must load");
    let schematic = loaded
        .schematics
        .iter()
        .find(|schematic| schematic.path == path.canonicalize().unwrap_or(path.clone()))
        .expect("loaded schematic");
    let symbol = schematic
        .screen
        .items
        .iter()
        .find_map(|item| match item {
            SchItem::Symbol(symbol) => Some(symbol),
            _ => None,
        })
        .expect("symbol");

    assert_eq!(
        resolve_symbol_sim_model(&schematic.path, &schematic.screen, symbol),
        Some(ki2::sim::ResolvedSimModel {
            library: ResolvedSimLibrary {
                source: SimLibrarySource::SchematicEmbedded {
                    name: "models/top.kicad_sim".to_string(),
                },
                kind: SimLibraryKind::Spice,
            },
            name: "MODEL".to_string(),
            kind: ResolvedSimModelKind::SpiceSubckt,
            model_type: None,
            ibis_model_type: None,
            diff_pin: None,
            pins: vec!["IN".to_string(), "OUT".to_string()],
            params: Vec::new(),
        })
    );

    let _ = fs::remove_file(path);
}

#[test]
fn resolves_symbol_sim_model_from_mixed_case_spice_include_chain() {
    let src = r#"(kicad_sch
  (version 20260306)
  (generator "eeschema")
  (uuid "40000000-0000-0000-0000-00000000032d")
  (paper "A4")
  (embedded_files
    (file
      (name "models/top.kicad_sim")
      (type model)
      (data |.InClUdE "child.lib"|))
    (file
      (name "models/child.lib")
      (type model)
      (data |.subckt MODEL IN OUT
.ends MODEL|)))
  (symbol
    (lib_id "Device:R")
    (property "Reference" "R?")
    (property "Sim.Device" "SPICE")
    (property "Sim.Library" "models/top.kicad_sim")
    (property "Sim.Name" "MODEL")
    (at 1 2 0))
)"#;
    let path = temp_schematic("resolver_mixed_case_spice_include_chain", src);
    let loaded = load_schematic_tree(Path::new(&path)).expect("must load");
    let schematic = loaded
        .schematics
        .iter()
        .find(|schematic| schematic.path == path.canonicalize().unwrap_or(path.clone()))
        .expect("loaded schematic");
    let symbol = schematic
        .screen
        .items
        .iter()
        .find_map(|item| match item {
            SchItem::Symbol(symbol) => Some(symbol),
            _ => None,
        })
        .expect("symbol");

    assert_eq!(
        resolve_symbol_sim_model(&schematic.path, &schematic.screen, symbol),
        Some(ki2::sim::ResolvedSimModel {
            library: ResolvedSimLibrary {
                source: SimLibrarySource::SchematicEmbedded {
                    name: "models/top.kicad_sim".to_string(),
                },
                kind: SimLibraryKind::Spice,
            },
            name: "MODEL".to_string(),
            kind: ResolvedSimModelKind::SpiceSubckt,
            model_type: None,
            ibis_model_type: None,
            diff_pin: None,
            pins: vec!["IN".to_string(), "OUT".to_string()],
            params: Vec::new(),
        })
    );

    let _ = fs::remove_file(path);
}

#[test]
fn resolves_symbol_sim_model_in_include_document_order() {
    // upstream: SPICE_LIBRARY_PARSER::parseFile enqueues root-level
    //   modelUnits and recurses into dotInclude nodes in document
    //   order, and SIM_LIBRARY::FindModel returns the first matching
    //   queue entry — the include's MODEL precedes the later root
    //   .model with the same name
    let src = r#"(kicad_sch
  (version 20260306)
  (generator "eeschema")
  (uuid "40000000-0000-0000-0000-00000000032e")
  (paper "A4")
  (embedded_files
    (file
      (name "top.kicad_sim")
      (type model)
      (data |.include "child.lib"
.model MODEL R(r=1)|))
    (file
      (name "child.lib")
      (type model)
      (data |.model MODEL C(c=1)|)))
  (symbol
    (lib_id "Device:R")
    (property "Reference" "R?")
    (property "Sim.Device" "SPICE")
    (property "Sim.Library" "top.kicad_sim")
    (property "Sim.Name" "MODEL")
    (at 1 2 0))
)"#;
    let path = temp_schematic("resolver_spice_include_document_order", src);
    let loaded = load_schematic_tree(Path::new(&path)).expect("must load");
    let schematic = loaded
        .schematics
        .iter()
        .find(|schematic| schematic.path == path.canonicalize().unwrap_or(path.clone()))
        .expect("loaded schematic");
    let symbol = schematic
        .screen
        .items
        .iter()
        .find_map(|item| match item {
            SchItem::Symbol(symbol) => Some(symbol),
            _ => None,
        })
        .expect("symbol");

    let model = resolve_symbol_sim_model(&schematic.path, &schematic.screen, symbol)
        .expect("model resolves");
    assert_eq!(model.name, "MODEL");
    assert_eq!(model.model_type.as_deref(), Some("C"));
    assert_eq!(model.params, vec![("c".to_string(), Some("1".to_string()))]);

    let _ = fs::remove_file(path);
}

#[test]
fn resolves_symbol_sim_model_skipping_subckt_interior_models() {
    // upstream: selected nodes inside a dotSubckt body are children of
    //   that unit in the parse tree and are never visited by
    //   parseFile's root loop, so the nested .model MODEL is not in the
    //   queue and the include's MODEL resolves
    let src = r#"(kicad_sch
  (version 20260306)
  (generator "eeschema")
  (uuid "40000000-0000-0000-0000-00000000032f")
  (paper "A4")
  (embedded_files
    (file
      (name "top.kicad_sim")
      (type model)
      (data |.subckt other in out
.model MODEL R(r=1)
.ends other
.include "child.lib"|))
    (file
      (name "child.lib")
      (type model)
      (data |.model MODEL C(c=1)|)))
  (symbol
    (lib_id "Device:R")
    (property "Reference" "R?")
    (property "Sim.Device" "SPICE")
    (property "Sim.Library" "top.kicad_sim")
    (property "Sim.Name" "MODEL")
    (at 1 2 0))
)"#;
    let path = temp_schematic("resolver_spice_subckt_interior_skip", src);
    let loaded = load_schematic_tree(Path::new(&path)).expect("must load");
    let schematic = loaded
        .schematics
        .iter()
        .find(|schematic| schematic.path == path.canonicalize().unwrap_or(path.clone()))
        .expect("loaded schematic");
    let symbol = schematic
        .screen
        .items
        .iter()
        .find_map(|item| match item {
            SchItem::Symbol(symbol) => Some(symbol),
            _ => None,
        })
        .expect("symbol");

    let model = resolve_symbol_sim_model(&schematic.path, &schematic.screen, symbol)
        .expect("model resolves");
    assert_eq!(model.name, "MODEL");
    assert_eq!(model.model_type.as_deref(), Some("C"));
    assert_eq!(model.params, vec![("c".to_string(), Some("1".to_string()))]);

    let _ = fs::remove_file(path);
}

#[test]
fn resolves_symbol_sim_model_from_embedded_ibis_component() {
    let src = r#"(kicad_sch
  (version 20260306)
  (generator "eeschema")
  (uuid "40000000-0000-0000-0000-00000000031a")
  (paper "A4")
  (embedded_files
    (file
      (name "driver.ibs")
      (type model)
      (data |[Component] DRIVER
[Pin]
pin signal model
A1 SIGA MODEL_A
B2 SIGB MODEL_B
[Model] MODEL_A
Model_type Output
|)))
  (symbol
    (lib_id "Device:R")
    (property "Reference" "R?")
    (property "Sim.Device" "SPICE")
    (property "Sim.Library" "driver.ibs")
    (property "Sim.Name" "DRIVER")
    (property "Sim.Ibis.Pin" "A1")
    (property "Sim.Ibis.Model" "MODEL_A")
    (at 1 2 0))
)"#;
    let path = temp_schematic("resolver_embedded_ibis_component", src);
    let loaded = load_schematic_tree(Path::new(&path)).expect("must load");
    let schematic = loaded
        .schematics
        .iter()
        .find(|schematic| schematic.path == path.canonicalize().unwrap_or(path.clone()))
        .expect("loaded schematic");
    let symbol = schematic
        .screen
        .items
        .iter()
        .find_map(|item| match item {
            SchItem::Symbol(symbol) => Some(symbol),
            _ => None,
        })
        .expect("symbol");

    assert_eq!(
        resolve_symbol_sim_model(&schematic.path, &schematic.screen, symbol),
        Some(ki2::sim::ResolvedSimModel {
            library: ResolvedSimLibrary {
                source: SimLibrarySource::SchematicEmbedded {
                    name: "driver.ibs".to_string(),
                },
                kind: SimLibraryKind::Ibis,
            },
            name: "DRIVER".to_string(),
            kind: ResolvedSimModelKind::IbisComponent,
            model_type: Some("MODEL_A".to_string()),
            ibis_model_type: Some("Output".to_string()),
            diff_pin: None,
            pins: vec!["A1".to_string(), "B2".to_string()],
            params: Vec::new(),
        })
    );

    let _ = fs::remove_file(path);
}

#[test]
fn resolves_symbol_sim_model_diff_pin_from_embedded_ibis_component() {
    let src = r#"(kicad_sch
  (version 20260306)
  (generator "eeschema")
  (uuid "40000000-0000-0000-0000-00000000031f")
  (paper "A4")
  (embedded_files
    (file
      (name "driver.ibs")
      (type model)
      (data |[Component] DRIVER
[Pin]
pin signal model
A1 SIGA MODEL_A
B2 SIGB MODEL_B
[Diff Pin]
A1 B2
|)))
  (symbol
    (lib_id "Device:R")
    (property "Reference" "R?")
    (property "Sim.Device" "SPICE")
    (property "Sim.Library" "driver.ibs")
    (property "Sim.Name" "DRIVER")
    (property "Sim.Ibis.Pin" "A1")
    (property "Sim.Ibis.Model" "MODEL_A")
    (at 1 2 0))
)"#;
    let path = temp_schematic("resolver_embedded_ibis_diff_pin", src);
    let loaded = load_schematic_tree(Path::new(&path)).expect("must load");
    let schematic = loaded
        .schematics
        .iter()
        .find(|schematic| schematic.path == path.canonicalize().unwrap_or(path.clone()))
        .expect("loaded schematic");
    let symbol = schematic
        .screen
        .items
        .iter()
        .find_map(|item| match item {
            SchItem::Symbol(symbol) => Some(symbol),
            _ => None,
        })
        .expect("symbol");

    assert_eq!(
        resolve_symbol_sim_model(&schematic.path, &schematic.screen, symbol),
        Some(ki2::sim::ResolvedSimModel {
            library: ResolvedSimLibrary {
                source: SimLibrarySource::SchematicEmbedded {
                    name: "driver.ibs".to_string(),
                },
                kind: SimLibraryKind::Ibis,
            },
            name: "DRIVER".to_string(),
            kind: ResolvedSimModelKind::IbisComponent,
            model_type: Some("MODEL_A".to_string()),
            ibis_model_type: None,
            diff_pin: Some("B2".to_string()),
            pins: vec!["A1".to_string(), "B2".to_string()],
            params: Vec::new(),
        })
    );

    let _ = fs::remove_file(path);
}

#[test]
fn load_tree_hydrates_resolved_spice_model_pins_on_symbol() {
    let src = r#"(kicad_sch
  (version 20260306)
  (generator "eeschema")
  (uuid "40000000-0000-0000-0000-000000000318")
  (paper "A4")
  (embedded_files
    (file
      (name "top.kicad_sim")
      (type model)
      (data |.subckt MODEL A B C PARAMS: RVAL=1k EXTRA=1
.ends MODEL|)))
  (symbol
    (lib_id "Device:R")
    (property "Reference" "R?")
    (property "Sim.Device" "SPICE")
    (property "Sim.Library" "top.kicad_sim")
    (property "Sim.Name" "MODEL")
    (at 1 2 0))
)"#;
    let path = temp_schematic("loader_hydrates_resolved_spice_model_pins", src);
    let loaded = load_schematic_tree(Path::new(&path)).expect("must load");
    let schematic = loaded
        .schematics
        .iter()
        .find(|schematic| schematic.path == path.canonicalize().unwrap_or(path.clone()))
        .expect("loaded schematic");
    let symbol = schematic
        .screen
        .items
        .iter()
        .find_map(|item| match item {
            SchItem::Symbol(symbol) => Some(symbol),
            _ => None,
        })
        .expect("symbol");

    assert_eq!(
        symbol
            .sim_model
            .as_ref()
            .and_then(|sim_model| sim_model.resolved_name.as_deref()),
        Some("MODEL")
    );
    assert_eq!(
        symbol
            .sim_model
            .as_ref()
            .and_then(|sim_model| sim_model.resolved_kind),
        Some(ResolvedSimModelKind::SpiceSubckt)
    );
    assert_eq!(
        symbol
            .sim_model
            .as_ref()
            .map(|sim_model| sim_model.generated_pin_names.clone()),
        Some(vec!["A".to_string(), "B".to_string(), "C".to_string()])
    );
    assert_eq!(
        symbol
            .sim_model
            .as_ref()
            .map(|sim_model| sim_model.generated_param_pairs.clone()),
        Some(vec![
            ("RVAL".to_string(), Some("1k".to_string())),
            ("EXTRA".to_string(), Some("1".to_string())),
        ])
    );

    let _ = fs::remove_file(path);
}

#[test]
fn load_tree_hydrates_resolved_spice_model_from_filesystem_include_chain() {
    let dir = temp_dir_path("loader_spice_include_chain");
    fs::create_dir_all(dir.join("models")).expect("create models dir");
    fs::write(dir.join("models/top.kicad_sim"), ".include child.lib\n").expect("write top sim lib");
    fs::write(dir.join("models/child.lib"), ".model MODEL NPN (BF=100)\n")
        .expect("write child sim lib");

    let src = r#"(kicad_sch
  (version 20260306)
  (generator "eeschema")
  (uuid "40000000-0000-0000-0000-000000000322")
  (paper "A4")
  (symbol
    (lib_id "Device:R")
    (property "Reference" "R?")
    (property "Sim.Device" "SPICE")
    (property "Sim.Library" "models/top.kicad_sim")
    (property "Sim.Name" "MODEL")
    (at 1 2 0))
)"#;
    let path = dir.join("include_chain.kicad_sch");
    fs::write(&path, src).expect("write schematic");
    let loaded = load_schematic_tree(&path).expect("must load");
    let schematic = loaded
        .schematics
        .iter()
        .find(|schematic| schematic.path == path.canonicalize().unwrap_or(path.clone()))
        .expect("loaded schematic");
    let symbol = schematic
        .screen
        .items
        .iter()
        .find_map(|item| match item {
            SchItem::Symbol(symbol) => Some(symbol),
            _ => None,
        })
        .expect("symbol");

    assert_eq!(
        symbol
            .sim_model
            .as_ref()
            .and_then(|sim_model| sim_model.resolved_model_type.as_deref()),
        Some("NPN")
    );
    assert_eq!(
        symbol
            .sim_model
            .as_ref()
            .map(|sim_model| sim_model.generated_param_pairs.clone()),
        Some(vec![("BF".to_string(), Some("100".to_string()))])
    );

    let _ = fs::remove_file(dir.join("models/top.kicad_sim"));
    let _ = fs::remove_file(dir.join("models/child.lib"));
    let _ = fs::remove_file(&path);
    let _ = fs::remove_dir_all(dir);
}

#[test]
fn load_tree_hydrates_filesystem_spice_include_from_project_fallback_path() {
    let dir = temp_dir_path("loader_filesystem_spice_include_project_fallback");
    fs::create_dir_all(dir.join("models")).expect("create models dir");
    fs::write(dir.join("models/top.kicad_sim"), ".include child.lib\n").expect("write top sim lib");
    fs::write(dir.join("child.lib"), ".model MODEL NPN (BF=100)\n").expect("write child sim lib");

    let src = r#"(kicad_sch
  (version 20260306)
  (generator "eeschema")
  (uuid "40000000-0000-0000-0000-000000000322")
  (paper "A4")
  (symbol
    (lib_id "Device:R")
    (property "Reference" "R?")
    (property "Sim.Device" "SPICE")
    (property "Sim.Library" "models/top.kicad_sim")
    (property "Sim.Name" "MODEL")
    (at 1 2 0))
)"#;
    let path = dir.join("include_chain.kicad_sch");
    fs::write(&path, src).expect("write schematic");
    let loaded = load_schematic_tree(&path).expect("must load");
    let schematic = loaded
        .schematics
        .iter()
        .find(|schematic| schematic.path == path.canonicalize().unwrap_or(path.clone()))
        .expect("loaded schematic");
    let symbol = schematic
        .screen
        .items
        .iter()
        .find_map(|item| match item {
            SchItem::Symbol(symbol) => Some(symbol),
            _ => None,
        })
        .expect("symbol");

    assert_eq!(
        symbol
            .sim_model
            .as_ref()
            .and_then(|sim_model| sim_model.resolved_model_type.as_deref()),
        Some("NPN")
    );
    assert_eq!(
        symbol
            .sim_model
            .as_ref()
            .map(|sim_model| sim_model.generated_param_pairs.clone()),
        Some(vec![("BF".to_string(), Some("100".to_string()))])
    );

    let _ = fs::remove_file(dir.join("models/top.kicad_sim"));
    let _ = fs::remove_file(dir.join("child.lib"));
    let _ = fs::remove_file(&path);
    let _ = fs::remove_dir_all(dir);
}

#[test]
fn load_tree_hydrates_embedded_spice_include_from_project_fallback_path() {
    let dir = temp_dir_path("loader_embedded_spice_include_project_fallback");
    fs::create_dir_all(&dir).expect("create temp dir");
    fs::write(dir.join("child.lib"), ".model MODEL NPN (BF=100)\n").expect("write child sim lib");

    let src = r#"(kicad_sch
  (version 20260306)
  (generator "eeschema")
  (uuid "40000000-0000-0000-0000-000000000322")
  (paper "A4")
  (embedded_files
    (file
      (name "models/top.kicad_sim")
      (type model)
      (data |.include child.lib
|)))
  (symbol
    (lib_id "Device:R")
    (property "Reference" "R?")
    (property "Sim.Device" "SPICE")
    (property "Sim.Library" "models/top.kicad_sim")
    (property "Sim.Name" "MODEL")
    (at 1 2 0))
)"#;
    let path = dir.join("include_chain.kicad_sch");
    fs::write(&path, src).expect("write schematic");
    let loaded = load_schematic_tree(&path).expect("must load");
    let schematic = loaded
        .schematics
        .iter()
        .find(|schematic| schematic.path == path.canonicalize().unwrap_or(path.clone()))
        .expect("loaded schematic");
    let symbol = schematic
        .screen
        .items
        .iter()
        .find_map(|item| match item {
            SchItem::Symbol(symbol) => Some(symbol),
            _ => None,
        })
        .expect("symbol");

    assert_eq!(
        symbol
            .sim_model
            .as_ref()
            .and_then(|sim_model| sim_model.resolved_model_type.as_deref()),
        Some("NPN")
    );
    assert_eq!(
        symbol
            .sim_model
            .as_ref()
            .map(|sim_model| sim_model.generated_param_pairs.clone()),
        Some(vec![("BF".to_string(), Some("100".to_string()))])
    );

    let _ = fs::remove_file(dir.join("child.lib"));
    let _ = fs::remove_file(&path);
    let _ = fs::remove_dir_all(dir);
}

#[test]
fn load_tree_hydrates_resolved_spice_model_from_backslash_include_chain() {
    let dir = temp_dir_path("loader_spice_backslash_include_chain");
    fs::create_dir_all(dir.join("models/child")).expect("create models dir");
    fs::write(
        dir.join("models/top.kicad_sim"),
        ".include \"child\\\\child.lib\"\n",
    )
    .expect("write top sim lib");
    fs::write(
        dir.join("models/child/child.lib"),
        ".model MODEL NPN (BF=100)\n",
    )
    .expect("write child sim lib");

    let src = r#"(kicad_sch
  (version 20260306)
  (generator "eeschema")
  (uuid "40000000-0000-0000-0000-000000000323")
  (paper "A4")
  (symbol
    (lib_id "Device:R")
    (property "Reference" "R?")
    (property "Sim.Device" "SPICE")
    (property "Sim.Library" "models/top.kicad_sim")
    (property "Sim.Name" "MODEL")
    (at 1 2 0))
)"#;
    let path = dir.join("backslash_include_chain.kicad_sch");
    fs::write(&path, src).expect("write schematic");
    let loaded = load_schematic_tree(&path).expect("must load");
    let schematic = loaded
        .schematics
        .iter()
        .find(|schematic| schematic.path == path.canonicalize().unwrap_or(path.clone()))
        .expect("loaded schematic");
    let symbol = schematic
        .screen
        .items
        .iter()
        .find_map(|item| match item {
            SchItem::Symbol(symbol) => Some(symbol),
            _ => None,
        })
        .expect("symbol");

    assert_eq!(
        symbol
            .sim_model
            .as_ref()
            .and_then(|sim_model| sim_model.resolved_model_type.as_deref()),
        Some("NPN")
    );
    assert_eq!(
        symbol
            .sim_model
            .as_ref()
            .map(|sim_model| sim_model.generated_param_pairs.clone()),
        Some(vec![("BF".to_string(), Some("100".to_string()))])
    );

    let _ = fs::remove_file(dir.join("models/top.kicad_sim"));
    let _ = fs::remove_file(dir.join("models/child/child.lib"));
    let _ = fs::remove_file(&path);
    let _ = fs::remove_dir_all(dir);
}

#[test]
fn load_tree_hydrates_resolved_ibis_component_pins_on_symbol() {
    let src = r#"(kicad_sch
  (version 20260306)
  (generator "eeschema")
  (uuid "40000000-0000-0000-0000-00000000031b")
  (paper "A4")
  (embedded_files
    (file
      (name "driver.ibs")
      (type model)
      (data |[Component] DRIVER
[Pin]
pin signal model
A1 SIGA MODEL_A
B2 SIGB MODEL_B
[Model] MODEL_A
Model_type Output
|)))
  (symbol
    (lib_id "Device:R")
    (property "Reference" "R?")
    (property "Sim.Device" "SPICE")
    (property "Sim.Library" "driver.ibs")
    (property "Sim.Name" "DRIVER")
    (property "Sim.Ibis.Pin" "A1")
    (property "Sim.Ibis.Model" "MODEL_A")
    (at 1 2 0))
)"#;
    let path = temp_schematic("loader_hydrates_resolved_ibis_component_pins", src);
    let loaded = load_schematic_tree(Path::new(&path)).expect("must load");
    let schematic = loaded
        .schematics
        .iter()
        .find(|schematic| schematic.path == path.canonicalize().unwrap_or(path.clone()))
        .expect("loaded schematic");
    let symbol = schematic
        .screen
        .items
        .iter()
        .find_map(|item| match item {
            SchItem::Symbol(symbol) => Some(symbol),
            _ => None,
        })
        .expect("symbol");

    assert_eq!(
        symbol
            .sim_model
            .as_ref()
            .and_then(|sim_model| sim_model.resolved_name.as_deref()),
        Some("DRIVER")
    );
    assert_eq!(
        symbol
            .sim_model
            .as_ref()
            .and_then(|sim_model| sim_model.resolved_kind),
        Some(ResolvedSimModelKind::IbisComponent)
    );
    assert_eq!(
        symbol
            .sim_model
            .as_ref()
            .and_then(|sim_model| sim_model.resolved_model_type.as_deref()),
        Some("MODEL_A")
    );
    assert_eq!(
        symbol
            .sim_model
            .as_ref()
            .and_then(|sim_model| sim_model.resolved_ibis_model_type.as_deref()),
        Some("Output")
    );
    assert_eq!(
        symbol
            .sim_model
            .as_ref()
            .map(|sim_model| sim_model.generated_pin_names.clone()),
        Some(vec!["A1".to_string(), "B2".to_string()])
    );
    assert_eq!(
        symbol
            .sim_model
            .as_ref()
            .map(|sim_model| sim_model.generated_param_pairs.clone()),
        Some(Vec::new())
    );

    let _ = fs::remove_file(path);
}

#[test]
fn load_tree_overrides_resolved_ibis_kind_from_sim_type() {
    let src = r#"(kicad_sch
  (version 20260306)
  (generator "eeschema")
  (uuid "40000000-0000-0000-0000-00000000031f")
  (paper "A4")
  (embedded_files
    (file
      (name "driver.ibs")
      (type model)
      (data |[Component] DRIVER
[Pin]
pin signal model
A1 SIGA MODEL_A
[Model] MODEL_A
Model_type Output
|)))
  (symbol
    (lib_id "Device:R")
    (property "Reference" "R?")
    (property "Sim.Device" "SPICE")
    (property "Sim.Type" "DCDRIVER")
    (property "Sim.Library" "driver.ibs")
    (property "Sim.Name" "DRIVER")
    (property "Sim.Ibis.Pin" "A1")
    (property "Sim.Ibis.Model" "MODEL_A")
    (at 1 2 0))
)"#;
    let path = temp_schematic("loader_overrides_resolved_ibis_kind", src);
    let loaded = load_schematic_tree(Path::new(&path)).expect("must load");
    let schematic = loaded
        .schematics
        .iter()
        .find(|schematic| schematic.path == path.canonicalize().unwrap_or(path.clone()))
        .expect("loaded schematic");
    let symbol = schematic
        .screen
        .items
        .iter()
        .find_map(|item| match item {
            SchItem::Symbol(symbol) => Some(symbol),
            _ => None,
        })
        .expect("symbol");

    assert_eq!(
        resolve_symbol_sim_model(&schematic.path, &schematic.screen, symbol),
        Some(ki2::sim::ResolvedSimModel {
            library: ResolvedSimLibrary {
                source: SimLibrarySource::SchematicEmbedded {
                    name: "driver.ibs".to_string(),
                },
                kind: SimLibraryKind::Ibis,
            },
            name: "DRIVER".to_string(),
            kind: ResolvedSimModelKind::IbisDriverDc,
            model_type: Some("MODEL_A".to_string()),
            ibis_model_type: Some("Output".to_string()),
            diff_pin: None,
            pins: vec!["A1".to_string()],
            params: Vec::new(),
        })
    );
    assert_eq!(
        symbol
            .sim_model
            .as_ref()
            .and_then(|sim_model| sim_model.resolved_kind),
        Some(ResolvedSimModelKind::IbisDriverDc)
    );

    let _ = fs::remove_file(path);
}

#[test]
fn load_tree_hydrates_ibis_model_type_from_selected_pin_without_explicit_model() {
    let src = r#"(kicad_sch
  (version 20260306)
  (generator "eeschema")
  (uuid "40000000-0000-0000-0000-00000000031e")
  (paper "A4")
  (embedded_files
    (file
      (name "driver.ibs")
      (type model)
      (data |[Component] DRIVER
[Pin]
pin signal model
A1 SIGA MODEL_A
B2 SIGB MODEL_B
[Model] MODEL_A
Model_type Output
|)))
  (symbol
    (lib_id "Device:R")
    (property "Reference" "R?")
    (property "Sim.Device" "SPICE")
    (property "Sim.Library" "driver.ibs")
    (property "Sim.Name" "DRIVER")
    (property "Sim.Ibis.Pin" "A1")
    (at 1 2 0))
)"#;
    let path = temp_schematic("loader_hydrates_ibis_model_type_from_pin", src);
    let loaded = load_schematic_tree(Path::new(&path)).expect("must load");
    let schematic = loaded
        .schematics
        .iter()
        .find(|schematic| schematic.path == path.canonicalize().unwrap_or(path.clone()))
        .expect("loaded schematic");
    let symbol = schematic
        .screen
        .items
        .iter()
        .find_map(|item| match item {
            SchItem::Symbol(symbol) => Some(symbol),
            _ => None,
        })
        .expect("symbol");

    assert_eq!(
        symbol
            .sim_model
            .as_ref()
            .and_then(|sim_model| sim_model.resolved_model_type.as_deref()),
        Some("MODEL_A")
    );
    assert_eq!(
        symbol
            .sim_model
            .as_ref()
            .and_then(|sim_model| sim_model.resolved_ibis_model_type.as_deref()),
        Some("Output")
    );

    let _ = fs::remove_file(path);
}

#[test]
fn load_tree_does_not_override_resolved_ibis_kind_for_lowercase_type() {
    let src = r#"(kicad_sch
  (version 20260306)
  (generator "eeschema")
  (uuid "40000000-0000-0000-0000-00000000031f")
  (paper "A4")
  (embedded_files
    (file
      (name "driver.ibs")
      (type model)
      (data |[Component] DRIVER
[Pin]
pin signal model
A1 SIGA MODEL_A
[Model] MODEL_A
Model_type Output
|)))
  (symbol
    (lib_id "Device:R")
    (property "Reference" "R?")
    (property "Sim.Device" "SPICE")
    (property "Sim.Type" "dcdriver")
    (property "Sim.Library" "driver.ibs")
    (property "Sim.Name" "DRIVER")
    (property "Sim.Ibis.Pin" "A1")
    (property "Sim.Ibis.Model" "MODEL_A")
    (at 1 2 0))
)"#;
    let path = temp_schematic(
        "loader_does_not_override_resolved_ibis_kind_for_lowercase_type",
        src,
    );
    let loaded = load_schematic_tree(Path::new(&path)).expect("must load");
    let schematic = loaded
        .schematics
        .iter()
        .find(|schematic| schematic.path == path.canonicalize().unwrap_or(path.clone()))
        .expect("loaded schematic");
    let symbol = schematic
        .screen
        .items
        .iter()
        .find_map(|item| match item {
            SchItem::Symbol(symbol) => Some(symbol),
            _ => None,
        })
        .expect("symbol");

    assert_eq!(
        resolve_symbol_sim_model(&schematic.path, &schematic.screen, symbol),
        Some(ki2::sim::ResolvedSimModel {
            library: ResolvedSimLibrary {
                source: SimLibrarySource::SchematicEmbedded {
                    name: "driver.ibs".to_string(),
                },
                kind: SimLibraryKind::Ibis,
            },
            name: "DRIVER".to_string(),
            kind: ResolvedSimModelKind::IbisComponent,
            model_type: Some("MODEL_A".to_string()),
            ibis_model_type: Some("Output".to_string()),
            diff_pin: None,
            pins: vec!["A1".to_string()],
            params: Vec::new(),
        })
    );
    assert_eq!(
        symbol
            .sim_model
            .as_ref()
            .and_then(|sim_model| sim_model.resolved_kind),
        Some(ResolvedSimModelKind::IbisComponent)
    );

    let _ = fs::remove_file(path);
}

#[test]
fn load_tree_hydrates_resolved_ibis_diff_pin_on_symbol() {
    let src = r#"(kicad_sch
  (version 20260306)
  (generator "eeschema")
  (uuid "40000000-0000-0000-0000-000000000320")
  (paper "A4")
  (embedded_files
    (file
      (name "driver.ibs")
      (type model)
      (data |[Component] DRIVER
[Pin]
pin signal model
A1 SIGA MODEL_A
B2 SIGB MODEL_B
[Diff Pin]
A1 B2
|)))
  (symbol
    (lib_id "Device:R")
    (property "Reference" "R?")
    (property "Sim.Device" "SPICE")
    (property "Sim.Library" "driver.ibs")
    (property "Sim.Name" "DRIVER")
    (property "Sim.Ibis.Pin" "A1")
    (property "Sim.Ibis.Model" "MODEL_A")
    (property "Sim.Ibis.Diff" "1")
    (at 1 2 0))
)"#;
    let path = temp_schematic("loader_hydrates_resolved_ibis_diff_pin", src);
    let loaded = load_schematic_tree(Path::new(&path)).expect("must load");
    let schematic = loaded
        .schematics
        .iter()
        .find(|schematic| schematic.path == path.canonicalize().unwrap_or(path.clone()))
        .expect("loaded schematic");
    let symbol = schematic
        .screen
        .items
        .iter()
        .find_map(|item| match item {
            SchItem::Symbol(symbol) => Some(symbol),
            _ => None,
        })
        .expect("symbol");

    assert_eq!(
        symbol
            .sim_model
            .as_ref()
            .map(|sim_model| sim_model.ibis_diff),
        Some(true)
    );
    assert_eq!(
        symbol
            .sim_model
            .as_ref()
            .and_then(|sim_model| sim_model.resolved_ibis_diff_pin.as_deref()),
        Some("B2")
    );

    let _ = fs::remove_file(path);
}

#[test]
fn load_tree_marks_resolved_ibis_libraries_as_ibis_origin() {
    let src = r#"(kicad_sch
  (version 20260306)
  (generator "eeschema")
  (uuid "40000000-0000-0000-0000-00000000031d")
  (paper "A4")
  (embedded_files
    (file
      (name "driver.ibs")
      (type model)
      (data |[Component] DRIVER
[Pin]
pin signal model
A1 SIGA MODEL_A
|)))
  (symbol
    (lib_id "Device:R")
    (property "Reference" "R?")
    (property "Sim.Device" "SPICE")
    (property "Sim.Library" "driver.ibs")
    (property "Sim.Name" "DRIVER")
    (at 1 2 0))
)"#;
    let path = temp_schematic("loader_marks_resolved_ibis_origin", src);
    let loaded = load_schematic_tree(Path::new(&path)).expect("must load");
    let schematic = loaded
        .schematics
        .iter()
        .find(|schematic| schematic.path == path.canonicalize().unwrap_or(path.clone()))
        .expect("loaded schematic");
    let symbol = schematic
        .screen
        .items
        .iter()
        .find_map(|item| match item {
            SchItem::Symbol(symbol) => Some(symbol),
            _ => None,
        })
        .expect("symbol");

    assert_eq!(
        symbol
            .sim_model
            .as_ref()
            .and_then(|sim_model| sim_model.origin),
        Some(SimModelOrigin::Ibis)
    );

    let _ = fs::remove_file(path);
}

#[test]
fn resolves_symbol_sim_model_from_embedded_spice_model() {
    let src = r#"(kicad_sch
  (version 20260306)
  (generator "eeschema")
  (uuid "40000000-0000-0000-0000-00000000031c")
  (paper "A4")
  (embedded_files
    (file
      (name "models.lib")
      (type model)
      (data |.model MODEL NPN (BF=100 VAF=50)|)))
  (symbol
    (lib_id "Device:R")
    (property "Reference" "R?")
    (property "Sim.Device" "SPICE")
    (property "Sim.Library" "models.lib")
    (property "Sim.Name" "MODEL")
    (at 1 2 0))
)"#;
    let path = temp_schematic("resolver_embedded_spice_model", src);
    let loaded = load_schematic_tree(Path::new(&path)).expect("must load");
    let schematic = loaded
        .schematics
        .iter()
        .find(|schematic| schematic.path == path.canonicalize().unwrap_or(path.clone()))
        .expect("loaded schematic");
    let symbol = schematic
        .screen
        .items
        .iter()
        .find_map(|item| match item {
            SchItem::Symbol(symbol) => Some(symbol),
            _ => None,
        })
        .expect("symbol");

    assert_eq!(
        resolve_symbol_sim_model(&schematic.path, &schematic.screen, symbol),
        Some(ki2::sim::ResolvedSimModel {
            library: ResolvedSimLibrary {
                source: SimLibrarySource::SchematicEmbedded {
                    name: "models.lib".to_string(),
                },
                kind: SimLibraryKind::Spice,
            },
            name: "MODEL".to_string(),
            kind: ResolvedSimModelKind::SpiceModel,
            model_type: Some("NPN".to_string()),
            ibis_model_type: None,
            diff_pin: None,
            pins: vec!["C".to_string(), "B".to_string(), "E".to_string()],
            params: vec![
                ("BF".to_string(), Some("100".to_string())),
                ("VAF".to_string(), Some("50".to_string())),
            ],
        })
    );
    assert_eq!(
        symbol
            .sim_model
            .as_ref()
            .and_then(|sim_model| sim_model.resolved_model_type.as_deref()),
        Some("NPN")
    );
    assert_eq!(
        symbol
            .sim_model
            .as_ref()
            .and_then(|sim_model| sim_model.resolved_kind),
        Some(ResolvedSimModelKind::SpiceModel)
    );
    assert_eq!(
        symbol
            .sim_model
            .as_ref()
            .map(|sim_model| sim_model.generated_param_pairs.clone()),
        Some(vec![
            ("BF".to_string(), Some("100".to_string())),
            ("VAF".to_string(), Some("50".to_string())),
        ])
    );

    let _ = fs::remove_file(path);
}

#[test]
fn resolves_embedded_spice_model_from_single_statement_only() {
    let src = r#"(kicad_sch
  (version 20260306)
  (generator "eeschema")
  (uuid "40000000-0000-0000-0000-00000000032b")
  (paper "A4")
  (embedded_files
    (file
      (name "models.lib")
      (type model)
      (data |.model MODEL NPN (BF=100)
* comment that should be ignored
.model OTHER PNP (IS=1)|)))
  (symbol
    (lib_id "Device:R")
    (property "Reference" "R?")
    (property "Sim.Device" "SPICE")
    (property "Sim.Library" "models.lib")
    (property "Sim.Name" "MODEL")
    (at 1 2 0))
)"#;
    let path = temp_schematic("resolver_spice_model_statement_only", src);
    let loaded = load_schematic_tree(Path::new(&path)).expect("must load");
    let schematic = loaded
        .schematics
        .iter()
        .find(|schematic| schematic.path == path.canonicalize().unwrap_or(path.clone()))
        .expect("loaded schematic");
    let symbol = schematic
        .screen
        .items
        .iter()
        .find_map(|item| match item {
            SchItem::Symbol(symbol) => Some(symbol),
            _ => None,
        })
        .expect("symbol");

    assert_eq!(
        resolve_symbol_sim_model(&schematic.path, &schematic.screen, symbol),
        Some(ki2::sim::ResolvedSimModel {
            library: ResolvedSimLibrary {
                source: SimLibrarySource::SchematicEmbedded {
                    name: "models.lib".to_string(),
                },
                kind: SimLibraryKind::Spice,
            },
            name: "MODEL".to_string(),
            kind: ResolvedSimModelKind::SpiceModel,
            model_type: Some("NPN".to_string()),
            ibis_model_type: None,
            diff_pin: None,
            pins: vec!["C".to_string(), "B".to_string(), "E".to_string()],
            params: vec![("BF".to_string(), Some("100".to_string()))],
        })
    );

    let _ = fs::remove_file(path);
}

#[test]
fn resolves_embedded_spice_model_with_continuation_lines() {
    let src = r#"(kicad_sch
  (version 20260306)
  (generator "eeschema")
  (uuid "40000000-0000-0000-0000-00000000032c")
  (paper "A4")
  (embedded_files
    (file
      (name "models.lib")
      (type model)
      (data |.model MODEL NPN (BF=100
+ VAF=50)|)))
  (symbol
    (lib_id "Device:R")
    (property "Reference" "R?")
    (property "Sim.Device" "SPICE")
    (property "Sim.Library" "models.lib")
    (property "Sim.Name" "MODEL")
    (at 1 2 0))
)"#;
    let path = temp_schematic("resolver_spice_model_continuation", src);
    let loaded = load_schematic_tree(Path::new(&path)).expect("must load");
    let schematic = loaded
        .schematics
        .iter()
        .find(|schematic| schematic.path == path.canonicalize().unwrap_or(path.clone()))
        .expect("loaded schematic");
    let symbol = schematic
        .screen
        .items
        .iter()
        .find_map(|item| match item {
            SchItem::Symbol(symbol) => Some(symbol),
            _ => None,
        })
        .expect("symbol");

    assert_eq!(
        symbol
            .sim_model
            .as_ref()
            .map(|sim_model| sim_model.generated_param_pairs.clone()),
        Some(vec![
            ("BF".to_string(), Some("100".to_string())),
            ("VAF".to_string(), Some("50".to_string())),
        ])
    );

    let _ = fs::remove_file(path);
}

#[test]
fn resolves_library_model_from_sim_name_before_inline_params() {
    let src = r#"(kicad_sch
  (version 20260306)
  (generator "eeschema")
  (uuid "40000000-0000-0000-0000-00000000032e")
  (paper "A4")
  (embedded_files
    (file
      (name "models.lib")
      (type model)
      (data |.model MODEL NPN (BF=100)|)))
  (symbol
    (lib_id "Device:R")
    (property "Reference" "R?")
    (property "Sim.Device" "SPICE")
    (property "Sim.Library" "models.lib")
    (property "Sim.Name" "MODEL AREA=2")
    (at 1 2 0))
)"#;
    let path = temp_schematic("resolver_strips_inline_sim_name_params", src);
    let loaded = load_schematic_tree(Path::new(&path)).expect("must load");
    let schematic = loaded
        .schematics
        .iter()
        .find(|schematic| schematic.path == path.canonicalize().unwrap_or(path.clone()))
        .expect("loaded schematic");
    let symbol = schematic
        .screen
        .items
        .iter()
        .find_map(|item| match item {
            SchItem::Symbol(symbol) => Some(symbol),
            _ => None,
        })
        .expect("symbol");

    assert_eq!(
        resolve_symbol_sim_model(&schematic.path, &schematic.screen, symbol),
        Some(ki2::sim::ResolvedSimModel {
            library: ResolvedSimLibrary {
                source: SimLibrarySource::SchematicEmbedded {
                    name: "models.lib".to_string(),
                },
                kind: SimLibraryKind::Spice,
            },
            name: "MODEL".to_string(),
            kind: ResolvedSimModelKind::SpiceModel,
            model_type: Some("NPN".to_string()),
            ibis_model_type: None,
            diff_pin: None,
            pins: vec!["C".to_string(), "B".to_string(), "E".to_string()],
            params: vec![("BF".to_string(), Some("100".to_string()))],
        })
    );

    let _ = fs::remove_file(path);
}

#[test]
fn load_tree_defaults_library_backed_sim_pins_from_resolved_model() {
    let src = r#"(kicad_sch
  (version 20260306)
  (generator "eeschema")
  (uuid "40000000-0000-0000-0000-000000000319")
  (paper "A4")
  (embedded_files
    (file
      (name "top.kicad_sim")
      (type model)
      (data |.subckt MODEL IN OUT VSS
.ends MODEL|)))
  (lib_symbols
    (symbol "Device:Q"
      (symbol "Q_1_1"
        (pin passive line (at 0 0 0) (length 2.54)
          (name "P1" (effects (font (size 1.27 1.27))))
          (number "1" (effects (font (size 1.27 1.27)))))
        (pin passive line (at 0 0 0) (length 2.54)
          (name "P2" (effects (font (size 1.27 1.27))))
          (number "2" (effects (font (size 1.27 1.27)))))
        (pin passive line (at 0 0 0) (length 2.54)
          (name "P3" (effects (font (size 1.27 1.27))))
          (number "3" (effects (font (size 1.27 1.27))))))))
  (symbol
    (lib_id "Device:Q")
    (property "Reference" "Q?")
    (property "Sim.Device" "SPICE")
    (property "Sim.Library" "top.kicad_sim")
    (property "Sim.Name" "MODEL")
    (at 1 2 0))
)"#;
    let path = temp_schematic("loader_defaults_library_backed_sim_pins", src);
    let loaded = load_schematic_tree(Path::new(&path)).expect("must load");
    let schematic = loaded
        .schematics
        .iter()
        .find(|schematic| schematic.path == path.canonicalize().unwrap_or(path.clone()))
        .expect("loaded schematic");
    let symbol = schematic
        .screen
        .items
        .iter()
        .find_map(|item| match item {
            SchItem::Symbol(symbol) => Some(symbol),
            _ => None,
        })
        .expect("symbol");

    assert!(schematic.screen.content_modified);
    assert_eq!(
        symbol
            .properties
            .iter()
            .find(|property| property.key == "Sim.Pins")
            .map(|property| property.value.as_str()),
        Some("1=IN 2=OUT 3=VSS")
    );
    assert_eq!(
        symbol
            .sim_model
            .as_ref()
            .map(|sim_model| sim_model.pin_pairs.clone()),
        Some(vec![
            ("1".to_string(), "IN".to_string()),
            ("2".to_string(), "OUT".to_string()),
            ("3".to_string(), "VSS".to_string()),
        ])
    );

    let _ = fs::remove_file(path);
}

#[test]
fn load_tree_hydrates_structured_sim_model_from_existing_sim_fields() {
    let src = r#"(kicad_sch
  (version 20260306)
  (generator "eeschema")
  (uuid "40000000-0000-0000-0000-000000000909")
  (paper "A4")
  (symbol
    (lib_id "Device:V")
    (property "Reference" "V?")
    (property "Sim.Device" "V")
    (property "Sim.Type" "PULSE")
    (property "Sim.Library" "models.kicad_sim")
    (property "Sim.Name" "MyPulse")
    (property "Sim.Ibis.Pin" "A1")
    (property "Sim.Ibis.Model" "DRIVER")
    (property "Sim.Params" "y1=0 y2=2 td=1n")
    (property "Sim.Pins" "1=1 2=2")
    (at 1 2 0))
)"#;
    let path = temp_schematic("loader_hydrates_structured_sim_model", src);
    let loaded = load_schematic_tree(Path::new(&path)).expect("must load");
    let schematic = loaded
        .schematics
        .iter()
        .find(|schematic| schematic.path == path.canonicalize().unwrap_or(path.clone()))
        .expect("loaded schematic");
    let symbol = schematic
        .screen
        .items
        .iter()
        .find_map(|item| match item {
            SchItem::Symbol(symbol) => Some(symbol),
            _ => None,
        })
        .expect("symbol");

    assert!(!schematic.screen.content_modified);
    assert_eq!(
        symbol
            .sim_model
            .as_ref()
            .and_then(|sim_model| sim_model.device.as_deref()),
        Some("V")
    );
    assert_eq!(
        symbol
            .sim_model
            .as_ref()
            .and_then(|sim_model| sim_model.model_type.as_deref()),
        Some("PULSE")
    );
    assert_eq!(
        symbol
            .sim_model
            .as_ref()
            .and_then(|sim_model| sim_model.library.as_deref()),
        Some("models.kicad_sim")
    );
    assert_eq!(
        symbol
            .sim_model
            .as_ref()
            .and_then(|sim_model| sim_model.name.as_deref()),
        Some("MyPulse")
    );
    assert_eq!(
        symbol
            .sim_model
            .as_ref()
            .and_then(|sim_model| sim_model.ibis_pin.as_deref()),
        Some("A1")
    );
    assert_eq!(
        symbol
            .sim_model
            .as_ref()
            .and_then(|sim_model| sim_model.ibis_model.as_deref()),
        Some("DRIVER")
    );
    assert_eq!(
        symbol
            .sim_model
            .as_ref()
            .and_then(|sim_model| sim_model.params.as_deref()),
        Some("y1=0 y2=2 td=1n")
    );
    assert_eq!(
        symbol
            .sim_model
            .as_ref()
            .and_then(|sim_model| sim_model.device.as_deref()),
        Some("V")
    );
    assert_eq!(
        symbol
            .sim_model
            .as_ref()
            .and_then(|sim_model| sim_model.model_type.as_deref()),
        Some("PULSE")
    );
    assert_eq!(
        symbol
            .sim_model
            .as_ref()
            .map(|sim_model| sim_model.pin_pairs.clone()),
        Some(vec![
            ("1".to_string(), "1".to_string()),
            ("2".to_string(), "2".to_string()),
        ])
    );
    assert_eq!(
        symbol
            .sim_model
            .as_ref()
            .map(|sim_model| sim_model.pins.clone()),
        Some(BTreeMap::from([
            ("1".to_string(), "1".to_string()),
            ("2".to_string(), "2".to_string()),
        ]))
    );

    let _ = fs::remove_file(path);
}

#[test]
fn load_tree_resolves_sim_name_before_inline_library_params() {
    let src = r#"(kicad_sch
  (version 20260306)
  (generator "eeschema")
  (uuid "40000000-0000-0000-0000-00000000090a")
  (paper "A4")
  (embedded_files
    (file
      (name "models.lib")
      (type model)
      (data |.model MODEL NPN (BF=100)|)))
  (symbol
    (lib_id "Device:R")
    (property "Reference" "R?")
    (property "Sim.Device" "SPICE")
    (property "Sim.Library" "models.lib")
    (property "Sim.Name" "MODEL AREA=2")
    (at 1 2 0))
)"#;
    let path = temp_schematic("loader_resolves_sim_name_before_inline_params", src);
    let loaded = load_schematic_tree(Path::new(&path)).expect("must load");
    let schematic = loaded
        .schematics
        .iter()
        .find(|schematic| schematic.path == path.canonicalize().unwrap_or(path.clone()))
        .expect("loaded schematic");
    let symbol = schematic
        .screen
        .items
        .iter()
        .find_map(|item| match item {
            SchItem::Symbol(symbol) => Some(symbol),
            _ => None,
        })
        .expect("symbol");

    assert_eq!(
        symbol
            .sim_model
            .as_ref()
            .and_then(|sim_model| sim_model.resolved_name.as_deref()),
        Some("MODEL")
    );
    assert_eq!(
        symbol
            .sim_model
            .as_ref()
            .and_then(|sim_model| sim_model.resolved_kind),
        Some(ResolvedSimModelKind::SpiceModel)
    );
    assert_eq!(
        symbol
            .sim_model
            .as_ref()
            .and_then(|sim_model| sim_model.resolved_model_type.as_deref()),
        Some("NPN")
    );

    let _ = fs::remove_file(path);
}

#[test]
fn keeps_non_space_sim_name_separators_in_library_lookup() {
    let src = r#"(kicad_sch
  (version 20260306)
  (generator "eeschema")
  (uuid "40000000-0000-0000-0000-00000000090b")
  (paper "A4")
  (embedded_files
    (file
      (name "models.lib")
      (type model)
      (data |.model MODEL NPN (BF=100)|)))
  (symbol
    (lib_id "Device:R")
    (property "Reference" "R?")
    (property "Sim.Device" "SPICE")
    (property "Sim.Library" "models.lib")
    (property "Sim.Name" "MODEL\tAREA=2")
    (at 1 2 0))
)"#;
    let path = temp_schematic("loader_keeps_non_space_sim_name_separators", src);
    let loaded = load_schematic_tree(Path::new(&path)).expect("must load");
    let schematic = loaded
        .schematics
        .iter()
        .find(|schematic| schematic.path == path.canonicalize().unwrap_or(path.clone()))
        .expect("loaded schematic");
    let symbol = schematic
        .screen
        .items
        .iter()
        .find_map(|item| match item {
            SchItem::Symbol(symbol) => Some(symbol),
            _ => None,
        })
        .expect("symbol");

    assert_eq!(
        symbol
            .sim_model
            .as_ref()
            .and_then(|sim_model| sim_model.resolved_name.as_deref()),
        Some("MODEL\tAREA=2")
    );
    assert_eq!(
        resolve_symbol_sim_model(&schematic.path, &schematic.screen, symbol),
        None
    );

    let _ = fs::remove_file(path);
}

#[test]
fn load_tree_records_warning_for_missing_library_backed_sim_name() {
    let src = r#"(kicad_sch
  (version 20260306)
  (generator "eeschema")
  (uuid "40000000-0000-0000-0000-00000000090c")
  (paper "A4")
  (embedded_files
    (file
      (name "models.lib")
      (type model)
      (data |.model MODEL NPN (BF=100)|)))
  (symbol
    (lib_id "Device:R")
    (property "Reference" "R?")
    (property "Sim.Device" "SPICE")
    (property "Sim.Library" "models.lib")
    (at 1 2 0))
)"#;
    let path = temp_schematic("loader_warns_missing_sim_name", src);
    let loaded = load_schematic_tree(Path::new(&path)).expect("must load");
    let schematic = loaded
        .schematics
        .iter()
        .find(|schematic| schematic.path == path.canonicalize().unwrap_or(path.clone()))
        .expect("loaded schematic");
    let symbol = schematic
        .screen
        .items
        .iter()
        .find_map(|item| match item {
            SchItem::Symbol(symbol) => Some(symbol),
            _ => None,
        })
        .expect("symbol");

    assert!(
        schematic
            .screen
            .parse_warnings
            .iter()
            .any(|warning| warning.contains("Error loading simulation model: no 'Sim.Name' field"))
    );
    assert_eq!(
        symbol
            .sim_model
            .as_ref()
            .and_then(|sim_model| sim_model.resolved_name.as_deref()),
        Some("unknown")
    );

    let _ = fs::remove_file(path);
}

#[test]
fn load_tree_records_warning_for_missing_sim_library() {
    let src = r#"(kicad_sch
  (version 20260306)
  (generator "eeschema")
  (uuid "40000000-0000-0000-0000-00000000090f")
  (paper "A4")
  (symbol
    (lib_id "Device:R")
    (property "Reference" "R?")
    (property "Sim.Device" "SPICE")
    (property "Sim.Library" "missing.lib")
    (property "Sim.Name" "MODEL")
    (at 1 2 0))
)"#;
    let path = temp_schematic("loader_warns_missing_sim_library", src);
    let loaded = load_schematic_tree(Path::new(&path)).expect("must load");
    let canonical = path.canonicalize().unwrap_or(path.clone());
    let schematic = loaded
        .schematics
        .iter()
        .find(|schematic| schematic.path == canonical)
        .expect("loaded schematic");
    let expected = canonical
        .parent()
        .unwrap_or_else(|| Path::new("."))
        .join("missing.lib")
        .display()
        .to_string();

    assert!(schematic.screen.parse_warnings.iter().any(|warning| {
        warning.contains("Simulation model library not found at")
            && warning.contains(expected.as_str())
    }));

    let _ = fs::remove_file(path);
}

#[test]
fn load_tree_records_warning_for_missing_sim_library_in_project_and_spice_lib_dir() {
    let _env_lock = env_lock();
    let dir = env::temp_dir().join(format!(
        "ki2_missing_sim_library_warning_{}",
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("clock")
            .as_nanos()
    ));
    let spice_dir = dir.join("spice");
    fs::create_dir_all(&spice_dir).expect("mkdir");

    let src = r#"(kicad_sch
  (version 20260306)
  (generator "eeschema")
  (uuid "40000000-0000-0000-0000-000000000910")
  (paper "A4")
  (symbol
    (lib_id "Device:R")
    (property "Reference" "R?")
    (property "Sim.Device" "SPICE")
    (property "Sim.Library" "missing.lib")
    (property "Sim.Name" "MODEL")
    (at 1 2 0))
)"#;
    let path = dir.join("root.kicad_sch");
    fs::write(&path, src).expect("write schematic");

    let old_spice_lib_dir = env::var_os("SPICE_LIB_DIR");

    unsafe { env::set_var("SPICE_LIB_DIR", &spice_dir) };

    let loaded = load_schematic_tree(Path::new(&path)).expect("must load");
    let canonical = path.canonicalize().unwrap_or(path.clone());
    let schematic = loaded
        .schematics
        .iter()
        .find(|schematic| schematic.path == canonical)
        .expect("loaded schematic");
    let project_location = path
        .parent()
        .unwrap_or_else(|| Path::new("."))
        .join("missing.lib")
        .display()
        .to_string();
    let spice_location = spice_dir.join("missing.lib").display().to_string();

    assert!(schematic.screen.parse_warnings.iter().any(|warning| {
        warning.contains("Simulation model library not found at")
            && warning.contains(project_location.as_str())
            && warning.contains(spice_location.as_str())
            && warning.contains("' or '")
    }));

    match old_spice_lib_dir {
        Some(value) => unsafe { env::set_var("SPICE_LIB_DIR", value) },
        None => unsafe { env::remove_var("SPICE_LIB_DIR") },
    }

    let _ = fs::remove_file(path);
    let _ = fs::remove_dir_all(dir);
}

#[test]
fn load_tree_records_warning_for_invalid_current_sim_type_pair() {
    let src = r#"(kicad_sch
  (version 20260306)
  (generator "eeschema")
  (uuid "40000000-0000-0000-0000-000000000911")
  (paper "A4")
  (symbol
    (lib_id "Device:R")
    (property "Reference" "R?")
    (property "Sim.Device" "R")
    (property "Sim.Type" "PULSE")
    (at 1 2 0))
)"#;
    let path = temp_schematic("loader_warns_invalid_current_sim_pair", src);
    let loaded = load_schematic_tree(Path::new(&path)).expect("must load");
    let schematic = loaded
        .schematics
        .iter()
        .find(|schematic| schematic.path == path.canonicalize().unwrap_or(path.clone()))
        .expect("loaded schematic");

    assert!(
        schematic.screen.parse_warnings.iter().any(
            |warning| warning.contains("No simulation model definition found for symbol 'R?'."),
        )
    );

    let _ = fs::remove_file(path);
}

#[test]
fn load_tree_records_warning_for_lowercase_current_sim_type_pair() {
    let src = r#"(kicad_sch
  (version 20260306)
  (generator "eeschema")
  (uuid "40000000-0000-0000-0000-000000000911")
  (paper "A4")
  (symbol
    (lib_id "Device:V")
    (property "Reference" "V?")
    (property "Sim.Device" "V")
    (property "Sim.Type" "pulse")
    (at 1 2 0))
)"#;
    let path = temp_schematic("loader_warns_lowercase_current_sim_type_pair", src);
    let loaded = load_schematic_tree(Path::new(&path)).expect("must load");
    let schematic = loaded
        .schematics
        .iter()
        .find(|schematic| schematic.path == path.canonicalize().unwrap_or(path.clone()))
        .expect("loaded schematic");

    assert!(
        schematic.screen.parse_warnings.iter().any(
            |warning| warning.contains("No simulation model definition found for symbol 'V?'."),
        )
    );

    let _ = fs::remove_file(path);
}

#[test]
fn load_tree_records_warning_for_invalid_current_sim_type_without_reference() {
    let src = r#"(kicad_sch
  (version 20260306)
  (generator "eeschema")
  (uuid "40000000-0000-0000-0000-000000000912")
  (paper "A4")
  (symbol
    (lib_id "Device:R")
    (property "Sim.Device" "I")
    (property "Sim.Type" "DEVICE")
    (at 1 2 0))
)"#;
    let path = temp_schematic("loader_warns_invalid_current_sim_without_ref", src);
    let loaded = load_schematic_tree(Path::new(&path)).expect("must load");
    let schematic = loaded
        .schematics
        .iter()
        .find(|schematic| schematic.path == path.canonicalize().unwrap_or(path.clone()))
        .expect("loaded schematic");

    assert!(
        schematic
            .screen
            .parse_warnings
            .iter()
            .any(|warning| warning.contains("No simulation model definition found."),)
    );

    let _ = fs::remove_file(path);
}

#[test]
fn load_tree_does_not_warn_for_valid_behavioral_current_sim_pairs() {
    let src = r#"(kicad_sch
  (version 20260306)
  (generator "eeschema")
  (uuid "40000000-0000-0000-0000-000000000913")
  (paper "A4")
  (symbol
    (lib_id "Device:R")
    (property "Reference" "R?")
    (property "Sim.Device" "R")
    (property "Sim.Type" "=")
    (at 1 2 0))
  (symbol
    (lib_id "Device:V")
    (property "Reference" "V?")
    (property "Sim.Device" "V")
    (property "Sim.Type" "=")
    (at 3 4 0))
  (symbol
    (lib_id "Device:R")
    (property "Reference" "S?")
    (property "Sim.Device" "SW")
    (property "Sim.Type" "V")
    (at 5 6 0))
)"#;
    let path = temp_schematic("loader_accepts_valid_current_sim_pairs", src);
    let loaded = load_schematic_tree(Path::new(&path)).expect("must load");
    let schematic = loaded
        .schematics
        .iter()
        .find(|schematic| schematic.path == path.canonicalize().unwrap_or(path.clone()))
        .expect("loaded schematic");

    assert!(
        schematic
            .screen
            .parse_warnings
            .iter()
            .all(|warning| !warning.contains("No simulation model definition found"))
    );

    let _ = fs::remove_file(path);
}

#[test]
fn load_tree_does_not_warn_for_valid_transistor_current_sim_pairs() {
    let src = r#"(kicad_sch
  (version 20260306)
  (generator "eeschema")
  (uuid "40000000-0000-0000-0000-000000000914")
  (paper "A4")
  (symbol
    (lib_id "Device:Q_NPN")
    (property "Reference" "Q?")
    (property "Sim.Device" "NPN")
    (property "Sim.Type" "VBIC")
    (at 1 2 0))
  (symbol
    (lib_id "Device:M")
    (property "Reference" "M?")
    (property "Sim.Device" "NMOS")
    (property "Sim.Type" "BSIM3")
    (at 3 4 0))
)"#;
    let path = temp_schematic("loader_accepts_valid_transistor_sim_pairs", src);
    let loaded = load_schematic_tree(Path::new(&path)).expect("must load");
    let schematic = loaded
        .schematics
        .iter()
        .find(|schematic| schematic.path == path.canonicalize().unwrap_or(path.clone()))
        .expect("loaded schematic");

    assert!(
        schematic
            .screen
            .parse_warnings
            .iter()
            .all(|warning| !warning.contains("No simulation model definition found"))
    );

    let _ = fs::remove_file(path);
}

#[test]
fn load_tree_does_not_warn_for_hicum2_current_sim_pairs() {
    let src = r#"(kicad_sch
  (version 20260306)
  (generator "eeschema")
  (uuid "40000000-0000-0000-0000-000000000930")
  (paper "A4")
  (symbol
    (lib_id "Device:Q_NPN")
    (property "Reference" "Q?")
    (property "Sim.Device" "NPN")
    (property "Sim.Type" "HICUM2")
    (at 1 2 0))
)"#;
    let path = temp_schematic("loader_accepts_hicum2_current_sim_pairs", src);
    let loaded = load_schematic_tree(Path::new(&path)).expect("must load");
    let schematic = loaded
        .schematics
        .iter()
        .find(|schematic| schematic.path == path.canonicalize().unwrap_or(path.clone()))
        .expect("loaded schematic");

    assert!(
        schematic
            .screen
            .parse_warnings
            .iter()
            .all(|warning| !warning.contains("No simulation model definition found"))
    );

    let _ = fs::remove_file(path);
}

#[test]
fn load_tree_does_not_warn_for_hicuml2_current_sim_pairs() {
    let src = r#"(kicad_sch
  (version 20260306)
  (generator "eeschema")
  (uuid "40000000-0000-0000-0000-000000000930")
  (paper "A4")
  (symbol
    (lib_id "Device:Q_NPN")
    (property "Reference" "Q?")
    (property "Sim.Device" "NPN")
    (property "Sim.Type" "HICUML2")
    (at 1 2 0))
)"#;
    let path = temp_schematic("loader_accepts_hicuml2_current_sim_pairs", src);
    let loaded = load_schematic_tree(Path::new(&path)).expect("must load");
    let schematic = loaded
        .schematics
        .iter()
        .find(|schematic| schematic.path == path.canonicalize().unwrap_or(path.clone()))
        .expect("loaded schematic");

    assert!(
        schematic
            .screen
            .parse_warnings
            .iter()
            .all(|warning| !warning.contains("No simulation model definition found"))
    );

    let _ = fs::remove_file(path);
}

#[test]
fn load_tree_marks_control_source_sim_fields_as_built_in() {
    let src = r#"(kicad_sch
  (version 20260306)
  (generator "eeschema")
  (uuid "40000000-0000-0000-0000-000000000931")
  (paper "A4")
  (symbol
    (lib_id "Device:R")
    (property "Reference" "E?")
    (property "Sim.Device" "E")
    (at 1 2 0))
)"#;
    let path = temp_schematic("loader_marks_control_source_sim_fields_as_built_in", src);
    let loaded = load_schematic_tree(Path::new(&path)).expect("must load");
    let schematic = loaded
        .schematics
        .iter()
        .find(|schematic| schematic.path == path.canonicalize().unwrap_or(path.clone()))
        .expect("loaded schematic");
    let symbol = schematic
        .screen
        .items
        .iter()
        .find_map(|item| match item {
            SchItem::Symbol(symbol) => Some(symbol),
            _ => None,
        })
        .expect("symbol");

    assert_eq!(
        symbol
            .sim_model
            .as_ref()
            .and_then(|sim_model| sim_model.origin),
        Some(SimModelOrigin::BuiltIn)
    );

    let _ = fs::remove_file(path);
}

#[test]
fn load_tree_hydrates_control_source_sim_model_from_value() {
    let src = r#"(kicad_sch
  (version 20260306)
  (generator "eeschema")
  (uuid "40000000-0000-0000-0000-000000000931")
  (paper "A4")
  (lib_symbols
    (symbol "Device:E"
      (symbol "E_1_1"
        (pin passive line (at 0 0 0) (length 2.54)
          (name "+" (effects (font (size 1.27 1.27))))
          (number "1" (effects (font (size 1.27 1.27)))))
        (pin passive line (at 0 0 0) (length 2.54)
          (name "-" (effects (font (size 1.27 1.27))))
          (number "2" (effects (font (size 1.27 1.27)))))
        (pin passive line (at 0 0 0) (length 2.54)
          (name "C+" (effects (font (size 1.27 1.27))))
          (number "3" (effects (font (size 1.27 1.27)))))
        (pin passive line (at 0 0 0) (length 2.54)
          (name "C-" (effects (font (size 1.27 1.27))))
          (number "4" (effects (font (size 1.27 1.27))))))))
  (symbol
    (lib_id "Device:E")
    (property "Reference" "E?")
    (property "Value" "2")
    (property "Sim.Device" "E")
    (at 1 2 0))
)"#;
    let path = temp_schematic("loader_hydrates_control_source_sim_model_from_value", src);
    let loaded = load_schematic_tree(Path::new(&path)).expect("must load");
    let schematic = loaded
        .schematics
        .iter()
        .find(|schematic| schematic.path == path.canonicalize().unwrap_or(path.clone()))
        .expect("loaded schematic");
    let symbol = schematic
        .screen
        .items
        .iter()
        .find_map(|item| match item {
            SchItem::Symbol(symbol) => Some(symbol),
            _ => None,
        })
        .expect("symbol");

    assert_eq!(
        symbol
            .sim_model
            .as_ref()
            .and_then(|sim_model| sim_model.origin),
        Some(SimModelOrigin::BuiltIn)
    );
    assert_eq!(
        symbol
            .sim_model
            .as_ref()
            .and_then(|sim_model| sim_model.value_binding),
        Some(SimValueBinding::Value)
    );
    assert_eq!(
        symbol
            .sim_model
            .as_ref()
            .and_then(|sim_model| sim_model.stored_value.as_deref()),
        Some("2")
    );
    assert_eq!(
        symbol
            .sim_model
            .as_ref()
            .and_then(|sim_model| sim_model.params.as_deref()),
        Some("gain=2")
    );
    assert_eq!(
        symbol
            .sim_model
            .as_ref()
            .map(|sim_model| sim_model.pin_pairs.clone()),
        Some(vec![
            ("1".to_string(), "+".to_string()),
            ("2".to_string(), "-".to_string()),
            ("3".to_string(), "C+".to_string()),
            ("4".to_string(), "C-".to_string()),
        ])
    );

    let _ = fs::remove_file(path);
}

#[test]
fn load_tree_keeps_invalid_sim_pairs_on_field_origin() {
    let src = r#"(kicad_sch
  (version 20260306)
  (generator "eeschema")
  (uuid "40000000-0000-0000-0000-000000000932")
  (paper "A4")
  (symbol
    (lib_id "Device:R")
    (property "Reference" "R?")
    (property "Sim.Device" "R")
    (property "Sim.Type" "V")
    (at 1 2 0))
)"#;
    let path = temp_schematic("loader_keeps_invalid_sim_pairs_on_field_origin", src);
    let loaded = load_schematic_tree(Path::new(&path)).expect("must load");
    let schematic = loaded
        .schematics
        .iter()
        .find(|schematic| schematic.path == path.canonicalize().unwrap_or(path.clone()))
        .expect("loaded schematic");
    let symbol = schematic
        .screen
        .items
        .iter()
        .find_map(|item| match item {
            SchItem::Symbol(symbol) => Some(symbol),
            _ => None,
        })
        .expect("symbol");

    assert_eq!(
        symbol
            .sim_model
            .as_ref()
            .and_then(|sim_model| sim_model.origin),
        Some(SimModelOrigin::Fields)
    );

    let _ = fs::remove_file(path);
}

#[test]
fn load_tree_infers_passive_structured_sim_model_from_value() {
    let src = r#"(kicad_sch
  (version 20260306)
  (generator "eeschema")
  (uuid "40000000-0000-0000-0000-000000000915")
  (paper "A4")
  (lib_symbols
    (symbol "Device:R"
      (symbol "R_1_1"
        (pin passive line (at 0 0 0) (length 2.54)
          (name "1" (effects (font (size 1.27 1.27))))
          (number "1" (effects (font (size 1.27 1.27)))))
        (pin passive line (at 0 0 0) (length 2.54)
          (name "2" (effects (font (size 1.27 1.27))))
          (number "2" (effects (font (size 1.27 1.27))))))))
  (symbol
    (lib_id "Device:R")
    (property "Reference" "R?")
    (property "Value" "10k")
    (at 1 2 0))
)"#;
    let path = temp_schematic("loader_infers_passive_structured_sim_model", src);
    let loaded = load_schematic_tree(Path::new(&path)).expect("must load");
    let schematic = loaded
        .schematics
        .iter()
        .find(|schematic| schematic.path == path.canonicalize().unwrap_or(path.clone()))
        .expect("loaded schematic");
    let symbol = schematic
        .screen
        .items
        .iter()
        .find_map(|item| match item {
            SchItem::Symbol(symbol) => Some(symbol),
            _ => None,
        })
        .expect("symbol");

    assert_eq!(
        symbol
            .sim_model
            .as_ref()
            .and_then(|sim_model| sim_model.origin),
        Some(SimModelOrigin::InferredValue)
    );
    assert_eq!(
        symbol
            .sim_model
            .as_ref()
            .and_then(|sim_model| sim_model.device.as_deref()),
        Some("R")
    );
    assert_eq!(
        symbol
            .sim_model
            .as_ref()
            .and_then(|sim_model| sim_model.model_type.as_deref()),
        None
    );
    assert_eq!(
        symbol.sim_model.as_ref().map(|sim_model| sim_model.enabled),
        Some(true)
    );
    assert_eq!(
        symbol
            .sim_model
            .as_ref()
            .and_then(|sim_model| sim_model.value_binding),
        Some(SimValueBinding::Value)
    );
    assert_eq!(
        symbol
            .sim_model
            .as_ref()
            .and_then(|sim_model| sim_model.stored_value.as_deref()),
        Some("10k")
    );
    assert_eq!(
        symbol
            .sim_model
            .as_ref()
            .and_then(|sim_model| sim_model.params.as_deref()),
        Some("r=\"10k\"")
    );
    assert_eq!(
        symbol
            .sim_model
            .as_ref()
            .map(|sim_model| sim_model.pin_pairs.clone()),
        Some(vec![
            ("1".to_string(), "+".to_string()),
            ("2".to_string(), "-".to_string()),
        ])
    );

    let _ = fs::remove_file(path);
}

#[test]
fn load_tree_inferred_sim_model_preserves_exclude_from_sim_state() {
    let src = r#"(kicad_sch
  (version 20260306)
  (generator "eeschema")
  (uuid "40000000-0000-0000-0000-000000000916")
  (paper "A4")
  (lib_symbols
    (symbol "Device:R"
      (symbol "R_1_1"
        (pin passive line (at 0 0 0) (length 2.54)
          (name "P1" (effects (font (size 1.27 1.27))))
          (number "1" (effects (font (size 1.27 1.27)))))
        (pin passive line (at 0 0 0) (length 2.54)
          (name "P2" (effects (font (size 1.27 1.27))))
          (number "2" (effects (font (size 1.27 1.27))))))))
  (symbol
    (lib_id "Device:R")
    (exclude_from_sim yes)
    (property "Reference" "R?")
    (property "Value" "10k")
    (at 1 2 0))
)"#;
    let path = temp_schematic("loader_inferred_sim_preserves_exclude_from_sim", src);
    let loaded = load_schematic_tree(Path::new(&path)).expect("must load");
    let schematic = loaded
        .schematics
        .iter()
        .find(|schematic| schematic.path == path.canonicalize().unwrap_or(path.clone()))
        .expect("loaded schematic");
    let symbol = schematic
        .screen
        .items
        .iter()
        .find_map(|item| match item {
            SchItem::Symbol(symbol) => Some(symbol),
            _ => None,
        })
        .expect("symbol");

    assert_eq!(
        symbol
            .sim_model
            .as_ref()
            .and_then(|sim_model| sim_model.origin),
        Some(SimModelOrigin::InferredValue)
    );
    assert_eq!(
        symbol.sim_model.as_ref().map(|sim_model| sim_model.enabled),
        Some(false)
    );

    let _ = fs::remove_file(path);
}

#[test]
fn load_tree_infers_raw_spice_fallback_from_malformed_generated_params() {
    // upstream: SIM_MODEL::Create(fields) falls back to
    //   SIM_MODEL_RAW_SPICE with the InferSimModel-generated
    //   Sim.Params text when ParseParams rejects it (the embedded
    //   quotes in the value terminate the generated quoted string)
    let src = r#"(kicad_sch
  (version 20260306)
  (generator "eeschema")
  (uuid "40000000-0000-0000-0000-000000000917")
  (paper "A4")
  (lib_symbols
    (symbol "Device:V"
      (symbol "V_1_1"
        (pin passive line (at 0 0 0) (length 2.54)
          (name "+" (effects (font (size 1.27 1.27))))
          (number "1" (effects (font (size 1.27 1.27)))))
        (pin passive line (at 0 0 0) (length 2.54)
          (name "-" (effects (font (size 1.27 1.27))))
          (number "2" (effects (font (size 1.27 1.27))))))))
  (symbol
    (lib_id "Device:V")
    (property "Reference" "V?")
    (property "Value" "pwl=\"0 0 1m 1\"")
    (at 1 2 0))
)"#;
    let path = temp_schematic("loader_infers_raw_fallback_malformed_params", src);
    let loaded = load_schematic_tree(Path::new(&path)).expect("must load");
    let schematic = loaded
        .schematics
        .iter()
        .find(|schematic| schematic.path == path.canonicalize().unwrap_or(path.clone()))
        .expect("loaded schematic");
    let symbol = schematic
        .screen
        .items
        .iter()
        .find_map(|item| match item {
            SchItem::Symbol(symbol) => Some(symbol),
            _ => None,
        })
        .expect("symbol");

    assert_eq!(
        symbol
            .sim_model
            .as_ref()
            .and_then(|sim_model| sim_model.origin),
        Some(SimModelOrigin::RawSpice)
    );
    assert_eq!(
        symbol
            .sim_model
            .as_ref()
            .and_then(|sim_model| sim_model.device.as_deref()),
        Some("SPICE")
    );
    assert_eq!(
        symbol
            .sim_model
            .as_ref()
            .and_then(|sim_model| sim_model.param_values.get("model").map(String::as_str)),
        Some("dc=\"pwl=\"0 0 1m 1\"\" ")
    );

    let _ = fs::remove_file(path);
}

#[test]
fn load_tree_infers_source_structured_sim_model_from_ac_value() {
    let src = r#"(kicad_sch
  (version 20260306)
  (generator "eeschema")
  (uuid "40000000-0000-0000-0000-000000000916")
  (paper "A4")
  (lib_symbols
    (symbol "Device:V"
      (symbol "V_1_1"
        (pin passive line (at 0 0 0) (length 2.54)
          (name "+" (effects (font (size 1.27 1.27))))
          (number "1" (effects (font (size 1.27 1.27)))))
        (pin passive line (at 0 0 0) (length 2.54)
          (name "-" (effects (font (size 1.27 1.27))))
          (number "2" (effects (font (size 1.27 1.27))))))))
  (symbol
    (lib_id "Device:V")
    (property "Reference" "V?")
    (property "Value" "AC 1")
    (at 1 2 0))
)"#;
    let path = temp_schematic("loader_infers_source_structured_sim_model", src);
    let loaded = load_schematic_tree(Path::new(&path)).expect("must load");
    let schematic = loaded
        .schematics
        .iter()
        .find(|schematic| schematic.path == path.canonicalize().unwrap_or(path.clone()))
        .expect("loaded schematic");
    let symbol = schematic
        .screen
        .items
        .iter()
        .find_map(|item| match item {
            SchItem::Symbol(symbol) => Some(symbol),
            _ => None,
        })
        .expect("symbol");

    assert_eq!(
        symbol
            .sim_model
            .as_ref()
            .and_then(|sim_model| sim_model.origin),
        Some(SimModelOrigin::InferredValue)
    );
    assert_eq!(
        symbol
            .sim_model
            .as_ref()
            .and_then(|sim_model| sim_model.device.as_deref()),
        Some("V")
    );
    assert_eq!(
        symbol
            .sim_model
            .as_ref()
            .and_then(|sim_model| sim_model.model_type.as_deref()),
        Some("DC")
    );
    assert_eq!(
        symbol
            .sim_model
            .as_ref()
            .and_then(|sim_model| sim_model.params.as_deref()),
        // upstream: InferSimModel V/I printf leaves a trailing space
        //   (prior Sim.Params appended after a space, empty here)
        Some("ac=\"1\" ")
    );
    assert_eq!(
        symbol
            .sim_model
            .as_ref()
            .and_then(|sim_model| sim_model.value_binding),
        Some(SimValueBinding::Value)
    );
    assert_eq!(
        symbol
            .sim_model
            .as_ref()
            .and_then(|sim_model| sim_model.stored_value.as_deref()),
        Some("AC 1")
    );

    let _ = fs::remove_file(path);
}

#[test]
fn load_tree_infers_structured_sim_model_after_legacy_pin_only_migration() {
    let src = r#"(kicad_sch
  (version 20260306)
  (generator "eeschema")
  (uuid "40000000-0000-0000-0000-000000000917")
  (paper "A4")
  (lib_symbols
    (symbol "Device:R"
      (symbol "R_1_1"
        (pin passive line (at 0 0 0) (length 2.54)
          (name "1" (effects (font (size 1.27 1.27))))
          (number "1" (effects (font (size 1.27 1.27)))))
        (pin passive line (at 0 0 0) (length 2.54)
          (name "2" (effects (font (size 1.27 1.27))))
          (number "2" (effects (font (size 1.27 1.27))))))))
  (symbol
    (lib_id "Device:R")
    (property "Reference" "R?")
    (property "Value" "22k")
    (property "Spice_Primitive" "R")
    (property "Spice_Node_Sequence" "2 1")
    (at 1 2 0))
)"#;
    let path = temp_schematic("loader_infers_structured_after_legacy_pin_only", src);
    let loaded = load_schematic_tree(Path::new(&path)).expect("must load");
    let schematic = loaded
        .schematics
        .iter()
        .find(|schematic| schematic.path == path.canonicalize().unwrap_or(path.clone()))
        .expect("loaded schematic");
    let symbol = schematic
        .screen
        .items
        .iter()
        .find_map(|item| match item {
            SchItem::Symbol(symbol) => Some(symbol),
            _ => None,
        })
        .expect("symbol");

    assert_eq!(
        symbol
            .sim_model
            .as_ref()
            .and_then(|sim_model| sim_model.origin),
        Some(SimModelOrigin::InferredValue)
    );
    assert_eq!(
        symbol
            .sim_model
            .as_ref()
            .and_then(|sim_model| sim_model.params.as_deref()),
        Some("r=\"22k\"")
    );
    assert_eq!(
        symbol
            .sim_model
            .as_ref()
            .map(|sim_model| sim_model.pin_pairs.clone()),
        Some(vec![
            ("2".to_string(), "1".to_string()),
            ("1".to_string(), "2".to_string()),
        ])
    );
    assert_eq!(
        symbol
            .sim_model
            .as_ref()
            .and_then(|sim_model| sim_model.value_binding),
        Some(SimValueBinding::Value)
    );
    assert_eq!(
        symbol
            .sim_model
            .as_ref()
            .and_then(|sim_model| sim_model.stored_value.as_deref()),
        Some("22k")
    );

    let _ = fs::remove_file(path);
}

#[test]
fn load_tree_hydrates_current_resistor_sim_model_from_value() {
    let src = r#"(kicad_sch
  (version 20260306)
  (generator "eeschema")
  (uuid "40000000-0000-0000-0000-000000000918")
  (paper "A4")
  (lib_symbols
    (symbol "Device:R"
      (symbol "R_1_1"
        (pin passive line (at 0 0 0) (length 2.54)
          (name "1" (effects (font (size 1.27 1.27))))
          (number "1" (effects (font (size 1.27 1.27)))))
        (pin passive line (at 0 0 0) (length 2.54)
          (name "2" (effects (font (size 1.27 1.27))))
          (number "2" (effects (font (size 1.27 1.27))))))))
  (symbol
    (lib_id "Device:R")
    (property "Reference" "R?")
    (property "Value" "10k")
    (property "Sim.Device" "R")
    (at 1 2 0))
)"#;
    let path = temp_schematic("loader_hydrates_current_resistor_sim_model_from_value", src);
    let loaded = load_schematic_tree(Path::new(&path)).expect("must load");
    let schematic = loaded
        .schematics
        .iter()
        .find(|schematic| schematic.path == path.canonicalize().unwrap_or(path.clone()))
        .expect("loaded schematic");
    let symbol = schematic
        .screen
        .items
        .iter()
        .find_map(|item| match item {
            SchItem::Symbol(symbol) => Some(symbol),
            _ => None,
        })
        .expect("symbol");

    assert_eq!(
        symbol
            .sim_model
            .as_ref()
            .and_then(|sim_model| sim_model.value_binding),
        Some(SimValueBinding::Value)
    );
    assert_eq!(
        symbol
            .sim_model
            .as_ref()
            .and_then(|sim_model| sim_model.stored_value.as_deref()),
        Some("10k")
    );
    assert_eq!(
        symbol
            .sim_model
            .as_ref()
            .and_then(|sim_model| sim_model.params.as_deref()),
        Some("r=10k")
    );
    assert_eq!(
        symbol
            .sim_model
            .as_ref()
            .map(|sim_model| sim_model.param_pairs.clone()),
        Some(vec![("r".to_string(), "10k".to_string())])
    );
    assert_eq!(
        symbol
            .sim_model
            .as_ref()
            .map(|sim_model| sim_model.param_values.clone()),
        Some(BTreeMap::from([("r".to_string(), "10k".to_string())]))
    );
    assert_eq!(
        symbol
            .sim_model
            .as_ref()
            .map(|sim_model| sim_model.pin_pairs.clone()),
        Some(vec![
            ("1".to_string(), "+".to_string()),
            ("2".to_string(), "-".to_string()),
        ])
    );

    let _ = fs::remove_file(path);
}

#[test]
fn load_tree_hydrates_current_dc_source_sim_model_from_value() {
    let src = r#"(kicad_sch
  (version 20260306)
  (generator "eeschema")
  (uuid "40000000-0000-0000-0000-000000000919")
  (paper "A4")
  (lib_symbols
    (symbol "Device:V"
      (symbol "V_1_1"
        (pin passive line (at 0 0 0) (length 2.54)
          (name "+" (effects (font (size 1.27 1.27))))
          (number "1" (effects (font (size 1.27 1.27)))))
        (pin passive line (at 0 0 0) (length 2.54)
          (name "-" (effects (font (size 1.27 1.27))))
          (number "2" (effects (font (size 1.27 1.27))))))))
  (symbol
    (lib_id "Device:V")
    (property "Reference" "V?")
    (property "Value" "1")
    (property "Sim.Device" "V")
    (property "Sim.Type" "DC")
    (at 1 2 0))
)"#;
    let path = temp_schematic(
        "loader_hydrates_current_dc_source_sim_model_from_value",
        src,
    );
    let loaded = load_schematic_tree(Path::new(&path)).expect("must load");
    let schematic = loaded
        .schematics
        .iter()
        .find(|schematic| schematic.path == path.canonicalize().unwrap_or(path.clone()))
        .expect("loaded schematic");
    let symbol = schematic
        .screen
        .items
        .iter()
        .find_map(|item| match item {
            SchItem::Symbol(symbol) => Some(symbol),
            _ => None,
        })
        .expect("symbol");

    assert_eq!(
        symbol
            .sim_model
            .as_ref()
            .and_then(|sim_model| sim_model.origin),
        Some(SimModelOrigin::BuiltIn)
    );
    assert_eq!(
        symbol
            .sim_model
            .as_ref()
            .and_then(|sim_model| sim_model.value_binding),
        Some(SimValueBinding::Value)
    );
    assert_eq!(
        symbol
            .sim_model
            .as_ref()
            .and_then(|sim_model| sim_model.stored_value.as_deref()),
        Some("1")
    );
    assert_eq!(
        symbol
            .sim_model
            .as_ref()
            .and_then(|sim_model| sim_model.params.as_deref()),
        Some("dc=1")
    );
    assert_eq!(
        symbol
            .sim_model
            .as_ref()
            .map(|sim_model| sim_model.param_pairs.clone()),
        Some(vec![("dc".to_string(), "1".to_string())])
    );
    assert_eq!(
        symbol
            .sim_model
            .as_ref()
            .map(|sim_model| sim_model.pin_pairs.clone()),
        Some(vec![
            ("1".to_string(), "+".to_string()),
            ("2".to_string(), "-".to_string()),
        ])
    );

    let _ = fs::remove_file(path);
}

#[test]
fn load_tree_hydrates_current_behavioral_resistor_sim_model_from_value() {
    let src = r#"(kicad_sch
  (version 20260306)
  (generator "eeschema")
  (uuid "40000000-0000-0000-0000-00000000091a")
  (paper "A4")
  (lib_symbols
    (symbol "Device:R"
      (symbol "R_1_1"
        (pin passive line (at 0 0 0) (length 2.54)
          (name "1" (effects (font (size 1.27 1.27))))
          (number "1" (effects (font (size 1.27 1.27)))))
        (pin passive line (at 0 0 0) (length 2.54)
          (name "2" (effects (font (size 1.27 1.27))))
          (number "2" (effects (font (size 1.27 1.27))))))))
  (symbol
    (lib_id "Device:R")
    (property "Reference" "R?")
    (property "Value" "{V(in)-V(out)}")
    (property "Sim.Device" "R")
    (at 1 2 0))
)"#;
    let path = temp_schematic(
        "loader_hydrates_current_behavioral_resistor_sim_model_from_value",
        src,
    );
    let loaded = load_schematic_tree(Path::new(&path)).expect("must load");
    let schematic = loaded
        .schematics
        .iter()
        .find(|schematic| schematic.path == path.canonicalize().unwrap_or(path.clone()))
        .expect("loaded schematic");
    let symbol = schematic
        .screen
        .items
        .iter()
        .find_map(|item| match item {
            SchItem::Symbol(symbol) => Some(symbol),
            _ => None,
        })
        .expect("symbol");

    assert_eq!(
        symbol
            .sim_model
            .as_ref()
            .and_then(|sim_model| sim_model.model_type.as_deref()),
        Some("=")
    );
    assert_eq!(
        symbol
            .sim_model
            .as_ref()
            .and_then(|sim_model| sim_model.value_binding),
        Some(SimValueBinding::Value)
    );
    assert_eq!(
        symbol
            .sim_model
            .as_ref()
            .and_then(|sim_model| sim_model.stored_value.as_deref()),
        Some("{V(in)-V(out)}")
    );
    assert_eq!(
        symbol
            .sim_model
            .as_ref()
            .map(|sim_model| sim_model.param_values.clone()),
        Some(BTreeMap::from([(
            "r".to_string(),
            "{V(in)-V(out)}".to_string()
        )]))
    );

    let _ = fs::remove_file(path);
}

#[test]
fn load_tree_defaults_current_resistor_sim_pins_from_fields() {
    let src = r#"(kicad_sch
  (version 20260306)
  (generator "eeschema")
  (uuid "40000000-0000-0000-0000-00000000091b")
  (paper "A4")
  (lib_symbols
    (symbol "Device:R"
      (symbol "R_1_1"
        (pin passive line (at 0 0 0) (length 2.54)
          (name "1" (effects (font (size 1.27 1.27))))
          (number "1" (effects (font (size 1.27 1.27)))))
        (pin passive line (at 0 0 0) (length 2.54)
          (name "2" (effects (font (size 1.27 1.27))))
          (number "2" (effects (font (size 1.27 1.27))))))))
  (symbol
    (lib_id "Device:R")
    (property "Reference" "R?")
    (property "Sim.Device" "R")
    (property "Sim.Params" "r=10k")
    (at 1 2 0))
)"#;
    let path = temp_schematic("loader_defaults_current_resistor_sim_pins_from_fields", src);
    let loaded = load_schematic_tree(Path::new(&path)).expect("must load");
    let schematic = loaded
        .schematics
        .iter()
        .find(|schematic| schematic.path == path.canonicalize().unwrap_or(path.clone()))
        .expect("loaded schematic");
    let symbol = schematic
        .screen
        .items
        .iter()
        .find_map(|item| match item {
            SchItem::Symbol(symbol) => Some(symbol),
            _ => None,
        })
        .expect("symbol");

    assert_eq!(
        symbol
            .sim_model
            .as_ref()
            .map(|sim_model| sim_model.pin_pairs.clone()),
        Some(vec![
            ("1".to_string(), "+".to_string()),
            ("2".to_string(), "-".to_string()),
        ])
    );
    assert_eq!(
        symbol
            .sim_model
            .as_ref()
            .map(|sim_model| sim_model.param_values.clone()),
        Some(BTreeMap::from([("r".to_string(), "10k".to_string())]))
    );

    let _ = fs::remove_file(path);
}

#[test]
fn load_tree_defaults_current_pulse_source_sim_pins_from_fields() {
    let src = r#"(kicad_sch
  (version 20260306)
  (generator "eeschema")
  (uuid "40000000-0000-0000-0000-00000000091c")
  (paper "A4")
  (lib_symbols
    (symbol "Device:V"
      (symbol "V_1_1"
        (pin passive line (at 0 0 0) (length 2.54)
          (name "+" (effects (font (size 1.27 1.27))))
          (number "1" (effects (font (size 1.27 1.27)))))
        (pin passive line (at 0 0 0) (length 2.54)
          (name "-" (effects (font (size 1.27 1.27))))
          (number "2" (effects (font (size 1.27 1.27))))))))
  (symbol
    (lib_id "Device:V")
    (property "Reference" "V?")
    (property "Sim.Device" "V")
    (property "Sim.Type" "PULSE")
    (property "Sim.Params" "y1=0 y2=2 td=1n")
    (at 1 2 0))
)"#;
    let path = temp_schematic(
        "loader_defaults_current_pulse_source_sim_pins_from_fields",
        src,
    );
    let loaded = load_schematic_tree(Path::new(&path)).expect("must load");
    let schematic = loaded
        .schematics
        .iter()
        .find(|schematic| schematic.path == path.canonicalize().unwrap_or(path.clone()))
        .expect("loaded schematic");
    let symbol = schematic
        .screen
        .items
        .iter()
        .find_map(|item| match item {
            SchItem::Symbol(symbol) => Some(symbol),
            _ => None,
        })
        .expect("symbol");

    assert_eq!(
        symbol
            .sim_model
            .as_ref()
            .map(|sim_model| sim_model.pin_pairs.clone()),
        Some(vec![
            ("1".to_string(), "1".to_string()),
            ("2".to_string(), "2".to_string()),
        ])
    );
    assert_eq!(
        symbol
            .sim_model
            .as_ref()
            .map(|sim_model| sim_model.param_values.clone()),
        Some(BTreeMap::from([
            ("td".to_string(), "1n".to_string()),
            ("y1".to_string(), "0".to_string()),
            ("y2".to_string(), "2".to_string()),
        ]))
    );

    let _ = fs::remove_file(path);
}

#[test]
fn load_tree_keeps_explicit_sim_params_over_value_primary() {
    let src = r#"(kicad_sch
  (version 20260306)
  (generator "eeschema")
  (uuid "40000000-0000-0000-0000-00000000091d")
  (paper "A4")
  (lib_symbols
    (symbol "Device:V"
      (symbol "V_1_1"
        (pin passive line (at 0 0 0) (length 2.54)
          (name "+" (effects (font (size 1.27 1.27))))
          (number "1" (effects (font (size 1.27 1.27)))))
        (pin passive line (at 0 0 0) (length 2.54)
          (name "-" (effects (font (size 1.27 1.27))))
          (number "2" (effects (font (size 1.27 1.27))))))))
  (symbol
    (lib_id "Device:V")
    (property "Reference" "V?")
    (property "Value" "1Meg")
    (property "Sim.Device" "V")
    (property "Sim.Type" "PULSE")
    (property "Sim.Params" "y2=2 td=1n")
    (at 1 2 0))
)"#;
    let path = temp_schematic(
        "loader_hydrates_missing_current_primary_param_from_value",
        src,
    );
    let loaded = load_schematic_tree(Path::new(&path)).expect("must load");
    let schematic = loaded
        .schematics
        .iter()
        .find(|schematic| schematic.path == path.canonicalize().unwrap_or(path.clone()))
        .expect("loaded schematic");
    let symbol = schematic
        .screen
        .items
        .iter()
        .find_map(|item| match item {
            SchItem::Symbol(symbol) => Some(symbol),
            _ => None,
        })
        .expect("symbol");

    // upstream: SIM_MODEL::ReadDataFields calls ParseValue only when
    //   ParseParams fails; for source models HasAutofill() is always
    //   true, so an explicit Sim.Params wins and the Value text
    //   ("1Meg") never fills the missing primary (y1 autofills to 0
    //   at generation time). Verified against kicad-cli 10.0.0 spice
    //   export of this shape: PULSE( 0 2 1n ).
    assert_eq!(
        symbol
            .sim_model
            .as_ref()
            .and_then(|sim_model| sim_model.value_binding),
        None
    );
    assert_eq!(
        symbol
            .sim_model
            .as_ref()
            .and_then(|sim_model| sim_model.stored_value.as_deref()),
        None
    );
    assert_eq!(
        symbol
            .sim_model
            .as_ref()
            .map(|sim_model| sim_model.param_pairs.clone()),
        Some(vec![
            ("y2".to_string(), "2".to_string()),
            ("td".to_string(), "1n".to_string()),
        ])
    );
    assert_eq!(
        symbol
            .sim_model
            .as_ref()
            .map(|sim_model| sim_model.pin_pairs.clone()),
        Some(vec![
            ("1".to_string(), "1".to_string()),
            ("2".to_string(), "2".to_string()),
        ])
    );

    let _ = fs::remove_file(path);
}

#[test]
fn load_tree_tracks_current_raw_spice_model_from_value() {
    let src = r#"(kicad_sch
  (version 20260306)
  (generator "eeschema")
  (uuid "40000000-0000-0000-0000-00000000091d")
  (paper "A4")
  (symbol
    (lib_id "Device:R")
    (property "Reference" "R?")
    (property "Value" "B=V(in,out)")
    (property "Sim.Device" "SPICE")
    (at 1 2 0))
)"#;
    let path = temp_schematic("loader_tracks_current_raw_spice_model_from_value", src);
    let loaded = load_schematic_tree(Path::new(&path)).expect("must load");
    let schematic = loaded
        .schematics
        .iter()
        .find(|schematic| schematic.path == path.canonicalize().unwrap_or(path.clone()))
        .expect("loaded schematic");
    let symbol = schematic
        .screen
        .items
        .iter()
        .find_map(|item| match item {
            SchItem::Symbol(symbol) => Some(symbol),
            _ => None,
        })
        .expect("symbol");

    assert_eq!(
        symbol
            .sim_model
            .as_ref()
            .and_then(|sim_model| sim_model.origin),
        Some(SimModelOrigin::RawSpice)
    );
    assert_eq!(
        symbol
            .sim_model
            .as_ref()
            .and_then(|sim_model| sim_model.value_binding),
        Some(SimValueBinding::Value)
    );
    assert_eq!(
        symbol
            .sim_model
            .as_ref()
            .and_then(|sim_model| sim_model.stored_value.as_deref()),
        Some("B=V(in,out)")
    );

    let _ = fs::remove_file(path);
}

#[test]
fn load_tree_hydrates_current_library_backed_sim_model_from_value() {
    let src = r#"(kicad_sch
  (version 20260306)
  (generator "eeschema")
  (uuid "40000000-0000-0000-0000-00000000091e")
  (paper "A4")
  (embedded_files
    (file
      (name "models.lib")
      (type model)
      (data |.subckt MODEL IN OUT
.ends MODEL|)))
  (lib_symbols
    (symbol "Device:R"
      (symbol "R_1_1"
        (pin passive line (at 0 0 0) (length 2.54)
          (name "1" (effects (font (size 1.27 1.27))))
          (number "1" (effects (font (size 1.27 1.27)))))
        (pin passive line (at 0 0 0) (length 2.54)
          (name "2" (effects (font (size 1.27 1.27))))
          (number "2" (effects (font (size 1.27 1.27))))))))
  (symbol
    (lib_id "Device:R")
    (property "Reference" "R?")
    (property "Value" "10k")
    (property "Sim.Device" "R")
    (property "Sim.Library" "models.lib")
    (property "Sim.Name" "MODEL")
    (at 1 2 0))
)"#;
    let path = temp_schematic(
        "loader_hydrates_current_library_backed_sim_model_from_value",
        src,
    );
    let loaded = load_schematic_tree(Path::new(&path)).expect("must load");
    let schematic = loaded
        .schematics
        .iter()
        .find(|schematic| schematic.path == path.canonicalize().unwrap_or(path.clone()))
        .expect("loaded schematic");
    let symbol = schematic
        .screen
        .items
        .iter()
        .find_map(|item| match item {
            SchItem::Symbol(symbol) => Some(symbol),
            _ => None,
        })
        .expect("symbol");

    assert_eq!(
        symbol
            .sim_model
            .as_ref()
            .and_then(|sim_model| sim_model.origin),
        Some(SimModelOrigin::LibraryReference)
    );
    assert_eq!(
        symbol
            .sim_model
            .as_ref()
            .and_then(|sim_model| sim_model.resolved_kind),
        Some(ResolvedSimModelKind::SpiceSubckt)
    );
    assert_eq!(
        symbol
            .sim_model
            .as_ref()
            .and_then(|sim_model| sim_model.value_binding),
        Some(SimValueBinding::Value)
    );
    assert_eq!(
        symbol
            .sim_model
            .as_ref()
            .and_then(|sim_model| sim_model.stored_value.as_deref()),
        Some("10k")
    );
    assert_eq!(
        symbol
            .sim_model
            .as_ref()
            .map(|sim_model| sim_model.param_pairs.clone()),
        Some(vec![("r".to_string(), "10k".to_string())])
    );
    assert_eq!(
        symbol
            .sim_model
            .as_ref()
            .map(|sim_model| sim_model.pin_pairs.clone()),
        Some(vec![
            ("1".to_string(), "+".to_string()),
            ("2".to_string(), "-".to_string()),
        ])
    );

    let _ = fs::remove_file(path);
}

#[test]
fn load_tree_hydrates_library_backed_control_source_sim_model_from_value() {
    let src = r#"(kicad_sch
  (version 20260306)
  (generator "eeschema")
  (uuid "40000000-0000-0000-0000-00000000091e")
  (paper "A4")
  (embedded_files
    (file
      (name "models.lib")
      (type model)
      (data |.subckt MODEL OUT IN CTRL_P CTRL_N
.ends MODEL|)))
  (lib_symbols
    (symbol "Device:G"
      (symbol "G_1_1"
        (pin passive line (at 0 0 0) (length 2.54)
          (name "+" (effects (font (size 1.27 1.27))))
          (number "1" (effects (font (size 1.27 1.27)))))
        (pin passive line (at 0 0 0) (length 2.54)
          (name "-" (effects (font (size 1.27 1.27))))
          (number "2" (effects (font (size 1.27 1.27)))))
        (pin passive line (at 0 0 0) (length 2.54)
          (name "C+" (effects (font (size 1.27 1.27))))
          (number "3" (effects (font (size 1.27 1.27)))))
        (pin passive line (at 0 0 0) (length 2.54)
          (name "C-" (effects (font (size 1.27 1.27))))
          (number "4" (effects (font (size 1.27 1.27))))))))
  (symbol
    (lib_id "Device:G")
    (property "Reference" "G?")
    (property "Value" "5m")
    (property "Sim.Device" "G")
    (property "Sim.Library" "models.lib")
    (property "Sim.Name" "MODEL")
    (at 1 2 0))
)"#;
    let path = temp_schematic(
        "loader_hydrates_library_backed_control_source_sim_model_from_value",
        src,
    );
    let loaded = load_schematic_tree(Path::new(&path)).expect("must load");
    let schematic = loaded
        .schematics
        .iter()
        .find(|schematic| schematic.path == path.canonicalize().unwrap_or(path.clone()))
        .expect("loaded schematic");
    let symbol = schematic
        .screen
        .items
        .iter()
        .find_map(|item| match item {
            SchItem::Symbol(symbol) => Some(symbol),
            _ => None,
        })
        .expect("symbol");

    assert_eq!(
        symbol
            .sim_model
            .as_ref()
            .and_then(|sim_model| sim_model.origin),
        Some(SimModelOrigin::LibraryReference)
    );
    assert_eq!(
        symbol
            .sim_model
            .as_ref()
            .and_then(|sim_model| sim_model.resolved_kind),
        Some(ResolvedSimModelKind::SpiceSubckt)
    );
    assert_eq!(
        symbol
            .sim_model
            .as_ref()
            .and_then(|sim_model| sim_model.value_binding),
        Some(SimValueBinding::Value)
    );
    assert_eq!(
        symbol
            .sim_model
            .as_ref()
            .and_then(|sim_model| sim_model.stored_value.as_deref()),
        Some("5m")
    );
    assert_eq!(
        symbol
            .sim_model
            .as_ref()
            .and_then(|sim_model| sim_model.params.as_deref()),
        Some("gain=5m")
    );
    assert_eq!(
        symbol
            .sim_model
            .as_ref()
            .map(|sim_model| sim_model.pin_pairs.clone()),
        Some(vec![
            ("1".to_string(), "+".to_string()),
            ("2".to_string(), "-".to_string()),
            ("3".to_string(), "C+".to_string()),
            ("4".to_string(), "C-".to_string()),
        ])
    );

    let _ = fs::remove_file(path);
}

#[test]
fn load_tree_preserves_mid_v7_sim_pin_indexes_without_source_pins() {
    let src = r#"(kicad_sch
  (version 20260306)
  (generator "eeschema")
  (uuid "40000000-0000-0000-0000-000000000304")
  (paper "A4")
  (symbol
    (lib_id "Device:R")
    (property "Reference" "R?")
    (property "Sim_Device" "R")
    (property "Sim_Type" "R")
    (property "Sim_Params" "r=10k")
    (property "Sim_Pins" "2 1")
    (at 1 2 0))
)"#;
    let path = temp_schematic("loader_preserves_mid_v7_sim_pin_indexes", src);
    let loaded = load_schematic_tree(Path::new(&path)).expect("must load");
    let schematic = loaded
        .schematics
        .iter()
        .find(|schematic| schematic.path == path.canonicalize().unwrap_or(path.clone()))
        .expect("loaded schematic");
    let symbol = schematic
        .screen
        .items
        .iter()
        .find_map(|item| match item {
            SchItem::Symbol(symbol) => Some(symbol),
            _ => None,
        })
        .expect("symbol");

    assert!(schematic.screen.content_modified);
    assert_eq!(
        symbol
            .properties
            .iter()
            .find(|property| property.key == "Sim.Pins")
            .map(|property| property.value.as_str()),
        Some("2 1")
    );

    let _ = fs::remove_file(path);
}

#[test]
fn load_tree_migrates_legacy_spice_fields_to_raw_sim_model() {
    let src = r#"(kicad_sch
  (version 20260306)
  (generator "eeschema")
  (uuid "40000000-0000-0000-0000-000000000005")
  (paper "A4")
  (symbol
    (lib_id "Device:R")
    (property "Reference" "R?")
    (property "Spice_Primitive" "R")
    (property "Spice_Model" "1k")
    (property "Spice_Node_Sequence" "2 1")
    (at 1 2 0))
)"#;
    let path = temp_schematic("loader_migrates_legacy_spice_fields", src);
    let loaded = load_schematic_tree(Path::new(&path)).expect("must load");
    let schematic = loaded
        .schematics
        .iter()
        .find(|schematic| schematic.path == path.canonicalize().unwrap_or(path.clone()))
        .expect("loaded schematic");
    let symbol = schematic
        .screen
        .items
        .iter()
        .find_map(|item| match item {
            SchItem::Symbol(symbol) => Some(symbol),
            _ => None,
        })
        .expect("symbol");

    assert!(schematic.screen.content_modified);
    assert!(
        !symbol
            .properties
            .iter()
            .any(|property| property.key == "Spice_Primitive")
    );
    assert!(
        !symbol
            .properties
            .iter()
            .any(|property| property.key == "Spice_Model")
    );
    assert!(
        !symbol
            .properties
            .iter()
            .any(|property| property.key == "Spice_Node_Sequence")
    );
    assert_eq!(
        symbol
            .properties
            .iter()
            .find(|property| property.key == "Sim.Device")
            .map(|property| property.value.as_str()),
        Some("SPICE")
    );
    assert_eq!(
        symbol
            .properties
            .iter()
            .find(|property| property.key == "Sim.Params")
            .map(|property| property.value.as_str()),
        Some("type=\"R\" model=\"1k\" lib=\"\"")
    );
    assert_eq!(
        symbol
            .properties
            .iter()
            .find(|property| property.key == "Sim.Pins")
            .map(|property| property.value.as_str()),
        Some("2=1 1=2")
    );
    assert_eq!(
        symbol
            .sim_model
            .as_ref()
            .and_then(|sim_model| sim_model.device.as_deref()),
        Some("SPICE")
    );
    assert_eq!(
        symbol
            .sim_model
            .as_ref()
            .and_then(|sim_model| sim_model.model_type.as_deref()),
        Some("R")
    );
    assert_eq!(
        symbol
            .sim_model
            .as_ref()
            .and_then(|sim_model| sim_model.params.as_deref()),
        Some("type=\"R\" model=\"1k\" lib=\"\"")
    );
    assert_eq!(
        symbol
            .sim_model
            .as_ref()
            .map(|sim_model| sim_model.param_values.clone()),
        Some(BTreeMap::from([
            ("lib".to_string(), "".to_string()),
            ("model".to_string(), "1k".to_string()),
            ("type".to_string(), "R".to_string()),
        ]))
    );
    assert_eq!(
        symbol
            .sim_model
            .as_ref()
            .and_then(|sim_model| sim_model.device.as_deref()),
        Some("SPICE")
    );
    assert_eq!(
        symbol
            .sim_model
            .as_ref()
            .and_then(|sim_model| sim_model.model_type.as_deref()),
        Some("R")
    );
    assert_eq!(
        symbol
            .sim_model
            .as_ref()
            .map(|sim_model| sim_model.pins.clone()),
        Some(BTreeMap::from([
            ("1".to_string(), "2".to_string()),
            ("2".to_string(), "1".to_string()),
        ]))
    );

    let _ = fs::remove_file(path);
}

#[test]
fn load_tree_migrates_model_only_legacy_spice_fields_to_raw_sim_model() {
    let src = r#"(kicad_sch
  (version 20260306)
  (generator "eeschema")
  (uuid "40000000-0000-0000-0000-000000000305")
  (paper "A4")
  (symbol
    (lib_id "Device:R")
    (property "Reference" "R?")
    (property "Spice_Model" "1k")
    (at 1 2 0))
)"#;
    let path = temp_schematic("loader_migrates_model_only_legacy_spice_fields", src);
    let loaded = load_schematic_tree(Path::new(&path)).expect("must load");
    let schematic = loaded
        .schematics
        .iter()
        .find(|schematic| schematic.path == path.canonicalize().unwrap_or(path.clone()))
        .expect("loaded schematic");
    let symbol = schematic
        .screen
        .items
        .iter()
        .find_map(|item| match item {
            SchItem::Symbol(symbol) => Some(symbol),
            _ => None,
        })
        .expect("symbol");

    assert!(schematic.screen.content_modified);
    assert!(
        !symbol
            .properties
            .iter()
            .any(|property| property.key == "Spice_Model")
    );
    assert_eq!(
        symbol
            .properties
            .iter()
            .find(|property| property.key == "Sim.Device")
            .map(|property| property.value.as_str()),
        Some("SPICE")
    );
    assert_eq!(
        symbol
            .properties
            .iter()
            .find(|property| property.key == "Sim.Params")
            .map(|property| property.value.as_str()),
        Some("1k")
    );
    assert_eq!(
        symbol
            .sim_model
            .as_ref()
            .and_then(|sim_model| sim_model.device.as_deref()),
        Some("SPICE")
    );
    assert_eq!(
        symbol
            .sim_model
            .as_ref()
            .and_then(|sim_model| sim_model.model_type.as_deref()),
        None
    );
    assert_eq!(
        symbol
            .sim_model
            .as_ref()
            .and_then(|sim_model| sim_model.params.as_deref()),
        Some("1k")
    );

    let _ = fs::remove_file(path);
}

#[test]
fn load_tree_migrates_lib_only_legacy_spice_fields_to_raw_sim_model() {
    let src = r#"(kicad_sch
  (version 20260306)
  (generator "eeschema")
  (uuid "40000000-0000-0000-0000-000000000306")
  (paper "A4")
  (symbol
    (lib_id "Device:R")
    (property "Reference" "R?")
    (property "Spice_Lib_File" "models.lib")
    (at 1 2 0))
)"#;
    let path = temp_schematic("loader_migrates_lib_only_legacy_spice_fields", src);
    let loaded = load_schematic_tree(Path::new(&path)).expect("must load");
    let schematic = loaded
        .schematics
        .iter()
        .find(|schematic| schematic.path == path.canonicalize().unwrap_or(path.clone()))
        .expect("loaded schematic");
    let symbol = schematic
        .screen
        .items
        .iter()
        .find_map(|item| match item {
            SchItem::Symbol(symbol) => Some(symbol),
            _ => None,
        })
        .expect("symbol");

    assert!(schematic.screen.content_modified);
    assert!(
        !symbol
            .properties
            .iter()
            .any(|property| property.key == "Spice_Lib_File")
    );
    assert_eq!(
        symbol
            .properties
            .iter()
            .find(|property| property.key == "Sim.Device")
            .map(|property| property.value.as_str()),
        Some("SPICE")
    );
    assert_eq!(
        symbol
            .properties
            .iter()
            .find(|property| property.key == "Sim.Params")
            .map(|property| property.value.as_str()),
        Some("type=\"\" model=\"\" lib=\"models.lib\"")
    );
    assert_eq!(
        symbol
            .sim_model
            .as_ref()
            .and_then(|sim_model| sim_model.device.as_deref()),
        Some("SPICE")
    );
    assert_eq!(
        symbol
            .sim_model
            .as_ref()
            .and_then(|sim_model| sim_model.model_type.as_deref()),
        None
    );
    assert_eq!(
        symbol
            .sim_model
            .as_ref()
            .and_then(|sim_model| sim_model.params.as_deref()),
        Some("type=\"\" model=\"\" lib=\"models.lib\"")
    );
    assert_eq!(
        symbol
            .sim_model
            .as_ref()
            .and_then(|sim_model| sim_model.library.as_deref()),
        Some("models.lib")
    );
    assert_eq!(
        symbol
            .sim_model
            .as_ref()
            .and_then(|sim_model| sim_model.name.as_deref()),
        None
    );
    assert_eq!(
        symbol
            .sim_model
            .as_ref()
            .map(|sim_model| sim_model.param_values.clone()),
        Some(BTreeMap::from([
            ("lib".to_string(), "models.lib".to_string()),
            ("model".to_string(), "".to_string()),
            ("type".to_string(), "".to_string()),
        ]))
    );

    let _ = fs::remove_file(path);
}

#[test]
fn load_tree_defaults_sim_pins_from_active_symbol_unit() {
    let src = r#"(kicad_sch
  (version 20260306)
  (generator "eeschema")
  (uuid "40000000-0000-0000-0000-000000000406")
  (paper "A4")
  (lib_symbols
    (symbol "Device:U"
      (symbol "U_1_1"
        (pin input line (at 0 0 180) (length 2.54) (name "A") (number "1")))
      (symbol "U_2_1"
        (pin input line (at 0 0 180) (length 2.54) (name "B") (number "2"))
        (pin input line (at 5 0 180) (length 2.54) (name "C") (number "3")))))
  (symbol
    (lib_id "Device:U")
    (unit 2)
    (property "Reference" "U?")
    (property "Spice_Lib_File" "models.lib")
    (at 1 2 0))
)"#;
    let path = temp_schematic("loader_defaults_sim_pins_from_active_unit", src);
    let loaded = load_schematic_tree(Path::new(&path)).expect("must load");
    let schematic = loaded
        .schematics
        .iter()
        .find(|schematic| schematic.path == path.canonicalize().unwrap_or(path.clone()))
        .expect("loaded schematic");
    let symbol = schematic
        .screen
        .items
        .iter()
        .find_map(|item| match item {
            SchItem::Symbol(symbol) => Some(symbol),
            _ => None,
        })
        .expect("symbol");

    assert!(schematic.screen.content_modified);
    assert_eq!(
        symbol
            .properties
            .iter()
            .find(|property| property.key == "Sim.Pins")
            .map(|property| property.value.as_str()),
        Some("2=1 3=2")
    );
    assert_eq!(
        symbol
            .sim_model
            .as_ref()
            .map(|sim_model| sim_model.pins.clone()),
        Some(BTreeMap::from([
            ("2".to_string(), "1".to_string()),
            ("3".to_string(), "2".to_string()),
        ]))
    );

    let _ = fs::remove_file(path);
}

#[test]
fn load_tree_sorts_default_sim_pins_numerically() {
    let src = r#"(kicad_sch
  (version 20260306)
  (generator "eeschema")
  (uuid "40000000-0000-0000-0000-000000000410")
  (paper "A4")
  (lib_symbols
    (symbol "Device:Q"
      (symbol "Q_1_1"
        (pin input line (at 0 0 180) (length 2.54) (name "A") (number "10"))
        (pin input line (at 5 0 180) (length 2.54) (name "B") (number "2"))
        (pin input line (at 10 0 180) (length 2.54) (name "C") (number "1")))))
  (symbol
    (lib_id "Device:Q")
    (property "Reference" "Q?")
    (property "Spice_Lib_File" "models.lib")
    (at 1 2 0))
)"#;
    let path = temp_schematic("loader_sorts_default_sim_pins_numerically", src);
    let loaded = load_schematic_tree(Path::new(&path)).expect("must load");
    let schematic = loaded
        .schematics
        .iter()
        .find(|schematic| schematic.path == path.canonicalize().unwrap_or(path.clone()))
        .expect("loaded schematic");
    let symbol = schematic
        .screen
        .items
        .iter()
        .find_map(|item| match item {
            SchItem::Symbol(symbol) => Some(symbol),
            _ => None,
        })
        .expect("symbol");

    assert!(schematic.screen.content_modified);
    assert_eq!(
        symbol
            .properties
            .iter()
            .find(|property| property.key == "Sim.Pins")
            .map(|property| property.value.as_str()),
        Some("1=1 2=2 10=3")
    );
    assert_eq!(
        symbol
            .sim_model
            .as_ref()
            .map(|sim_model| sim_model.pins.clone()),
        Some(BTreeMap::from([
            ("1".to_string(), "1".to_string()),
            ("2".to_string(), "2".to_string()),
            ("10".to_string(), "3".to_string()),
        ]))
    );

    let _ = fs::remove_file(path);
}

#[test]
fn load_tree_migrates_primitive_and_lib_legacy_spice_fields_to_raw_sim_model() {
    let src = r#"(kicad_sch
  (version 20260306)
  (generator "eeschema")
  (uuid "40000000-0000-0000-0000-000000000307")
  (paper "A4")
  (symbol
    (lib_id "Device:Q_NPN_EBC")
    (property "Reference" "Q?")
    (property "Spice_Primitive" "Q")
    (property "Spice_Lib_File" "models.lib")
    (at 1 2 0))
)"#;
    let path = temp_schematic("loader_migrates_primitive_lib_legacy_spice_fields", src);
    let loaded = load_schematic_tree(Path::new(&path)).expect("must load");
    let schematic = loaded
        .schematics
        .iter()
        .find(|schematic| schematic.path == path.canonicalize().unwrap_or(path.clone()))
        .expect("loaded schematic");
    let symbol = schematic
        .screen
        .items
        .iter()
        .find_map(|item| match item {
            SchItem::Symbol(symbol) => Some(symbol),
            _ => None,
        })
        .expect("symbol");

    assert!(schematic.screen.content_modified);
    assert_eq!(
        symbol
            .properties
            .iter()
            .find(|property| property.key == "Sim.Device")
            .map(|property| property.value.as_str()),
        Some("SPICE")
    );
    assert_eq!(
        symbol
            .properties
            .iter()
            .find(|property| property.key == "Sim.Params")
            .map(|property| property.value.as_str()),
        Some("type=\"Q\" model=\"\" lib=\"models.lib\"")
    );
    assert_eq!(
        symbol
            .sim_model
            .as_ref()
            .and_then(|sim_model| sim_model.device.as_deref()),
        Some("SPICE")
    );
    assert_eq!(
        symbol
            .sim_model
            .as_ref()
            .and_then(|sim_model| sim_model.model_type.as_deref()),
        Some("Q")
    );
    assert_eq!(
        symbol
            .sim_model
            .as_ref()
            .and_then(|sim_model| sim_model.params.as_deref()),
        Some("type=\"Q\" model=\"\" lib=\"models.lib\"")
    );
    assert_eq!(
        symbol
            .sim_model
            .as_ref()
            .and_then(|sim_model| sim_model.library.as_deref()),
        Some("models.lib")
    );
    assert_eq!(
        symbol
            .sim_model
            .as_ref()
            .and_then(|sim_model| sim_model.name.as_deref()),
        None
    );
    assert_eq!(
        symbol
            .sim_model
            .as_ref()
            .map(|sim_model| sim_model.param_values.clone()),
        Some(BTreeMap::from([
            ("lib".to_string(), "models.lib".to_string()),
            ("model".to_string(), "".to_string()),
            ("type".to_string(), "Q".to_string()),
        ]))
    );

    let _ = fs::remove_file(path);
}

#[test]
fn load_tree_migrates_primitive_only_legacy_spice_fields_from_value() {
    let src = r#"(kicad_sch
  (version 20260306)
  (generator "eeschema")
  (uuid "40000000-0000-0000-0000-000000000309")
  (paper "A4")
  (symbol
    (lib_id "Device:R")
    (property "Reference" "R?")
    (property "Value" "1k")
    (property "Spice_Primitive" "Q")
    (at 1 2 0))
)"#;
    let path = temp_schematic("loader_migrates_primitive_only_legacy_spice_fields", src);
    let loaded = load_schematic_tree(Path::new(&path)).expect("must load");
    let schematic = loaded
        .schematics
        .iter()
        .find(|schematic| schematic.path == path.canonicalize().unwrap_or(path.clone()))
        .expect("loaded schematic");
    let symbol = schematic
        .screen
        .items
        .iter()
        .find_map(|item| match item {
            SchItem::Symbol(symbol) => Some(symbol),
            _ => None,
        })
        .expect("symbol");

    assert!(schematic.screen.content_modified);
    assert!(
        !symbol
            .properties
            .iter()
            .any(|property| property.key == "Spice_Primitive")
    );
    assert_eq!(
        symbol
            .properties
            .iter()
            .find(|property| property.kind == PropertyKind::SymbolValue)
            .map(|property| property.value.as_str()),
        Some("${SIM.PARAMS}")
    );
    assert_eq!(
        symbol
            .properties
            .iter()
            .find(|property| property.key == "Sim.Device")
            .map(|property| property.value.as_str()),
        Some("SPICE")
    );
    assert_eq!(
        symbol
            .properties
            .iter()
            .find(|property| property.key == "Sim.Params")
            .map(|property| property.value.as_str()),
        Some("type=\"Q\" model=\"1k\" lib=\"\"")
    );
    assert_eq!(
        symbol
            .sim_model
            .as_ref()
            .and_then(|sim_model| sim_model.device.as_deref()),
        Some("SPICE")
    );
    assert_eq!(
        symbol
            .sim_model
            .as_ref()
            .and_then(|sim_model| sim_model.model_type.as_deref()),
        Some("Q")
    );
    assert_eq!(
        symbol
            .sim_model
            .as_ref()
            .and_then(|sim_model| sim_model.name.as_deref()),
        Some("1k")
    );

    let _ = fs::remove_file(path);
}

#[test]
fn load_tree_migrates_value_backed_legacy_spice_fields_to_raw_sim_model() {
    let src = r#"(kicad_sch
  (version 20260306)
  (generator "eeschema")
  (uuid "40000000-0000-0000-0000-00000000030a")
  (paper "A4")
  (symbol
    (lib_id "Device:Q_NPN_EBC")
    (property "Reference" "Q?")
    (property "Value" "BC547")
    (property "Spice_Primitive" "Q")
    (at 1 2 0))
)"#;
    let path = temp_schematic("loader_migrates_value_backed_legacy_spice_fields", src);
    let loaded = load_schematic_tree(Path::new(&path)).expect("must load");
    let schematic = loaded
        .schematics
        .iter()
        .find(|schematic| schematic.path == path.canonicalize().unwrap_or(path.clone()))
        .expect("loaded schematic");
    let symbol = schematic
        .screen
        .items
        .iter()
        .find_map(|item| match item {
            SchItem::Symbol(symbol) => Some(symbol),
            _ => None,
        })
        .expect("symbol");

    assert!(schematic.screen.content_modified);
    assert!(
        !symbol
            .properties
            .iter()
            .any(|property| property.key == "Spice_Primitive")
    );
    assert_eq!(
        symbol
            .properties
            .iter()
            .find(|property| property.kind == PropertyKind::SymbolValue)
            .map(|property| property.value.as_str()),
        Some("${SIM.PARAMS}")
    );
    assert_eq!(
        symbol
            .properties
            .iter()
            .find(|property| property.key == "Sim.Device")
            .map(|property| property.value.as_str()),
        Some("SPICE")
    );
    assert_eq!(
        symbol
            .properties
            .iter()
            .find(|property| property.key == "Sim.Params")
            .map(|property| property.value.as_str()),
        Some("type=\"Q\" model=\"BC547\" lib=\"\"")
    );
    assert_eq!(
        symbol
            .sim_model
            .as_ref()
            .and_then(|sim_model| sim_model.device.as_deref()),
        Some("SPICE")
    );
    assert_eq!(
        symbol
            .sim_model
            .as_ref()
            .and_then(|sim_model| sim_model.model_type.as_deref()),
        Some("Q")
    );
    assert_eq!(
        symbol
            .sim_model
            .as_ref()
            .and_then(|sim_model| sim_model.name.as_deref()),
        Some("BC547")
    );
    assert_eq!(
        symbol
            .sim_model
            .as_ref()
            .and_then(|sim_model| sim_model.value_binding),
        Some(SimValueBinding::Params)
    );
    assert_eq!(
        symbol
            .sim_model
            .as_ref()
            .and_then(|sim_model| sim_model.origin),
        Some(SimModelOrigin::RawSpice)
    );

    let _ = fs::remove_file(path);
}

#[test]
fn load_tree_migrates_value_backed_legacy_spice_lib_fields_to_raw_sim_model() {
    let src = r#"(kicad_sch
  (version 20260306)
  (generator "eeschema")
  (uuid "40000000-0000-0000-0000-00000000030b")
  (paper "A4")
  (symbol
    (lib_id "Device:Q_NPN_EBC")
    (property "Reference" "Q?")
    (property "Value" "BC547")
    (property "Spice_Primitive" "Q")
    (property "Spice_Lib_File" "models.lib")
    (at 1 2 0))
)"#;
    let path = temp_schematic("loader_migrates_value_backed_legacy_spice_lib_fields", src);
    let loaded = load_schematic_tree(Path::new(&path)).expect("must load");
    let schematic = loaded
        .schematics
        .iter()
        .find(|schematic| schematic.path == path.canonicalize().unwrap_or(path.clone()))
        .expect("loaded schematic");
    let symbol = schematic
        .screen
        .items
        .iter()
        .find_map(|item| match item {
            SchItem::Symbol(symbol) => Some(symbol),
            _ => None,
        })
        .expect("symbol");

    assert!(schematic.screen.content_modified);
    assert!(
        !symbol
            .properties
            .iter()
            .any(|property| property.key == "Spice_Primitive" || property.key == "Spice_Lib_File")
    );
    assert_eq!(
        symbol
            .properties
            .iter()
            .find(|property| property.kind == PropertyKind::SymbolValue)
            .map(|property| property.value.as_str()),
        Some("${SIM.PARAMS}")
    );
    assert_eq!(
        symbol
            .properties
            .iter()
            .find(|property| property.key == "Sim.Params")
            .map(|property| property.value.as_str()),
        Some("type=\"Q\" model=\"BC547\" lib=\"models.lib\"")
    );
    assert_eq!(
        symbol
            .sim_model
            .as_ref()
            .and_then(|sim_model| sim_model.library.as_deref()),
        Some("models.lib")
    );
    assert_eq!(
        symbol
            .sim_model
            .as_ref()
            .and_then(|sim_model| sim_model.name.as_deref()),
        Some("BC547")
    );
    assert_eq!(
        symbol
            .sim_model
            .as_ref()
            .and_then(|sim_model| sim_model.value_binding),
        Some(SimValueBinding::Params)
    );
    assert_eq!(
        symbol
            .sim_model
            .as_ref()
            .and_then(|sim_model| sim_model.origin),
        Some(SimModelOrigin::LibraryReference)
    );

    let _ = fs::remove_file(path);
}

#[test]
fn load_tree_migrates_resolved_legacy_spice_lib_fields_to_library_model() {
    let src = r#"(kicad_sch
  (version 20260306)
  (generator "eeschema")
  (uuid "40000000-0000-0000-0000-00000000030b")
  (paper "A4")
  (embedded_files
    (file
      (name "models.lib")
      (type model)
      (data |.subckt BC547 C B E
.ends BC547|)))
  (lib_symbols
    (symbol "Device:Q"
      (symbol "Q_1_1"
        (pin passive line (at 0 0 0) (length 2.54)
          (name "C" (effects (font (size 1.27 1.27))))
          (number "1" (effects (font (size 1.27 1.27)))))
        (pin passive line (at 0 0 0) (length 2.54)
          (name "B" (effects (font (size 1.27 1.27))))
          (number "2" (effects (font (size 1.27 1.27)))))
        (pin passive line (at 0 0 0) (length 2.54)
          (name "E" (effects (font (size 1.27 1.27))))
          (number "3" (effects (font (size 1.27 1.27))))))))
  (symbol
    (lib_id "Device:Q")
    (property "Reference" "Q?")
    (property "Value" "seed")
    (property "Spice_Primitive" "Q")
    (property "Spice_Model" "BC547 area=2")
    (property "Spice_Lib_File" "models.lib")
    (at 1 2 0))
)"#;
    let path = temp_schematic("loader_migrates_resolved_legacy_spice_lib_fields", src);
    let loaded = load_schematic_tree(Path::new(&path)).expect("must load");
    let schematic = loaded
        .schematics
        .iter()
        .find(|schematic| schematic.path == path.canonicalize().unwrap_or(path.clone()))
        .expect("loaded schematic");
    let symbol = schematic
        .screen
        .items
        .iter()
        .find_map(|item| match item {
            SchItem::Symbol(symbol) => Some(symbol),
            _ => None,
        })
        .expect("symbol");

    assert!(schematic.screen.content_modified);
    assert!(!symbol.properties.iter().any(|property| matches!(
        property.key.as_str(),
        "Spice_Primitive" | "Spice_Model" | "Spice_Lib_File"
    )));
    assert_eq!(
        symbol
            .properties
            .iter()
            .find(|property| property.key == "Sim.Library")
            .map(|property| property.value.as_str()),
        Some("models.lib")
    );
    assert_eq!(
        symbol
            .properties
            .iter()
            .find(|property| property.key == "Sim.Name")
            .map(|property| property.value.as_str()),
        Some("BC547")
    );
    assert_eq!(
        symbol
            .properties
            .iter()
            .find(|property| property.key == "Sim.Params")
            .map(|property| property.value.as_str()),
        Some("area=2")
    );
    assert_eq!(
        symbol
            .properties
            .iter()
            .find(|property| property.key == "Sim.Pins")
            .map(|property| property.value.as_str()),
        Some("1=C 2=B 3=E")
    );
    assert_eq!(
        symbol
            .sim_model
            .as_ref()
            .and_then(|sim_model| sim_model.library.as_deref()),
        Some("models.lib")
    );
    assert_eq!(
        symbol
            .sim_model
            .as_ref()
            .and_then(|sim_model| sim_model.name.as_deref()),
        Some("BC547")
    );
    assert_eq!(
        symbol
            .sim_model
            .as_ref()
            .and_then(|sim_model| sim_model.params.as_deref()),
        Some("area=2")
    );
    assert_eq!(
        symbol
            .sim_model
            .as_ref()
            .and_then(|sim_model| sim_model.origin),
        Some(SimModelOrigin::LibraryReference)
    );
    assert_eq!(
        symbol
            .sim_model
            .as_ref()
            .and_then(|sim_model| sim_model.resolved_kind),
        Some(ResolvedSimModelKind::SpiceSubckt)
    );
    assert_eq!(
        symbol
            .sim_model
            .as_ref()
            .map(|sim_model| sim_model.pin_pairs.clone()),
        Some(vec![
            ("1".to_string(), "C".to_string()),
            ("2".to_string(), "B".to_string()),
            ("3".to_string(), "E".to_string()),
        ])
    );

    let _ = fs::remove_file(path);
}

#[test]
fn load_tree_migrates_value_backed_resolved_legacy_spice_lib_fields_to_library_model() {
    let src = r#"(kicad_sch
  (version 20260306)
  (generator "eeschema")
  (uuid "40000000-0000-0000-0000-00000000030c")
  (paper "A4")
  (embedded_files
    (file
      (name "models.lib")
      (type model)
      (data |.subckt BC547 C B E
.ends BC547|)))
  (lib_symbols
    (symbol "Device:Q"
      (symbol "Q_1_1"
        (pin passive line (at 0 0 0) (length 2.54)
          (name "C" (effects (font (size 1.27 1.27))))
          (number "1" (effects (font (size 1.27 1.27)))))
        (pin passive line (at 0 0 0) (length 2.54)
          (name "B" (effects (font (size 1.27 1.27))))
          (number "2" (effects (font (size 1.27 1.27)))))
        (pin passive line (at 0 0 0) (length 2.54)
          (name "E" (effects (font (size 1.27 1.27))))
          (number "3" (effects (font (size 1.27 1.27))))))))
  (symbol
    (lib_id "Device:Q")
    (property "Reference" "Q?")
    (property "Value" "BC547")
    (property "Spice_Primitive" "Q")
    (property "Spice_Lib_File" "models.lib")
    (at 1 2 0))
)"#;
    let path = temp_schematic(
        "loader_migrates_value_backed_resolved_legacy_spice_lib_fields",
        src,
    );
    let loaded = load_schematic_tree(Path::new(&path)).expect("must load");
    let schematic = loaded
        .schematics
        .iter()
        .find(|schematic| schematic.path == path.canonicalize().unwrap_or(path.clone()))
        .expect("loaded schematic");
    let symbol = schematic
        .screen
        .items
        .iter()
        .find_map(|item| match item {
            SchItem::Symbol(symbol) => Some(symbol),
            _ => None,
        })
        .expect("symbol");

    assert!(schematic.screen.content_modified);
    assert_eq!(
        symbol
            .properties
            .iter()
            .find(|property| property.kind == PropertyKind::SymbolValue)
            .map(|property| property.value.as_str()),
        Some("${SIM.NAME}")
    );
    assert_eq!(
        symbol
            .properties
            .iter()
            .find(|property| property.key == "Sim.Library")
            .map(|property| property.value.as_str()),
        Some("models.lib")
    );
    assert_eq!(
        symbol
            .properties
            .iter()
            .find(|property| property.key == "Sim.Name")
            .map(|property| property.value.as_str()),
        Some("BC547")
    );
    assert_eq!(
        symbol
            .sim_model
            .as_ref()
            .and_then(|sim_model| sim_model.value_binding),
        Some(SimValueBinding::Name)
    );
    assert_eq!(
        symbol
            .sim_model
            .as_ref()
            .and_then(|sim_model| sim_model.origin),
        Some(SimModelOrigin::LibraryReference)
    );
    assert_eq!(
        symbol
            .sim_model
            .as_ref()
            .map(|sim_model| sim_model.pin_pairs.clone()),
        Some(vec![
            ("1".to_string(), "C".to_string()),
            ("2".to_string(), "B".to_string()),
            ("3".to_string(), "E".to_string()),
        ])
    );

    let _ = fs::remove_file(path);
}

#[test]
fn load_tree_defaults_legacy_library_backed_sim_pins_from_resolved_model() {
    let src = r#"(kicad_sch
  (version 20260306)
  (generator "eeschema")
  (uuid "40000000-0000-0000-0000-00000000030c")
  (paper "A4")
  (embedded_files
    (file
      (name "models.lib")
      (type model)
      (data |.subckt MODEL IN OUT VSS
.ends MODEL|)))
  (lib_symbols
    (symbol "Device:Q"
      (symbol "Q_1_1"
        (pin passive line (at 0 0 0) (length 2.54)
          (name "P1" (effects (font (size 1.27 1.27))))
          (number "1" (effects (font (size 1.27 1.27)))))
        (pin passive line (at 0 0 0) (length 2.54)
          (name "P2" (effects (font (size 1.27 1.27))))
          (number "2" (effects (font (size 1.27 1.27)))))
        (pin passive line (at 0 0 0) (length 2.54)
          (name "P3" (effects (font (size 1.27 1.27))))
          (number "3" (effects (font (size 1.27 1.27))))))))
  (symbol
    (lib_id "Device:Q")
    (property "Reference" "Q?")
    (property "Value" "MODEL")
    (property "Spice_Primitive" "Q")
    (property "Spice_Lib_File" "models.lib")
    (at 1 2 0))
)"#;
    let path = temp_schematic("loader_defaults_legacy_library_backed_sim_pins", src);
    let loaded = load_schematic_tree(Path::new(&path)).expect("must load");
    let schematic = loaded
        .schematics
        .iter()
        .find(|schematic| schematic.path == path.canonicalize().unwrap_or(path.clone()))
        .expect("loaded schematic");
    let symbol = schematic
        .screen
        .items
        .iter()
        .find_map(|item| match item {
            SchItem::Symbol(symbol) => Some(symbol),
            _ => None,
        })
        .expect("symbol");

    assert!(schematic.screen.content_modified);
    assert_eq!(
        symbol
            .properties
            .iter()
            .find(|property| property.key == "Sim.Pins")
            .map(|property| property.value.as_str()),
        Some("1=IN 2=OUT 3=VSS")
    );
    assert_eq!(
        symbol
            .sim_model
            .as_ref()
            .and_then(|sim_model| sim_model.origin),
        Some(SimModelOrigin::LibraryReference)
    );
    assert_eq!(
        symbol
            .sim_model
            .as_ref()
            .map(|sim_model| sim_model.pin_pairs.clone()),
        Some(vec![
            ("1".to_string(), "IN".to_string()),
            ("2".to_string(), "OUT".to_string()),
            ("3".to_string(), "VSS".to_string()),
        ])
    );

    let _ = fs::remove_file(path);
}

#[test]
fn load_tree_defaults_explicit_ibis_sim_pins_from_resolved_component() {
    let src = r#"(kicad_sch
  (version 20260306)
  (generator "eeschema")
  (uuid "40000000-0000-0000-0000-00000000090f")
  (paper "A4")
  (embedded_files
    (file
      (name "driver.ibs")
      (type model)
      (data |[Component] DRIVER
[Pin]
pin signal model
A1 SIGA MODEL_A
B2 SIGB MODEL_B
C3 VSS POWER
|)))
  (lib_symbols
    (symbol "Device:R"
      (symbol "R_1_1"
        (pin passive line (at 0 0 0) (length 2.54)
          (name "P1" (effects (font (size 1.27 1.27))))
          (number "1" (effects (font (size 1.27 1.27)))))
        (pin passive line (at 0 0 0) (length 2.54)
          (name "P2" (effects (font (size 1.27 1.27))))
          (number "2" (effects (font (size 1.27 1.27)))))
        (pin passive line (at 0 0 0) (length 2.54)
          (name "P3" (effects (font (size 1.27 1.27))))
          (number "3" (effects (font (size 1.27 1.27))))))))
  (symbol
    (lib_id "Device:R")
    (property "Reference" "R?")
    (property "Value" "DRIVER")
    (property "Sim.Device" "SPICE")
    (property "Sim.Library" "driver.ibs")
    (property "Sim.Name" "DRIVER")
    (property "Sim.Ibis.Pin" "A1")
    (property "Sim.Ibis.Model" "MODEL_A")
    (at 1 2 0))
)"#;
    let path = temp_schematic("loader_defaults_explicit_ibis_sim_pins", src);
    let loaded = load_schematic_tree(Path::new(&path)).expect("must load");
    let schematic = loaded
        .schematics
        .iter()
        .find(|schematic| schematic.path == path.canonicalize().unwrap_or(path.clone()))
        .expect("loaded schematic");
    let symbol = schematic
        .screen
        .items
        .iter()
        .find_map(|item| match item {
            SchItem::Symbol(symbol) => Some(symbol),
            _ => None,
        })
        .expect("symbol");

    assert!(schematic.screen.content_modified);
    assert_eq!(
        symbol
            .properties
            .iter()
            .find(|property| property.key == "Sim.Pins")
            .map(|property| property.value.as_str()),
        Some("1=A1 2=B2 3=C3")
    );
    assert_eq!(
        symbol
            .sim_model
            .as_ref()
            .and_then(|sim_model| sim_model.origin),
        Some(SimModelOrigin::Ibis)
    );
    assert_eq!(
        symbol
            .sim_model
            .as_ref()
            .map(|sim_model| sim_model.pin_pairs.clone()),
        Some(vec![
            ("1".to_string(), "A1".to_string()),
            ("2".to_string(), "B2".to_string()),
            ("3".to_string(), "C3".to_string()),
        ])
    );
    assert_eq!(
        symbol
            .sim_model
            .as_ref()
            .map(|sim_model| sim_model.generated_pin_names.clone()),
        Some(vec!["A1".to_string(), "B2".to_string(), "C3".to_string()])
    );

    let _ = fs::remove_file(path);
}

#[test]
fn load_tree_treats_explicit_ibis_device_as_ibis_origin() {
    let src = r#"(kicad_sch
  (version 20260306)
  (generator "eeschema")
  (uuid "40000000-0000-0000-0000-000000000990")
  (paper "A4")
  (embedded_files
    (file
      (name "driver.ibs")
      (type model)
      (data |[Component] DRIVER
[Pin]
pin signal model
A1 SIGA MODEL_A
B2 SIGB MODEL_B
|)))
  (lib_symbols
    (symbol "Device:R"
      (symbol "R_1_1"
        (pin passive line (at 0 0 0) (length 2.54)
          (name "P1" (effects (font (size 1.27 1.27))))
          (number "1" (effects (font (size 1.27 1.27)))))
        (pin passive line (at 0 0 0) (length 2.54)
          (name "P2" (effects (font (size 1.27 1.27))))
          (number "2" (effects (font (size 1.27 1.27))))))))
  (symbol
    (lib_id "Device:R")
    (property "Reference" "R?")
    (property "Value" "DRIVER")
    (property "Sim.Device" "IBIS")
    (property "Sim.Library" "driver.ibs")
    (property "Sim.Name" "DRIVER")
    (at 1 2 0))
)"#;
    let path = temp_schematic("loader_treats_explicit_ibis_device_as_ibis_origin", src);
    let loaded = load_schematic_tree(Path::new(&path)).expect("must load");
    let schematic = loaded
        .schematics
        .iter()
        .find(|schematic| schematic.path == path.canonicalize().unwrap_or(path.clone()))
        .expect("loaded schematic");
    let symbol = schematic
        .screen
        .items
        .iter()
        .find_map(|item| match item {
            SchItem::Symbol(symbol) => Some(symbol),
            _ => None,
        })
        .expect("symbol");

    assert_eq!(
        symbol
            .sim_model
            .as_ref()
            .and_then(|sim_model| sim_model.origin),
        Some(SimModelOrigin::Ibis)
    );
    assert_eq!(
        symbol
            .sim_model
            .as_ref()
            .and_then(|sim_model| sim_model.resolved_library.as_ref())
            .map(|library| library.kind),
        Some(SimLibraryKind::Ibis)
    );
    assert_eq!(
        symbol
            .sim_model
            .as_ref()
            .and_then(|sim_model| sim_model.resolved_kind),
        Some(ResolvedSimModelKind::IbisComponent)
    );

    let _ = fs::remove_file(path);
}

#[test]
fn load_tree_strips_inline_params_from_legacy_spice_lib_model_name() {
    let src = r#"(kicad_sch
  (version 20260306)
  (generator "eeschema")
  (uuid "40000000-0000-0000-0000-00000000030e")
  (paper "A4")
  (symbol
    (lib_id "Device:Q_NPN_EBC")
    (property "Reference" "Q?")
    (property "Value" "seed")
    (property "Spice_Primitive" "Q")
    (property "Spice_Model" "BC547 area=2")
    (property "Spice_Lib_File" "models.lib")
    (at 1 2 0))
)"#;
    let path = temp_schematic("loader_strips_inline_legacy_spice_lib_model_params", src);
    let loaded = load_schematic_tree(Path::new(&path)).expect("must load");
    let schematic = loaded
        .schematics
        .iter()
        .find(|schematic| schematic.path == path.canonicalize().unwrap_or(path.clone()))
        .expect("loaded schematic");
    let symbol = schematic
        .screen
        .items
        .iter()
        .find_map(|item| match item {
            SchItem::Symbol(symbol) => Some(symbol),
            _ => None,
        })
        .expect("symbol");

    assert!(schematic.screen.content_modified);
    assert_eq!(
        symbol
            .properties
            .iter()
            .find(|property| property.key == "Sim.Params")
            .map(|property| property.value.as_str()),
        Some("type=\"Q\" model=\"BC547\" lib=\"models.lib\"")
    );
    assert_eq!(
        symbol
            .sim_model
            .as_ref()
            .and_then(|sim_model| sim_model.name.as_deref()),
        Some("BC547")
    );

    let _ = fs::remove_file(path);
}

#[test]
fn load_tree_migrates_legacy_spice_pin_maps_with_newline_whitespace() {
    let src = r#"(kicad_sch
  (version 20260306)
  (generator "eeschema")
  (uuid "40000000-0000-0000-0000-000000000205")
  (paper "A4")
  (symbol
    (lib_id "Device:R")
    (property "Reference" "R?")
    (property "Spice_Primitive" "R")
    (property "Spice_Model" "1k")
    (property "Spice_Node_Sequence" "2\t1")
    (at 1 2 0))
)"#;
    let path = temp_schematic("loader_migrates_legacy_spice_pin_map_whitespace", src);
    let loaded = load_schematic_tree(Path::new(&path)).expect("must load");
    let schematic = loaded
        .schematics
        .iter()
        .find(|schematic| schematic.path == path.canonicalize().unwrap_or(path.clone()))
        .expect("loaded schematic");
    let symbol = schematic
        .screen
        .items
        .iter()
        .find_map(|item| match item {
            SchItem::Symbol(symbol) => Some(symbol),
            _ => None,
        })
        .expect("symbol");

    assert!(schematic.screen.content_modified);
    assert_eq!(
        symbol
            .properties
            .iter()
            .find(|property| property.key == "Sim.Pins")
            .map(|property| property.value.as_str()),
        Some("2=1 1=2")
    );
    assert_eq!(
        symbol
            .sim_model
            .as_ref()
            .map(|sim_model| sim_model.pins.clone()),
        Some(BTreeMap::from([
            ("1".to_string(), "2".to_string()),
            ("2".to_string(), "1".to_string()),
        ]))
    );

    let _ = fs::remove_file(path);
}

#[test]
fn load_tree_migrates_legacy_spice_lib_fields_to_raw_sim_model() {
    let src = r#"(kicad_sch
  (version 20260306)
  (generator "eeschema")
  (uuid "40000000-0000-0000-0000-000000000105")
  (paper "A4")
  (lib_symbols
    (symbol "Device:Q_NPN_EBC"
      (symbol "Q_NPN_EBC_1_1"
        (pin input line (at 0 0 180) (length 2.54) (name "B") (number "2"))
        (pin input line (at 5 0 180) (length 2.54) (name "C") (number "3"))
        (pin input line (at 10 0 180) (length 2.54) (name "E") (number "1")))))
  (symbol
    (lib_id "Device:Q_NPN_EBC")
    (property "Reference" "Q?")
    (property "Spice_Primitive" "Q")
    (property "Spice_Model" "BC\"547")
    (property "Spice_Lib_File" "models.lib")
    (at 1 2 0))
)"#;
    let path = temp_schematic("loader_migrates_legacy_spice_lib_fields", src);
    let loaded = load_schematic_tree(Path::new(&path)).expect("must load");
    let schematic = loaded
        .schematics
        .iter()
        .find(|schematic| schematic.path == path.canonicalize().unwrap_or(path.clone()))
        .expect("loaded schematic");
    let symbol = schematic
        .screen
        .items
        .iter()
        .find_map(|item| match item {
            SchItem::Symbol(symbol) => Some(symbol),
            _ => None,
        })
        .expect("symbol");

    assert!(schematic.screen.content_modified);
    assert!(
        !symbol
            .properties
            .iter()
            .any(|property| property.key == "Spice_Primitive")
    );
    assert!(
        !symbol
            .properties
            .iter()
            .any(|property| property.key == "Spice_Model")
    );
    assert!(
        !symbol
            .properties
            .iter()
            .any(|property| property.key == "Spice_Lib_File")
    );
    assert_eq!(
        symbol
            .properties
            .iter()
            .find(|property| property.key == "Sim.Device")
            .map(|property| property.value.as_str()),
        Some("SPICE")
    );
    assert_eq!(
        symbol
            .properties
            .iter()
            .find(|property| property.key == "Sim.Params")
            .map(|property| property.value.as_str()),
        Some("type=\"Q\" model=\"BC\\\"547\" lib=\"models.lib\"")
    );
    assert_eq!(
        symbol
            .properties
            .iter()
            .find(|property| property.key == "Sim.Pins")
            .map(|property| property.value.as_str()),
        Some("1=1 2=2 3=3")
    );
    assert_eq!(
        symbol
            .sim_model
            .as_ref()
            .and_then(|sim_model| sim_model.device.as_deref()),
        Some("SPICE")
    );
    assert_eq!(
        symbol
            .sim_model
            .as_ref()
            .and_then(|sim_model| sim_model.model_type.as_deref()),
        Some("Q")
    );
    assert_eq!(
        symbol
            .sim_model
            .as_ref()
            .and_then(|sim_model| sim_model.params.as_deref()),
        Some("type=\"Q\" model=\"BC\\\"547\" lib=\"models.lib\"")
    );
    assert_eq!(
        symbol
            .sim_model
            .as_ref()
            .and_then(|sim_model| sim_model.library.as_deref()),
        Some("models.lib")
    );
    assert_eq!(
        symbol
            .sim_model
            .as_ref()
            .and_then(|sim_model| sim_model.name.as_deref()),
        Some("BC\"547")
    );
    assert_eq!(
        symbol
            .sim_model
            .as_ref()
            .map(|sim_model| sim_model.param_values.clone()),
        Some(BTreeMap::from([
            ("lib".to_string(), "models.lib".to_string()),
            ("model".to_string(), "BC\"547".to_string()),
            ("type".to_string(), "Q".to_string()),
        ]))
    );
    assert_eq!(
        symbol
            .sim_model
            .as_ref()
            .map(|sim_model| sim_model.pins.clone()),
        Some(BTreeMap::from([
            ("1".to_string(), "1".to_string()),
            ("2".to_string(), "2".to_string()),
            ("3".to_string(), "3".to_string()),
        ]))
    );

    let _ = fs::remove_file(path);
}

#[test]
fn load_tree_migrates_inferred_legacy_spice_fields_from_value() {
    let src = r#"(kicad_sch
  (version 20260306)
  (generator "eeschema")
  (uuid "40000000-0000-0000-0000-000000000006")
  (paper "A4")
  (symbol
    (lib_id "Device:R")
    (property "Reference" "R?")
    (property "Value" "1k")
    (property "Spice_Primitive" "R")
    (property "Spice_Node_Sequence" "2 1")
    (at 1 2 0))
)"#;
    let path = temp_schematic("loader_migrates_inferred_legacy_spice_fields", src);
    let loaded = load_schematic_tree(Path::new(&path)).expect("must load");
    let schematic = loaded
        .schematics
        .iter()
        .find(|schematic| schematic.path == path.canonicalize().unwrap_or(path.clone()))
        .expect("loaded schematic");
    let symbol = schematic
        .screen
        .items
        .iter()
        .find_map(|item| match item {
            SchItem::Symbol(symbol) => Some(symbol),
            _ => None,
        })
        .expect("symbol");

    assert!(schematic.screen.content_modified);
    assert!(
        !symbol
            .properties
            .iter()
            .any(|property| property.key == "Spice_Primitive")
    );
    assert!(
        !symbol
            .properties
            .iter()
            .any(|property| property.key == "Spice_Node_Sequence")
    );
    assert!(
        !symbol
            .properties
            .iter()
            .any(|property| property.key == "Sim.Device")
    );
    assert!(
        !symbol
            .properties
            .iter()
            .any(|property| property.key == "Sim.Params")
    );
    assert_eq!(
        symbol
            .properties
            .iter()
            .find(|property| property.kind == PropertyKind::SymbolValue)
            .map(|property| property.value.as_str()),
        Some("1k")
    );
    assert_eq!(
        symbol
            .properties
            .iter()
            .find(|property| property.key == "Sim.Pins")
            .map(|property| property.value.as_str()),
        Some("2=1 1=2")
    );
    assert_eq!(
        symbol
            .sim_model
            .as_ref()
            .and_then(|sim_model| sim_model.device.as_deref()),
        None
    );
    assert_eq!(
        symbol
            .sim_model
            .as_ref()
            .and_then(|sim_model| sim_model.params.as_deref()),
        None
    );
    assert_eq!(
        symbol
            .sim_model
            .as_ref()
            .map(|sim_model| sim_model.pins.clone()),
        Some(BTreeMap::from([
            ("1".to_string(), "2".to_string()),
            ("2".to_string(), "1".to_string()),
        ]))
    );

    let _ = fs::remove_file(path);
}

#[test]
fn load_tree_migrates_punctuated_legacy_spice_pin_maps() {
    let src = r#"(kicad_sch
  (version 20260306)
  (generator "eeschema")
  (uuid "40000000-0000-0000-0000-000000000409")
  (paper "A4")
  (symbol
    (lib_id "Device:R")
    (property "Reference" "R?")
    (property "Spice_Primitive" "R")
    (property "Spice_Model" "1k")
    (property "Spice_Node_Sequence" "{2:1}")
    (at 1 2 0))
)"#;
    let path = temp_schematic("loader_migrates_punctuated_legacy_spice_pin_maps", src);
    let loaded = load_schematic_tree(Path::new(&path)).expect("must load");
    let schematic = loaded
        .schematics
        .iter()
        .find(|schematic| schematic.path == path.canonicalize().unwrap_or(path.clone()))
        .expect("loaded schematic");
    let symbol = schematic
        .screen
        .items
        .iter()
        .find_map(|item| match item {
            SchItem::Symbol(symbol) => Some(symbol),
            _ => None,
        })
        .expect("symbol");

    assert!(schematic.screen.content_modified);
    assert_eq!(
        symbol
            .properties
            .iter()
            .find(|property| property.key == "Sim.Pins")
            .map(|property| property.value.as_str()),
        Some("2=1 1=2")
    );
    assert_eq!(
        symbol
            .sim_model
            .as_ref()
            .map(|sim_model| sim_model.pins.clone()),
        Some(BTreeMap::from([
            ("1".to_string(), "2".to_string()),
            ("2".to_string(), "1".to_string()),
        ]))
    );

    let _ = fs::remove_file(path);
}

// upstream: SIM_LIBRARY::Create branches on the .ibs extension;
//   SIM_LIBRARY_IBIS::ReadFile creates one KIBIS_DEVICE model per
//   [Component], so a Sim.Name matching a component name resolves and
//   produces no simulation-model messages (probe230f, native kicad-cli)
#[test]
fn erc_simulation_model_ibis_library_valid_component_silent() {
    let _env_lock = env_lock();
    let probe = IncludeProbe::build_with_extra_files(
        "erc_sim_ibis_valid_component",
        "Virtual",
        "ibis230.ibs",
        &fs::read_to_string(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/tests/upstream/kicad/qa/data/eeschema/ibis_v1_1.ibs"
        ))
        .expect("read upstream ibis fixture"),
        &[],
    );
    assert!(probe.messages.is_empty(), "unexpected messages: {:?}", probe.messages);
}

// upstream: SIM_LIBRARY::FindModel matches library model names
//   (component names for IBIS) case-insensitively; a missing component
//   reports the could-not-find-base error with the resolved library
//   path (probe230g, native kicad-cli)
#[test]
fn erc_simulation_model_ibis_library_missing_component_reports_base_model() {
    let _env_lock = env_lock();
    let lib_symbol = r#"(symbol "Device:R"
      (symbol "R_1_1"
        (pin passive line (at 0 3.81 270) (length 1.27)
          (name "~" (effects (font (size 1.27 1.27)))) (number "1" (effects (font (size 1.27 1.27)))))
        (pin passive line (at 0 -3.81 90) (length 1.27)
          (name "~" (effects (font (size 1.27 1.27)))) (number "2" (effects (font (size 1.27 1.27)))))))"#;
    let src = r#"(kicad_sch
  (version 20260306)
  (generator "eeschema")
  (uuid "40000000-0000-0000-0000-0000000000e1")
  (paper "A4")
  (lib_symbols
    {LIB})
  (symbol (lib_id "Device:R") (at 100 50 0) (unit 1)
    (uuid "40000000-0000-0000-0000-0000000000e2")
    (property "Reference" "R1" (at 100 45 0) (effects (font (size 1.27 1.27))))
    (property "Value" "R" (at 100 55 0) (effects (font (size 1.27 1.27))))
    (property "Sim.Device" "SPICE" (at 100 50 0) (effects (font (size 1.27 1.27)) hide))
    (property "Sim.Library" "ibis230.ibs" (at 100 50 0) (effects (font (size 1.27 1.27)) hide))
    (property "Sim.Name" "NoSuchComp" (at 100 50 0) (effects (font (size 1.27 1.27)) hide))
    (pin "1" (uuid "40000000-0000-0000-0000-0000000000e3"))
    (pin "2" (uuid "40000000-0000-0000-0000-0000000000e4")))
)"#
    .replace("{LIB}", lib_symbol);
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .expect("clock")
        .as_nanos();
    let root = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("erc_sim_ibis_missing_{nanos}"));
    fs::create_dir_all(&root).expect("create probe root");
    let path = root.join("probe.kicad_sch");
    fs::write(&path, &src).expect("write schematic");
    fs::write(
        root.join("probe.kicad_pro"),
        r#"{"meta": {"filename": "x.kicad_pro", "version": 1}, "erc": {"rule_severities": {"simulation_model_issue": "error"}}, "sheets": [["40000000-0000-0000-0000-0000000000e1", "root"]]}"#,
    )
    .expect("write companion project");
    fs::copy(
        concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/tests/upstream/kicad/qa/data/eeschema/ibis_v1_1.ibs"
        ),
        root.join("ibis230.ibs"),
    )
    .expect("copy ibis fixture");
    let loaded = load_schematic_tree(Path::new(&path)).expect("must load");
    let project = SchematicProject::from_load_result(loaded);
    let messages: Vec<String> = erc::run(&project)
        .iter()
        .filter(|diagnostic| diagnostic.code == "erc-simulation-model-issue")
        .map(|diagnostic| diagnostic.message.clone())
        .collect();

    assert_eq!(messages.len(), 1);
    assert!(
        messages[0].starts_with(
            "Error loading simulation model: could not find base model 'NoSuchComp' in library '"
        ),
        "unexpected message: {}",
        messages[0]
    );
    assert!(messages[0].ends_with("/ibis230.ibs'"));
}
