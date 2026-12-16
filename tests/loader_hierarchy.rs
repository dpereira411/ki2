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
use ki2::loader::{DrawingSheetSource, load_schematic_tree, load_schematic_trees};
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

// upstream: SCH_IO_KICAD_SEXPR_PARSER::ParseLib version gating — files
//   older than 20250318 convert "~" field/pin-name values to empty;
//   the flattened-loader subset re-parse must carry the source
//   version (issue19646 PWR_FLAG mismatch regression)
#[test]
fn flattened_library_load_keeps_source_version_tilde_conversion() {
    let dir = env::temp_dir().join(format!(
        "ki2_lib_tilde_version_{}",
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("clock")
            .as_nanos()
    ));
    fs::create_dir_all(&dir).expect("mkdir");
    let lib_path = dir.join("mylib.kicad_sym");
    fs::write(
        &lib_path,
        r##"(kicad_symbol_lib
  (version 20231120)
  (generator "kicad_symbol_editor")
  (symbol "PWR_FLAG"
    (power)
    (property "Reference" "#FLG" (id 0) (at 0 0 0) (effects (font (size 1 1))))
    (property "Value" "PWR_FLAG" (id 1) (at 0 0 0) (effects (font (size 1 1))))
    (property "Datasheet" "~" (id 2) (at 0 0 0) (effects (font (size 1 1))))
    (symbol "PWR_FLAG_0_1"
      (pin power_out line (at 0 0 0) (length 0) (name "~" (effects (font (size 1 1)))) (number "1" (effects (font (size 1 1)))))))
)"##,
    )
    .expect("write lib");
    let loaded = ki2::parser::load_flattened_symbol_library_symbol(&lib_path, "TEST", "PWR_FLAG")
        .expect("load flattened")
        .expect("symbol present");
    let datasheet = loaded
        .properties
        .iter()
        .find(|property| property.kind == PropertyKind::SymbolDatasheet)
        .expect("datasheet field");
    assert_eq!(datasheet.value, "");
    let pin = loaded
        .units
        .iter()
        .flat_map(|unit| &unit.draw_items)
        .find(|item| item.kind == "pin")
        .expect("pin");
    assert_eq!(pin.name.as_deref(), Some(""));
    let _ = fs::remove_dir_all(&dir);
}

// upstream: library symbol lookup is by item name within the library
//   buffer; stored names may carry a nickname prefix (rescue
//   libraries: "v_i_sources-rescue:R-Device" for item "R-Device")
#[test]
fn flattened_library_load_matches_rescue_prefixed_symbol_names() {
    let dir = env::temp_dir().join(format!(
        "ki2_lib_rescue_prefix_{}",
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("clock")
            .as_nanos()
    ));
    fs::create_dir_all(&dir).expect("mkdir");
    let lib_path = dir.join("rescue.kicad_sym");
    fs::write(
        &lib_path,
        r##"(kicad_symbol_lib
  (version 20231120)
  (generator "kicad_symbol_editor")
  (symbol "mylib-rescue:R-Device"
    (property "Reference" "R" (id 0) (at 0 0 0) (effects (font (size 1 1))))
    (property "Value" "R-Device" (id 1) (at 0 0 0) (effects (font (size 1 1))))
    (symbol "R-Device_1_1"
      (pin passive line (at 0 0 180) (length 2.54) (name "1" (effects (font (size 1 1)))) (number "1" (effects (font (size 1 1)))))))
)"##,
    )
    .expect("write lib");
    let loaded = ki2::parser::load_flattened_symbol_library_symbol(&lib_path, "mylib", "R-Device")
        .expect("load flattened")
        .expect("rescue-prefixed symbol present");
    assert_eq!(loaded.lib_id, "mylib:R-Device");
    assert_eq!(loaded.name, "R-Device");
    let _ = fs::remove_dir_all(&dir);
}

// upstream: CLI::EXIT_CODES (include/cli/exit_codes.h) — ERR_ARGS=1,
//   ERR_UNKNOWN=2, ERR_INVALID_INPUT_FILE=3,
//   ERR_INVALID_OUTPUT_CONFLICT=4, ERR_RC_VIOLATIONS=5 — as returned by
//   SCH_EXPORT_NETLIST_COMMAND/SCH_ERC_COMMAND doPerform and the
//   EESCHEMA_JOBS_HANDLER job functions. Verified against kicad-cli
//   10.0.0 exit codes and stderr messages.
#[test]
fn cli_exit_codes_match_kicad_cli() {
    let dir = env::temp_dir().join(format!(
        "ki2_exit_codes_{}",
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("clock")
            .as_nanos()
    ));
    fs::create_dir_all(&dir).expect("mkdir");
    let bad_path = dir.join("bad.kicad_sch");
    fs::write(&bad_path, "(kicad_sch (bogus_token 1 2))").expect("write bad schematic");
    let run = |args: &[&str]| {
        let output = ki2_command().args(args).output().expect("run ki2");
        (
            output.status.code().expect("exit code"),
            String::from_utf8_lossy(&output.stderr).into_owned(),
        )
    };

    let (code, stderr) = run(&[
        "netlist",
        "--format",
        "xml",
        "--output",
        dir.join("out.xml").to_str().expect("path"),
        dir.join("missing.kicad_sch").to_str().expect("path"),
    ]);
    assert_eq!(code, 3, "{stderr}");
    assert!(
        stderr.contains("Schematic file does not exist or is not accessible"),
        "{stderr}"
    );

    let (code, stderr) = run(&[
        "netlist",
        "--format",
        "xml",
        "--output",
        dir.join("out.xml").to_str().expect("path"),
        bad_path.to_str().expect("path"),
    ]);
    assert_eq!(code, 3, "{stderr}");
    assert!(stderr.contains("Failed to load schematic"), "{stderr}");

    let (code, stderr) = run(&[
        "netlist",
        "--format",
        "bogus",
        "--output",
        dir.join("out.xml").to_str().expect("path"),
        bad_path.to_str().expect("path"),
    ]);
    assert_eq!(code, 1, "{stderr}");
    assert!(stderr.contains("Invalid format"), "{stderr}");

    let (code, _) = run(&["netlist"]);
    assert_eq!(code, 1);

    // ERC with violations: 0 normally, ERR_RC_VIOLATIONS (5) with the flag.
    let fixture = support::upstream_fixture("netlists/noconnects/noconnects.kicad_sch");
    let (code, _) = run(&[
        "erc",
        "--output",
        dir.join("erc.rpt").to_str().expect("path"),
        fixture.to_str().expect("path"),
    ]);
    assert_eq!(code, 0);
    let (code, _) = run(&[
        "erc",
        "--exit-code-violations",
        "--output",
        dir.join("erc.rpt").to_str().expect("path"),
        fixture.to_str().expect("path"),
    ]);
    assert_eq!(code, 5);

    let _ = fs::remove_dir_all(dir);
}

#[test]
fn worksheet_parser_rejects_unknown_items_and_tbtext_children() {
    // upstream: DRAWING_SHEET_PARSER::Parse() default: Unexpected();
    //   parseText() default: Unexpected().
    let dir = env::temp_dir().join(format!(
        "ki2_worksheet_strict_{}",
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("clock")
            .as_nanos()
    ));
    fs::create_dir_all(&dir).expect("mkdir");
    let path = dir.join("bad.kicad_wks");

    let unknown_item = ki2::worksheet::parse_reduced_worksheet_text_items(
        &path,
        "(kicad_wks (version 20210606) (generator pl_editor) (bogus (pos 1 1)))",
        Some(1),
        None,
    );
    assert!(unknown_item.is_err(), "{unknown_item:?}");

    let unknown_child = ki2::worksheet::parse_reduced_worksheet_text_items(
        &path,
        "(kicad_wks (version 20210606) (generator pl_editor) (tbtext \"X\" (pos 1 1) (boguschild 3)))",
        Some(1),
        None,
    );
    assert!(unknown_child.is_err(), "{unknown_child:?}");

    let _ = fs::remove_dir(dir);
}

#[test]
fn worksheet_parser_validates_graphic_item_bodies() {
    // upstream: DRAWING_SHEET_PARSER::parseGraphic()/parsePolygon()/
    //   parseBitmap() token sets, Unexpected() defaults, and
    //   parseInt( 1, 100 ) repeat range.
    let dir = env::temp_dir().join(format!(
        "ki2_worksheet_graphics_{}",
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("clock")
            .as_nanos()
    ));
    fs::create_dir_all(&dir).expect("mkdir");
    let path = dir.join("graphics.kicad_wks");
    let parse =
        |raw: &str| ki2::worksheet::parse_reduced_worksheet_text_items(&path, raw, Some(1), None);

    let valid = parse(
        "(kicad_wks (version 20210606) (generator pl_editor) \
         (rect (name \"\") (start 110 34) (end 2 2) (comment \"frame\")) \
         (line (start 50 2 ltcorner) (end 50 0 ltcorner) (repeat 30) (incrx 50)) \
         (polygon (pos 1 2) (pts (xy 0 0) (xy 5 0) (xy 5 5)) (linewidth 0.2) (rotate 90)) \
         (bitmap (pos 3 4) (scale 1.5) (data QUJD REVG)))",
    );
    assert!(valid.is_ok(), "{valid:?}");

    // upstream: parseGraphic legacy bare-`end` tolerance — a bare `end`
    //   token (no `(`) still parses its coordinate and consumes the
    //   graphic's closing paren; other bare tokens stay errors.
    let bare_end = parse(
        "(kicad_wks (version 20210606) (generator pl_editor) \
         (line (name \"\") (start 50 2) end 50 0) \
         (tbtext \"X\" (pos 1 1)))",
    );
    assert!(bare_end.is_ok(), "{bare_end:?}");
    assert_eq!(bare_end.expect("bare end parses").len(), 1);

    for raw in [
        "(kicad_wks (version 20210606) (rect (bogus 1)))",
        "(kicad_wks (version 20210606) (line (start 0 0) (end 1 1) (repeat 101)))",
        "(kicad_wks (version 20210606) (line (start 0 0) (end 1 1) (repeat 0)))",
        "(kicad_wks (version 20210606) (polygon (pts (zz 0 0))))",
        "(kicad_wks (version 20210606) (bitmap (bogus 1)))",
        "(kicad_wks (version 20210606) (bitmap (data (nested))))",
        "(kicad_wks (version 20210606) (line (start 0 0) end 1 1 (name \"x\")))",
        "(kicad_wks (version 20210606) (line (start 0 0) start 1 1))",
    ] {
        assert!(parse(raw).is_err(), "expected rejection: {raw}");
    }

    let _ = fs::remove_dir(dir);
}

#[test]
fn current_drawing_sheet_text_items_parse_filesystem_tbtext() {
    let dir = std::env::temp_dir().join(format!(
        "ki2_filesystem_drawing_sheet_text_items_{}",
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
  (tbtext "%T" (pos 10 20))
  (tbtext "${REVISION}" (pos 30 40 rbcorner))
  (rect (start 0 0) (end 1 1)))"#,
    )
    .expect("write worksheet");

    let loaded = load_schematic_tree(&root_path).expect("load tree");
    let items = loaded
        .current_drawing_sheet_text_items()
        .expect("worksheet items");
    assert_eq!(items.len(), 2);
    assert_eq!(items[0].text, "${TITLE}");
    assert_eq!(items[0].at, [277.0, 180.0]);
    assert_eq!(items[1].text, "${REVISION}");
    assert_eq!(items[1].at, [257.0, 160.0]);

    let _ = fs::remove_file(root_path);
    let _ = fs::remove_file(project_path);
    let _ = fs::remove_file(worksheet_path);
    let _ = fs::remove_dir(dir);
}

#[test]
fn current_drawing_sheet_text_items_expand_repeated_tbtext() {
    let dir = std::env::temp_dir().join(format!(
        "ki2_repeated_drawing_sheet_text_items_{}",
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
  (tbtext "1" (pos 10 20) (repeat 3) (incrx 5) (incry 2)))"#,
    )
    .expect("write worksheet");

    let loaded = load_schematic_tree(&root_path).expect("load tree");
    let items = loaded
        .current_drawing_sheet_text_items()
        .expect("worksheet items");
    assert_eq!(
        items,
        vec![
            ki2::worksheet::WorksheetTextItem {
                text: "1".to_string(),
                at: [277.0, 180.0]
            },
            ki2::worksheet::WorksheetTextItem {
                text: "2".to_string(),
                at: [272.0, 178.0]
            },
            ki2::worksheet::WorksheetTextItem {
                text: "3".to_string(),
                at: [267.0, 176.0]
            },
        ]
    );

    let _ = fs::remove_file(root_path);
    let _ = fs::remove_file(project_path);
    let _ = fs::remove_file(worksheet_path);
    let _ = fs::remove_dir(dir);
}

#[test]
fn current_drawing_sheet_text_items_honor_incrlabel_for_letters() {
    let dir = std::env::temp_dir().join(format!(
        "ki2_letter_drawing_sheet_incrlabel_{}",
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
  (tbtext "A" (pos 1 2) (repeat 3) (incry 10) (incrlabel 2)))"#,
    )
    .expect("write worksheet");

    let loaded = load_schematic_tree(&root_path).expect("load tree");
    let items = loaded
        .current_drawing_sheet_text_items()
        .expect("worksheet items");
    assert_eq!(
        items
            .iter()
            .map(|item| item.text.as_str())
            .collect::<Vec<_>>(),
        vec!["A", "C", "E"]
    );

    let _ = fs::remove_file(root_path);
    let _ = fs::remove_file(project_path);
    let _ = fs::remove_file(worksheet_path);
    let _ = fs::remove_dir(dir);
}

#[test]
fn current_drawing_sheet_text_items_honor_page_options() {
    let dir = std::env::temp_dir().join(format!(
        "ki2_drawing_sheet_page_options_{}",
        std::process::id()
    ));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).expect("create dir");
    let root_path = dir.join("root.kicad_sch");
    let child_path = dir.join("child.kicad_sch");
    let project_path = dir.join("root.kicad_pro");
    let worksheet_path = dir.join("custom.kicad_wks");

    fs::write(
        &root_path,
        r#"(kicad_sch
  (version 20260306)
  (generator "ki2")
  (uuid "71000000-0000-0000-0000-000000000001")
  (sheet
    (at 0 0)
    (size 10 10)
    (uuid "71000000-0000-0000-0000-000000000002")
    (property "Sheetname" "Child")
    (property "Sheetfile" "child.kicad_sch"))
  (sheet_instances
    (path "" (page "1"))
    (path "/71000000-0000-0000-0000-000000000002" (page "2"))))"#,
    )
    .expect("write root schematic");
    fs::write(
        &child_path,
        r#"(kicad_sch
  (version 20260306)
  (generator "ki2")
  (uuid "71000000-0000-0000-0000-000000000003"))"#,
    )
    .expect("write child schematic");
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
  (tbtext "all" (pos 0 0))
  (tbtext "first" (pos 1 0) (option page1only))
  (tbtext "later" (pos 2 0) (option notonpage1)))"#,
    )
    .expect("write worksheet");

    let mut loaded = load_schematic_tree(&root_path).expect("load tree");
    assert_eq!(
        loaded
            .current_drawing_sheet_text_items()
            .expect("root worksheet items")
            .iter()
            .map(|item| item.text.as_str())
            .collect::<Vec<_>>(),
        vec!["all", "first"]
    );

    let child_instance_path = loaded
        .sheet_paths
        .iter()
        .find(|sheet_path| !sheet_path.instance_path.is_empty())
        .map(|sheet_path| sheet_path.instance_path.clone())
        .expect("child instance path");
    assert!(loaded.set_current_sheet_path(&child_instance_path));
    assert_eq!(
        loaded
            .current_drawing_sheet_text_items()
            .expect("child worksheet items")
            .iter()
            .map(|item| item.text.as_str())
            .collect::<Vec<_>>(),
        vec!["all", "later"]
    );

    let _ = fs::remove_file(root_path);
    let _ = fs::remove_file(child_path);
    let _ = fs::remove_file(project_path);
    let _ = fs::remove_file(worksheet_path);
    let _ = fs::remove_dir(dir);
}

#[test]
fn current_drawing_sheet_text_items_resolve_corner_anchors_and_margins() {
    let dir = std::env::temp_dir().join(format!(
        "ki2_drawing_sheet_corner_anchors_{}",
        std::process::id()
    ));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).expect("create dir");
    let root_path = dir.join("demo.kicad_sch");
    let project_path = dir.join("demo.kicad_pro");
    let worksheet_path = dir.join("custom.kicad_wks");

    fs::write(
        &root_path,
        r#"(kicad_sch (version 20231120) (generator "ki2") (paper "A4"))"#,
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
  (setup (left_margin 10) (right_margin 20) (top_margin 30) (bottom_margin 40))
  (tbtext "LT" (pos 1 2 ltcorner))
  (tbtext "LB" (pos 3 4 lbcorner))
  (tbtext "RB" (pos 5 6 rbcorner))
  (tbtext "RT" (pos 7 8 rtcorner)))"#,
    )
    .expect("write worksheet");

    let loaded = load_schematic_tree(&root_path).expect("load tree");
    let items = loaded
        .current_drawing_sheet_text_items()
        .expect("worksheet items");
    assert_eq!(
        items,
        vec![
            ki2::worksheet::WorksheetTextItem {
                text: "LT".to_string(),
                at: [11.0, 32.0]
            },
            ki2::worksheet::WorksheetTextItem {
                text: "LB".to_string(),
                at: [13.0, 166.0]
            },
            ki2::worksheet::WorksheetTextItem {
                text: "RB".to_string(),
                at: [272.0, 164.0]
            },
            ki2::worksheet::WorksheetTextItem {
                text: "RT".to_string(),
                at: [270.0, 38.0]
            },
        ]
    );

    let _ = fs::remove_file(root_path);
    let _ = fs::remove_file(project_path);
    let _ = fs::remove_file(worksheet_path);
    let _ = fs::remove_dir(dir);
}

#[test]
fn current_drawing_sheet_text_items_clip_repeated_items_to_page() {
    let dir = std::env::temp_dir().join(format!(
        "ki2_drawing_sheet_repeat_clipping_{}",
        std::process::id()
    ));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).expect("create dir");
    let root_path = dir.join("demo.kicad_sch");
    let project_path = dir.join("demo.kicad_pro");
    let worksheet_path = dir.join("custom.kicad_wks");

    fs::write(
        &root_path,
        r#"(kicad_sch (version 20231120) (generator "ki2") (paper "A4"))"#,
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
  (setup (left_margin 10) (right_margin 10) (top_margin 10) (bottom_margin 10))
  (tbtext "1" (pos 25 1 ltcorner) (repeat 100) (incrx 50)))"#,
    )
    .expect("write worksheet");

    let loaded = load_schematic_tree(&root_path).expect("load tree");
    let items = loaded
        .current_drawing_sheet_text_items()
        .expect("worksheet items");
    assert_eq!(
        items
            .iter()
            .map(|item| item.text.as_str())
            .collect::<Vec<_>>(),
        vec!["1", "2", "3", "4", "5", "6"]
    );
    assert_eq!(
        items.iter().map(|item| item.at[0]).collect::<Vec<_>>(),
        vec![35.0, 85.0, 135.0, 185.0, 235.0, 285.0]
    );

    let _ = fs::remove_file(root_path);
    let _ = fs::remove_file(project_path);
    let _ = fs::remove_file(worksheet_path);
    let _ = fs::remove_dir(dir);
}

#[test]
fn current_drawing_sheet_text_items_decode_backslash_sequences() {
    let dir = std::env::temp_dir().join(format!(
        "ki2_drawing_sheet_backslash_sequences_{}",
        std::process::id()
    ));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).expect("create dir");
    let root_path = dir.join("demo.kicad_sch");
    let project_path = dir.join("demo.kicad_pro");
    let worksheet_path = dir.join("custom.kicad_wks");

    fs::write(
        &root_path,
        r#"(kicad_sch (version 20231120) (generator "ki2") (paper "A4"))"#,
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
  (tbtext "Line\\nA" (pos 1 2) (repeat 2) (incrlabel 9))
  (tbtext "A\\\\B" (pos 3 4)))"#,
    )
    .expect("write worksheet");

    let loaded = load_schematic_tree(&root_path).expect("load tree");
    let items = loaded
        .current_drawing_sheet_text_items()
        .expect("worksheet items");
    assert_eq!(items[0].text, "Line\nA");
    assert_eq!(items[1].text, "Line\nA");
    assert_eq!(items[2].text, "A\\B");

    let _ = fs::remove_file(root_path);
    let _ = fs::remove_file(project_path);
    let _ = fs::remove_file(worksheet_path);
    let _ = fs::remove_dir(dir);
}

#[test]
fn current_drawing_sheet_text_items_parse_embedded_tbtext() {
    let dir = std::env::temp_dir().join(format!(
        "ki2_embedded_drawing_sheet_text_items_{}",
        std::process::id()
    ));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).expect("create dir");
    let root_path = dir.join("demo.kicad_sch");
    let project_path = dir.join("demo.kicad_pro");

    fs::write(
        &root_path,
        r#"(kicad_sch
  (version 20250114)
  (generator "ki2")
  (uuid "60000000-0000-0000-0000-000000000100")
  (paper "A4")
  (embedded_files
    (file
      (name "custom.kicad_wks")
      (checksum deadbeef)
      (type worksheet)
      (data |(kicad_wks (version 20210606) (generator pl_editor) (tbtext "${COMMENT1}" (pos 5 6)))|))))"#,
    )
    .expect("write schematic");
    fs::write(
        &project_path,
        "{\n  \"schematic\": {\n    \"page_layout_descr_file\": \"custom.kicad_wks\"\n  }\n}\n",
    )
    .expect("write project");

    let loaded = load_schematic_tree(&root_path).expect("load tree");
    let items = loaded
        .current_drawing_sheet_text_items()
        .expect("worksheet items");
    assert_eq!(items.len(), 1);
    assert_eq!(items[0].text, "${COMMENT1}");
    assert_eq!(items[0].at, [282.0, 194.0]);

    let _ = fs::remove_file(root_path);
    let _ = fs::remove_file(project_path);
    let _ = fs::remove_dir(dir);
}

#[test]
fn current_drawing_sheet_shown_text_items_resolve_sheet_and_project_vars() {
    let dir = std::env::temp_dir().join(format!(
        "ki2_drawing_sheet_shown_text_items_{}",
        std::process::id()
    ));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).expect("create dir");
    let root_path = dir.join("demo.kicad_sch");
    let project_path = dir.join("demo.kicad_pro");
    let worksheet_path = dir.join("custom.kicad_wks");

    fs::write(
        &root_path,
        r#"(kicad_sch
  (version 20231120)
  (generator "ki2")
  (uuid "60000000-0000-0000-0000-000000000101")
  (paper "A4")
  (title_block (title "Demo Title"))
  (sheet_instances (path "" (page "7"))))"#,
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
  (tbtext "${TITLE}" (pos 1 2))
  (tbtext "Sheet ${#}/${##}" (pos 3 4))
  (tbtext "${PAPER}" (pos 5 6))
  (tbtext "${PROJECTNAME}" (pos 7 8)))"#,
    )
    .expect("write worksheet");

    let loaded = load_schematic_tree(&root_path).expect("load tree");
    let items = loaded
        .current_drawing_sheet_shown_text_items()
        .expect("shown worksheet items");
    assert_eq!(
        items
            .iter()
            .map(|item| item.text.as_str())
            .collect::<Vec<_>>(),
        vec!["Demo Title", "Sheet 7/1", "A4", "demo"]
    );

    let _ = fs::remove_file(root_path);
    let _ = fs::remove_file(project_path);
    let _ = fs::remove_file(worksheet_path);
    let _ = fs::remove_dir(dir);
}

#[test]
fn current_drawing_sheet_shown_text_items_use_reduced_default_worksheet() {
    let path = temp_schematic(
        "default_drawing_sheet_shown_text",
        r#"(kicad_sch
  (version 20231120)
  (generator "ki2")
  (uuid "60000000-0000-0000-0000-000000000102")
  (paper "A4")
  (title_block (title "Demo Title") (company "Acme") (comment 1 "First"))
  (sheet_instances (path "" (page "7"))))"#,
    );

    let loaded = load_schematic_tree(&path).expect("load tree");
    let items = loaded
        .current_drawing_sheet_shown_text_items()
        .expect("shown worksheet items");
    let texts = items
        .iter()
        .map(|item| item.text.as_str())
        .collect::<Vec<_>>();
    assert!(texts.contains(&"Title: Demo Title"));
    assert!(texts.contains(&"Size: A4"));
    assert!(texts.contains(&"Id: 7/1"));
    assert!(texts.contains(&"Acme"));
    assert!(texts.contains(&"First"));
    assert!(texts.contains(&"A"));
    assert!(texts.contains(&"1"));

    let _ = fs::remove_file(path);
}

#[test]
fn validates_hierarchical_tree_fixture() {
    let loaded = load_schematic_tree(&fixture("hierarchical.kicad_sch")).expect("tree must load");
    assert_eq!(loaded.schematics.len(), 2);
    assert_eq!(loaded.links.len(), 1);
    assert_eq!(
        loaded.links[0].sheet_uuid.as_deref(),
        Some("73000000-0000-0000-0000-000000000002")
    );
    assert_eq!(loaded.links[0].sheet_name.as_deref(), Some("PowerSection"));

    let root = &loaded.schematics[0];
    assert_eq!(
        root.root_sheet.uuid.as_deref(),
        Some("73000000-0000-0000-0000-000000000001")
    );
    assert_eq!(
        root.screen.uuid.as_deref(),
        Some("73000000-0000-0000-0000-000000000001")
    );
    // parseSchSheetInstances(): from 20221110 the empty root path sets the root page number
    // instead of adding a sheet instance.
    assert!(root.screen.sheet_instances.is_empty());
    assert_eq!(root.screen.root_sheet_page.as_deref(), Some("1"));
    assert_eq!(root.screen.symbol_instances.len(), 2);
    assert!(
        root.screen
            .items
            .iter()
            .any(|item| matches!(item, SchItem::Wire(line) if line.kind == LineKind::Wire))
    );
    assert!(root.screen.items.iter().any(
        |item| matches!(item, SchItem::Label(label) if label.kind == LabelKind::Hierarchical)
    ));

    let project = SchematicProject::from_load_result(loaded);
    let root = project.root().expect("root schematic");
    assert_eq!(
        root.root_sheet.uuid.as_deref(),
        Some("73000000-0000-0000-0000-000000000001")
    );
    assert_eq!(project.sheet_paths.len(), 2);
    assert_eq!(
        project
            .root_sheet_path()
            .expect("project root sheet path")
            .instance_path,
        ""
    );
    assert_eq!(
        project
            .current_sheet_path()
            .expect("project current sheet path")
            .instance_path,
        ""
    );
    assert_eq!(
        project
            .current_schematic()
            .expect("project current schematic")
            .path,
        project.root_path
    );
    assert_eq!(
        project
            .sheet_paths_of(&project.root_path)
            .next()
            .expect("root sheet path")
            .instance_path,
        ""
    );
    assert_eq!(project.children_of(&project.root_path).count(), 1);
    let child_link = project
        .children_of(&project.root_path)
        .next()
        .expect("child link");
    assert_eq!(project.parents_of(&child_link.child_path).count(), 1);
    assert_eq!(project.sheet_paths_of(&child_link.child_path).count(), 1);
}

#[test]
fn reuses_previously_loaded_child_schematic() {
    let child_src = r#"(kicad_sch
  (version 20260306)
  (generator "eeschema")
  (uuid "70000000-0000-0000-0000-000000000005")
  (paper "A4")
  (symbol
    (lib_id "Device:R")
    (uuid "70000000-0000-0000-0000-000000000004")
    (property "Reference" "R?" (at 1 2 0))
    (property "Value" "seed" (at 3 4 0))
    (property "Footprint" "seed-footprint" (at 5 6 0))
    (instances
      (project "demo"
        (path "/70000000-0000-0000-0000-000000000001/70000000-0000-0000-0000-000000000002"
          (reference "R1")
          (unit 1)
          (value "10k")
          (footprint "Resistor_SMD:R_0603"))
        (path "/70000000-0000-0000-0000-000000000001/70000000-0000-0000-0000-000000000003"
          (reference "R2")
          (unit 2)
          (value "22k")
          (footprint "Resistor_SMD:R_0402")))))
)"#;
    let root_src = r#"(kicad_sch
  (version 20231120)
  (generator "eeschema")
  (uuid "70000000-0000-0000-0000-000000000001")
  (paper "A4")
  (sheet (at 0 0) (size 10 10) (uuid "70000000-0000-0000-0000-000000000002")
    (property "Sheetname" "A")
    (property "Sheetfile" "child.kicad_sch"))
  (sheet (at 20 0) (size 10 10) (uuid "70000000-0000-0000-0000-000000000003")
    (property "Sheetname" "B")
    (property "Sheetfile" "child.kicad_sch"))
  (sheet_instances
    (path "" (page "9"))
    (path "/70000000-0000-0000-0000-000000000001/70000000-0000-0000-0000-000000000002" (page "1"))
    (path "/70000000-0000-0000-0000-000000000001/70000000-0000-0000-0000-000000000003" (page "2")))
)"#;
    let dir = env::temp_dir().join(format!(
        "ki2_reuse_{}",
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("clock")
            .as_nanos()
    ));
    fs::create_dir_all(&dir).expect("mkdir");
    let root_path = dir.join("root.kicad_sch");
    let child_path = dir.join("child.kicad_sch");
    fs::write(&root_path, root_src).expect("write root");
    fs::write(&child_path, child_src).expect("write child");

    let loaded = load_schematic_tree(&root_path).expect("load reused child");
    assert_eq!(loaded.schematics.len(), 2);
    assert_eq!(loaded.links.len(), 2);
    assert_eq!(
        loaded
            .links
            .iter()
            .filter(|link| link.reused_existing_child)
            .count(),
        1
    );
    assert_eq!(loaded.children_of(&root_path).count(), 2);
    let child = loaded
        .schematics
        .iter()
        .find(|schematic| schematic.path.ends_with("child.kicad_sch"))
        .expect("child schematic");
    assert_eq!(child.screen.page_number, None);
    assert_eq!(child.screen.page_count, None);
    assert_eq!(child.screen.virtual_page_number, None);
    let child_symbol = child
        .screen
        .items
        .iter()
        .find_map(|item| match item {
            SchItem::Symbol(symbol) => Some(symbol),
            _ => None,
        })
        .expect("child symbol before selection");
    assert_eq!(
        child_symbol
            .properties
            .iter()
            .find(|property| property.kind == PropertyKind::SymbolReference)
            .map(|property| property.value.as_str()),
        Some("R1")
    );
    assert_eq!(child_symbol.unit, Some(1));
    // upstream: the shared value/footprint field texts are the parser's
    //   last-instance-wins texts; only reference/unit seeding follows
    //   the first occurrence until a sheet is selected
    assert_eq!(
        child_symbol
            .properties
            .iter()
            .find(|property| property.kind == PropertyKind::SymbolValue)
            .map(|property| property.value.as_str()),
        Some("22k")
    );
    assert_eq!(
        child_symbol
            .properties
            .iter()
            .find(|property| property.kind == PropertyKind::SymbolFootprint)
            .map(|property| property.value.as_str()),
        Some("Resistor_SMD:R_0402")
    );
    assert_eq!(loaded.sheet_paths_of(&child_path).count(), 2);
    assert_eq!(loaded.parents_of(&child_path).count(), 2);
    assert_eq!(
        loaded
            .root_sheet_path()
            .expect("load result root sheet path")
            .page
            .as_deref(),
        Some("9")
    );
    assert_eq!(
        loaded
            .current_sheet_path()
            .expect("load result current sheet path")
            .instance_path,
        ""
    );
    assert_eq!(loaded.current_page_number(), Some("9"));
    assert_eq!(loaded.current_page_count(), Some(3));
    assert_eq!(loaded.current_virtual_page_number(), Some(3));
    assert_eq!(
        loaded
            .current_schematic()
            .expect("load result current schematic")
            .path,
        root_path.canonicalize().unwrap_or(root_path.clone())
    );
    let mut loaded = loaded;
    assert!(loaded.set_current_sheet_path(
        "/70000000-0000-0000-0000-000000000001/70000000-0000-0000-0000-000000000003"
    ));
    assert_eq!(
        loaded
            .current_sheet_path()
            .expect("updated load result current sheet path")
            .instance_path,
        "/70000000-0000-0000-0000-000000000001/70000000-0000-0000-0000-000000000003"
    );
    assert_eq!(loaded.current_page_number(), Some("2"));
    assert_eq!(loaded.current_page_count(), Some(3));
    assert_eq!(loaded.current_virtual_page_number(), Some(2));
    assert_eq!(
        loaded
            .current_schematic()
            .expect("updated load result current schematic")
            .path,
        child_path.canonicalize().unwrap_or(child_path.clone())
    );
    assert_eq!(
        loaded
            .current_schematic()
            .expect("updated current load-result schematic")
            .screen
            .page_number
            .as_deref(),
        Some("2")
    );
    assert_eq!(
        loaded
            .current_schematic()
            .expect("updated current load-result schematic")
            .screen
            .page_count,
        Some(3)
    );
    assert_eq!(
        loaded
            .current_schematic()
            .expect("updated current load-result schematic")
            .screen
            .virtual_page_number,
        Some(2)
    );
    let loaded_symbol = loaded
        .current_schematic()
        .expect("updated current load-result schematic")
        .screen
        .items
        .iter()
        .find_map(|item| match item {
            SchItem::Symbol(symbol) => Some(symbol),
            _ => None,
        })
        .expect("updated child symbol");
    assert_eq!(
        loaded_symbol
            .properties
            .iter()
            .find(|property| property.kind == PropertyKind::SymbolReference)
            .map(|property| property.value.as_str()),
        Some("R2")
    );
    assert_eq!(loaded_symbol.unit, Some(2));
    assert_eq!(
        loaded_symbol
            .properties
            .iter()
            .find(|property| property.kind == PropertyKind::SymbolValue)
            .map(|property| property.value.as_str()),
        Some("22k")
    );
    assert_eq!(
        loaded_symbol
            .properties
            .iter()
            .find(|property| property.kind == PropertyKind::SymbolFootprint)
            .map(|property| property.value.as_str()),
        Some("Resistor_SMD:R_0402")
    );
    assert!(!loaded.set_current_sheet_path("/missing"));
    assert_eq!(
        loaded
            .sheet_path(
                "/70000000-0000-0000-0000-000000000001/70000000-0000-0000-0000-000000000002"
            )
            .expect("sheet path A")
            .page
            .as_deref(),
        Some("1")
    );
    assert_eq!(
        loaded
            .sheet_path(
                "/70000000-0000-0000-0000-000000000001/70000000-0000-0000-0000-000000000003"
            )
            .expect("sheet path B")
            .page
            .as_deref(),
        Some("2")
    );
    assert_eq!(
        loaded
            .sheet_path_for_symbol_path(
                "/70000000-0000-0000-0000-000000000001/70000000-0000-0000-0000-000000000002/70000000-0000-0000-0000-000000000004"
            )
            .expect("load result symbol owner path")
            .instance_path,
        "/70000000-0000-0000-0000-000000000001/70000000-0000-0000-0000-000000000002"
    );
    assert_eq!(
        loaded
            .parent_sheet_path(
                "/70000000-0000-0000-0000-000000000001/70000000-0000-0000-0000-000000000002"
            )
            .expect("load result parent path")
            .instance_path,
        ""
    );
    assert!(loaded.set_current_sheet_path(
        "/70000000-0000-0000-0000-000000000001/70000000-0000-0000-0000-000000000002"
    ));
    assert_eq!(loaded.current_page_number(), Some("1"));
    assert_eq!(loaded.current_page_count(), Some(3));
    assert_eq!(loaded.current_virtual_page_number(), Some(1));
    let switched_a_symbol = loaded
        .current_schematic()
        .expect("switched load-result child schematic A")
        .screen
        .items
        .iter()
        .find_map(|item| match item {
            SchItem::Symbol(symbol) => Some(symbol),
            _ => None,
        })
        .expect("switched load-result child symbol A");
    assert_eq!(
        switched_a_symbol
            .properties
            .iter()
            .find(|property| property.kind == PropertyKind::SymbolReference)
            .map(|property| property.value.as_str()),
        Some("R1")
    );
    assert!(loaded.set_current_sheet_path(
        "/70000000-0000-0000-0000-000000000001/70000000-0000-0000-0000-000000000003"
    ));
    assert_eq!(loaded.current_page_number(), Some("2"));
    assert_eq!(loaded.current_page_count(), Some(3));
    assert_eq!(loaded.current_virtual_page_number(), Some(2));
    let switched_b_symbol = loaded
        .current_schematic()
        .expect("switched load-result child schematic B")
        .screen
        .items
        .iter()
        .find_map(|item| match item {
            SchItem::Symbol(symbol) => Some(symbol),
            _ => None,
        })
        .expect("switched load-result child symbol B");
    assert_eq!(
        switched_b_symbol
            .properties
            .iter()
            .find(|property| property.kind == PropertyKind::SymbolReference)
            .map(|property| property.value.as_str()),
        Some("R2")
    );
    assert!(loaded.set_current_sheet_path(""));
    let reset_child = loaded
        .schematics
        .iter()
        .find(|schematic| schematic.path.ends_with("child.kicad_sch"))
        .expect("reset child schematic");
    assert_eq!(reset_child.screen.page_number, None);
    assert_eq!(reset_child.screen.page_count, None);
    assert_eq!(reset_child.screen.virtual_page_number, None);
    let reset_child_symbol = reset_child
        .screen
        .items
        .iter()
        .find_map(|item| match item {
            SchItem::Symbol(symbol) => Some(symbol),
            _ => None,
        })
        .expect("reset child symbol");
    assert_eq!(
        reset_child_symbol
            .properties
            .iter()
            .find(|property| property.kind == PropertyKind::SymbolReference)
            .map(|property| property.value.as_str()),
        Some("R1")
    );
    assert_eq!(reset_child_symbol.unit, Some(1));
    assert_eq!(
        reset_child_symbol
            .properties
            .iter()
            .find(|property| property.kind == PropertyKind::SymbolValue)
            .map(|property| property.value.as_str()),
        Some("22k")
    );
    assert_eq!(
        reset_child_symbol
            .properties
            .iter()
            .find(|property| property.kind == PropertyKind::SymbolFootprint)
            .map(|property| property.value.as_str()),
        Some("Resistor_SMD:R_0402")
    );

    let project = SchematicProject::from_load_result(loaded);
    assert_eq!(project.sheet_paths_of(&child_path).count(), 2);
    assert_eq!(
        project
            .sheet_path(
                "/70000000-0000-0000-0000-000000000001/70000000-0000-0000-0000-000000000002"
            )
            .expect("project sheet path A")
            .page
            .as_deref(),
        Some("1")
    );
    assert_eq!(
        project
            .sheet_path_for_symbol_path(
                "/70000000-0000-0000-0000-000000000001/70000000-0000-0000-0000-000000000002/70000000-0000-0000-0000-000000000004"
            )
            .expect("project symbol owner path")
            .instance_path,
        "/70000000-0000-0000-0000-000000000001/70000000-0000-0000-0000-000000000002"
    );
    assert_eq!(
        project
            .parent_sheet_path(
                "/70000000-0000-0000-0000-000000000001/70000000-0000-0000-0000-000000000002"
            )
            .expect("project parent path")
            .instance_path,
        ""
    );
    let mut project = project;
    assert!(project.set_current_sheet_path(
        "/70000000-0000-0000-0000-000000000001/70000000-0000-0000-0000-000000000002"
    ));
    assert_eq!(project.current_page_number(), Some("1"));
    assert_eq!(project.current_page_count(), Some(3));
    assert_eq!(project.current_virtual_page_number(), Some(1));
    assert_eq!(
        project
            .current_schematic()
            .expect("project current child schematic")
            .screen
            .page_number
            .as_deref(),
        Some("1")
    );
    assert_eq!(
        project
            .current_schematic()
            .expect("project current child schematic")
            .screen
            .page_count,
        Some(3)
    );
    assert_eq!(
        project
            .current_schematic()
            .expect("project current child schematic")
            .screen
            .virtual_page_number,
        Some(1)
    );
    let project_symbol = project
        .current_schematic()
        .expect("project current child schematic")
        .screen
        .items
        .iter()
        .find_map(|item| match item {
            SchItem::Symbol(symbol) => Some(symbol),
            _ => None,
        })
        .expect("project child symbol");
    assert_eq!(
        project_symbol
            .properties
            .iter()
            .find(|property| property.kind == PropertyKind::SymbolReference)
            .map(|property| property.value.as_str()),
        Some("R1")
    );
    assert_eq!(project_symbol.unit, Some(1));
    assert_eq!(
        project_symbol
            .properties
            .iter()
            .find(|property| property.kind == PropertyKind::SymbolValue)
            .map(|property| property.value.as_str()),
        Some("22k")
    );
    assert_eq!(
        project_symbol
            .properties
            .iter()
            .find(|property| property.kind == PropertyKind::SymbolFootprint)
            .map(|property| property.value.as_str()),
        Some("Resistor_SMD:R_0402")
    );
    assert!(project.set_current_sheet_path(
        "/70000000-0000-0000-0000-000000000001/70000000-0000-0000-0000-000000000003"
    ));
    assert_eq!(project.current_page_number(), Some("2"));
    assert_eq!(project.current_page_count(), Some(3));
    assert_eq!(project.current_virtual_page_number(), Some(2));
    let project_symbol_b = project
        .current_schematic()
        .expect("project current child schematic B")
        .screen
        .items
        .iter()
        .find_map(|item| match item {
            SchItem::Symbol(symbol) => Some(symbol),
            _ => None,
        })
        .expect("project child symbol B");
    assert_eq!(
        project_symbol_b
            .properties
            .iter()
            .find(|property| property.kind == PropertyKind::SymbolReference)
            .map(|property| property.value.as_str()),
        Some("R2")
    );
    assert!(project.set_current_sheet_path(""));
    let reset_project_child = project
        .schematic(&child_path)
        .expect("reset project child schematic");
    assert_eq!(reset_project_child.screen.page_number, None);
    assert_eq!(reset_project_child.screen.page_count, None);
    assert_eq!(reset_project_child.screen.virtual_page_number, None);
    let reset_project_symbol = reset_project_child
        .screen
        .items
        .iter()
        .find_map(|item| match item {
            SchItem::Symbol(symbol) => Some(symbol),
            _ => None,
        })
        .expect("reset project child symbol");
    assert_eq!(
        reset_project_symbol
            .properties
            .iter()
            .find(|property| property.kind == PropertyKind::SymbolReference)
            .map(|property| property.value.as_str()),
        Some("R1")
    );
    assert_eq!(reset_project_symbol.unit, Some(1));
    assert_eq!(
        reset_project_symbol
            .properties
            .iter()
            .find(|property| property.kind == PropertyKind::SymbolValue)
            .map(|property| property.value.as_str()),
        Some("22k")
    );
    assert_eq!(
        reset_project_symbol
            .properties
            .iter()
            .find(|property| property.kind == PropertyKind::SymbolFootprint)
            .map(|property| property.value.as_str()),
        Some("Resistor_SMD:R_0402")
    );

    let _ = fs::remove_file(root_path);
    let _ = fs::remove_file(child_path);
    let _ = fs::remove_dir(dir);
}

#[test]
fn builds_sheet_paths_and_updates_legacy_symbol_instance_data_after_load() {
    let dir = env::temp_dir().join(format!(
        "ki2_post_load_instances_{}",
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("clock")
            .as_nanos()
    ));
    fs::create_dir_all(&dir).expect("mkdir");
    let root_path = dir.join("root.kicad_sch");
    let child_path = dir.join("child.kicad_sch");

    let child_src = r#"(kicad_sch
  (version 20221001)
  (generator "eeschema")
  (uuid "70000000-0000-0000-0000-000000000012")
  (paper "A4")
  (symbol
    (lib_id "Device:R")
    (uuid "70000000-0000-0000-0000-000000000013")
    (property "Reference" "R?")
    (property "Value" "seed")
    (property "Footprint" "seed-footprint")
    (at 10 10 0))
)"#;
    let root_src = r#"(kicad_sch
  (version 20221001)
  (generator "eeschema")
  (uuid "70000000-0000-0000-0000-000000000011")
  (paper "A4")
  (sheet
    (at 0 0)
    (size 10 10)
    (uuid "70000000-0000-0000-0000-000000000014")
    (property "Sheetname" "Child")
    (property "Sheetfile" "child.kicad_sch"))
  (sheet_instances
    (path "" (page "2"))
    (path "/70000000-0000-0000-0000-000000000014" (page "1")))
  (symbol_instances
    (path "/70000000-0000-0000-0000-000000000014/70000000-0000-0000-0000-000000000013"
      (reference "R7")
      (unit 2)
      (value "47k")
      (footprint "Resistor_SMD:R_0603")))
)"#;

    fs::write(&root_path, root_src).expect("write root");
    fs::write(&child_path, child_src).expect("write child");

    let loaded = load_schematic_tree(&root_path).expect("load tree");
    assert_eq!(loaded.sheet_paths.len(), 2);
    assert_eq!(
        loaded.sheet_paths[0].instance_path,
        "/70000000-0000-0000-0000-000000000011/70000000-0000-0000-0000-000000000014"
    );
    assert_eq!(
        loaded.sheet_paths[0].sheet_uuid.as_deref(),
        Some("70000000-0000-0000-0000-000000000014")
    );
    assert_eq!(loaded.sheet_paths[0].sheet_name.as_deref(), Some("Child"));
    assert_eq!(loaded.sheet_paths[0].page.as_deref(), Some("1"));
    assert_eq!(loaded.sheet_paths[0].sheet_number, 1);
    assert_eq!(loaded.sheet_paths[0].sheet_count, 2);
    assert_eq!(loaded.sheet_paths[1].instance_path, "");
    assert_eq!(
        loaded.sheet_paths[1].sheet_uuid.as_deref(),
        Some("70000000-0000-0000-0000-000000000011")
    );
    assert_eq!(loaded.sheet_paths[1].sheet_name, None);
    assert_eq!(loaded.sheet_paths[1].page.as_deref(), Some("2"));
    assert_eq!(loaded.sheet_paths[1].sheet_number, 2);
    assert_eq!(loaded.sheet_paths[1].sheet_count, 2);

    let root = loaded
        .schematics
        .iter()
        .find(|schematic| schematic.path.ends_with("root.kicad_sch"))
        .expect("root schematic");
    assert_eq!(root.screen.page_number.as_deref(), Some("2"));
    assert_eq!(root.screen.page_count, Some(2));
    assert_eq!(root.screen.virtual_page_number, Some(2));

    let child = loaded
        .schematics
        .iter()
        .find(|schematic| schematic.path.ends_with("child.kicad_sch"))
        .expect("child schematic");
    assert_eq!(child.screen.page_number.as_deref(), Some("1"));
    assert_eq!(child.screen.page_count, Some(2));
    assert_eq!(child.screen.virtual_page_number, Some(1));
    let symbol = child
        .screen
        .items
        .iter()
        .find_map(|item| match item {
            SchItem::Symbol(symbol) => Some(symbol),
            _ => None,
        })
        .expect("child symbol");

    assert_eq!(symbol.unit, Some(2));
    assert_eq!(
        symbol
            .properties
            .iter()
            .find(|property| property.kind == PropertyKind::SymbolReference)
            .map(|property| property.value.as_str()),
        Some("R7")
    );
    assert_eq!(
        symbol
            .properties
            .iter()
            .find(|property| property.kind == PropertyKind::SymbolValue)
            .map(|property| property.value.as_str()),
        Some("47k")
    );
    assert_eq!(
        symbol
            .properties
            .iter()
            .find(|property| property.kind == PropertyKind::SymbolFootprint)
            .map(|property| property.value.as_str()),
        Some("Resistor_SMD:R_0603")
    );
    assert_eq!(symbol.instances.len(), 1);
    assert_eq!(symbol.instances[0].project, "");
    assert_eq!(
        symbol.instances[0].path,
        "/70000000-0000-0000-0000-000000000011/70000000-0000-0000-0000-000000000014"
    );
    assert_eq!(symbol.instances[0].reference.as_deref(), Some("R7"));
    assert_eq!(symbol.instances[0].unit, Some(2));

    let _ = fs::remove_file(root_path);
    let _ = fs::remove_file(child_path);
    let _ = fs::remove_dir(dir);
}

#[test]
fn current_variant_refreshes_reused_symbol_occurrence_state() {
    let dir = env::temp_dir().join(format!(
        "ki2_current_variant_reused_symbol_{}",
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
  (uuid "72000000-0000-0000-0000-000000000101")
  (paper "A4")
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
            (field (name "MPN") (value "ALT-A"))))
        (path "/72000000-0000-0000-0000-000000000111/72000000-0000-0000-0000-000000000113"
          (reference "R2")
          (unit 2)
          (value "22k")
          (footprint "Resistor_SMD:R_0402")
          (variant
            (name "ALT")
            (dnp no)
            (exclude_from_sim no)
            (in_bom yes)
            (on_board yes)
            (in_pos_files yes)
            (field (name "MPN") (value "ALT-B")))))))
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
  (sheet
    (at 20 0)
    (size 10 10)
    (uuid "72000000-0000-0000-0000-000000000113")
    (property "Sheetname" "B")
    (property "Sheetfile" "child.kicad_sch"))
  (sheet_instances
    (path "" (page "9"))
    (path "/72000000-0000-0000-0000-000000000112" (page "1"))
    (path "/72000000-0000-0000-0000-000000000113" (page "2")))
)"#;

    fs::write(&root_path, root_src).expect("write root");
    fs::write(&child_path, child_src).expect("write child");

    let mut loaded = load_schematic_tree(&root_path).expect("load reused child");
    let symbol = loaded
        .schematics
        .iter()
        .find(|schematic| schematic.path.ends_with("child.kicad_sch"))
        .and_then(|schematic| {
            schematic.screen.items.iter().find_map(|item| match item {
                SchItem::Symbol(symbol) => Some(symbol),
                _ => None,
            })
        })
        .expect("child symbol");
    assert!(!symbol.dnp);
    assert!(!symbol.excluded_from_sim);
    assert!(symbol.in_bom);
    assert!(symbol.on_board);
    assert!(symbol.in_pos_files);
    assert_eq!(
        symbol
            .properties
            .iter()
            .find(|property| property.key == "MPN")
            .map(|property| property.value.as_str()),
        Some("seed-mpn")
    );

    loaded.set_current_variant(Some("ALT"));
    let symbol = loaded
        .schematics
        .iter()
        .find(|schematic| schematic.path.ends_with("child.kicad_sch"))
        .and_then(|schematic| {
            schematic.screen.items.iter().find_map(|item| match item {
                SchItem::Symbol(symbol) => Some(symbol),
                _ => None,
            })
        })
        .expect("child symbol");
    assert!(symbol.dnp);
    assert!(symbol.excluded_from_sim);
    assert!(!symbol.in_bom);
    assert!(!symbol.on_board);
    assert!(!symbol.in_pos_files);
    assert_eq!(
        symbol
            .properties
            .iter()
            .find(|property| property.key == "MPN")
            .map(|property| property.value.as_str()),
        Some("ALT-A")
    );

    assert!(loaded.set_current_sheet_path(
        "/72000000-0000-0000-0000-000000000111/72000000-0000-0000-0000-000000000113"
    ));
    let selected_symbol = loaded
        .current_schematic()
        .expect("selected child schematic")
        .screen
        .items
        .iter()
        .find_map(|item| match item {
            SchItem::Symbol(symbol) => Some(symbol),
            _ => None,
        })
        .expect("selected child symbol");
    assert!(!selected_symbol.dnp);
    assert!(!selected_symbol.excluded_from_sim);
    assert!(selected_symbol.in_bom);
    assert!(selected_symbol.on_board);
    assert!(selected_symbol.in_pos_files);
    assert_eq!(
        selected_symbol
            .properties
            .iter()
            .find(|property| property.key == "MPN")
            .map(|property| property.value.as_str()),
        Some("ALT-B")
    );

    loaded.set_current_variant(None);
    let reset_symbol = loaded
        .current_schematic()
        .expect("reset child schematic")
        .screen
        .items
        .iter()
        .find_map(|item| match item {
            SchItem::Symbol(symbol) => Some(symbol),
            _ => None,
        })
        .expect("reset child symbol");
    assert!(!reset_symbol.dnp);
    assert!(!reset_symbol.excluded_from_sim);
    assert!(reset_symbol.in_bom);
    assert!(reset_symbol.on_board);
    assert!(reset_symbol.in_pos_files);
    assert_eq!(
        reset_symbol
            .properties
            .iter()
            .find(|property| property.key == "MPN")
            .map(|property| property.value.as_str()),
        Some("seed-mpn")
    );

    let _ = fs::remove_file(root_path);
    let _ = fs::remove_file(child_path);
    let _ = fs::remove_dir(dir);
}

#[test]
fn project_current_variant_refreshes_reused_symbol_occurrence_state() {
    let dir = env::temp_dir().join(format!(
        "ki2_project_current_variant_reused_symbol_{}",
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
  (uuid "72000000-0000-0000-0000-000000000101")
  (paper "A4")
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
            (field (name "MPN") (value "ALT-A"))))
        (path "/72000000-0000-0000-0000-000000000111/72000000-0000-0000-0000-000000000113"
          (reference "R2")
          (unit 2)
          (value "22k")
          (footprint "Resistor_SMD:R_0402")
          (variant
            (name "ALT")
            (dnp no)
            (exclude_from_sim no)
            (in_bom yes)
            (on_board yes)
            (in_pos_files yes)
            (field (name "MPN") (value "ALT-B")))))))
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
  (sheet
    (at 20 0)
    (size 10 10)
    (uuid "72000000-0000-0000-0000-000000000113")
    (property "Sheetname" "B")
    (property "Sheetfile" "child.kicad_sch"))
  (sheet_instances
    (path "" (page "9"))
    (path "/72000000-0000-0000-0000-000000000112" (page "1"))
    (path "/72000000-0000-0000-0000-000000000113" (page "2")))
)"#;

    fs::write(&root_path, root_src).expect("write root");
    fs::write(&child_path, child_src).expect("write child");

    let loaded = load_schematic_tree(&root_path).expect("load reused child");
    let mut project = SchematicProject::from_load_result(loaded);

    project.set_current_variant(Some("ALT"));

    assert!(project.set_current_sheet_path(
        "/72000000-0000-0000-0000-000000000111/72000000-0000-0000-0000-000000000112"
    ));
    let symbol = project
        .current_schematic()
        .expect("selected child schematic")
        .screen
        .items
        .iter()
        .find_map(|item| match item {
            SchItem::Symbol(symbol) => Some(symbol),
            _ => None,
        })
        .expect("selected child symbol");
    assert!(symbol.dnp);
    assert!(symbol.excluded_from_sim);
    assert!(!symbol.in_bom);
    assert!(!symbol.on_board);
    assert!(!symbol.in_pos_files);
    assert_eq!(
        symbol
            .properties
            .iter()
            .find(|property| property.key == "MPN")
            .map(|property| property.value.as_str()),
        Some("ALT-A")
    );

    assert!(project.set_current_sheet_path(
        "/72000000-0000-0000-0000-000000000111/72000000-0000-0000-0000-000000000113"
    ));
    let symbol = project
        .current_schematic()
        .expect("selected child schematic")
        .screen
        .items
        .iter()
        .find_map(|item| match item {
            SchItem::Symbol(symbol) => Some(symbol),
            _ => None,
        })
        .expect("selected child symbol");
    assert!(!symbol.dnp);
    assert!(!symbol.excluded_from_sim);
    assert!(symbol.in_bom);
    assert!(symbol.on_board);
    assert!(symbol.in_pos_files);
    assert_eq!(
        symbol
            .properties
            .iter()
            .find(|property| property.key == "MPN")
            .map(|property| property.value.as_str()),
        Some("ALT-B")
    );

    project.set_current_variant(None);
    let symbol = project
        .current_schematic()
        .expect("selected child schematic")
        .screen
        .items
        .iter()
        .find_map(|item| match item {
            SchItem::Symbol(symbol) => Some(symbol),
            _ => None,
        })
        .expect("selected child symbol");
    assert!(!symbol.dnp);
    assert!(!symbol.excluded_from_sim);
    assert!(symbol.in_bom);
    assert!(symbol.on_board);
    assert!(symbol.in_pos_files);
    assert_eq!(
        symbol
            .properties
            .iter()
            .find(|property| property.key == "MPN")
            .map(|property| property.value.as_str()),
        Some("seed-mpn")
    );

    let _ = fs::remove_file(root_path);
    let _ = fs::remove_file(child_path);
    let _ = fs::remove_dir(dir);
}

#[test]
fn current_variant_refreshes_live_sheet_variant_state() {
    let dir = env::temp_dir().join(format!(
        "ki2_current_variant_sheet_{}",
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
  (uuid "72000000-0000-0000-0000-000000000201")
  (paper "A4")
)"#;
    let root_src = r#"(kicad_sch
  (version 20260306)
  (generator "eeschema")
  (uuid "72000000-0000-0000-0000-000000000211")
  (paper "A4")
  (sheet
    (at 0 0)
    (size 10 10)
    (uuid "72000000-0000-0000-0000-000000000212")
    (property "Sheetname" "A")
    (property "Sheetfile" "child.kicad_sch")
    (property "POP" "seed-pop")
    (instances
      (project "demo"
        (path "/72000000-0000-0000-0000-000000000211/72000000-0000-0000-0000-000000000212"
          (page "1")
          (variant
            (name "ALT")
            (dnp yes)
            (exclude_from_sim yes)
            (in_bom no)
            (on_board no)
            (field (name "POP") (value "ALT-POP")))))))
  (sheet
    (at 20 0)
    (size 10 10)
    (uuid "72000000-0000-0000-0000-000000000213")
    (property "Sheetname" "B")
    (property "Sheetfile" "child.kicad_sch")
    (property "POP" "seed-pop-b")
    (instances
      (project "demo"
        (path "/72000000-0000-0000-0000-000000000211/72000000-0000-0000-0000-000000000213"
          (page "3")
          (variant
            (name "ALT")
            (dnp no)
            (exclude_from_sim no)
            (in_bom yes)
            (on_board yes)
            (field (name "POP") (value "ALT-POP-B")))))))
  (sheet_instances
    (path "" (page "2"))
    (path "/72000000-0000-0000-0000-000000000212" (page "1"))
    (path "/72000000-0000-0000-0000-000000000213" (page "3")))
)"#;

    fs::write(&root_path, root_src).expect("write root");
    fs::write(&child_path, child_src).expect("write child");

    let mut loaded = load_schematic_tree(&root_path).expect("load tree");
    let root = loaded
        .schematics
        .iter()
        .find(|schematic| schematic.path.ends_with("root.kicad_sch"))
        .expect("root schematic");
    let sheet = root
        .screen
        .items
        .iter()
        .find_map(|item| match item {
            SchItem::Sheet(sheet) if sheet.name() == Some("A") => Some(sheet),
            _ => None,
        })
        .expect("sheet");
    assert!(!sheet.dnp);
    assert!(!sheet.excluded_from_sim);
    assert!(sheet.in_bom);
    assert!(sheet.on_board);
    assert_eq!(
        sheet
            .properties
            .iter()
            .find(|property| property.key == "POP")
            .map(|property| property.value.as_str()),
        Some("seed-pop")
    );

    loaded.set_current_variant(Some("ALT"));
    let root = loaded
        .schematics
        .iter()
        .find(|schematic| schematic.path.ends_with("root.kicad_sch"))
        .expect("root schematic");
    let sheet = root
        .screen
        .items
        .iter()
        .find_map(|item| match item {
            SchItem::Sheet(sheet) if sheet.name() == Some("A") => Some(sheet),
            _ => None,
        })
        .expect("sheet");
    assert!(sheet.dnp);
    assert!(sheet.excluded_from_sim);
    assert!(!sheet.in_bom);
    assert!(!sheet.on_board);
    assert_eq!(
        sheet
            .properties
            .iter()
            .find(|property| property.key == "POP")
            .map(|property| property.value.as_str()),
        Some("ALT-POP")
    );

    assert!(loaded.set_current_sheet_path(
        "/72000000-0000-0000-0000-000000000211/72000000-0000-0000-0000-000000000213"
    ));
    let root = loaded
        .schematics
        .iter()
        .find(|schematic| schematic.path.ends_with("root.kicad_sch"))
        .expect("root schematic");
    let sheet_b = root
        .screen
        .items
        .iter()
        .find_map(|item| match item {
            SchItem::Sheet(sheet) if sheet.name() == Some("B") => Some(sheet),
            _ => None,
        })
        .expect("sheet b");
    assert!(!sheet_b.dnp);
    assert!(!sheet_b.excluded_from_sim);
    assert!(sheet_b.in_bom);
    assert!(sheet_b.on_board);
    assert_eq!(
        sheet_b
            .properties
            .iter()
            .find(|property| property.key == "POP")
            .map(|property| property.value.as_str()),
        Some("ALT-POP-B")
    );

    loaded.set_current_variant(None);
    let root = loaded
        .schematics
        .iter()
        .find(|schematic| schematic.path.ends_with("root.kicad_sch"))
        .expect("root schematic");
    let sheet = root
        .screen
        .items
        .iter()
        .find_map(|item| match item {
            SchItem::Sheet(sheet) if sheet.name() == Some("A") => Some(sheet),
            _ => None,
        })
        .expect("sheet");
    assert!(!sheet.dnp);
    assert!(!sheet.excluded_from_sim);
    assert!(sheet.in_bom);
    assert!(sheet.on_board);
    assert_eq!(
        sheet
            .properties
            .iter()
            .find(|property| property.key == "POP")
            .map(|property| property.value.as_str()),
        Some("seed-pop")
    );

    let sheet_b = root
        .screen
        .items
        .iter()
        .find_map(|item| match item {
            SchItem::Sheet(sheet) if sheet.name() == Some("B") => Some(sheet),
            _ => None,
        })
        .expect("sheet b");
    assert!(!sheet_b.dnp);
    assert!(!sheet_b.excluded_from_sim);
    assert!(sheet_b.in_bom);
    assert!(sheet_b.on_board);
    assert_eq!(
        sheet_b
            .properties
            .iter()
            .find(|property| property.key == "POP")
            .map(|property| property.value.as_str()),
        Some("seed-pop-b")
    );

    let _ = fs::remove_file(root_path);
    let _ = fs::remove_file(child_path);
    let _ = fs::remove_dir(dir);
}

#[test]
fn current_variant_recomputes_intersheet_refs_for_variant_text() {
    let dir = env::temp_dir().join(format!(
        "ki2_current_variant_intersheet_text_{}",
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("clock")
            .as_nanos()
    ));
    fs::create_dir_all(&dir).expect("mkdir");
    let root_path = dir.join("root.kicad_sch");
    let child_path = dir.join("child.kicad_sch");
    let project_path = dir.join("root.kicad_pro");

    let child_src = r#"(kicad_sch
  (version 20260306)
  (generator "eeschema")
  (uuid "72000000-0000-0000-0000-000000000221")
  (paper "A4")
  (global_label "${DNP}" (shape input) (at 10 10 0))
)"#;
    let root_src = r#"(kicad_sch
  (version 20260306)
  (generator "eeschema")
  (uuid "72000000-0000-0000-0000-000000000231")
  (paper "A4")
  (sheet
    (at 0 0)
    (size 10 10)
    (uuid "72000000-0000-0000-0000-000000000232")
    (property "Sheetname" "A")
    (property "Sheetfile" "child.kicad_sch")
    (instances
      (project "demo"
        (path "/72000000-0000-0000-0000-000000000231/72000000-0000-0000-0000-000000000232"
          (page "1")
          (variant
            (name "ALT")
            (dnp yes))))))
  (sheet
    (at 20 0)
    (size 10 10)
    (uuid "72000000-0000-0000-0000-000000000233")
    (property "Sheetname" "B")
    (property "Sheetfile" "child.kicad_sch")
    (instances
      (project "demo"
        (path "/72000000-0000-0000-0000-000000000231/72000000-0000-0000-0000-000000000233"
          (page "3")
          (variant
            (name "ALT")
            (dnp no))))))
  (sheet_instances
    (path "" (page "2"))
    (path "/72000000-0000-0000-0000-000000000232" (page "1"))
    (path "/72000000-0000-0000-0000-000000000233" (page "3")))
)"#;
    let project_src = r#"{
  "meta": { "version": 2 },
  "drawing": { "intersheets_ref_show": true }
}"#;

    fs::write(&root_path, root_src).expect("write root");
    fs::write(&child_path, child_src).expect("write child");
    fs::write(&project_path, project_src).expect("write project");

    let mut loaded = load_schematic_tree(&root_path).expect("load tree");
    assert_eq!(
        loaded.intersheet_ref_pages_by_label.get(""),
        Some(&BTreeSet::from([1, 3]))
    );
    assert!(!loaded.intersheet_ref_pages_by_label.contains_key("DNP"));

    let child_a_instance_path = loaded
        .sheet_paths
        .iter()
        .find(|sheet_path| {
            sheet_path.schematic_path.ends_with("child.kicad_sch")
                && sheet_path.sheet_name.as_deref() == Some("A")
        })
        .map(|sheet_path| sheet_path.instance_path.clone())
        .expect("child A instance path");
    assert!(loaded.set_current_sheet_path(&child_a_instance_path));
    loaded.set_current_variant(Some("ALT"));

    assert_eq!(
        loaded.intersheet_ref_pages_by_label.get("DNP"),
        Some(&BTreeSet::from([1]))
    );
    assert_eq!(
        loaded.intersheet_ref_pages_by_label.get(""),
        Some(&BTreeSet::from([3]))
    );

    let child = loaded
        .schematics
        .iter()
        .find(|schematic| schematic.path.ends_with("child.kicad_sch"))
        .expect("child schematic");
    let child_global = child
        .screen
        .items
        .iter()
        .find_map(|item| match item {
            SchItem::Label(label) if label.kind == LabelKind::Global => Some(label),
            _ => None,
        })
        .expect("child global label");
    let child_property = child_global
        .properties
        .iter()
        .find(|property| property.kind == PropertyKind::GlobalLabelIntersheetRefs)
        .expect("child intersheet refs");
    assert_eq!(child_property.value, "[1]");

    let _ = fs::remove_file(root_path);
    let _ = fs::remove_file(child_path);
    let _ = fs::remove_file(project_path);
    let _ = fs::remove_dir(dir);
}

#[test]
fn current_variant_recomputes_intersheet_refs_for_variant_token() {
    let dir = env::temp_dir().join(format!(
        "ki2_current_variant_intersheet_variant_token_{}",
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("clock")
            .as_nanos()
    ));
    fs::create_dir_all(&dir).expect("mkdir");
    let root_path = dir.join("root.kicad_sch");
    let child_path = dir.join("child.kicad_sch");
    let project_path = dir.join("root.kicad_pro");

    let child_src = r#"(kicad_sch
  (version 20260306)
  (generator "eeschema")
  (uuid "72000000-0000-0000-0000-000000000241")
  (paper "A4")
  (global_label "${VARIANT}" (shape input) (at 10 10 0))
)"#;
    let root_src = r#"(kicad_sch
  (version 20260306)
  (generator "eeschema")
  (uuid "72000000-0000-0000-0000-000000000251")
  (paper "A4")
  (sheet
    (at 0 0)
    (size 10 10)
    (uuid "72000000-0000-0000-0000-000000000252")
    (property "Sheetname" "A")
    (property "Sheetfile" "child.kicad_sch"))
  (sheet
    (at 20 0)
    (size 10 10)
    (uuid "72000000-0000-0000-0000-000000000253")
    (property "Sheetname" "B")
    (property "Sheetfile" "child.kicad_sch"))
  (sheet_instances
    (path "" (page "2"))
    (path "/72000000-0000-0000-0000-000000000252" (page "1"))
    (path "/72000000-0000-0000-0000-000000000253" (page "3")))
)"#;
    let project_src = r#"{
  "meta": { "version": 2 },
  "drawing": { "intersheets_ref_show": true }
}"#;

    fs::write(&root_path, root_src).expect("write root");
    fs::write(&child_path, child_src).expect("write child");
    fs::write(&project_path, project_src).expect("write project");

    let mut loaded = load_schematic_tree(&root_path).expect("load tree");
    assert_eq!(
        loaded.intersheet_ref_pages_by_label.get(""),
        Some(&BTreeSet::from([1, 3]))
    );
    loaded.set_current_variant(Some("ALT"));
    assert_eq!(
        loaded.intersheet_ref_pages_by_label.get("ALT"),
        Some(&BTreeSet::from([1, 3]))
    );
    assert!(!loaded.intersheet_ref_pages_by_label.contains_key(""));

    let _ = fs::remove_file(root_path);
    let _ = fs::remove_file(child_path);
    let _ = fs::remove_file(project_path);
    let _ = fs::remove_dir(dir);
}

#[test]
fn current_variant_recomputes_intersheet_refs_for_variant_description() {
    let dir = env::temp_dir().join(format!(
        "ki2_current_variant_intersheet_variant_desc_{}",
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("clock")
            .as_nanos()
    ));
    fs::create_dir_all(&dir).expect("mkdir");
    let root_path = dir.join("root.kicad_sch");
    let child_path = dir.join("child.kicad_sch");
    let project_path = dir.join("root.kicad_pro");

    let child_src = r#"(kicad_sch
  (version 20260306)
  (generator "eeschema")
  (uuid "72000000-0000-0000-0000-000000000261")
  (paper "A4")
  (global_label "${VARIANT_DESC}" (shape input) (at 10 10 0))
)"#;
    let root_src = r#"(kicad_sch
  (version 20260306)
  (generator "eeschema")
  (uuid "72000000-0000-0000-0000-000000000271")
  (paper "A4")
  (sheet
    (at 0 0)
    (size 10 10)
    (uuid "72000000-0000-0000-0000-000000000272")
    (property "Sheetname" "A")
    (property "Sheetfile" "child.kicad_sch"))
  (sheet
    (at 20 0)
    (size 10 10)
    (uuid "72000000-0000-0000-0000-000000000273")
    (property "Sheetname" "B")
    (property "Sheetfile" "child.kicad_sch"))
  (sheet_instances
    (path "" (page "2"))
    (path "/72000000-0000-0000-0000-000000000272" (page "1"))
    (path "/72000000-0000-0000-0000-000000000273" (page "3")))
)"#;
    let project_src = r#"{
  "meta": { "version": 2 },
  "drawing": { "intersheets_ref_show": true },
  "schematic": {
    "variants": [
      { "name": "ALT", "description": "Assembly" }
    ]
  }
}"#;

    fs::write(&root_path, root_src).expect("write root");
    fs::write(&child_path, child_src).expect("write child");
    fs::write(&project_path, project_src).expect("write project");

    let mut loaded = load_schematic_tree(&root_path).expect("load tree");
    let child_a_instance_path = loaded
        .sheet_paths
        .iter()
        .find(|sheet_path| {
            sheet_path.schematic_path.ends_with("child.kicad_sch")
                && sheet_path.sheet_name.as_deref() == Some("A")
        })
        .map(|sheet_path| sheet_path.instance_path.clone())
        .expect("child A instance path");
    assert!(loaded.set_current_sheet_path(&child_a_instance_path));
    loaded.set_current_variant(Some("ALT"));

    assert_eq!(
        loaded.intersheet_ref_pages_by_label.get("Assembly"),
        Some(&BTreeSet::from([1, 3]))
    );
    assert!(
        !loaded
            .intersheet_ref_pages_by_label
            .contains_key("${VARIANT_DESC}")
    );

    let child = loaded
        .schematics
        .iter()
        .find(|schematic| schematic.path.ends_with("child.kicad_sch"))
        .expect("child schematic");
    let child_global = child
        .screen
        .items
        .iter()
        .find_map(|item| match item {
            SchItem::Label(label) if label.kind == LabelKind::Global => Some(label),
            _ => None,
        })
        .expect("child global label");
    let child_property = child_global
        .properties
        .iter()
        .find(|property| property.kind == PropertyKind::GlobalLabelIntersheetRefs)
        .expect("child intersheet refs");
    assert_eq!(child_property.value, "[1,3]");

    let _ = fs::remove_file(root_path);
    let _ = fs::remove_file(child_path);
    let _ = fs::remove_file(project_path);
    let _ = fs::remove_dir(dir);
}

#[test]
fn project_current_variant_refreshes_live_sheet_variant_state() {
    let dir = env::temp_dir().join(format!(
        "ki2_project_current_variant_sheet_{}",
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
  (uuid "72000000-0000-0000-0000-000000000201")
  (paper "A4")
)"#;
    let root_src = r#"(kicad_sch
  (version 20260306)
  (generator "eeschema")
  (uuid "72000000-0000-0000-0000-000000000211")
  (paper "A4")
  (sheet
    (at 0 0)
    (size 10 10)
    (uuid "72000000-0000-0000-0000-000000000212")
    (property "Sheetname" "A")
    (property "Sheetfile" "child.kicad_sch")
    (property "POP" "seed-pop")
    (instances
      (project "demo"
        (path "/72000000-0000-0000-0000-000000000211/72000000-0000-0000-0000-000000000212"
          (page "1")
          (variant
            (name "ALT")
            (dnp yes)
            (exclude_from_sim yes)
            (in_bom no)
            (on_board no)
            (field (name "POP") (value "ALT-POP")))))))
  (sheet
    (at 20 0)
    (size 10 10)
    (uuid "72000000-0000-0000-0000-000000000213")
    (property "Sheetname" "B")
    (property "Sheetfile" "child.kicad_sch")
    (property "POP" "seed-pop-b")
    (instances
      (project "demo"
        (path "/72000000-0000-0000-0000-000000000211/72000000-0000-0000-0000-000000000213"
          (page "3")
          (variant
            (name "ALT")
            (dnp no)
            (exclude_from_sim no)
            (in_bom yes)
            (on_board yes)
            (field (name "POP") (value "ALT-POP-B")))))))
  (sheet_instances
    (path "" (page "2"))
    (path "/72000000-0000-0000-0000-000000000212" (page "1"))
    (path "/72000000-0000-0000-0000-000000000213" (page "3")))
)"#;

    fs::write(&root_path, root_src).expect("write root");
    fs::write(&child_path, child_src).expect("write child");

    let loaded = load_schematic_tree(&root_path).expect("load tree");
    let mut project = SchematicProject::from_load_result(loaded);

    project.set_current_variant(Some("ALT"));
    let root = project.root().expect("root schematic");
    let sheet = root
        .screen
        .items
        .iter()
        .find_map(|item| match item {
            SchItem::Sheet(sheet) if sheet.name() == Some("A") => Some(sheet),
            _ => None,
        })
        .expect("sheet");
    assert!(sheet.dnp);
    assert!(sheet.excluded_from_sim);
    assert!(!sheet.in_bom);
    assert!(!sheet.on_board);
    assert_eq!(
        sheet
            .properties
            .iter()
            .find(|property| property.key == "POP")
            .map(|property| property.value.as_str()),
        Some("ALT-POP")
    );

    assert!(project.set_current_sheet_path(
        "/72000000-0000-0000-0000-000000000211/72000000-0000-0000-0000-000000000213"
    ));
    let root = project.root().expect("root schematic");
    let sheet = root
        .screen
        .items
        .iter()
        .find_map(|item| match item {
            SchItem::Sheet(sheet) if sheet.name() == Some("B") => Some(sheet),
            _ => None,
        })
        .expect("sheet");
    assert!(!sheet.dnp);
    assert!(!sheet.excluded_from_sim);
    assert!(sheet.in_bom);
    assert!(sheet.on_board);
    assert_eq!(
        sheet
            .properties
            .iter()
            .find(|property| property.key == "POP")
            .map(|property| property.value.as_str()),
        Some("ALT-POP-B")
    );

    project.set_current_variant(None);
    let root = project.root().expect("root schematic");
    let sheet = root
        .screen
        .items
        .iter()
        .find_map(|item| match item {
            SchItem::Sheet(sheet) if sheet.name() == Some("B") => Some(sheet),
            _ => None,
        })
        .expect("sheet");
    assert!(!sheet.dnp);
    assert!(!sheet.excluded_from_sim);
    assert!(sheet.in_bom);
    assert!(sheet.on_board);
    assert_eq!(
        sheet
            .properties
            .iter()
            .find(|property| property.key == "POP")
            .map(|property| property.value.as_str()),
        Some("seed-pop-b")
    );

    let _ = fs::remove_file(root_path);
    let _ = fs::remove_file(child_path);
    let _ = fs::remove_dir(dir);
}

#[test]
fn load_tree_discovers_companion_project_settings() {
    let dir = std::env::temp_dir().join(format!("ki2_companion_project_{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).expect("create dir");
    let root_path = dir.join("demo.kicad_sch");
    let project_path = dir.join("demo.kicad_pro");

    fs::write(
        &root_path,
        r#"(kicad_sch (version 20231120) (generator "ki2"))"#,
    )
    .expect("write schematic");
    fs::write(
        &project_path,
        "{\n  \"meta\": {\n    \"version\": 2\n  },\n  \"drawing\": {\n    \"intersheets_ref_show\": true,\n    \"intersheets_ref_own_page\": false,\n    \"intersheets_ref_short\": true,\n    \"intersheets_ref_prefix\": \"@\",\n    \"intersheets_ref_suffix\": \"!\"\n  },\n  \"schematic\": {\n    \"page_layout_descr_file\": \"${KIPRJMOD}/custom.kicad_wks\",\n    \"connection_grid_size\": 50.0\n  },\n  \"erc\": {\n    \"rule_severities\": {}\n  }\n}\n",
    )
    .expect("write project");

    let loaded = load_schematic_tree(&root_path).expect("load tree");
    let project = loaded.project().expect("project settings");
    assert_eq!(project.path, project_path);
    assert_eq!(project.meta_version(), Some(2));
    assert_eq!(project.erc_rule_severity("single_global_label"), None);
    assert!(project.intersheet_refs().show);
    assert!(!project.intersheet_refs().own_page);
    assert!(project.intersheet_refs().short);
    assert_eq!(project.intersheet_refs().prefix, "@");
    assert_eq!(project.intersheet_refs().suffix, "!");
    assert_eq!(
        project.schematic.page_layout_descr_file.as_deref(),
        Some("${KIPRJMOD}/custom.kicad_wks")
    );
    assert_eq!(project.schematic.connection_grid_size_mm, 1.27);
    assert_eq!(
        loaded.current_drawing_sheet_source(),
        DrawingSheetSource::Filesystem(dir.join("custom.kicad_wks"))
    );

    let _ = fs::remove_file(root_path);
    let _ = fs::remove_file(project_path);
    let _ = fs::remove_dir(dir);
}

#[test]
fn current_drawing_sheet_source_prefers_matching_embedded_worksheet() {
    let dir = std::env::temp_dir().join(format!(
        "ki2_embedded_drawing_sheet_source_{}",
        std::process::id()
    ));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).expect("create dir");
    let root_path = dir.join("demo.kicad_sch");
    let project_path = dir.join("demo.kicad_pro");

    fs::write(
        &root_path,
        r#"(kicad_sch
  (version 20250114)
  (generator "ki2")
  (uuid "60000000-0000-0000-0000-000000000099")
  (paper "A4")
  (embedded_files
    (file
      (name "custom.kicad_wks")
      (checksum deadbeef)
      (type worksheet)
      (data |worksheet-body|))))"#,
    )
    .expect("write schematic");
    fs::write(
        &project_path,
        "{\n  \"schematic\": {\n    \"page_layout_descr_file\": \"custom.kicad_wks\"\n  }\n}\n",
    )
    .expect("write project");

    let loaded = load_schematic_tree(&root_path).expect("load tree");
    assert_eq!(loaded.schematics[0].screen.embedded_files.len(), 1);
    assert_eq!(
        loaded.schematics[0].screen.embedded_files[0]
            .name
            .as_deref(),
        Some("custom.kicad_wks")
    );
    assert_eq!(
        loaded.schematics[0].screen.embedded_files[0].file_type,
        Some(EmbeddedFileType::Worksheet)
    );
    assert_eq!(
        loaded.schematics[0].screen.embedded_files[0]
            .data
            .as_deref(),
        Some("worksheet-body")
    );
    assert_eq!(
        loaded.current_drawing_sheet_source(),
        DrawingSheetSource::SchematicEmbedded {
            name: "custom.kicad_wks".to_string(),
            text: "worksheet-body".to_string(),
        }
    );

    let _ = fs::remove_file(root_path);
    let _ = fs::remove_file(project_path);
    let _ = fs::remove_dir(dir);
}

#[test]
fn load_tree_rejects_invalid_companion_project_settings() {
    let dir = std::env::temp_dir().join(format!(
        "ki2_invalid_companion_project_{}",
        std::process::id()
    ));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).expect("create dir");
    let root_path = dir.join("demo.kicad_sch");
    let project_path = dir.join("demo.kicad_pro");

    fs::write(
        &root_path,
        r#"(kicad_sch (version 20231120) (generator "ki2"))"#,
    )
    .expect("write schematic");
    fs::write(&project_path, "{ invalid json\n").expect("write project");

    let err = load_schematic_tree(&root_path).expect_err("invalid project must fail");
    assert!(err.to_string().contains("invalid .kicad_pro json"));

    let _ = fs::remove_file(root_path);
    let _ = fs::remove_file(project_path);
    let _ = fs::remove_dir(dir);
}

#[test]
fn load_tree_discovers_companion_project_local_settings() {
    let dir = std::env::temp_dir().join(format!(
        "ki2_companion_project_local_{}",
        std::process::id()
    ));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).expect("create dir");
    let root_path = dir.join("demo.kicad_sch");
    let project_local_path = dir.join("demo.kicad_prl");

    fs::write(
        &root_path,
        r#"(kicad_sch (version 20231120) (generator "ki2"))"#,
    )
    .expect("write schematic");
    fs::write(
        &project_local_path,
        "{\n  \"schematic\": {\n    \"last_open_sheet\": \"/root/child\"\n  }\n}\n",
    )
    .expect("write project local settings");

    let loaded = load_schematic_tree(&root_path).expect("load tree");
    let project_local = loaded
        .project_local_settings()
        .expect("project local settings");
    assert_eq!(project_local.path, project_local_path);
    assert_eq!(
        project_local
            .json
            .get("schematic")
            .and_then(|value| value.get("last_open_sheet"))
            .and_then(|value| value.as_str()),
        Some("/root/child")
    );

    let _ = fs::remove_file(root_path);
    let _ = fs::remove_file(project_local_path);
    let _ = fs::remove_dir(dir);
}

#[test]
fn current_sheet_switch_refreshes_reused_child_sheet_variants() {
    let dir = env::temp_dir().join(format!(
        "ki2_current_variant_reused_child_sheet_{}",
        std::process::id()
    ));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).expect("create dir");
    let root_path = dir.join("root.kicad_sch");
    let child_path = dir.join("child.kicad_sch");
    let grand_path = dir.join("grand.kicad_sch");

    let root_src = r#"(kicad_sch
  (version 20231120)
  (generator "ki2")
  (uuid "73000000-0000-0000-0000-000000000211")
  (sheet
    (at 0 0)
    (size 10 10)
    (uuid "73000000-0000-0000-0000-000000000212")
    (property "Sheetname" "A")
    (property "Sheetfile" "child.kicad_sch"))
  (sheet
    (at 20 0)
    (size 10 10)
    (uuid "73000000-0000-0000-0000-000000000213")
    (property "Sheetname" "B")
    (property "Sheetfile" "child.kicad_sch"))
  (sheet_instances
    (path "" (page "1"))
    (path "/73000000-0000-0000-0000-000000000212" (page "2"))
    (path "/73000000-0000-0000-0000-000000000213" (page "3")))
)"#;

    let child_src = r#"(kicad_sch
  (version 20231120)
  (generator "ki2")
  (uuid "73000000-0000-0000-0000-000000000220")
  (sheet
    (at 0 0)
    (size 10 10)
    (uuid "73000000-0000-0000-0000-000000000221")
    (property "Sheetname" "Grand")
    (property "Sheetfile" "grand.kicad_sch")
    (property "POP" "seed-pop-grand")
    (instances
      (project "demo"
        (path "/73000000-0000-0000-0000-000000000211/73000000-0000-0000-0000-000000000212/73000000-0000-0000-0000-000000000221"
          (page "10")
          (variant
            (name "ALT")
            (field (name "POP") (value "ALT-POP-A"))))
        (path "/73000000-0000-0000-0000-000000000211/73000000-0000-0000-0000-000000000213/73000000-0000-0000-0000-000000000221"
          (page "11")
          (variant
            (name "ALT")
            (field (name "POP") (value "ALT-POP-B")))))))
  (sheet_instances
    (path "/73000000-0000-0000-0000-000000000212" (page "2"))
    (path "/73000000-0000-0000-0000-000000000213" (page "3")))
)"#;

    let grand_src = r#"(kicad_sch
  (version 20231120)
  (generator "ki2")
  (uuid "73000000-0000-0000-0000-000000000230")
)"#;

    fs::write(&root_path, root_src).expect("write root");
    fs::write(&child_path, child_src).expect("write child");
    fs::write(&grand_path, grand_src).expect("write grand");

    let mut loaded = load_schematic_tree(&root_path).expect("load tree");
    loaded.set_current_variant(Some("ALT"));

    let child = loaded
        .schematics
        .iter()
        .find(|schematic| schematic.path.ends_with("child.kicad_sch"))
        .expect("child schematic");
    let grand_sheet = child
        .screen
        .items
        .iter()
        .find_map(|item| match item {
            SchItem::Sheet(sheet) if sheet.name() == Some("Grand") => Some(sheet),
            _ => None,
        })
        .expect("grand sheet");
    assert_eq!(
        grand_sheet
            .properties
            .iter()
            .find(|property| property.key == "POP")
            .map(|property| property.value.as_str()),
        Some("ALT-POP-A")
    );

    let second_child_path = loaded
        .sheet_paths
        .iter()
        .find(|sheet_path| {
            sheet_path.schematic_path.ends_with("child.kicad_sch")
                && sheet_path.page.as_deref() == Some("3")
        })
        .map(|sheet_path| sheet_path.instance_path.clone())
        .expect("second child path");
    assert!(loaded.set_current_sheet_path(&second_child_path));
    let child = loaded
        .schematics
        .iter()
        .find(|schematic| schematic.path.ends_with("child.kicad_sch"))
        .expect("child schematic");
    let grand_sheet = child
        .screen
        .items
        .iter()
        .find_map(|item| match item {
            SchItem::Sheet(sheet) if sheet.name() == Some("Grand") => Some(sheet),
            _ => None,
        })
        .expect("grand sheet");
    assert_eq!(
        grand_sheet
            .properties
            .iter()
            .find(|property| property.key == "POP")
            .map(|property| property.value.as_str()),
        Some("ALT-POP-B")
    );

    let _ = fs::remove_file(root_path);
    let _ = fs::remove_file(child_path);
    let _ = fs::remove_file(grand_path);
    let _ = fs::remove_dir(dir);
}

#[test]
fn modern_symbol_instances_apply_literal_tilde_value_and_footprint() {
    let dir = env::temp_dir().join(format!(
        "ki2_modern_symbol_instances_empty_payloads_{}",
        std::process::id()
    ));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).expect("create dir");
    let root_path = dir.join("root.kicad_sch");
    let child_path = dir.join("child.kicad_sch");

    let child_src = r#"(kicad_sch
  (version 20260306)
  (generator "eeschema")
  (uuid "74000000-0000-0000-0000-000000000101")
  (symbol
    (lib_id "Device:R")
    (uuid "74000000-0000-0000-0000-000000000102")
    (property "Reference" "R?")
    (property "Value" "seed")
    (property "Footprint" "seed-footprint")
    (instances
      (project "demo"
        (path "/74000000-0000-0000-0000-000000000111/74000000-0000-0000-0000-000000000112"
          (reference "R1")
          (unit 2)
          (value "~")
          (footprint "~")))))
)"#;
    let root_src = r#"(kicad_sch
  (version 20260306)
  (generator "eeschema")
  (uuid "74000000-0000-0000-0000-000000000111")
  (sheet
    (at 0 0)
    (size 10 10)
    (uuid "74000000-0000-0000-0000-000000000112")
    (property "Sheetname" "A")
    (property "Sheetfile" "child.kicad_sch"))
  (sheet_instances
    (path "" (page "1"))
    (path "/74000000-0000-0000-0000-000000000112" (page "2")))
)"#;

    fs::write(&root_path, root_src).expect("write root");
    fs::write(&child_path, child_src).expect("write child");

    let loaded = load_schematic_tree(&root_path).expect("load tree");
    let symbol = loaded
        .schematics
        .iter()
        .find(|schematic| schematic.path.ends_with("child.kicad_sch"))
        .and_then(|schematic| {
            schematic.screen.items.iter().find_map(|item| match item {
                SchItem::Symbol(symbol) => Some(symbol),
                _ => None,
            })
        })
        .expect("child symbol");

    assert_eq!(
        symbol
            .properties
            .iter()
            .find(|property| property.kind == PropertyKind::SymbolReference)
            .map(|property| property.value.as_str()),
        Some("R1")
    );
    assert_eq!(symbol.unit, Some(2));
    // upstream: for files >= 20250318 a "~" instance value is a
    //   literal tilde (SetValueFieldText), not an empty marker
    assert_eq!(
        symbol
            .properties
            .iter()
            .find(|property| property.kind == PropertyKind::SymbolValue)
            .map(|property| property.value.as_str()),
        Some("~")
    );
    assert_eq!(
        symbol
            .properties
            .iter()
            .find(|property| property.kind == PropertyKind::SymbolFootprint)
            .map(|property| property.value.as_str()),
        Some("~")
    );

    let _ = fs::remove_file(root_path);
    let _ = fs::remove_file(child_path);
    let _ = fs::remove_dir(dir);
}

#[test]
fn placed_symbols_start_with_mandatory_fields() {
    let src = r#"(kicad_sch
  (version 20260306)
  (generator "eeschema")
  (uuid "62000000-0000-0000-0000-000000000001")
  (symbol
    (lib_id "Device:R"))
)"#;
    let path = temp_schematic("placed_symbol_mandatory_fields", src);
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

    assert_eq!(symbol.properties.len(), 5);
    assert_eq!(
        symbol
            .properties
            .iter()
            .map(|property| property.kind)
            .collect::<Vec<_>>(),
        vec![
            PropertyKind::SymbolReference,
            PropertyKind::SymbolValue,
            PropertyKind::SymbolFootprint,
            PropertyKind::SymbolDatasheet,
            PropertyKind::SymbolDescription,
        ]
    );
    assert!(
        symbol
            .properties
            .iter()
            .all(|property| property.value.is_empty())
    );
    assert_eq!(symbol.prefix, "U");
    assert!(symbol.in_netlist);
    assert_eq!(symbol.unit, Some(1));
    assert_eq!(symbol.body_style, Some(1));

    let _ = fs::remove_file(path);
}

#[test]
fn later_empty_symbol_reference_clears_prefix() {
    let src = r#"(kicad_sch
  (version 20260306)
  (generator "eeschema")
  (uuid "62000000-0000-0000-0000-000000000004")
  (symbol
    (lib_id "Device:R")
    (property "Reference" "J12")
    (property "Reference" "")))"#;
    let path = temp_schematic("empty_symbol_prefix_from_reference", src);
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

    assert_eq!(symbol.prefix, "");
    assert!(symbol.in_netlist);
    assert_eq!(
        symbol
            .properties
            .iter()
            .find(|property| property.kind == PropertyKind::SymbolReference)
            .map(|property| property.value.as_str()),
        Some("")
    );

    let _ = fs::remove_file(path);
}

#[test]
fn text_box_and_table_cell_preserve_hidden_effects_state() {
    let src = r#"(kicad_sch
  (version 20260306)
  (generator "eeschema")
  (uuid "62000000-0000-0000-0000-000000000007")
  (text_box "hidden box" (at 0 0 0) (size 5 5) (effects (hide)))
  (table
    (column_count 1)
    (column_widths 5)
    (row_heights 5)
    (cells
      (table_cell "hidden cell" (at 0 0 0) (size 5 5) (effects (hide)))))
)"#;
    let path = temp_schematic("hidden_text_box_and_table_cell", src);
    let schematic = parse_schematic_file(Path::new(&path)).expect("must parse");

    let text_box = schematic
        .screen
        .items
        .iter()
        .find_map(|item| match item {
            SchItem::TextBox(text_box) => Some(text_box),
            _ => None,
        })
        .expect("text box");
    assert!(!text_box.visible);
    assert!(text_box.has_effects);
    assert!(text_box.effects.as_ref().expect("text box effects").hidden);

    let table = schematic
        .screen
        .items
        .iter()
        .find_map(|item| match item {
            SchItem::Table(table) => Some(table),
            _ => None,
        })
        .expect("table");
    let cell = table.get_cell(0, 0).expect("table cell");
    assert!(!cell.visible);
    assert!(cell.has_effects);
    assert!(cell.effects.as_ref().expect("table cell effects").hidden);

    let _ = fs::remove_file(path);
}

#[test]
fn table_without_border_or_separators_keeps_constructor_defaults() {
    let src = r#"(kicad_sch
  (version 20260306)
  (generator "eeschema")
  (uuid "62000000-0000-0000-0000-000000000008")
  (table
    (column_count 1)
    (column_widths 5)
    (row_heights 5)
    (cells
      (table_cell "c1" (at 0 0 0) (size 5 5))))
)"#;
    let path = temp_schematic("table_constructor_defaults", src);
    let schematic = parse_schematic_file(Path::new(&path)).expect("must parse");

    let table = schematic
        .screen
        .items
        .iter()
        .find_map(|item| match item {
            SchItem::Table(table) => Some(table),
            _ => None,
        })
        .expect("table");

    assert!(table.border_external);
    assert!(table.border_header);
    assert_eq!(table.border_stroke.width, Some(0.1524));
    assert_eq!(table.border_stroke.style, StrokeStyle::Default);
    assert!(table.separators_rows);
    assert!(table.separators_cols);
    assert_eq!(table.separators_stroke.width, Some(0.1524));
    assert_eq!(table.separators_stroke.style, StrokeStyle::Default);

    let _ = fs::remove_file(path);
}

// upstream: qa/tests/eeschema/test_sch_sheet_list.cpp::TestSheetListPageProperties
//   — after CLI load all sheet page numbers are empty; assigning initial
//   numbers (SCH_SHEET_LIST::SetInitialPageNumbers) is GUI-only via
//   SCH_EDIT_FRAME::OpenProjectFiles and must not happen during load.
#[test]
fn leaves_sheet_pages_empty_when_all_sheet_instance_pages_are_missing() {
    let dir = env::temp_dir().join(format!(
        "ki2_sheet_page_init_{}",
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("clock")
            .as_nanos()
    ));
    fs::create_dir_all(&dir).expect("mkdir");
    let root_path = dir.join("root.kicad_sch");
    let a_path = dir.join("a.kicad_sch");
    let b_path = dir.join("b.kicad_sch");

    let child_src = r#"(kicad_sch
  (version 20260306)
  (generator "eeschema")
  (uuid "70000000-0000-0000-0000-000000000024")
)"#;
    let root_src = r#"(kicad_sch
  (version 20260306)
  (generator "eeschema")
  (uuid "70000000-0000-0000-0000-000000000021")
  (sheet
    (uuid "70000000-0000-0000-0000-000000000022")
    (property "Sheetname" "A")
    (property "Sheetfile" "a.kicad_sch"))
  (sheet
    (uuid "70000000-0000-0000-0000-000000000023")
    (property "Sheetname" "B")
    (property "Sheetfile" "b.kicad_sch"))
)"#;

    fs::write(&root_path, root_src).expect("write root");
    fs::write(&a_path, child_src).expect("write child a");
    fs::write(&b_path, child_src).expect("write child b");

    let loaded = load_schematic_tree(&root_path).expect("load tree");

    assert_eq!(loaded.sheet_paths[0].instance_path, "");
    assert_eq!(loaded.sheet_paths[0].page, None);
    assert_eq!(
        loaded.sheet_paths[1].instance_path,
        "/70000000-0000-0000-0000-000000000021/70000000-0000-0000-0000-000000000022"
    );
    assert_eq!(loaded.sheet_paths[1].page, None);
    assert_eq!(
        loaded.sheet_paths[2].instance_path,
        "/70000000-0000-0000-0000-000000000021/70000000-0000-0000-0000-000000000023"
    );
    assert_eq!(loaded.sheet_paths[2].page, None);

    let _ = fs::remove_file(root_path);
    let _ = fs::remove_file(a_path);
    let _ = fs::remove_file(b_path);
    let _ = fs::remove_dir(dir);
}

#[test]
fn recomputes_intersheet_refs_from_loaded_sheet_paths() {
    let dir = env::temp_dir().join(format!(
        "ki2_intersheet_refs_{}",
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
  (uuid "71000000-0000-0000-0000-000000000003")
  (paper "A4")
  (global_label "VCC" (shape input) (at 10 10 0))
)"#;
    let root_src = r#"(kicad_sch
  (version 20260306)
  (generator "eeschema")
  (uuid "71000000-0000-0000-0000-000000000001")
  (paper "A4")
  (global_label "VCC"
    (shape input)
    (at 1 2 0)
    (property "Intersheet References" "stale" (id 0) (hide yes)))
  (sheet
    (at 0 0)
    (size 10 10)
    (uuid "71000000-0000-0000-0000-000000000002")
    (property "Sheetname" "Child")
    (property "Sheetfile" "child.kicad_sch"))
  (sheet_instances
    (path "" (page "2"))
    (path "/71000000-0000-0000-0000-000000000002" (page "1")))
)"#;

    fs::write(&root_path, root_src).expect("write root");
    fs::write(&child_path, child_src).expect("write child");

    let loaded = load_schematic_tree(&root_path).expect("load tree");

    let root = loaded
        .schematics
        .iter()
        .find(|schematic| schematic.path.ends_with("root.kicad_sch"))
        .expect("root schematic");
    let root_global = root
        .screen
        .items
        .iter()
        .find_map(|item| match item {
            SchItem::Label(label) if label.kind == LabelKind::Global => Some(label),
            _ => None,
        })
        .expect("root global label");
    let root_property = root_global
        .properties
        .iter()
        .find(|property| property.kind == PropertyKind::GlobalLabelIntersheetRefs)
        .expect("root intersheet refs");
    assert_eq!(root_property.value, "");
    assert_eq!(root_property.id, Some(6));
    assert_eq!(root_property.key, "Intersheet References");
    assert!(!root_property.visible);

    let child = loaded
        .schematics
        .iter()
        .find(|schematic| schematic.path.ends_with("child.kicad_sch"))
        .expect("child schematic");
    let child_global = child
        .screen
        .items
        .iter()
        .find_map(|item| match item {
            SchItem::Label(label) if label.kind == LabelKind::Global => Some(label),
            _ => None,
        })
        .expect("child global label");
    let child_property = child_global
        .properties
        .iter()
        .find(|property| property.kind == PropertyKind::GlobalLabelIntersheetRefs)
        .expect("child intersheet refs");
    assert_eq!(child_property.value, "${INTERSHEET_REFS}");
    assert_eq!(child_property.id, Some(6));
    assert_eq!(child_property.key, "Intersheet References");

    let _ = fs::remove_file(root_path);
    let _ = fs::remove_file(child_path);
    let _ = fs::remove_dir(dir);
}

#[test]
fn recomputing_intersheet_refs_preserves_explicit_visible_property_state() {
    let dir = env::temp_dir().join(format!(
        "ki2_intersheet_refs_visible_{}",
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
  (uuid "71000000-0000-0000-0000-000000000013")
  (paper "A4")
  (global_label "VCC" (shape input) (at 10 10 0))
)"#;
    let root_src = r#"(kicad_sch
  (version 20260306)
  (generator "eeschema")
  (uuid "71000000-0000-0000-0000-000000000011")
  (paper "A4")
  (global_label "VCC"
    (shape input)
    (at 1 2 0)
    (property "Intersheet References" "show" (at 8 9 0)))
  (sheet
    (at 0 0)
    (size 10 10)
    (uuid "71000000-0000-0000-0000-000000000012")
    (property "Sheetname" "Child")
    (property "Sheetfile" "child.kicad_sch"))
  (sheet_instances
    (path "" (page "2"))
    (path "/71000000-0000-0000-0000-000000000012" (page "1")))
)"#;

    fs::write(&root_path, root_src).expect("write root");
    fs::write(&child_path, child_src).expect("write child");

    let loaded = load_schematic_tree(&root_path).expect("load tree");
    let root = loaded
        .schematics
        .iter()
        .find(|schematic| schematic.path.ends_with("root.kicad_sch"))
        .expect("root schematic");
    let global = root
        .screen
        .items
        .iter()
        .find_map(|item| match item {
            SchItem::Label(label) if label.kind == LabelKind::Global => Some(label),
            _ => None,
        })
        .expect("global label");
    let property = global
        .properties
        .iter()
        .find(|property| property.kind == PropertyKind::GlobalLabelIntersheetRefs)
        .expect("intersheet refs");

    assert_eq!(property.value, "");
    assert!(!property.visible);
    assert_eq!(property.at, Some([8.0, 9.0]));

    let _ = fs::remove_file(root_path);
    let _ = fs::remove_file(child_path);
    let _ = fs::remove_dir(dir);
}

#[test]
fn recomputes_intersheet_refs_across_reused_screens() {
    let dir = env::temp_dir().join(format!(
        "ki2_intersheet_refs_reused_{}",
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
  (uuid "71000000-0000-0000-0000-000000000103")
  (paper "A4")
  (global_label "VCC" (shape input) (at 10 10 0))
)"#;
    let root_src = r#"(kicad_sch
  (version 20260306)
  (generator "eeschema")
  (uuid "71000000-0000-0000-0000-000000000101")
  (paper "A4")
  (sheet
    (at 0 0)
    (size 10 10)
    (uuid "71000000-0000-0000-0000-000000000102")
    (property "Sheetname" "A")
    (property "Sheetfile" "child.kicad_sch"))
  (sheet
    (at 20 0)
    (size 10 10)
    (uuid "71000000-0000-0000-0000-000000000104")
    (property "Sheetname" "B")
    (property "Sheetfile" "child.kicad_sch"))
  (sheet_instances
    (path "" (page "9"))
    (path "/71000000-0000-0000-0000-000000000102" (page "1"))
    (path "/71000000-0000-0000-0000-000000000104" (page "2")))
)"#;

    fs::write(&root_path, root_src).expect("write root");
    fs::write(&child_path, child_src).expect("write child");

    let mut loaded = load_schematic_tree(&root_path).expect("load tree");
    let child = loaded
        .schematics
        .iter()
        .find(|schematic| schematic.path.ends_with("child.kicad_sch"))
        .expect("child schematic");
    let global = child
        .screen
        .items
        .iter()
        .find_map(|item| match item {
            SchItem::Label(label) if label.kind == LabelKind::Global => Some(label),
            _ => None,
        })
        .expect("global label");
    let property = global
        .properties
        .iter()
        .find(|property| property.kind == PropertyKind::GlobalLabelIntersheetRefs)
        .expect("intersheet refs");

    assert_eq!(property.value, "${INTERSHEET_REFS}");

    let child_instance_path = loaded
        .sheet_paths
        .iter()
        .find(|sheet_path| {
            sheet_path.schematic_path.ends_with("child.kicad_sch")
                && !sheet_path.instance_path.is_empty()
        })
        .map(|sheet_path| sheet_path.instance_path.clone())
        .expect("child instance path");
    assert!(loaded.set_current_sheet_path(&child_instance_path));

    let child = loaded
        .schematics
        .iter()
        .find(|schematic| schematic.path.ends_with("child.kicad_sch"))
        .expect("child schematic");
    let global = child
        .screen
        .items
        .iter()
        .find_map(|item| match item {
            SchItem::Label(label) if label.kind == LabelKind::Global => Some(label),
            _ => None,
        })
        .expect("global label");
    let property = global
        .properties
        .iter()
        .find(|property| property.kind == PropertyKind::GlobalLabelIntersheetRefs)
        .expect("intersheet refs");

    assert_eq!(property.value, "${INTERSHEET_REFS}");

    let _ = fs::remove_file(root_path);
    let _ = fs::remove_file(child_path);
    let _ = fs::remove_dir(dir);
}

#[test]
fn switching_current_sheet_resets_noncurrent_intersheet_refs() {
    let dir = env::temp_dir().join(format!(
        "ki2_intersheet_refs_switch_{}",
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
  (uuid "71000000-0000-0000-0000-000000000203")
  (paper "A4")
  (global_label "VCC" (shape input) (at 10 10 0))
)"#;
    let root_src = r#"(kicad_sch
  (version 20260306)
  (generator "eeschema")
  (uuid "71000000-0000-0000-0000-000000000201")
  (paper "A4")
  (global_label "VCC" (shape input) (at 1 2 0))
  (sheet
    (at 0 0)
    (size 10 10)
    (uuid "71000000-0000-0000-0000-000000000202")
    (property "Sheetname" "Child")
    (property "Sheetfile" "child.kicad_sch"))
  (sheet_instances
    (path "" (page "9"))
    (path "/71000000-0000-0000-0000-000000000202" (page "1")))
)"#;

    fs::write(&root_path, root_src).expect("write root");
    fs::write(&child_path, child_src).expect("write child");

    let mut loaded = load_schematic_tree(&root_path).expect("load tree");
    let child_instance_path = loaded
        .sheet_paths
        .iter()
        .find(|sheet_path| {
            sheet_path.schematic_path.ends_with("child.kicad_sch")
                && !sheet_path.instance_path.is_empty()
        })
        .map(|sheet_path| sheet_path.instance_path.clone())
        .expect("child instance path");
    assert!(loaded.set_current_sheet_path(&child_instance_path));
    assert!(loaded.set_current_sheet_path(""));

    let child = loaded
        .schematics
        .iter()
        .find(|schematic| schematic.path.ends_with("child.kicad_sch"))
        .expect("child schematic");
    let global = child
        .screen
        .items
        .iter()
        .find_map(|item| match item {
            SchItem::Label(label) if label.kind == LabelKind::Global => Some(label),
            _ => None,
        })
        .expect("global label");
    let property = global
        .properties
        .iter()
        .find(|property| property.kind == PropertyKind::GlobalLabelIntersheetRefs)
        .expect("intersheet refs");

    assert_eq!(property.value, "${INTERSHEET_REFS}");

    let _ = fs::remove_file(root_path);
    let _ = fs::remove_file(child_path);
    let _ = fs::remove_dir(dir);
}

#[test]
fn project_setting_hides_current_sheet_intersheet_refs() {
    let dir = env::temp_dir().join(format!(
        "ki2_intersheet_refs_project_setting_{}",
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("clock")
            .as_nanos()
    ));
    fs::create_dir_all(&dir).expect("mkdir");
    let root_path = dir.join("root.kicad_sch");
    let project_path = dir.join("root.kicad_pro");

    let root_src = r#"(kicad_sch
  (version 20260306)
  (generator "eeschema")
  (uuid "71000000-0000-0000-0000-000000000301")
  (paper "A4")
  (global_label "VCC" (shape input) (at 1 2 0))
)"#;
    let project_src = r#"{
  "meta": { "version": 2 },
  "drawing": { "intersheets_ref_show": false }
}"#;

    fs::write(&root_path, root_src).expect("write root");
    fs::write(&project_path, project_src).expect("write project");

    let loaded = load_schematic_tree(&root_path).expect("load tree");
    let root = loaded
        .schematics
        .iter()
        .find(|schematic| schematic.path.ends_with("root.kicad_sch"))
        .expect("root schematic");
    let global = root
        .screen
        .items
        .iter()
        .find_map(|item| match item {
            SchItem::Label(label) if label.kind == LabelKind::Global => Some(label),
            _ => None,
        })
        .expect("global label");
    let property = global
        .properties
        .iter()
        .find(|property| property.kind == PropertyKind::GlobalLabelIntersheetRefs)
        .expect("intersheet refs");

    assert_eq!(property.value, "${INTERSHEET_REFS}");
    assert!(!property.visible);
    assert_eq!(property.at, Some([1.0, 2.0]));

    let _ = fs::remove_file(root_path);
    let _ = fs::remove_file(project_path);
    let _ = fs::remove_dir(dir);
}

#[test]
fn project_setting_excludes_current_page_from_intersheet_refs() {
    let dir = env::temp_dir().join(format!(
        "ki2_intersheet_refs_own_page_{}",
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("clock")
            .as_nanos()
    ));
    fs::create_dir_all(&dir).expect("mkdir");
    let root_path = dir.join("root.kicad_sch");
    let child_path = dir.join("child.kicad_sch");
    let project_path = dir.join("root.kicad_pro");

    let child_src = r#"(kicad_sch
  (version 20260306)
  (generator "eeschema")
  (uuid "71000000-0000-0000-0000-000000000313")
  (paper "A4")
  (global_label "VCC" (shape input) (at 10 10 0))
)"#;
    let root_src = r#"(kicad_sch
  (version 20260306)
  (generator "eeschema")
  (uuid "71000000-0000-0000-0000-000000000311")
  (paper "A4")
  (global_label "VCC" (shape input) (at 1 2 0))
  (sheet
    (at 0 0)
    (size 10 10)
    (uuid "71000000-0000-0000-0000-000000000312")
    (property "Sheetname" "Child")
    (property "Sheetfile" "child.kicad_sch"))
  (sheet_instances
    (path "" (page "2"))
    (path "/71000000-0000-0000-0000-000000000312" (page "1")))
)"#;
    let project_src = r#"{
  "meta": { "version": 2 },
  "drawing": {
    "intersheets_ref_show": true,
    "intersheets_ref_own_page": false
  }
}"#;

    fs::write(&root_path, root_src).expect("write root");
    fs::write(&child_path, child_src).expect("write child");
    fs::write(&project_path, project_src).expect("write project");

    let mut loaded = load_schematic_tree(&root_path).expect("load tree");
    let root = loaded
        .schematics
        .iter()
        .find(|schematic| schematic.path.ends_with("root.kicad_sch"))
        .expect("root schematic");
    let root_global = root
        .screen
        .items
        .iter()
        .find_map(|item| match item {
            SchItem::Label(label) if label.kind == LabelKind::Global => Some(label),
            _ => None,
        })
        .expect("root global label");
    let root_property = root_global
        .properties
        .iter()
        .find(|property| property.kind == PropertyKind::GlobalLabelIntersheetRefs)
        .expect("root intersheet refs");
    assert_eq!(root_property.value, "[1]");

    let child_instance_path = loaded
        .sheet_paths
        .iter()
        .find(|sheet_path| {
            sheet_path.schematic_path.ends_with("child.kicad_sch")
                && !sheet_path.instance_path.is_empty()
        })
        .map(|sheet_path| sheet_path.instance_path.clone())
        .expect("child instance path");
    assert!(loaded.set_current_sheet_path(&child_instance_path));

    let child = loaded
        .schematics
        .iter()
        .find(|schematic| schematic.path.ends_with("child.kicad_sch"))
        .expect("child schematic");
    let child_global = child
        .screen
        .items
        .iter()
        .find_map(|item| match item {
            SchItem::Label(label) if label.kind == LabelKind::Global => Some(label),
            _ => None,
        })
        .expect("child global label");
    let child_property = child_global
        .properties
        .iter()
        .find(|property| property.kind == PropertyKind::GlobalLabelIntersheetRefs)
        .expect("child intersheet refs");
    assert_eq!(child_property.value, "[2]");

    let _ = fs::remove_file(root_path);
    let _ = fs::remove_file(child_path);
    let _ = fs::remove_file(project_path);
    let _ = fs::remove_dir(dir);
}

#[test]
fn project_settings_format_current_sheet_intersheet_refs() {
    let dir = env::temp_dir().join(format!(
        "ki2_intersheet_refs_formatting_{}",
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("clock")
            .as_nanos()
    ));
    fs::create_dir_all(&dir).expect("mkdir");
    let root_path = dir.join("root.kicad_sch");
    let child_a_path = dir.join("child_a.kicad_sch");
    let child_b_path = dir.join("child_b.kicad_sch");
    let project_path = dir.join("root.kicad_pro");

    let child_src = |uuid: &str| {
        format!(
            r#"(kicad_sch
  (version 20260306)
  (generator "eeschema")
  (uuid "{uuid}")
  (paper "A4")
  (global_label "VCC" (shape input) (at 10 10 0))
)"#
        )
    };
    let root_src = r#"(kicad_sch
  (version 20260306)
  (generator "eeschema")
  (uuid "71000000-0000-0000-0000-000000000321")
  (paper "A4")
  (global_label "VCC" (shape input) (at 1 2 0))
  (sheet
    (at 0 0)
    (size 10 10)
    (uuid "71000000-0000-0000-0000-000000000322")
    (property "Sheetname" "A")
    (property "Sheetfile" "child_a.kicad_sch"))
  (sheet
    (at 20 0)
    (size 10 10)
    (uuid "71000000-0000-0000-0000-000000000323")
    (property "Sheetname" "B")
    (property "Sheetfile" "child_b.kicad_sch"))
  (sheet_instances
    (path "" (page "1"))
    (path "/71000000-0000-0000-0000-000000000322" (page "2"))
    (path "/71000000-0000-0000-0000-000000000323" (page "3")))
)"#;
    let project_src = r#"{
  "meta": { "version": 2 },
  "drawing": {
    "intersheets_ref_show": true,
    "intersheets_ref_short": true,
    "intersheets_ref_prefix": "@",
    "intersheets_ref_suffix": "!"
  }
}"#;

    fs::write(&root_path, root_src).expect("write root");
    fs::write(
        &child_a_path,
        child_src("71000000-0000-0000-0000-000000000324"),
    )
    .expect("write child a");
    fs::write(
        &child_b_path,
        child_src("71000000-0000-0000-0000-000000000325"),
    )
    .expect("write child b");
    fs::write(&project_path, project_src).expect("write project");

    let loaded = load_schematic_tree(&root_path).expect("load tree");
    let root = loaded
        .schematics
        .iter()
        .find(|schematic| schematic.path.ends_with("root.kicad_sch"))
        .expect("root schematic");
    let root_global = root
        .screen
        .items
        .iter()
        .find_map(|item| match item {
            SchItem::Label(label) if label.kind == LabelKind::Global => Some(label),
            _ => None,
        })
        .expect("root global label");
    let root_property = root_global
        .properties
        .iter()
        .find(|property| property.kind == PropertyKind::GlobalLabelIntersheetRefs)
        .expect("root intersheet refs");

    assert_eq!(root_property.value, "@1..3!");
    assert!(root_property.visible);
    assert_ne!(root_property.at, Some(root_global.at));

    let _ = fs::remove_file(root_path);
    let _ = fs::remove_file(child_a_path);
    let _ = fs::remove_file(child_b_path);
    let _ = fs::remove_file(project_path);
    let _ = fs::remove_dir(dir);
}

#[test]
fn intersheet_refs_group_global_labels_by_shown_sheet_text() {
    let dir = env::temp_dir().join(format!(
        "ki2_intersheet_refs_shown_text_{}",
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("clock")
            .as_nanos()
    ));
    fs::create_dir_all(&dir).expect("mkdir");
    let root_path = dir.join("root.kicad_sch");
    let child_path = dir.join("child.kicad_sch");
    let project_path = dir.join("root.kicad_pro");

    let child_src = r#"(kicad_sch
  (version 20260306)
  (generator "eeschema")
  (uuid "71000000-0000-0000-0000-000000000333")
  (paper "A4")
  (global_label "${SHEETNAME}" (shape input) (at 10 10 0))
)"#;
    let root_src = r#"(kicad_sch
  (version 20260306)
  (generator "eeschema")
  (uuid "71000000-0000-0000-0000-000000000331")
  (paper "A4")
  (sheet
    (at 0 0)
    (size 10 10)
    (uuid "71000000-0000-0000-0000-000000000332")
    (property "Sheetname" "A")
    (property "Sheetfile" "child.kicad_sch"))
  (sheet
    (at 20 0)
    (size 10 10)
    (uuid "71000000-0000-0000-0000-000000000334")
    (property "Sheetname" "B")
    (property "Sheetfile" "child.kicad_sch"))
  (sheet_instances
    (path "" (page "1"))
    (path "/71000000-0000-0000-0000-000000000332" (page "2"))
    (path "/71000000-0000-0000-0000-000000000334" (page "3")))
)"#;
    let project_src = r#"{
  "meta": { "version": 2 },
  "drawing": { "intersheets_ref_show": true }
}"#;

    fs::write(&root_path, root_src).expect("write root");
    fs::write(&child_path, child_src).expect("write child");
    fs::write(&project_path, project_src).expect("write project");

    let mut loaded = load_schematic_tree(&root_path).expect("load tree");
    assert_eq!(
        loaded.intersheet_ref_pages_by_label.get("A"),
        Some(&BTreeSet::from([2]))
    );
    assert_eq!(
        loaded.intersheet_ref_pages_by_label.get("B"),
        Some(&BTreeSet::from([3]))
    );
    assert!(
        !loaded
            .intersheet_ref_pages_by_label
            .contains_key("${SHEETNAME}")
    );

    let child_a_instance_path = loaded
        .sheet_paths
        .iter()
        .find(|sheet_path| {
            sheet_path.schematic_path.ends_with("child.kicad_sch")
                && sheet_path.sheet_name.as_deref() == Some("A")
        })
        .map(|sheet_path| sheet_path.instance_path.clone())
        .expect("child A instance path");
    let child_b_instance_path = loaded
        .sheet_paths
        .iter()
        .find(|sheet_path| {
            sheet_path.schematic_path.ends_with("child.kicad_sch")
                && sheet_path.sheet_name.as_deref() == Some("B")
        })
        .map(|sheet_path| sheet_path.instance_path.clone())
        .expect("child B instance path");
    assert!(loaded.set_current_sheet_path(&child_a_instance_path));

    let child = loaded
        .schematics
        .iter()
        .find(|schematic| schematic.path.ends_with("child.kicad_sch"))
        .expect("child schematic");
    let child_global = child
        .screen
        .items
        .iter()
        .find_map(|item| match item {
            SchItem::Label(label) if label.kind == LabelKind::Global => Some(label),
            _ => None,
        })
        .expect("child global label");
    let child_property = child_global
        .properties
        .iter()
        .find(|property| property.kind == PropertyKind::GlobalLabelIntersheetRefs)
        .expect("child intersheet refs");
    assert_eq!(child_property.value, "[2]");

    assert!(loaded.set_current_sheet_path(&child_b_instance_path));
    let child = loaded
        .schematics
        .iter()
        .find(|schematic| schematic.path.ends_with("child.kicad_sch"))
        .expect("child schematic");
    let child_global = child
        .screen
        .items
        .iter()
        .find_map(|item| match item {
            SchItem::Label(label) if label.kind == LabelKind::Global => Some(label),
            _ => None,
        })
        .expect("child global label");
    let child_property = child_global
        .properties
        .iter()
        .find(|property| property.kind == PropertyKind::GlobalLabelIntersheetRefs)
        .expect("child intersheet refs");
    assert_eq!(child_property.value, "[3]");

    let _ = fs::remove_file(root_path);
    let _ = fs::remove_file(child_path);
    let _ = fs::remove_file(project_path);
    let _ = fs::remove_dir(dir);
}

#[test]
fn intersheet_refs_group_global_labels_by_cross_referenced_symbol_field() {
    let dir = env::temp_dir().join(format!(
        "ki2_intersheet_refs_cross_ref_symbol_field_{}",
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("clock")
            .as_nanos()
    ));
    fs::create_dir_all(&dir).expect("mkdir");
    let root_path = dir.join("root.kicad_sch");
    let child_path = dir.join("child.kicad_sch");
    let project_path = dir.join("root.kicad_pro");

    let child_src = r#"(kicad_sch
  (version 20260306)
  (generator "eeschema")
  (uuid "71100000-0000-0000-0000-000000000333")
  (paper "A4")
  (symbol
    (lib_id "Device:R")
    (uuid "71100000-0000-0000-0000-000000000336")
    (instances
      (project "demo"
        (path "/71100000-0000-0000-0000-000000000331/71100000-0000-0000-0000-000000000332"
          (reference "R1")
          (value "10k"))
        (path "/71100000-0000-0000-0000-000000000331/71100000-0000-0000-0000-000000000334"
          (reference "R1")
          (value "22k")))))
  (global_label "${R1:VALUE}" (shape input) (at 10 10 0))
)"#;
    let root_src = r#"(kicad_sch
  (version 20260306)
  (generator "eeschema")
  (uuid "71100000-0000-0000-0000-000000000331")
  (paper "A4")
  (sheet
    (at 0 0)
    (size 10 10)
    (uuid "71100000-0000-0000-0000-000000000332")
    (property "Sheetname" "A")
    (property "Sheetfile" "child.kicad_sch"))
  (sheet
    (at 20 0)
    (size 10 10)
    (uuid "71100000-0000-0000-0000-000000000334")
    (property "Sheetname" "B")
    (property "Sheetfile" "child.kicad_sch"))
  (sheet_instances
    (path "" (page "1"))
    (path "/71100000-0000-0000-0000-000000000332" (page "2"))
    (path "/71100000-0000-0000-0000-000000000334" (page "3")))
)"#;
    let project_src = r#"{
  "meta": { "version": 2 },
  "drawing": { "intersheets_ref_show": true }
}"#;

    fs::write(&root_path, root_src).expect("write root");
    fs::write(&child_path, child_src).expect("write child");
    fs::write(&project_path, project_src).expect("write project");

    let mut loaded = load_schematic_tree(&root_path).expect("load tree");
    // upstream: ${R1:VALUE} resolves through the shared field text
    //   (parser last-instance-wins), so both occurrences group under
    //   "22k" (native kicad-cli netlist probe: both values 22k)
    assert!(!loaded.intersheet_ref_pages_by_label.contains_key("10k"));
    assert_eq!(
        loaded.intersheet_ref_pages_by_label.get("22k"),
        Some(&BTreeSet::from([2, 3]))
    );
    assert!(
        !loaded
            .intersheet_ref_pages_by_label
            .contains_key("${R1:VALUE}")
    );

    let child_a_instance_path = loaded
        .sheet_paths
        .iter()
        .find(|sheet_path| {
            sheet_path.schematic_path.ends_with("child.kicad_sch")
                && sheet_path.sheet_name.as_deref() == Some("A")
        })
        .map(|sheet_path| sheet_path.instance_path.clone())
        .expect("child A instance path");
    let child_b_instance_path = loaded
        .sheet_paths
        .iter()
        .find(|sheet_path| {
            sheet_path.schematic_path.ends_with("child.kicad_sch")
                && sheet_path.sheet_name.as_deref() == Some("B")
        })
        .map(|sheet_path| sheet_path.instance_path.clone())
        .expect("child B instance path");
    assert!(loaded.set_current_sheet_path(&child_a_instance_path));

    let child = loaded
        .schematics
        .iter()
        .find(|schematic| schematic.path.ends_with("child.kicad_sch"))
        .expect("child schematic");
    let child_global = child
        .screen
        .items
        .iter()
        .find_map(|item| match item {
            SchItem::Label(label) if label.kind == LabelKind::Global => Some(label),
            _ => None,
        })
        .expect("child global label");
    let child_property = child_global
        .properties
        .iter()
        .find(|property| property.kind == PropertyKind::GlobalLabelIntersheetRefs)
        .expect("child intersheet refs");
    assert_eq!(child_property.value, "[2,3]");

    assert!(loaded.set_current_sheet_path(&child_b_instance_path));
    let child = loaded
        .schematics
        .iter()
        .find(|schematic| schematic.path.ends_with("child.kicad_sch"))
        .expect("child schematic");
    let child_global = child
        .screen
        .items
        .iter()
        .find_map(|item| match item {
            SchItem::Label(label) if label.kind == LabelKind::Global => Some(label),
            _ => None,
        })
        .expect("child global label");
    let child_property = child_global
        .properties
        .iter()
        .find(|property| property.kind == PropertyKind::GlobalLabelIntersheetRefs)
        .expect("child intersheet refs");
    assert_eq!(child_property.value, "[2,3]");

    let _ = fs::remove_file(root_path);
    let _ = fs::remove_file(child_path);
    let _ = fs::remove_file(project_path);
    let _ = fs::remove_dir(dir);
}

#[test]
fn intersheet_refs_group_global_labels_by_parent_symbol_reference() {
    let dir = env::temp_dir().join(format!(
        "ki2_intersheet_refs_parent_symbol_ref_{}",
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("clock")
            .as_nanos()
    ));
    fs::create_dir_all(&dir).expect("mkdir");
    let root_path = dir.join("root.kicad_sch");
    let child_path = dir.join("child.kicad_sch");
    let project_path = dir.join("root.kicad_pro");

    let child_src = r#"(kicad_sch
  (version 20260306)
  (generator "eeschema")
  (uuid "71200000-0000-0000-0000-000000000333")
  (paper "A4")
  (symbol
    (lib_id "Device:R")
    (uuid "71200000-0000-0000-0000-000000000336")
    (instances
      (project "demo"
        (path "/71200000-0000-0000-0000-000000000331/71200000-0000-0000-0000-000000000332"
          (reference "R1A")
          (value "10k"))
        (path "/71200000-0000-0000-0000-000000000331/71200000-0000-0000-0000-000000000334"
          (reference "R1B")
          (value "22k")))))
  (global_label "${R1:VALUE}" (shape input) (at 10 10 0))
)"#;
    let root_src = r#"(kicad_sch
  (version 20260306)
  (generator "eeschema")
  (uuid "71200000-0000-0000-0000-000000000331")
  (paper "A4")
  (sheet
    (at 0 0)
    (size 10 10)
    (uuid "71200000-0000-0000-0000-000000000332")
    (property "Sheetname" "A")
    (property "Sheetfile" "child.kicad_sch"))
  (sheet
    (at 20 0)
    (size 10 10)
    (uuid "71200000-0000-0000-0000-000000000334")
    (property "Sheetname" "B")
    (property "Sheetfile" "child.kicad_sch"))
  (sheet_instances
    (path "" (page "1"))
    (path "/71200000-0000-0000-0000-000000000332" (page "2"))
    (path "/71200000-0000-0000-0000-000000000334" (page "3")))
)"#;
    let project_src = r#"{
  "meta": { "version": 2 },
  "drawing": { "intersheets_ref_show": true }
}"#;

    fs::write(&root_path, root_src).expect("write root");
    fs::write(&child_path, child_src).expect("write child");
    fs::write(&project_path, project_src).expect("write project");

    let loaded = load_schematic_tree(&root_path).expect("load tree");
    // upstream: ${R1:VALUE} resolves through the shared field text
    //   (parser last-instance-wins), so both occurrences group under
    //   "22k" (native kicad-cli netlist probe: both values 22k)
    assert!(!loaded.intersheet_ref_pages_by_label.contains_key("10k"));
    assert_eq!(
        loaded.intersheet_ref_pages_by_label.get("22k"),
        Some(&BTreeSet::from([2, 3]))
    );
    assert!(
        !loaded
            .intersheet_ref_pages_by_label
            .contains_key("${R1:VALUE}")
    );

    let _ = fs::remove_file(root_path);
    let _ = fs::remove_file(child_path);
    let _ = fs::remove_file(project_path);
    let _ = fs::remove_dir(dir);
}

#[test]
fn intersheet_refs_mark_unknown_cross_references() {
    let dir = env::temp_dir().join(format!(
        "ki2_intersheet_refs_unknown_cross_ref_{}",
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("clock")
            .as_nanos()
    ));
    fs::create_dir_all(&dir).expect("mkdir");
    let root_path = dir.join("root.kicad_sch");
    let child_path = dir.join("child.kicad_sch");
    let project_path = dir.join("root.kicad_pro");

    let child_src = r#"(kicad_sch
  (version 20260306)
  (generator "eeschema")
  (uuid "71300000-0000-0000-0000-000000000333")
  (paper "A4")
  (global_label "${R9:VALUE}" (shape input) (at 10 10 0))
)"#;
    let root_src = r#"(kicad_sch
  (version 20260306)
  (generator "eeschema")
  (uuid "71300000-0000-0000-0000-000000000331")
  (paper "A4")
  (sheet
    (at 0 0)
    (size 10 10)
    (uuid "71300000-0000-0000-0000-000000000332")
    (property "Sheetname" "A")
    (property "Sheetfile" "child.kicad_sch"))
  (sheet_instances
    (path "" (page "1"))
    (path "/71300000-0000-0000-0000-000000000332" (page "2")))
)"#;
    let project_src = r#"{
  "meta": { "version": 2 },
  "drawing": { "intersheets_ref_show": true }
}"#;

    fs::write(&root_path, root_src).expect("write root");
    fs::write(&child_path, child_src).expect("write child");
    fs::write(&project_path, project_src).expect("write project");

    let loaded = load_schematic_tree(&root_path).expect("load tree");
    // upstream: SCHEMATIC::ResolveCrossReference — a reference-designator
    //   search that finds no symbol shows "<Unresolved: REF>" ("<Unknown
    //   reference: REF>" is reserved for KIID-path references resolving to
    //   a non-symbol/non-sheet item)
    assert_eq!(
        loaded.intersheet_ref_pages_by_label.get("<Unresolved: R9>"),
        Some(&BTreeSet::from([2]))
    );
    assert!(
        !loaded
            .intersheet_ref_pages_by_label
            .contains_key("${R9:VALUE}")
    );

    let _ = fs::remove_file(root_path);
    let _ = fs::remove_file(child_path);
    let _ = fs::remove_file(project_path);
    let _ = fs::remove_dir(dir);
}

#[test]
fn intersheet_refs_group_global_labels_by_net_name() {
    let dir = env::temp_dir().join(format!(
        "ki2_intersheet_refs_net_name_{}",
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("clock")
            .as_nanos()
    ));
    fs::create_dir_all(&dir).expect("mkdir");
    let root_path = dir.join("root.kicad_sch");
    let child_path = dir.join("child.kicad_sch");
    let project_path = dir.join("root.kicad_pro");

    let child_src = r#"(kicad_sch
  (version 20260306)
  (generator "eeschema")
  (uuid "71400000-0000-0000-0000-000000000333")
  (paper "A4")
  (label "${SHEETNAME}" (at 0 0 0))
  (wire (pts (xy 0 0) (xy 10 0)))
  (global_label "${NET_NAME}" (shape input) (at 10 0 0))
)"#;
    let root_src = r#"(kicad_sch
  (version 20260306)
  (generator "eeschema")
  (uuid "71400000-0000-0000-0000-000000000331")
  (paper "A4")
  (sheet
    (at 0 0)
    (size 10 10)
    (uuid "71400000-0000-0000-0000-000000000332")
    (property "Sheetname" "A")
    (property "Sheetfile" "child.kicad_sch"))
  (sheet
    (at 20 0)
    (size 10 10)
    (uuid "71400000-0000-0000-0000-000000000334")
    (property "Sheetname" "B")
    (property "Sheetfile" "child.kicad_sch"))
  (sheet_instances
    (path "" (page "1"))
    (path "/71400000-0000-0000-0000-000000000332" (page "2"))
    (path "/71400000-0000-0000-0000-000000000334" (page "3")))
)"#;
    let project_src = r#"{
  "meta": { "version": 2 },
  "drawing": { "intersheets_ref_show": true }
}"#;

    fs::write(&root_path, root_src).expect("write root");
    fs::write(&child_path, child_src).expect("write child");
    fs::write(&project_path, project_src).expect("write project");

    let mut loaded = load_schematic_tree(&root_path).expect("load tree");
    // upstream: the child-sheet ${NET_NAME} global resolves "" at
    //   driver-naming time (current-sheet Connection() miss) and wins
    //   over the local label, merging both occurrences under "<NO NET>"
    //   (verified against kicad-cli 10.0.0 netlist export).
    assert_eq!(
        loaded.intersheet_ref_pages_by_label.get("<NO NET>"),
        Some(&BTreeSet::from([2, 3]))
    );
    assert!(
        !loaded
            .intersheet_ref_pages_by_label
            .contains_key("${NET_NAME}")
    );

    let child_a_instance_path = loaded
        .sheet_paths
        .iter()
        .find(|sheet_path| {
            sheet_path.schematic_path.ends_with("child.kicad_sch")
                && sheet_path.sheet_name.as_deref() == Some("A")
        })
        .map(|sheet_path| sheet_path.instance_path.clone())
        .expect("child A instance path");
    let child_b_instance_path = loaded
        .sheet_paths
        .iter()
        .find(|sheet_path| {
            sheet_path.schematic_path.ends_with("child.kicad_sch")
                && sheet_path.sheet_name.as_deref() == Some("B")
        })
        .map(|sheet_path| sheet_path.instance_path.clone())
        .expect("child B instance path");
    assert!(loaded.set_current_sheet_path(&child_a_instance_path));

    let child = loaded
        .schematics
        .iter()
        .find(|schematic| schematic.path.ends_with("child.kicad_sch"))
        .expect("child schematic");
    let child_global = child
        .screen
        .items
        .iter()
        .find_map(|item| match item {
            SchItem::Label(label)
                if label.kind == LabelKind::Global && label.text == "${NET_NAME}" =>
            {
                Some(label)
            }
            _ => None,
        })
        .expect("child global label");
    let child_property = child_global
        .properties
        .iter()
        .find(|property| property.kind == PropertyKind::GlobalLabelIntersheetRefs)
        .expect("child intersheet refs");
    assert_eq!(child_property.value, "[2,3]");

    assert!(loaded.set_current_sheet_path(&child_b_instance_path));
    let child = loaded
        .schematics
        .iter()
        .find(|schematic| schematic.path.ends_with("child.kicad_sch"))
        .expect("child schematic");
    let child_global = child
        .screen
        .items
        .iter()
        .find_map(|item| match item {
            SchItem::Label(label)
                if label.kind == LabelKind::Global && label.text == "${NET_NAME}" =>
            {
                Some(label)
            }
            _ => None,
        })
        .expect("child global label");
    let child_property = child_global
        .properties
        .iter()
        .find(|property| property.kind == PropertyKind::GlobalLabelIntersheetRefs)
        .expect("child intersheet refs");
    assert_eq!(child_property.value, "[2,3]");

    let _ = fs::remove_file(root_path);
    let _ = fs::remove_file(child_path);
    let _ = fs::remove_file(project_path);
    let _ = fs::remove_dir(dir);
}

#[test]
fn intersheet_refs_group_global_labels_by_sheet_pin_name() {
    let dir = env::temp_dir().join(format!(
        "ki2_intersheet_refs_sheet_pin_net_name_{}",
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("clock")
            .as_nanos()
    ));
    fs::create_dir_all(&dir).expect("mkdir");
    let root_path = dir.join("root.kicad_sch");
    let child_path = dir.join("child.kicad_sch");
    let project_path = dir.join("root.kicad_pro");

    let child_src = r#"(kicad_sch
  (version 20260306)
  (generator "eeschema")
  (uuid "71450000-0000-0000-0000-000000000999")
  (paper "A4"))"#;
    let root_src = r#"(kicad_sch
  (version 20260306)
  (generator "eeschema")
  (uuid "71450000-0000-0000-0000-000000000001")
  (paper "A4")
  (sheet
    (at 0 0)
    (size 10 10)
    (uuid "71450000-0000-0000-0000-000000000002")
    (property "Sheetname" "A")
    (property "Sheetfile" "child.kicad_sch")
    (pin "OUT_A" output (at 10 5 0)))
  (wire (pts (xy 10 5) (xy 20 5)))
  (global_label "${NET_NAME}" (shape input) (at 20 5 0))
  (sheet
    (at 0 20)
    (size 10 10)
    (uuid "71450000-0000-0000-0000-000000000003")
    (property "Sheetname" "B")
    (property "Sheetfile" "child.kicad_sch")
    (pin "OUT_B" output (at 10 25 0)))
  (wire (pts (xy 10 25) (xy 20 25)))
  (global_label "${NET_NAME}" (shape input) (at 20 25 0))
  (sheet_instances
    (path "" (page "1"))
    (path "/71450000-0000-0000-0000-000000000002" (page "2"))
    (path "/71450000-0000-0000-0000-000000000003" (page "3"))))"#;
    let project_src = r#"{
  "meta": { "version": 2 },
  "drawing": { "intersheets_ref_show": true }
}"#;

    fs::write(&root_path, root_src).expect("write root");
    fs::write(&child_path, child_src).expect("write child");
    fs::write(&project_path, project_src).expect("write project");

    let loaded = load_schematic_tree(&root_path).expect("load tree");
    // upstream: the root ${NET_NAME} globals resolve "<NO NET>" at
    //   driver-naming time (just-Reset connection) and outrank the
    //   sheet pins, merging both root wires under "<NO NET>"
    //   (verified against kicad-cli 10.0.0 netlist export).
    assert!(
        loaded
            .intersheet_ref_pages_by_label
            .contains_key("<NO NET>"),
        "{:?}",
        loaded.intersheet_ref_pages_by_label
    );
    assert!(
        !loaded
            .intersheet_ref_pages_by_label
            .contains_key("${NET_NAME}")
    );

    let _ = fs::remove_file(root_path);
    let _ = fs::remove_file(child_path);
    let _ = fs::remove_file(project_path);
    let _ = fs::remove_dir(dir);
}

#[test]
fn intersheet_refs_group_global_labels_by_short_net_name() {
    let dir = env::temp_dir().join(format!(
        "ki2_intersheet_refs_short_net_name_{}",
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("clock")
            .as_nanos()
    ));
    fs::create_dir_all(&dir).expect("mkdir");
    let root_path = dir.join("root.kicad_sch");
    let child_path = dir.join("child.kicad_sch");
    let project_path = dir.join("root.kicad_pro");

    let child_src = r#"(kicad_sch
  (version 20260306)
  (generator "eeschema")
  (uuid "71500000-0000-0000-0000-000000000333")
  (paper "A4")
  (label "${SHEETNAME}" (at 0 0 0))
  (wire (pts (xy 0 0) (xy 10 0)))
  (global_label "${SHORT_NET_NAME}" (shape input) (at 10 0 0))
)"#;
    let root_src = r#"(kicad_sch
  (version 20260306)
  (generator "eeschema")
  (uuid "71500000-0000-0000-0000-000000000331")
  (paper "A4")
  (sheet
    (at 0 0)
    (size 10 10)
    (uuid "71500000-0000-0000-0000-000000000332")
    (property "Sheetname" "A")
    (property "Sheetfile" "child.kicad_sch"))
  (sheet
    (at 20 0)
    (size 10 10)
    (uuid "71500000-0000-0000-0000-000000000334")
    (property "Sheetname" "B")
    (property "Sheetfile" "child.kicad_sch"))
  (sheet_instances
    (path "" (page "1"))
    (path "/71500000-0000-0000-0000-000000000332" (page "2"))
    (path "/71500000-0000-0000-0000-000000000334" (page "3")))
)"#;
    let project_src = r#"{
  "meta": { "version": 2 },
  "drawing": { "intersheets_ref_show": true }
}"#;

    fs::write(&root_path, root_src).expect("write root");
    fs::write(&child_path, child_src).expect("write child");
    fs::write(&project_path, project_src).expect("write project");

    let loaded = load_schematic_tree(&root_path).expect("load tree");
    // upstream: the child-sheet ${SHORT_NET_NAME} global resolves ""
    //   at driver-naming time (LocalName() of the missed/reset
    //   connection) and wins over the local label, merging both
    //   occurrences under "<NO NET>" (verified against kicad-cli
    //   10.0.0 netlist export); post-graph shown text likewise reads
    //   the final connection LocalName "", so both occurrences group
    //   under the "" key.
    assert_eq!(
        loaded.intersheet_ref_pages_by_label.get(""),
        Some(&BTreeSet::from([2, 3])),
        "{:?}",
        loaded.intersheet_ref_pages_by_label
    );
    assert!(
        !loaded
            .intersheet_ref_pages_by_label
            .contains_key("${SHORT_NET_NAME}")
    );

    let _ = fs::remove_file(root_path);
    let _ = fs::remove_file(child_path);
    let _ = fs::remove_file(project_path);
    let _ = fs::remove_dir(dir);
}

#[test]
fn intersheet_refs_group_global_labels_by_net_class() {
    let dir = env::temp_dir().join(format!(
        "ki2_intersheet_refs_net_class_{}",
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("clock")
            .as_nanos()
    ));
    fs::create_dir_all(&dir).expect("mkdir");
    let root_path = dir.join("root.kicad_sch");
    let child_path = dir.join("child.kicad_sch");
    let project_path = dir.join("root.kicad_pro");

    let child_src = r#"(kicad_sch
  (version 20260306)
  (generator "eeschema")
  (uuid "71600000-0000-0000-0000-000000000333")
  (paper "A4")
  (label "${SHEETNAME}" (at 0 0 0))
  (wire (pts (xy 0 0) (xy 10 0)))
  (directive_label "D" (shape dot) (at 5 0 0)
    (property "Netclass" "${SHEETNAME}"))
  (global_label "${NET_CLASS}" (shape input) (at 10 0 0))
)"#;
    let root_src = r#"(kicad_sch
  (version 20260306)
  (generator "eeschema")
  (uuid "71600000-0000-0000-0000-000000000331")
  (paper "A4")
  (sheet
    (at 0 0)
    (size 10 10)
    (uuid "71600000-0000-0000-0000-000000000332")
    (property "Sheetname" "A")
    (property "Sheetfile" "child.kicad_sch"))
  (sheet
    (at 20 0)
    (size 10 10)
    (uuid "71600000-0000-0000-0000-000000000334")
    (property "Sheetname" "B")
    (property "Sheetfile" "child.kicad_sch"))
  (sheet_instances
    (path "" (page "1"))
    (path "/71600000-0000-0000-0000-000000000332" (page "2"))
    (path "/71600000-0000-0000-0000-000000000334" (page "3")))
)"#;
    let project_src = r#"{
  "meta": { "version": 2 },
  "drawing": { "intersheets_ref_show": true }
}"#;

    fs::write(&root_path, root_src).expect("write root");
    fs::write(&child_path, child_src).expect("write child");
    fs::write(&project_path, project_src).expect("write project");

    let mut loaded = load_schematic_tree(&root_path).expect("load tree");
    // upstream: the child-sheet ${NET_CLASS} global resolves empty in
    //   ResolveDrivers and wins over the local label (GLOBAL priority),
    //   so both occurrences merge into one "<NO NET>" net whose sweep
    //   classes union the per-occurrence directive fields; ${NET_CLASS}
    //   then resolves through GetEffectiveNetClass() (post-sweep
    //   assignments) to "A,B,Default" on both sheets. Verified against
    //   kicad-cli 10.0.0 netlist export on the merged-net probe.
    assert_eq!(
        loaded.intersheet_ref_pages_by_label.get("A,B,Default"),
        Some(&BTreeSet::from([2, 3]))
    );
    assert!(
        !loaded
            .intersheet_ref_pages_by_label
            .contains_key("${NET_CLASS}")
    );

    let child_a_instance_path = loaded
        .sheet_paths
        .iter()
        .find(|sheet_path| {
            sheet_path.schematic_path.ends_with("child.kicad_sch")
                && sheet_path.sheet_name.as_deref() == Some("A")
        })
        .map(|sheet_path| sheet_path.instance_path.clone())
        .expect("child A instance path");
    assert!(loaded.set_current_sheet_path(&child_a_instance_path));

    let child = loaded
        .schematics
        .iter()
        .find(|schematic| schematic.path.ends_with("child.kicad_sch"))
        .expect("child schematic");
    let child_global = child
        .screen
        .items
        .iter()
        .find_map(|item| match item {
            SchItem::Label(label)
                if label.kind == LabelKind::Global && label.text == "${NET_CLASS}" =>
            {
                Some(label)
            }
            _ => None,
        })
        .expect("child global label");
    let child_property = child_global
        .properties
        .iter()
        .find(|property| property.kind == PropertyKind::GlobalLabelIntersheetRefs)
        .expect("child intersheet refs");
    assert_eq!(child_property.value, "[2,3]");

    let _ = fs::remove_file(root_path);
    let _ = fs::remove_file(child_path);
    let _ = fs::remove_file(project_path);
    let _ = fs::remove_dir(dir);
}

#[test]
fn intersheet_refs_group_global_labels_by_driver_label_net_class() {
    let dir = env::temp_dir().join(format!(
        "ki2_intersheet_refs_driver_label_net_class_{}",
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("clock")
            .as_nanos()
    ));
    fs::create_dir_all(&dir).expect("mkdir");
    let root_path = dir.join("root.kicad_sch");
    let child_path = dir.join("child.kicad_sch");
    let project_path = dir.join("root.kicad_pro");

    let child_src = r#"(kicad_sch
  (version 20260306)
  (generator "eeschema")
  (uuid "71610000-0000-0000-0000-000000000333")
  (paper "A4")
  (global_label "${SHEETNAME}" (shape input) (at 0 0 0)
    (property "Netclass" "${SHEETNAME}"))
  (wire (pts (xy 0 0) (xy 10 0)))
  (global_label "${NET_CLASS}" (shape input) (at 10 0 0))
)"#;
    let root_src = r#"(kicad_sch
  (version 20260306)
  (generator "eeschema")
  (uuid "71610000-0000-0000-0000-000000000331")
  (paper "A4")
  (sheet
    (at 0 0)
    (size 10 10)
    (uuid "71610000-0000-0000-0000-000000000332")
    (property "Sheetname" "A")
    (property "Sheetfile" "child.kicad_sch"))
  (sheet
    (at 20 0)
    (size 10 10)
    (uuid "71610000-0000-0000-0000-000000000334")
    (property "Sheetname" "B")
    (property "Sheetfile" "child.kicad_sch"))
  (sheet_instances
    (path "" (page "1"))
    (path "/71610000-0000-0000-0000-000000000332" (page "2"))
    (path "/71610000-0000-0000-0000-000000000334" (page "3")))
)"#;
    let project_src = r#"{
  "meta": { "version": 2 },
  "drawing": { "intersheets_ref_show": true }
}"#;

    fs::write(&root_path, root_src).expect("write root");
    fs::write(&child_path, child_src).expect("write child");
    fs::write(&project_path, project_src).expect("write project");

    let mut loaded = load_schematic_tree(&root_path).expect("load tree");
    assert_eq!(
        loaded.intersheet_ref_pages_by_label.get("A"),
        Some(&BTreeSet::from([2]))
    );
    assert_eq!(
        loaded.intersheet_ref_pages_by_label.get("B"),
        Some(&BTreeSet::from([3]))
    );
    assert!(
        !loaded
            .intersheet_ref_pages_by_label
            .contains_key("${NET_CLASS}")
    );

    let child_a_instance_path = loaded
        .sheet_paths
        .iter()
        .find(|sheet_path| {
            sheet_path.schematic_path.ends_with("child.kicad_sch")
                && sheet_path.sheet_name.as_deref() == Some("A")
        })
        .map(|sheet_path| sheet_path.instance_path.clone())
        .expect("child A instance path");
    assert!(loaded.set_current_sheet_path(&child_a_instance_path));

    let child = loaded
        .schematics
        .iter()
        .find(|schematic| schematic.path.ends_with("child.kicad_sch"))
        .expect("child schematic");
    let child_global = child
        .screen
        .items
        .iter()
        .find_map(|item| match item {
            SchItem::Label(label)
                if label.kind == LabelKind::Global && label.text == "${NET_CLASS}" =>
            {
                Some(label)
            }
            _ => None,
        })
        .expect("child global label");
    let child_property = child_global
        .properties
        .iter()
        .find(|property| property.kind == PropertyKind::GlobalLabelIntersheetRefs)
        .expect("child intersheet refs");
    // Both child occurrences' ${NET_CLASS} labels now resolve through the
    // merged empty-name ("<NO NET>") net, whose sweep class unions both
    // occurrences' ${SHEETNAME} netclass fields, so the stamped refs list
    // both pages. (Native also merges these nets under "<NO NET>", though
    // its class for the merged net is just "Default" — recorded divergence.)
    assert_eq!(child_property.value, "[2,3]");

    let _ = fs::remove_file(root_path);
    let _ = fs::remove_file(child_path);
    let _ = fs::remove_file(project_path);
    let _ = fs::remove_dir(dir);
}

#[test]
fn intersheet_refs_group_global_labels_by_bus_member_net_class() {
    let dir = env::temp_dir().join(format!(
        "ki2_intersheet_refs_bus_member_net_class_{}",
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("clock")
            .as_nanos()
    ));
    fs::create_dir_all(&dir).expect("mkdir");
    let root_path = dir.join("root.kicad_sch");
    let project_path = dir.join("root.kicad_pro");

    let root_src = r#"(kicad_sch
  (version 20260306)
  (generator "eeschema")
  (uuid "71615000-0000-0000-0000-000000000331")
  (paper "A4")
  (bus (pts (xy 0 0) (xy 10 0)))
  (global_label "DATA[0..3]" (shape input) (at 10 0 0)
    (property "Netclass" "FAST"))
  (bus_entry (at 0 0) (size -5 5))
  (wire (pts (xy -5 5) (xy -10 5)))
  (global_label "${NET_CLASS}" (shape input) (at -10 5 0))
  (sheet_instances
    (path "" (page "1"))))"#;
    let project_src = r#"{
  "meta": { "version": 2 },
  "drawing": { "intersheets_ref_show": true }
}"#;

    fs::write(&root_path, root_src).expect("write root");
    fs::write(&project_path, project_src).expect("write project");

    let loaded = load_schematic_tree(&root_path).expect("load tree");
    // upstream: the root ${NET_CLASS} global resolves against its
    //   just-reset connection in ResolveDrivers (net named "Default")
    //   and outranks the bus-member rename, so with-graph shown text
    //   resolves to the "Default" net's effective class. Verified
    //   against kicad-cli 10.0.0 netlist export on the pinned variant
    //   (net "Default" class "Default", value "Default|Default").
    assert!(
        loaded.intersheet_ref_pages_by_label.contains_key("Default"),
        "{:?}",
        loaded.intersheet_ref_pages_by_label
    );
    assert!(
        !loaded
            .intersheet_ref_pages_by_label
            .contains_key("${NET_CLASS}"),
        "{:?}",
        loaded.intersheet_ref_pages_by_label
    );

    let _ = fs::remove_file(root_path);
    let _ = fs::remove_file(project_path);
    let _ = fs::remove_dir(dir);
}

#[test]
fn intersheet_refs_group_global_labels_by_rule_area_net_class() {
    let dir = env::temp_dir().join(format!(
        "ki2_intersheet_refs_rule_area_net_class_{}",
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("clock")
            .as_nanos()
    ));
    fs::create_dir_all(&dir).expect("mkdir");
    let root_path = dir.join("root.kicad_sch");
    let child_path = dir.join("child.kicad_sch");
    let project_path = dir.join("root.kicad_pro");

    let child_src = r#"(kicad_sch
  (version 20260306)
  (generator "eeschema")
  (uuid "71700000-0000-0000-0000-000000000333")
  (paper "A4")
  (label "${SHEETNAME}" (at 0 0 0))
  (wire (pts (xy 0 0) (xy 10 0)))
  (rule_area
    (polyline (pts (xy -1 -1) (xy 11 -1) (xy 11 2) (xy -1 2))))
  (directive_label "D" (shape dot) (at 5 -1 0)
    (property "Netclass" "${SHEETNAME}"))
  (global_label "${NET_CLASS}" (shape input) (at 10 0 0))
)"#;
    let root_src = r#"(kicad_sch
  (version 20260306)
  (generator "eeschema")
  (uuid "71700000-0000-0000-0000-000000000331")
  (paper "A4")
  (sheet
    (at 0 0)
    (size 10 10)
    (uuid "71700000-0000-0000-0000-000000000332")
    (property "Sheetname" "A")
    (property "Sheetfile" "child.kicad_sch"))
  (sheet
    (at 20 0)
    (size 10 10)
    (uuid "71700000-0000-0000-0000-000000000334")
    (property "Sheetname" "B")
    (property "Sheetfile" "child.kicad_sch"))
  (sheet_instances
    (path "" (page "1"))
    (path "/71700000-0000-0000-0000-000000000332" (page "2"))
    (path "/71700000-0000-0000-0000-000000000334" (page "3")))
)"#;
    let project_src = r#"{
  "meta": { "version": 2 },
  "drawing": { "intersheets_ref_show": true }
}"#;

    fs::write(&root_path, root_src).expect("write root");
    fs::write(&child_path, child_src).expect("write child");
    fs::write(&project_path, project_src).expect("write project");

    let loaded = load_schematic_tree(&root_path).expect("load tree");
    // upstream: the child-sheet ${NET_CLASS} global resolves empty in
    //   ResolveDrivers and wins over the local label (GLOBAL priority),
    //   so both occurrences merge into one "<NO NET>" net whose sweep
    //   classes union the per-occurrence rule-area directive fields;
    //   ${NET_CLASS} then resolves post-sweep to "A,B,Default" on both
    //   sheets. Verified against kicad-cli 10.0.0 netlist export.
    assert_eq!(
        loaded.intersheet_ref_pages_by_label.get("A,B,Default"),
        Some(&BTreeSet::from([2, 3])),
        "{:?}",
        loaded.intersheet_ref_pages_by_label
    );
    assert!(
        !loaded
            .intersheet_ref_pages_by_label
            .contains_key("${NET_CLASS}")
    );

    let _ = fs::remove_file(root_path);
    let _ = fs::remove_file(child_path);
    let _ = fs::remove_file(project_path);
    let _ = fs::remove_dir(dir);
}

#[test]
fn intersheet_refs_group_global_labels_by_symbol_pin_net_name() {
    let dir = env::temp_dir().join(format!(
        "ki2_intersheet_refs_symbol_pin_net_name_{}",
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("clock")
            .as_nanos()
    ));
    fs::create_dir_all(&dir).expect("mkdir");
    let root_path = dir.join("root.kicad_sch");
    let child_path = dir.join("child.kicad_sch");
    let project_path = dir.join("root.kicad_pro");

    let child_src = r#"(kicad_sch
  (version 20260306)
  (generator "eeschema")
  (uuid "71800000-0000-0000-0000-000000000333")
  (paper "A4")
  (lib_symbols
    (symbol "Device:R"
      (property "Reference" "R")
      (property "Value" "R")
      (symbol "R_1_1"
        (pin passive line (at 0 0 0) (length 2.54) (name "IN") (number "1"))
        (pin passive line (at 20 0 180) (length 2.54) (name "OUT") (number "2")))))
  (symbol
    (lib_id "Device:R")
    (at 0 0 0)
    (property "Reference" "R1")
    (property "Value" "10k"))
  (label "${SHEETNAME}" (at 0 0 0))
  (wire (pts (xy 0 0) (xy 10 0)))
  (global_label "${R1:NET_NAME(1)}" (shape input) (at 10 0 0))
)"#;
    let root_src = r#"(kicad_sch
  (version 20260306)
  (generator "eeschema")
  (uuid "71800000-0000-0000-0000-000000000331")
  (paper "A4")
  (sheet
    (at 0 0)
    (size 10 10)
    (uuid "71800000-0000-0000-0000-000000000332")
    (property "Sheetname" "A")
    (property "Sheetfile" "child.kicad_sch"))
  (sheet
    (at 20 0)
    (size 10 10)
    (uuid "71800000-0000-0000-0000-000000000334")
    (property "Sheetname" "B")
    (property "Sheetfile" "child.kicad_sch"))
  (sheet_instances
    (path "" (page "1"))
    (path "/71800000-0000-0000-0000-000000000332" (page "2"))
    (path "/71800000-0000-0000-0000-000000000334" (page "3")))
)"#;
    let project_src = r#"{
  "meta": { "version": 2 },
  "drawing": { "intersheets_ref_show": true }
}"#;

    fs::write(&root_path, root_src).expect("write root");
    fs::write(&child_path, child_src).expect("write child");
    fs::write(&project_path, project_src).expect("write project");

    let loaded = load_schematic_tree(&root_path).expect("load tree");
    // upstream: ${R1:NET_NAME(1)} resolves the pin connection's
    //   driver-time cached name "<sheetpath><NO NET>" (just-Reset pin
    //   connection) and outranks the local label per occurrence
    //   (verified against kicad-cli 10.0.0 netlist export:
    //   "/A/<NO NET>" and "/B/<NO NET>").
    // Internal page-ref keys carry the escaped net-name form (the XML
    // exporter unescapes at emission, matching native "<value>" text).
    assert_eq!(
        loaded
            .intersheet_ref_pages_by_label
            .get("{slash}A{slash}<NO NET>"),
        Some(&BTreeSet::from([2])),
        "{:?}",
        loaded.intersheet_ref_pages_by_label
    );
    assert_eq!(
        loaded
            .intersheet_ref_pages_by_label
            .get("{slash}B{slash}<NO NET>"),
        Some(&BTreeSet::from([3]))
    );
    assert!(
        !loaded
            .intersheet_ref_pages_by_label
            .contains_key("${R1:NET_NAME(1)}")
    );

    let _ = fs::remove_file(root_path);
    let _ = fs::remove_file(child_path);
    let _ = fs::remove_file(project_path);
    let _ = fs::remove_dir(dir);
}

#[test]
fn intersheet_refs_group_global_labels_by_symbol_pin_name() {
    let dir = env::temp_dir().join(format!(
        "ki2_intersheet_refs_symbol_pin_name_{}",
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("clock")
            .as_nanos()
    ));
    fs::create_dir_all(&dir).expect("mkdir");
    let root_path = dir.join("root.kicad_sch");
    let child_path = dir.join("child.kicad_sch");
    let project_path = dir.join("root.kicad_pro");

    let child_src = r#"(kicad_sch
  (version 20260306)
  (generator "eeschema")
  (uuid "71900000-0000-0000-0000-000000000333")
  (paper "A4")
  (lib_symbols
    (symbol "Device:R"
      (property "Reference" "R")
      (property "Value" "R")
      (symbol "R_1_1"
        (pin passive line (at 0 0 0) (length 2.54) (name "IN") (number "1"))
        (pin passive line (at 20 0 180) (length 2.54) (name "OUT") (number "2")))))
  (symbol
    (lib_id "Device:R")
    (at 0 0 0)
    (property "Reference" "R1")
    (property "Value" "10k"))
  (global_label "${R1:PIN_NAME(1)}" (shape input) (at 10 10 0))
)"#;
    let root_src = r#"(kicad_sch
  (version 20260306)
  (generator "eeschema")
  (uuid "71900000-0000-0000-0000-000000000331")
  (paper "A4")
  (sheet
    (at 0 0)
    (size 10 10)
    (uuid "71900000-0000-0000-0000-000000000332")
    (property "Sheetname" "A")
    (property "Sheetfile" "child.kicad_sch"))
  (sheet
    (at 20 0)
    (size 10 10)
    (uuid "71900000-0000-0000-0000-000000000334")
    (property "Sheetname" "B")
    (property "Sheetfile" "child.kicad_sch"))
  (sheet_instances
    (path "" (page "1"))
    (path "/71900000-0000-0000-0000-000000000332" (page "2"))
    (path "/71900000-0000-0000-0000-000000000334" (page "3")))
)"#;
    let project_src = r#"{
  "meta": { "version": 2 },
  "drawing": { "intersheets_ref_show": true }
}"#;

    fs::write(&root_path, root_src).expect("write root");
    fs::write(&child_path, child_src).expect("write child");
    fs::write(&project_path, project_src).expect("write project");

    let loaded = load_schematic_tree(&root_path).expect("load tree");
    assert_eq!(
        loaded.intersheet_ref_pages_by_label.get("IN"),
        Some(&BTreeSet::from([2, 3])),
        "{:?}",
        loaded.intersheet_ref_pages_by_label
    );
    assert!(
        !loaded
            .intersheet_ref_pages_by_label
            .contains_key("${R1:PIN_NAME(1)}")
    );

    let _ = fs::remove_file(root_path);
    let _ = fs::remove_file(child_path);
    let _ = fs::remove_file(project_path);
    let _ = fs::remove_dir(dir);
}

#[test]
fn intersheet_refs_group_global_labels_by_symbol_pin_net_class() {
    let dir = env::temp_dir().join(format!(
        "ki2_intersheet_refs_symbol_pin_net_class_{}",
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("clock")
            .as_nanos()
    ));
    fs::create_dir_all(&dir).expect("mkdir");
    let root_path = dir.join("root.kicad_sch");
    let child_path = dir.join("child.kicad_sch");
    let project_path = dir.join("root.kicad_pro");

    let child_src = r#"(kicad_sch
  (version 20260306)
  (generator "eeschema")
  (uuid "71950000-0000-0000-0000-000000000333")
  (paper "A4")
  (lib_symbols
    (symbol "Device:R"
      (property "Reference" "R")
      (property "Value" "R")
      (symbol "R_1_1"
        (pin passive line (at 0 0 0) (length 2.54) (name "IN") (number "1"))
        (pin passive line (at 20 0 180) (length 2.54) (name "OUT") (number "2")))))
  (symbol
    (lib_id "Device:R")
    (at 0 0 0)
    (property "Reference" "R1")
    (property "Value" "10k"))
  (label "${SHEETNAME}" (at 0 0 0))
  (wire (pts (xy 0 0) (xy 10 0)))
  (directive_label "D" (shape dot) (at 5 0 0)
    (property "Netclass" "${SHEETNAME}"))
  (global_label "${R1:NET_CLASS(1)}" (shape input) (at 10 0 0))
)"#;
    let root_src = r#"(kicad_sch
  (version 20260306)
  (generator "eeschema")
  (uuid "71950000-0000-0000-0000-000000000331")
  (paper "A4")
  (sheet
    (at 0 0)
    (size 10 10)
    (uuid "71950000-0000-0000-0000-000000000332")
    (property "Sheetname" "A")
    (property "Sheetfile" "child.kicad_sch"))
  (sheet
    (at 20 0)
    (size 10 10)
    (uuid "71950000-0000-0000-0000-000000000334")
    (property "Sheetname" "B")
    (property "Sheetfile" "child.kicad_sch"))
  (sheet_instances
    (path "" (page "1"))
    (path "/71950000-0000-0000-0000-000000000332" (page "2"))
    (path "/71950000-0000-0000-0000-000000000334" (page "3")))
)"#;
    let project_src = r#"{
  "meta": { "version": 2 },
  "drawing": { "intersheets_ref_show": true }
}"#;

    fs::write(&root_path, root_src).expect("write root");
    fs::write(&child_path, child_src).expect("write child");
    fs::write(&project_path, project_src).expect("write project");

    let loaded = load_schematic_tree(&root_path).expect("load tree");
    // upstream: ${R1:NET_CLASS(1)} resolves through the pin connection's
    //   GetEffectiveNetClass()->GetName() (post-sweep assignments). The
    //   cross-reference global drives naming over the local label, so
    //   both occurrences merge into one net whose sweep classes union
    //   the per-occurrence directive fields ("A,B,Default", verified
    //   against kicad-cli 10.0.0 netlist export on the merged probe).
    assert_eq!(
        loaded.intersheet_ref_pages_by_label.get("A,B,Default"),
        Some(&BTreeSet::from([2, 3]))
    );
    assert!(
        !loaded
            .intersheet_ref_pages_by_label
            .contains_key("${R1:NET_CLASS(1)}")
    );

    let _ = fs::remove_file(root_path);
    let _ = fs::remove_file(child_path);
    let _ = fs::remove_file(project_path);
    let _ = fs::remove_dir(dir);
}

#[test]
fn intersheet_refs_group_global_labels_by_project_name() {
    let dir = env::temp_dir().join(format!(
        "ki2_intersheet_refs_project_name_{}",
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("clock")
            .as_nanos()
    ));
    fs::create_dir_all(&dir).expect("mkdir");
    let root_path = dir.join("root.kicad_sch");
    let child_path = dir.join("child.kicad_sch");
    let project_path = dir.join("root.kicad_pro");

    let child_src = r#"(kicad_sch
  (version 20260306)
  (generator "eeschema")
  (uuid "71000000-0000-0000-0000-000000000351")
  (paper "A4")
  (global_label "${PROJECTNAME}" (shape input) (at 10 10 0))
)"#;
    let root_src = r#"(kicad_sch
  (version 20260306)
  (generator "eeschema")
  (uuid "71000000-0000-0000-0000-000000000361")
  (paper "A4")
  (sheet
    (at 0 0)
    (size 10 10)
    (uuid "71000000-0000-0000-0000-000000000362")
    (property "Sheetname" "A")
    (property "Sheetfile" "child.kicad_sch"))
  (sheet
    (at 20 0)
    (size 10 10)
    (uuid "71000000-0000-0000-0000-000000000363")
    (property "Sheetname" "B")
    (property "Sheetfile" "child.kicad_sch"))
  (sheet_instances
    (path "" (page "1"))
    (path "/71000000-0000-0000-0000-000000000362" (page "2"))
    (path "/71000000-0000-0000-0000-000000000363" (page "3")))
)"#;
    let project_src = r#"{
  "meta": { "version": 2 },
  "drawing": { "intersheets_ref_show": true }
}"#;

    fs::write(&root_path, root_src).expect("write root");
    fs::write(&child_path, child_src).expect("write child");
    fs::write(&project_path, project_src).expect("write project");

    let mut loaded = load_schematic_tree(&root_path).expect("load tree");
    assert_eq!(
        loaded.intersheet_ref_pages_by_label.get("root"),
        Some(&BTreeSet::from([2, 3]))
    );
    assert!(
        !loaded
            .intersheet_ref_pages_by_label
            .contains_key("${PROJECTNAME}")
    );

    let child_a_instance_path = loaded
        .sheet_paths
        .iter()
        .find(|sheet_path| {
            sheet_path.schematic_path.ends_with("child.kicad_sch")
                && sheet_path.sheet_name.as_deref() == Some("A")
        })
        .map(|sheet_path| sheet_path.instance_path.clone())
        .expect("child A instance path");
    assert!(loaded.set_current_sheet_path(&child_a_instance_path));

    let child = loaded
        .schematics
        .iter()
        .find(|schematic| schematic.path.ends_with("child.kicad_sch"))
        .expect("child schematic");
    let child_global = child
        .screen
        .items
        .iter()
        .find_map(|item| match item {
            SchItem::Label(label) if label.kind == LabelKind::Global => Some(label),
            _ => None,
        })
        .expect("child global label");
    let child_property = child_global
        .properties
        .iter()
        .find(|property| property.kind == PropertyKind::GlobalLabelIntersheetRefs)
        .expect("child intersheet refs");
    assert_eq!(child_property.value, "[2,3]");

    let _ = fs::remove_file(root_path);
    let _ = fs::remove_file(child_path);
    let _ = fs::remove_file(project_path);
    let _ = fs::remove_dir(dir);
}

#[test]
fn intersheet_refs_group_global_labels_by_project_text_variable() {
    let dir = env::temp_dir().join(format!(
        "ki2_intersheet_refs_project_var_{}",
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("clock")
            .as_nanos()
    ));
    fs::create_dir_all(&dir).expect("mkdir");
    let root_path = dir.join("root.kicad_sch");
    let child_path = dir.join("child.kicad_sch");
    let project_path = dir.join("root.kicad_pro");

    let child_src = r#"(kicad_sch
  (version 20260306)
  (generator "eeschema")
  (uuid "71000000-0000-0000-0000-000000000371")
  (paper "A4")
  (global_label "${BUS}" (shape input) (at 10 10 0))
)"#;
    let root_src = r#"(kicad_sch
  (version 20260306)
  (generator "eeschema")
  (uuid "71000000-0000-0000-0000-000000000381")
  (paper "A4")
  (sheet
    (at 0 0)
    (size 10 10)
    (uuid "71000000-0000-0000-0000-000000000382")
    (property "Sheetname" "A")
    (property "Sheetfile" "child.kicad_sch"))
  (sheet
    (at 20 0)
    (size 10 10)
    (uuid "71000000-0000-0000-0000-000000000383")
    (property "Sheetname" "B")
    (property "Sheetfile" "child.kicad_sch"))
  (sheet_instances
    (path "" (page "1"))
    (path "/71000000-0000-0000-0000-000000000382" (page "2"))
    (path "/71000000-0000-0000-0000-000000000383" (page "3")))
)"#;
    let project_src = r#"{
  "meta": { "version": 2 },
  "drawing": { "intersheets_ref_show": true },
  "text_variables": { "BUS": "CLK_MAIN" }
}"#;

    fs::write(&root_path, root_src).expect("write root");
    fs::write(&child_path, child_src).expect("write child");
    fs::write(&project_path, project_src).expect("write project");

    let mut loaded = load_schematic_tree(&root_path).expect("load tree");
    assert_eq!(
        loaded.intersheet_ref_pages_by_label.get("CLK_MAIN"),
        Some(&BTreeSet::from([2, 3]))
    );
    assert!(!loaded.intersheet_ref_pages_by_label.contains_key("${BUS}"));

    let child_b_instance_path = loaded
        .sheet_paths
        .iter()
        .find(|sheet_path| {
            sheet_path.schematic_path.ends_with("child.kicad_sch")
                && sheet_path.sheet_name.as_deref() == Some("B")
        })
        .map(|sheet_path| sheet_path.instance_path.clone())
        .expect("child B instance path");
    assert!(loaded.set_current_sheet_path(&child_b_instance_path));

    let child = loaded
        .schematics
        .iter()
        .find(|schematic| schematic.path.ends_with("child.kicad_sch"))
        .expect("child schematic");
    let child_global = child
        .screen
        .items
        .iter()
        .find_map(|item| match item {
            SchItem::Label(label) if label.kind == LabelKind::Global => Some(label),
            _ => None,
        })
        .expect("child global label");
    let child_property = child_global
        .properties
        .iter()
        .find(|property| property.kind == PropertyKind::GlobalLabelIntersheetRefs)
        .expect("child intersheet refs");
    assert_eq!(child_property.value, "[2,3]");

    let _ = fs::remove_file(root_path);
    let _ = fs::remove_file(child_path);
    let _ = fs::remove_file(project_path);
    let _ = fs::remove_dir(dir);
}

#[test]
fn intersheet_refs_group_global_labels_by_current_date() {
    let dir = env::temp_dir().join(format!(
        "ki2_intersheet_refs_current_date_{}",
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("clock")
            .as_nanos()
    ));
    fs::create_dir_all(&dir).expect("mkdir");
    let root_path = dir.join("root.kicad_sch");
    let child_path = dir.join("child.kicad_sch");
    let project_path = dir.join("root.kicad_pro");

    let child_src = r#"(kicad_sch
  (version 20260306)
  (generator "eeschema")
  (uuid "71000000-0000-0000-0000-000000000391")
  (paper "A4")
  (global_label "${CURRENT_DATE}" (shape input) (at 10 10 0))
)"#;
    let root_src = r#"(kicad_sch
  (version 20260306)
  (generator "eeschema")
  (uuid "71000000-0000-0000-0000-000000000401")
  (paper "A4")
  (sheet
    (at 0 0)
    (size 10 10)
    (uuid "71000000-0000-0000-0000-000000000402")
    (property "Sheetname" "A")
    (property "Sheetfile" "child.kicad_sch"))
  (sheet
    (at 20 0)
    (size 10 10)
    (uuid "71000000-0000-0000-0000-000000000403")
    (property "Sheetname" "B")
    (property "Sheetfile" "child.kicad_sch"))
  (sheet_instances
    (path "" (page "1"))
    (path "/71000000-0000-0000-0000-000000000402" (page "2"))
    (path "/71000000-0000-0000-0000-000000000403" (page "3")))
)"#;
    let project_src = r#"{
  "meta": { "version": 2 },
  "drawing": { "intersheets_ref_show": true }
}"#;

    fs::write(&root_path, root_src).expect("write root");
    fs::write(&child_path, child_src).expect("write child");
    fs::write(&project_path, project_src).expect("write project");

    let mut loaded = load_schematic_tree(&root_path).expect("load tree");
    let shown_date = loaded
        .intersheet_ref_pages_by_label
        .keys()
        .find(|label| *label != "${CURRENT_DATE}")
        .cloned()
        .expect("resolved current date label");
    assert_eq!(shown_date.len(), 10);
    assert_eq!(&shown_date[4..5], "-");
    assert_eq!(&shown_date[7..8], "-");
    assert_eq!(
        loaded.intersheet_ref_pages_by_label.get(&shown_date),
        Some(&BTreeSet::from([2, 3]))
    );
    assert!(
        !loaded
            .intersheet_ref_pages_by_label
            .contains_key("${CURRENT_DATE}")
    );

    let child_a_instance_path = loaded
        .sheet_paths
        .iter()
        .find(|sheet_path| {
            sheet_path.schematic_path.ends_with("child.kicad_sch")
                && sheet_path.sheet_name.as_deref() == Some("A")
        })
        .map(|sheet_path| sheet_path.instance_path.clone())
        .expect("child A instance path");
    assert!(loaded.set_current_sheet_path(&child_a_instance_path));

    let child = loaded
        .schematics
        .iter()
        .find(|schematic| schematic.path.ends_with("child.kicad_sch"))
        .expect("child schematic");
    let child_global = child
        .screen
        .items
        .iter()
        .find_map(|item| match item {
            SchItem::Label(label) if label.kind == LabelKind::Global => Some(label),
            _ => None,
        })
        .expect("child global label");
    let child_property = child_global
        .properties
        .iter()
        .find(|property| property.kind == PropertyKind::GlobalLabelIntersheetRefs)
        .expect("child intersheet refs");
    assert_eq!(child_property.value, "[2,3]");

    let _ = fs::remove_file(root_path);
    let _ = fs::remove_file(child_path);
    let _ = fs::remove_file(project_path);
    let _ = fs::remove_dir(dir);
}

#[test]
fn intersheet_refs_group_global_labels_by_vcs_hash() {
    let dir = env::temp_dir().join(format!(
        "ki2_intersheet_refs_vcshash_{}",
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("clock")
            .as_nanos()
    ));
    fs::create_dir_all(&dir).expect("mkdir");
    let root_path = dir.join("root.kicad_sch");
    let child_path = dir.join("child.kicad_sch");
    let project_path = dir.join("root.kicad_pro");

    let child_src = r#"(kicad_sch
  (version 20260306)
  (generator "eeschema")
  (uuid "71000000-0000-0000-0000-000000000411")
  (paper "A4")
  (global_label "${VCSHASH}" (shape input) (at 10 10 0))
)"#;
    let root_src = r#"(kicad_sch
  (version 20260306)
  (generator "eeschema")
  (uuid "71000000-0000-0000-0000-000000000421")
  (paper "A4")
  (sheet
    (at 0 0)
    (size 10 10)
    (uuid "71000000-0000-0000-0000-000000000422")
    (property "Sheetname" "A")
    (property "Sheetfile" "child.kicad_sch"))
  (sheet
    (at 20 0)
    (size 10 10)
    (uuid "71000000-0000-0000-0000-000000000423")
    (property "Sheetname" "B")
    (property "Sheetfile" "child.kicad_sch"))
  (sheet_instances
    (path "" (page "1"))
    (path "/71000000-0000-0000-0000-000000000422" (page "2"))
    (path "/71000000-0000-0000-0000-000000000423" (page "3")))
)"#;
    let project_src = r#"{
  "meta": { "version": 2 },
  "drawing": { "intersheets_ref_show": true }
}"#;

    fs::write(&root_path, root_src).expect("write root");
    fs::write(&child_path, child_src).expect("write child");
    fs::write(&project_path, project_src).expect("write project");
    let (full_hash, _) = init_git_repo_with_head(&dir);

    let mut loaded = load_schematic_tree(&root_path).expect("load tree");
    assert_eq!(
        loaded.intersheet_ref_pages_by_label.get(&full_hash),
        Some(&BTreeSet::from([2, 3]))
    );
    assert!(
        !loaded
            .intersheet_ref_pages_by_label
            .contains_key("${VCSHASH}")
    );

    let child_a_instance_path = loaded
        .sheet_paths
        .iter()
        .find(|sheet_path| {
            sheet_path.schematic_path.ends_with("child.kicad_sch")
                && sheet_path.sheet_name.as_deref() == Some("A")
        })
        .map(|sheet_path| sheet_path.instance_path.clone())
        .expect("child A instance path");
    assert!(loaded.set_current_sheet_path(&child_a_instance_path));

    let child = loaded
        .schematics
        .iter()
        .find(|schematic| schematic.path.ends_with("child.kicad_sch"))
        .expect("child schematic");
    let child_global = child
        .screen
        .items
        .iter()
        .find_map(|item| match item {
            SchItem::Label(label) if label.kind == LabelKind::Global => Some(label),
            _ => None,
        })
        .expect("child global label");
    let child_property = child_global
        .properties
        .iter()
        .find(|property| property.kind == PropertyKind::GlobalLabelIntersheetRefs)
        .expect("child intersheet refs");
    assert_eq!(child_property.value, "[2,3]");

    let _ = fs::remove_file(root_path);
    let _ = fs::remove_file(child_path);
    let _ = fs::remove_file(project_path);
    let _ = fs::remove_dir_all(dir);
}

#[test]
fn intersheet_refs_group_global_labels_by_vcs_short_hash() {
    let dir = env::temp_dir().join(format!(
        "ki2_intersheet_refs_vcsshorthash_{}",
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("clock")
            .as_nanos()
    ));
    fs::create_dir_all(&dir).expect("mkdir");
    let root_path = dir.join("root.kicad_sch");
    let child_path = dir.join("child.kicad_sch");
    let project_path = dir.join("root.kicad_pro");

    let child_src = r#"(kicad_sch
  (version 20260306)
  (generator "eeschema")
  (uuid "71000000-0000-0000-0000-000000000431")
  (paper "A4")
  (global_label "${VCSSHORTHASH}" (shape input) (at 10 10 0))
)"#;
    let root_src = r#"(kicad_sch
  (version 20260306)
  (generator "eeschema")
  (uuid "71000000-0000-0000-0000-000000000441")
  (paper "A4")
  (sheet
    (at 0 0)
    (size 10 10)
    (uuid "71000000-0000-0000-0000-000000000442")
    (property "Sheetname" "A")
    (property "Sheetfile" "child.kicad_sch"))
  (sheet
    (at 20 0)
    (size 10 10)
    (uuid "71000000-0000-0000-0000-000000000443")
    (property "Sheetname" "B")
    (property "Sheetfile" "child.kicad_sch"))
  (sheet_instances
    (path "" (page "1"))
    (path "/71000000-0000-0000-0000-000000000442" (page "2"))
    (path "/71000000-0000-0000-0000-000000000443" (page "3")))
)"#;
    let project_src = r#"{
  "meta": { "version": 2 },
  "drawing": { "intersheets_ref_show": true }
}"#;

    fs::write(&root_path, root_src).expect("write root");
    fs::write(&child_path, child_src).expect("write child");
    fs::write(&project_path, project_src).expect("write project");
    let (_, short_hash) = init_git_repo_with_head(&dir);

    let mut loaded = load_schematic_tree(&root_path).expect("load tree");
    assert_eq!(
        loaded.intersheet_ref_pages_by_label.get(&short_hash),
        Some(&BTreeSet::from([2, 3]))
    );
    assert!(
        !loaded
            .intersheet_ref_pages_by_label
            .contains_key("${VCSSHORTHASH}")
    );

    let child_b_instance_path = loaded
        .sheet_paths
        .iter()
        .find(|sheet_path| {
            sheet_path.schematic_path.ends_with("child.kicad_sch")
                && sheet_path.sheet_name.as_deref() == Some("B")
        })
        .map(|sheet_path| sheet_path.instance_path.clone())
        .expect("child B instance path");
    assert!(loaded.set_current_sheet_path(&child_b_instance_path));

    let child = loaded
        .schematics
        .iter()
        .find(|schematic| schematic.path.ends_with("child.kicad_sch"))
        .expect("child schematic");
    let child_global = child
        .screen
        .items
        .iter()
        .find_map(|item| match item {
            SchItem::Label(label) if label.kind == LabelKind::Global => Some(label),
            _ => None,
        })
        .expect("child global label");
    let child_property = child_global
        .properties
        .iter()
        .find(|property| property.kind == PropertyKind::GlobalLabelIntersheetRefs)
        .expect("child intersheet refs");
    assert_eq!(child_property.value, "[2,3]");

    let _ = fs::remove_file(root_path);
    let _ = fs::remove_file(child_path);
    let _ = fs::remove_file(project_path);
    let _ = fs::remove_dir_all(dir);
}

#[test]
fn intersheet_refs_group_global_labels_by_filename() {
    let dir = env::temp_dir().join(format!(
        "ki2_intersheet_refs_filename_{}",
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("clock")
            .as_nanos()
    ));
    fs::create_dir_all(&dir).expect("mkdir");
    let root_path = dir.join("root.kicad_sch");
    let child_a_path = dir.join("child_a.kicad_sch");
    let child_b_path = dir.join("child_b.kicad_sch");
    let project_path = dir.join("root.kicad_pro");

    let child_src = |uuid: &str| {
        format!(
            r#"(kicad_sch
  (version 20260306)
  (generator "eeschema")
  (uuid "{uuid}")
  (paper "A4")
  (global_label "${{FILENAME}}" (shape input) (at 10 10 0))
)"#
        )
    };
    let root_src = r#"(kicad_sch
  (version 20260306)
  (generator "eeschema")
  (uuid "71000000-0000-0000-0000-000000000451")
  (paper "A4")
  (sheet
    (at 0 0)
    (size 10 10)
    (uuid "71000000-0000-0000-0000-000000000452")
    (property "Sheetname" "A")
    (property "Sheetfile" "child_a.kicad_sch"))
  (sheet
    (at 20 0)
    (size 10 10)
    (uuid "71000000-0000-0000-0000-000000000453")
    (property "Sheetname" "B")
    (property "Sheetfile" "child_b.kicad_sch"))
  (sheet_instances
    (path "" (page "1"))
    (path "/71000000-0000-0000-0000-000000000452" (page "2"))
    (path "/71000000-0000-0000-0000-000000000453" (page "3")))
)"#;
    let project_src = r#"{
  "meta": { "version": 2 },
  "drawing": { "intersheets_ref_show": true }
}"#;

    fs::write(&root_path, root_src).expect("write root");
    fs::write(
        &child_a_path,
        child_src("71000000-0000-0000-0000-000000000461"),
    )
    .expect("write child a");
    fs::write(
        &child_b_path,
        child_src("71000000-0000-0000-0000-000000000462"),
    )
    .expect("write child b");
    fs::write(&project_path, project_src).expect("write project");

    let mut loaded = load_schematic_tree(&root_path).expect("load tree");
    assert_eq!(
        loaded
            .intersheet_ref_pages_by_label
            .get("child_a.kicad_sch"),
        Some(&BTreeSet::from([2]))
    );
    assert_eq!(
        loaded
            .intersheet_ref_pages_by_label
            .get("child_b.kicad_sch"),
        Some(&BTreeSet::from([3]))
    );
    assert!(
        !loaded
            .intersheet_ref_pages_by_label
            .contains_key("${FILENAME}")
    );

    let child_a_instance_path = loaded
        .sheet_paths
        .iter()
        .find(|sheet_path| {
            sheet_path.schematic_path.ends_with("child_a.kicad_sch")
                && sheet_path.sheet_name.as_deref() == Some("A")
        })
        .map(|sheet_path| sheet_path.instance_path.clone())
        .expect("child A instance path");
    assert!(loaded.set_current_sheet_path(&child_a_instance_path));

    let child = loaded
        .schematics
        .iter()
        .find(|schematic| schematic.path.ends_with("child_a.kicad_sch"))
        .expect("child schematic");
    let child_global = child
        .screen
        .items
        .iter()
        .find_map(|item| match item {
            SchItem::Label(label) if label.kind == LabelKind::Global => Some(label),
            _ => None,
        })
        .expect("child global label");
    let child_property = child_global
        .properties
        .iter()
        .find(|property| property.kind == PropertyKind::GlobalLabelIntersheetRefs)
        .expect("child intersheet refs");
    assert_eq!(child_property.value, "[2]");

    let _ = fs::remove_file(root_path);
    let _ = fs::remove_file(child_a_path);
    let _ = fs::remove_file(child_b_path);
    let _ = fs::remove_file(project_path);
    let _ = fs::remove_dir(dir);
}

#[test]
fn intersheet_refs_group_global_labels_by_filepath() {
    let dir = env::temp_dir().join(format!(
        "ki2_intersheet_refs_filepath_{}",
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("clock")
            .as_nanos()
    ));
    fs::create_dir_all(&dir).expect("mkdir");
    let root_path = dir.join("root.kicad_sch");
    let child_a_path = dir.join("child_a.kicad_sch");
    let child_b_path = dir.join("child_b.kicad_sch");
    let project_path = dir.join("root.kicad_pro");

    let child_src = |uuid: &str| {
        format!(
            r#"(kicad_sch
  (version 20260306)
  (generator "eeschema")
  (uuid "{uuid}")
  (paper "A4")
  (global_label "${{FILEPATH}}" (shape input) (at 10 10 0))
)"#
        )
    };
    let root_src = r#"(kicad_sch
  (version 20260306)
  (generator "eeschema")
  (uuid "71000000-0000-0000-0000-000000000471")
  (paper "A4")
  (sheet
    (at 0 0)
    (size 10 10)
    (uuid "71000000-0000-0000-0000-000000000472")
    (property "Sheetname" "A")
    (property "Sheetfile" "child_a.kicad_sch"))
  (sheet
    (at 20 0)
    (size 10 10)
    (uuid "71000000-0000-0000-0000-000000000473")
    (property "Sheetname" "B")
    (property "Sheetfile" "child_b.kicad_sch"))
  (sheet_instances
    (path "" (page "1"))
    (path "/71000000-0000-0000-0000-000000000472" (page "2"))
    (path "/71000000-0000-0000-0000-000000000473" (page "3")))
)"#;
    let project_src = r#"{
  "meta": { "version": 2 },
  "drawing": { "intersheets_ref_show": true }
}"#;

    fs::write(&root_path, root_src).expect("write root");
    fs::write(
        &child_a_path,
        child_src("71000000-0000-0000-0000-000000000481"),
    )
    .expect("write child a");
    fs::write(
        &child_b_path,
        child_src("71000000-0000-0000-0000-000000000482"),
    )
    .expect("write child b");
    fs::write(&project_path, project_src).expect("write project");

    let mut loaded = load_schematic_tree(&root_path).expect("load tree");
    let child_a_key = child_a_path
        .canonicalize()
        .expect("canonical child a path")
        .to_string_lossy()
        .into_owned();
    let child_b_key = child_b_path
        .canonicalize()
        .expect("canonical child b path")
        .to_string_lossy()
        .into_owned();
    assert_eq!(
        loaded.intersheet_ref_pages_by_label.get(&child_a_key),
        Some(&BTreeSet::from([2]))
    );
    assert_eq!(
        loaded.intersheet_ref_pages_by_label.get(&child_b_key),
        Some(&BTreeSet::from([3]))
    );
    assert!(
        !loaded
            .intersheet_ref_pages_by_label
            .contains_key("${FILEPATH}")
    );

    let child_b_instance_path = loaded
        .sheet_paths
        .iter()
        .find(|sheet_path| {
            sheet_path.schematic_path.ends_with("child_b.kicad_sch")
                && sheet_path.sheet_name.as_deref() == Some("B")
        })
        .map(|sheet_path| sheet_path.instance_path.clone())
        .expect("child B instance path");
    assert!(loaded.set_current_sheet_path(&child_b_instance_path));

    let child = loaded
        .schematics
        .iter()
        .find(|schematic| schematic.path.ends_with("child_b.kicad_sch"))
        .expect("child schematic");
    let child_global = child
        .screen
        .items
        .iter()
        .find_map(|item| match item {
            SchItem::Label(label) if label.kind == LabelKind::Global => Some(label),
            _ => None,
        })
        .expect("child global label");
    let child_property = child_global
        .properties
        .iter()
        .find(|property| property.kind == PropertyKind::GlobalLabelIntersheetRefs)
        .expect("child intersheet refs");
    assert_eq!(child_property.value, "[3]");

    let _ = fs::remove_file(root_path);
    let _ = fs::remove_file(child_a_path);
    let _ = fs::remove_file(child_b_path);
    let _ = fs::remove_file(project_path);
    let _ = fs::remove_dir(dir);
}

#[test]
fn intersheet_refs_group_global_labels_by_connection_type() {
    let dir = env::temp_dir().join(format!(
        "ki2_intersheet_refs_connection_type_{}",
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("clock")
            .as_nanos()
    ));
    fs::create_dir_all(&dir).expect("mkdir");
    let root_path = dir.join("root.kicad_sch");
    let child_path = dir.join("child.kicad_sch");
    let project_path = dir.join("root.kicad_pro");

    let child_src = r#"(kicad_sch
  (version 20260306)
  (generator "eeschema")
  (uuid "71000000-0000-0000-0000-000000000491")
  (paper "A4")
  (global_label "${CONNECTION_TYPE}" (shape output) (at 10 10 0))
)"#;
    let root_src = r#"(kicad_sch
  (version 20260306)
  (generator "eeschema")
  (uuid "71000000-0000-0000-0000-000000000501")
  (paper "A4")
  (sheet
    (at 0 0)
    (size 10 10)
    (uuid "71000000-0000-0000-0000-000000000502")
    (property "Sheetname" "A")
    (property "Sheetfile" "child.kicad_sch"))
  (sheet
    (at 20 0)
    (size 10 10)
    (uuid "71000000-0000-0000-0000-000000000503")
    (property "Sheetname" "B")
    (property "Sheetfile" "child.kicad_sch"))
  (sheet_instances
    (path "" (page "1"))
    (path "/71000000-0000-0000-0000-000000000502" (page "2"))
    (path "/71000000-0000-0000-0000-000000000503" (page "3")))
)"#;
    let project_src = r#"{
  "meta": { "version": 2 },
  "drawing": { "intersheets_ref_show": true }
}"#;

    fs::write(&root_path, root_src).expect("write root");
    fs::write(&child_path, child_src).expect("write child");
    fs::write(&project_path, project_src).expect("write project");

    let mut loaded = load_schematic_tree(&root_path).expect("load tree");
    assert_eq!(
        loaded.intersheet_ref_pages_by_label.get("Output"),
        Some(&BTreeSet::from([2, 3]))
    );
    assert!(
        !loaded
            .intersheet_ref_pages_by_label
            .contains_key("${CONNECTION_TYPE}")
    );

    let child_a_instance_path = loaded
        .sheet_paths
        .iter()
        .find(|sheet_path| {
            sheet_path.schematic_path.ends_with("child.kicad_sch")
                && sheet_path.sheet_name.as_deref() == Some("A")
        })
        .map(|sheet_path| sheet_path.instance_path.clone())
        .expect("child A instance path");
    assert!(loaded.set_current_sheet_path(&child_a_instance_path));

    let child = loaded
        .schematics
        .iter()
        .find(|schematic| schematic.path.ends_with("child.kicad_sch"))
        .expect("child schematic");
    let child_global = child
        .screen
        .items
        .iter()
        .find_map(|item| match item {
            SchItem::Label(label) if label.kind == LabelKind::Global => Some(label),
            _ => None,
        })
        .expect("child global label");
    let child_property = child_global
        .properties
        .iter()
        .find(|property| property.kind == PropertyKind::GlobalLabelIntersheetRefs)
        .expect("child intersheet refs");
    assert_eq!(child_property.value, "[2,3]");

    let _ = fs::remove_file(root_path);
    let _ = fs::remove_file(child_path);
    let _ = fs::remove_file(project_path);
    let _ = fs::remove_dir(dir);
}

#[test]
fn intersheet_refs_group_global_labels_by_title_block_text() {
    let dir = env::temp_dir().join(format!(
        "ki2_intersheet_refs_title_text_{}",
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("clock")
            .as_nanos()
    ));
    fs::create_dir_all(&dir).expect("mkdir");
    let root_path = dir.join("root.kicad_sch");
    let child_a_path = dir.join("child_a.kicad_sch");
    let child_b_path = dir.join("child_b.kicad_sch");
    let project_path = dir.join("root.kicad_pro");

    let child_src = |uuid: &str, title: &str| {
        format!(
            r#"(kicad_sch
  (version 20260306)
  (generator "eeschema")
  (uuid "{uuid}")
  (paper "A4")
  (title_block (title "{title}"))
  (global_label "${{TITLE}}" (shape input) (at 10 10 0))
)"#
        )
    };
    let root_src = r#"(kicad_sch
  (version 20260306)
  (generator "eeschema")
  (uuid "71000000-0000-0000-0000-000000000341")
  (paper "A4")
  (sheet
    (at 0 0)
    (size 10 10)
    (uuid "71000000-0000-0000-0000-000000000342")
    (property "Sheetname" "A")
    (property "Sheetfile" "child_a.kicad_sch"))
  (sheet
    (at 20 0)
    (size 10 10)
    (uuid "71000000-0000-0000-0000-000000000343")
    (property "Sheetname" "B")
    (property "Sheetfile" "child_b.kicad_sch"))
  (sheet_instances
    (path "" (page "1"))
    (path "/71000000-0000-0000-0000-000000000342" (page "2"))
    (path "/71000000-0000-0000-0000-000000000343" (page "3")))
)"#;
    let project_src = r#"{
  "meta": { "version": 2 },
  "drawing": { "intersheets_ref_show": true }
}"#;

    fs::write(&root_path, root_src).expect("write root");
    fs::write(
        &child_a_path,
        child_src("71000000-0000-0000-0000-000000000344", "TITLE-A"),
    )
    .expect("write child a");
    fs::write(
        &child_b_path,
        child_src("71000000-0000-0000-0000-000000000345", "TITLE-B"),
    )
    .expect("write child b");
    fs::write(&project_path, project_src).expect("write project");

    let loaded = load_schematic_tree(&root_path).expect("load tree");
    assert_eq!(
        loaded.intersheet_ref_pages_by_label.get("TITLE-A"),
        Some(&BTreeSet::from([2]))
    );
    assert_eq!(
        loaded.intersheet_ref_pages_by_label.get("TITLE-B"),
        Some(&BTreeSet::from([3]))
    );
    assert!(
        !loaded
            .intersheet_ref_pages_by_label
            .contains_key("${TITLE}")
    );

    let _ = fs::remove_file(root_path);
    let _ = fs::remove_file(child_a_path);
    let _ = fs::remove_file(child_b_path);
    let _ = fs::remove_file(project_path);
    let _ = fs::remove_dir(dir);
}

#[test]
fn current_sheet_refresh_materializes_shape_hatching() {
    let dir = env::temp_dir().join(format!(
        "ki2_shape_hatching_refresh_{}",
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
  (uuid "71000000-0000-0000-0000-000000000191")
  (rectangle
    (start 0 0)
    (end 10 6)
    (stroke (width 0.2) (type solid))
    (fill (type hatch))
    (uuid "71000000-0000-0000-0000-000000000192"))
)"#;
    let root_src = r#"(kicad_sch
  (version 20260306)
  (generator "eeschema")
  (uuid "71000000-0000-0000-0000-000000000181")
  (sheet
    (at 0 0)
    (size 10 10)
    (uuid "71000000-0000-0000-0000-000000000182")
    (property "Sheetname" "A")
    (property "Sheetfile" "child.kicad_sch"))
  (sheet_instances
    (path "" (page "1"))
    (path "/71000000-0000-0000-0000-000000000182" (page "2")))
)"#;

    fs::write(&root_path, root_src).expect("write root");
    fs::write(&child_path, child_src).expect("write child");

    let mut loaded = load_schematic_tree(&root_path).expect("load tree");
    let child = loaded
        .schematics
        .iter()
        .find(|schematic| schematic.path.ends_with("child.kicad_sch"))
        .expect("child schematic");
    let shape = child
        .screen
        .items
        .iter()
        .find_map(|item| match item {
            SchItem::Shape(shape) if shape.kind == ShapeKind::Rectangle => Some(shape),
            _ => None,
        })
        .expect("child rectangle");
    assert!(shape.hatch_lines.is_empty());
    assert!(shape.hatch_dirty);

    assert!(loaded.set_current_sheet_path(
        "/71000000-0000-0000-0000-000000000181/71000000-0000-0000-0000-000000000182"
    ));
    let child = loaded.current_schematic().expect("current child schematic");
    let shape = child
        .screen
        .items
        .iter()
        .find_map(|item| match item {
            SchItem::Shape(shape) if shape.kind == ShapeKind::Rectangle => Some(shape),
            _ => None,
        })
        .expect("child rectangle");
    assert!(!shape.hatch_lines.is_empty());
    assert!(!shape.hatch_dirty);

    let _ = fs::remove_file(root_path);
    let _ = fs::remove_file(child_path);
    let _ = fs::remove_dir(dir);
}

#[test]
fn updates_symbol_references_from_loaded_sheet_paths() {
    let dir = env::temp_dir().join(format!(
        "ki2_update_screen_refs_{}",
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
  (uuid "71000000-0000-0000-0000-000000000033")
  (paper "A4")
  (symbol
    (lib_id "Device:R")
    (uuid "71000000-0000-0000-0000-000000000021")
    (property "Reference" "R?" (at 1 2 90) (hide yes) (show_name no))
    (property "Value" "seed" (at 3 4 180) (do_not_autoplace yes))
    (property "Footprint" "seed-footprint" (at 5 6 270))
    (at 10 10 0)
    (instances
      (project "demo"
        (path "/71000000-0000-0000-0000-000000000031/71000000-0000-0000-0000-000000000032"
          (reference "R11")
          (unit 3)
          (value "22k")
          (footprint "Resistor_SMD:R_0402")))))
)"#;
    let root_src = r#"(kicad_sch
  (version 20260306)
  (generator "eeschema")
  (uuid "71000000-0000-0000-0000-000000000031")
  (paper "A4")
  (sheet
    (at 0 0)
    (size 10 10)
    (uuid "71000000-0000-0000-0000-000000000032")
    (property "Sheetname" "Child")
    (property "Sheetfile" "child.kicad_sch"))
  (sheet_instances
    (path "" (page "2"))
    (path "/71000000-0000-0000-0000-000000000032" (page "1")))
)"#;

    fs::write(&root_path, root_src).expect("write root");
    fs::write(&child_path, child_src).expect("write child");

    let loaded = load_schematic_tree(&root_path).expect("load tree");
    let child = loaded
        .schematics
        .iter()
        .find(|schematic| schematic.path.ends_with("child.kicad_sch"))
        .expect("child schematic");
    let symbol = child
        .screen
        .items
        .iter()
        .find_map(|item| match item {
            SchItem::Symbol(symbol) => Some(symbol),
            _ => None,
        })
        .expect("symbol");

    assert_eq!(symbol.unit, Some(3));
    assert_eq!(
        symbol
            .properties
            .iter()
            .find(|property| property.kind == PropertyKind::SymbolReference)
            .map(|property| property.value.as_str()),
        Some("R11")
    );
    let reference = symbol
        .properties
        .iter()
        .find(|property| property.kind == PropertyKind::SymbolReference)
        .expect("reference");
    assert_eq!(reference.at, Some([11.0, 12.0]));
    assert_eq!(reference.angle, Some(90.0));
    assert!(!reference.visible);
    assert!(!reference.show_name);
    assert_eq!(
        symbol
            .properties
            .iter()
            .find(|property| property.kind == PropertyKind::SymbolValue)
            .map(|property| property.value.as_str()),
        Some("22k")
    );
    let value = symbol
        .properties
        .iter()
        .find(|property| property.kind == PropertyKind::SymbolValue)
        .expect("value");
    assert_eq!(value.at, Some([13.0, 14.0]));
    assert_eq!(value.angle, Some(180.0));
    assert!(!value.can_autoplace);
    assert_eq!(
        symbol
            .properties
            .iter()
            .find(|property| property.kind == PropertyKind::SymbolFootprint)
            .map(|property| property.value.as_str()),
        Some("Resistor_SMD:R_0402")
    );
    let footprint = symbol
        .properties
        .iter()
        .find(|property| property.kind == PropertyKind::SymbolFootprint)
        .expect("footprint");
    assert_eq!(footprint.at, Some([15.0, 16.0]));
    assert_eq!(footprint.angle, Some(270.0));
    let _ = fs::remove_file(root_path);
    let _ = fs::remove_file(child_path);
    let _ = fs::remove_dir(dir);
}

#[test]
fn update_all_screen_references_keeps_late_property_value_and_footprint() {
    let dir = env::temp_dir().join(format!(
        "ki2_update_screen_refs_value_footprint_{}",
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
  (uuid "71000000-0000-0000-0000-000000000053")
  (paper "A4")
  (symbol
    (lib_id "Device:R")
    (uuid "71000000-0000-0000-0000-000000000041")
    (property "Reference" "R?" (at 1 2 90))
    (property "Value" "seed" (at 3 4 180))
    (property "Footprint" "seed-footprint" (at 5 6 270))
    (at 10 10 0)
    (instances
      (project "demo"
        (path "/71000000-0000-0000-0000-000000000051/71000000-0000-0000-0000-000000000052"
          (reference "R11")
          (unit 3)
          (value "22k")
          (footprint "Resistor_SMD:R_0402"))))
    (property "Value" "late-stale")
    (property "Footprint" "late-stale-footprint"))
)"#;
    let root_src = r#"(kicad_sch
  (version 20260306)
  (generator "eeschema")
  (uuid "71000000-0000-0000-0000-000000000051")
  (paper "A4")
  (sheet
    (at 0 0)
    (size 10 10)
    (uuid "71000000-0000-0000-0000-000000000052")
    (property "Sheetname" "Child")
    (property "Sheetfile" "child.kicad_sch"))
  (sheet_instances
    (path "" (page "2"))
    (path "/71000000-0000-0000-0000-000000000052" (page "1")))
)"#;

    fs::write(&root_path, root_src).expect("write root");
    fs::write(&child_path, child_src).expect("write child");

    let loaded = load_schematic_tree(&root_path).expect("load tree");
    let child = loaded
        .schematics
        .iter()
        .find(|schematic| schematic.path.ends_with("child.kicad_sch"))
        .expect("child schematic");
    let symbol = child
        .screen
        .items
        .iter()
        .find_map(|item| match item {
            SchItem::Symbol(symbol) => Some(symbol),
            _ => None,
        })
        .expect("symbol");

    // upstream: property tokens after (instances) overwrite the field
    //   text in file order, and UpdateAllScreenReferences does not
    //   re-apply instance values (native kicad-cli netlist probe:
    //   late-stale wins over the instance token)
    assert_eq!(
        symbol
            .properties
            .iter()
            .find(|property| property.kind == PropertyKind::SymbolValue)
            .map(|property| property.value.as_str()),
        Some("late-stale")
    );
    assert_eq!(
        symbol
            .properties
            .iter()
            .find(|property| property.kind == PropertyKind::SymbolFootprint)
            .map(|property| property.value.as_str()),
        Some("late-stale-footprint")
    );

    let _ = fs::remove_file(root_path);
    let _ = fs::remove_file(child_path);
    let _ = fs::remove_dir(dir);
}

#[test]
fn fixes_legacy_global_power_symbol_value_after_load() {
    let dir = env::temp_dir().join(format!(
        "ki2_legacy_power_fix_{}",
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("clock")
            .as_nanos()
    ));
    fs::create_dir_all(&dir).expect("mkdir");
    let root_path = dir.join("root.kicad_sch");

    let root_src = r#"(kicad_sch
  (version 20230220)
  (generator "eeschema")
  (uuid "71000000-0000-0000-0000-000000000061")
  (paper "A4")
  (lib_symbols
    (symbol "power:VCC"
      (power global)
      (property "Value" "OLDLIB")
      (symbol "VCC_1_1"
        (pin power_in line
          hide
          (at 0 0 0)
          (length 0)
          (name "VCC")
          (number "1")))))
  (symbol
    (lib_id "power:VCC")
    (property "Value" "WRONG")
    (at 10 10 0)
    (uuid "71000000-0000-0000-0000-000000000062"))
)"#;

    fs::write(&root_path, root_src).expect("write root");

    let loaded = load_schematic_tree(&root_path).expect("load tree");
    let root = loaded
        .schematics
        .iter()
        .find(|schematic| schematic.path.ends_with("root.kicad_sch"))
        .expect("root schematic");
    let lib_symbol = root.screen.lib_symbols.first().expect("lib symbol");
    assert!(lib_symbol.power);
    assert!(!lib_symbol.local_power);
    let first_pin = lib_symbol
        .units
        .iter()
        .flat_map(|unit| unit.draw_items.iter())
        .find(|item| item.kind == "pin")
        .expect("lib pin");
    assert_eq!(first_pin.electrical_type.as_deref(), Some("power_in"));
    assert!(!first_pin.visible);
    assert_eq!(first_pin.name.as_deref(), Some("VCC"));
    let symbol = root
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
            .find(|property| property.kind == PropertyKind::SymbolValue)
            .map(|property| property.value.as_str()),
        Some("VCC")
    );

    let _ = fs::remove_file(root_path);
    let _ = fs::remove_dir(dir);
}

#[test]
fn does_not_fix_local_or_visible_power_symbol_values_after_load() {
    let dir = env::temp_dir().join(format!(
        "ki2_legacy_power_no_fix_{}",
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("clock")
            .as_nanos()
    ));
    fs::create_dir_all(&dir).expect("mkdir");
    let root_path = dir.join("root.kicad_sch");

    let root_src = r#"(kicad_sch
  (version 20230220)
  (generator "eeschema")
  (uuid "71000000-0000-0000-0000-000000000161")
  (paper "A4")
  (lib_symbols
    (symbol "power:LOCAL"
      (power local)
      (property "Value" "OLDLOCAL")
      (symbol "LOCAL_1_1"
        (pin power_in line
          hide
          (at 0 0 0)
          (length 0)
          (name "LOCAL")
          (number "1"))))
    (symbol "power:VISIBLE"
      (power global)
      (property "Value" "OLDVISIBLE")
      (symbol "VISIBLE_1_1"
        (pin power_in line
          (at 0 0 0)
          (length 0)
          (name "VISIBLE")
          (number "1")))))
  (symbol
    (lib_id "power:LOCAL")
    (property "Value" "WRONG-LOCAL")
    (at 10 10 0)
    (uuid "71000000-0000-0000-0000-000000000162"))
  (symbol
    (lib_id "power:VISIBLE")
    (property "Value" "WRONG-VISIBLE")
    (at 20 10 0)
    (uuid "71000000-0000-0000-0000-000000000163"))
)"#;

    fs::write(&root_path, root_src).expect("write root");

    let loaded = load_schematic_tree(&root_path).expect("load tree");
    let root = loaded
        .schematics
        .iter()
        .find(|schematic| schematic.path.ends_with("root.kicad_sch"))
        .expect("root schematic");
    let symbols = root
        .screen
        .items
        .iter()
        .filter_map(|item| match item {
            SchItem::Symbol(symbol) => Some(symbol),
            _ => None,
        })
        .collect::<Vec<_>>();

    assert_eq!(
        symbols[0]
            .properties
            .iter()
            .find(|property| property.kind == PropertyKind::SymbolValue)
            .map(|property| property.value.as_str()),
        Some("WRONG-LOCAL")
    );
    assert_eq!(
        symbols[1]
            .properties
            .iter()
            .find(|property| property.kind == PropertyKind::SymbolValue)
            .map(|property| property.value.as_str()),
        Some("WRONG-VISIBLE")
    );

    let _ = fs::remove_file(root_path);
    let _ = fs::remove_dir(dir);
}

#[test]
fn fixes_legacy_global_label_intersheet_ref_position_after_load() {
    let dir = env::temp_dir().join(format!(
        "ki2_global_label_iref_fixup_{}",
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("clock")
            .as_nanos()
    ));
    fs::create_dir_all(&dir).expect("mkdir");
    let root_path = dir.join("root.kicad_sch");

    let root_src = r#"(kicad_sch
  (version 20260306)
  (generator "eeschema")
  (uuid "71000000-0000-0000-0000-000000000081")
  (global_label "VCC" (at 10 20 0))
)"#;

    fs::write(&root_path, root_src).expect("write root");

    let loaded = load_schematic_tree(&root_path).expect("load tree");
    let root = loaded
        .schematics
        .iter()
        .find(|schematic| schematic.path.ends_with("root.kicad_sch"))
        .expect("root schematic");
    let label = root
        .screen
        .items
        .iter()
        .find_map(|item| match item {
            SchItem::Label(label) if label.kind == LabelKind::Global => Some(label),
            _ => None,
        })
        .expect("global label");
    let intersheet_refs = label
        .properties
        .iter()
        .find(|property| property.kind == PropertyKind::GlobalLabelIntersheetRefs)
        .expect("intersheet refs field");

    assert_eq!(intersheet_refs.at, Some([10.0, 20.0]));
    assert!(!intersheet_refs.visible);

    let _ = fs::remove_file(root_path);
    let _ = fs::remove_dir(dir);
}

#[test]
fn annotates_power_symbol_references_after_load() {
    let dir = env::temp_dir().join(format!(
        "ki2_power_annotation_{}",
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("clock")
            .as_nanos()
    ));
    fs::create_dir_all(&dir).expect("mkdir");
    let root_path = dir.join("root.kicad_sch");

    let root_src = r#"(kicad_sch
  (version 20260306)
  (generator "eeschema")
  (uuid "71000000-0000-0000-0000-000000000091")
  (paper "A4")
  (lib_symbols
    (symbol "power:VCC"
      (power global)
      (property "Reference" "VCC")
      (symbol "VCC_1_1"
        (pin power_in line
          hide
          (at 0 0 0)
          (length 0)
          (name "VCC")
          (number "1")))))
  (symbol
    (lib_id "power:VCC")
    (property "Reference" "VCC1")
    (at 10 10 0)
    (uuid "71000000-0000-0000-0000-000000000092")))
"#;

    fs::write(&root_path, root_src).expect("write root");

    let loaded = load_schematic_tree(&root_path).expect("load tree");
    let root = loaded
        .schematics
        .iter()
        .find(|schematic| schematic.path.ends_with("root.kicad_sch"))
        .expect("root schematic");
    let symbol = root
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
            .find(|property| property.kind == PropertyKind::SymbolReference)
            .map(|property| property.value.as_str()),
        Some("#VCC1")
    );

    let _ = fs::remove_file(root_path);
    let _ = fs::remove_dir(dir);
}

#[test]
fn annotates_duplicate_power_symbol_references_after_load() {
    let dir = env::temp_dir().join(format!(
        "ki2_power_annotation_duplicates_{}",
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("clock")
            .as_nanos()
    ));
    fs::create_dir_all(&dir).expect("mkdir");
    let root_path = dir.join("root.kicad_sch");

    let root_src = r#"(kicad_sch
  (version 20260306)
  (generator "eeschema")
  (uuid "71000000-0000-0000-0000-000000000191")
  (paper "A4")
  (lib_symbols
    (symbol "power:VCC"
      (power global)
      (property "Reference" "VCC")
      (symbol "VCC_1_1"
        (pin power_in line
          hide
          (at 0 0 0)
          (length 0)
          (name "VCC")
          (number "1")))))
  (symbol
    (lib_id "power:VCC")
    (property "Reference" "VCC1")
    (at 10 10 0)
    (uuid "71000000-0000-0000-0000-000000000192"))
  (symbol
    (lib_id "power:VCC")
    (property "Reference" "VCC1")
    (at 20 10 0)
    (uuid "71000000-0000-0000-0000-000000000193")))
"#;

    fs::write(&root_path, root_src).expect("write root");

    let loaded = load_schematic_tree(&root_path).expect("load tree");
    let root = loaded
        .schematics
        .iter()
        .find(|schematic| schematic.path.ends_with("root.kicad_sch"))
        .expect("root schematic");
    let references = root
        .screen
        .items
        .iter()
        .filter_map(|item| match item {
            SchItem::Symbol(symbol) => symbol
                .properties
                .iter()
                .find(|property| property.kind == PropertyKind::SymbolReference)
                .map(|property| property.value.clone()),
            _ => None,
        })
        .collect::<Vec<_>>();

    assert_eq!(references, vec!["#VCC1".to_string(), "#VCC".to_string()]);

    let _ = fs::remove_file(root_path);
    let _ = fs::remove_dir(dir);
}

#[test]
fn annotates_local_power_symbol_references_after_load() {
    let dir = env::temp_dir().join(format!(
        "ki2_local_power_annotation_{}",
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("clock")
            .as_nanos()
    ));
    fs::create_dir_all(&dir).expect("mkdir");
    let root_path = dir.join("root.kicad_sch");

    let root_src = r#"(kicad_sch
  (version 20260306)
  (generator "eeschema")
  (uuid "71000000-0000-0000-0000-000000000291")
  (paper "A4")
  (lib_symbols
    (symbol "power:LOCAL"
      (power local)
      (property "Reference" "LOCAL")
      (symbol "LOCAL_1_1"
        (pin power_in line
          hide
          (at 0 0 0)
          (length 0)
          (name "LOCAL")
          (number "1")))))
  (symbol
    (lib_id "power:LOCAL")
    (property "Reference" "L_PWR1")
    (at 10 10 0)
    (uuid "71000000-0000-0000-0000-000000000292")))
"#;

    fs::write(&root_path, root_src).expect("write root");

    let loaded = load_schematic_tree(&root_path).expect("load tree");
    let root = loaded
        .schematics
        .iter()
        .find(|schematic| schematic.path.ends_with("root.kicad_sch"))
        .expect("root schematic");
    let symbol = root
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
            .find(|property| property.kind == PropertyKind::SymbolReference)
            .map(|property| property.value.as_str()),
        Some("#L_PWR1")
    );

    let _ = fs::remove_file(root_path);
    let _ = fs::remove_dir(dir);
}

#[test]
fn remaps_old_page_token_to_paper() {
    let src = r#"(kicad_sch
  (version 20200506)
  (generator "eeschema")
  (page "A4")
)"#;
    let path = temp_schematic("old_page_to_paper", src);
    let schematic = parse_schematic_file(Path::new(&path)).expect("must accept old page as paper");
    assert_eq!(
        schematic
            .screen
            .paper
            .as_ref()
            .map(|paper| paper.kind.as_str()),
        Some("A4")
    );
    assert!(schematic.screen.page.is_none());
    let _ = fs::remove_file(path);

    let portrait_src = r#"(kicad_sch
  (version 20200506)
  (generator "eeschema")
  (page "User" 40 50 portrait)
)"#;
    let portrait_path = temp_schematic("old_page_to_user_paper", portrait_src);
    let schematic =
        parse_schematic_file(Path::new(&portrait_path)).expect("must accept old page as paper");
    let paper = schematic.screen.paper.as_ref().expect("paper");
    assert_eq!(paper.kind, "User");
    assert_eq!(paper.width, Some(40.0));
    assert_eq!(paper.height, Some(50.0));
    assert!(paper.portrait);
    assert!(schematic.screen.page.is_none());
    let _ = fs::remove_file(portrait_path);

    let modern_path = temp_schematic(
        "modern_page_stays_sniff",
        r#"(kicad_sch
  (version 20200507)
  (generator "eeschema")
  (page 7 9)
)"#,
    );
    let schematic = parse_schematic_file(Path::new(&modern_path)).expect("must parse page sniff");
    assert_eq!(
        schematic
            .screen
            .paper
            .as_ref()
            .map(|paper| paper.kind.as_str()),
        Some("A4")
    );
    assert_eq!(
        schematic
            .screen
            .page
            .as_ref()
            .map(|page| (page.page.as_str(), page.sheet.as_str())),
        Some(("7", "9"))
    );
    let _ = fs::remove_file(modern_path);
}

#[test]
fn standard_paper_resolves_upstream_dimensions_and_portrait_rotation() {
    let src = r#"(kicad_sch
  (version 20231120)
  (generator "eeschema")
  (uuid "10000000-0000-0000-0000-00000000000a")
  (paper "A4")
)"#;
    let path = temp_schematic("a4_paper_dimensions", src);
    let schematic = parse_schematic_file(Path::new(&path)).expect("must parse paper");
    let paper = schematic.screen.paper.as_ref().expect("paper");
    assert_eq!(paper.kind, "A4");
    assert_eq!(paper.width, Some(297.0));
    assert_eq!(paper.height, Some(210.0));
    assert!(!paper.portrait);
    let _ = fs::remove_file(path);

    let portrait_src = r#"(kicad_sch
  (version 20231120)
  (generator "eeschema")
  (uuid "10000000-0000-0000-0000-00000000000b")
  (paper "A4" portrait)
)"#;
    let portrait_path = temp_schematic("a4_paper_portrait", portrait_src);
    let schematic = parse_schematic_file(Path::new(&portrait_path)).expect("must parse paper");
    let paper = schematic.screen.paper.as_ref().expect("paper");
    assert_eq!(paper.width, Some(210.0));
    assert_eq!(paper.height, Some(297.0));
    assert!(paper.portrait);
    let _ = fs::remove_file(portrait_path);

    let unquoted_src = r#"(kicad_sch
  (version 20231120)
  (generator "eeschema")
  (uuid "10000000-0000-0000-0000-00000000000c")
  (paper A4)
)"#;
    let unquoted_path = temp_schematic("unquoted_a4_paper", unquoted_src);
    let schematic = parse_schematic_file(Path::new(&unquoted_path)).expect("must parse paper");
    let paper = schematic.screen.paper.as_ref().expect("paper");
    assert_eq!(paper.kind, "A4");
    assert_eq!(paper.width, Some(297.0));
    assert_eq!(paper.height, Some(210.0));
    let _ = fs::remove_file(unquoted_path);

    let gerber_src = r#"(kicad_sch
  (version 20231120)
  (generator "eeschema")
  (uuid "10000000-0000-0000-0000-00000000000d")
  (paper GERBER)
)"#;
    let gerber_path = temp_schematic("gerber_paper", gerber_src);
    let schematic = parse_schematic_file(Path::new(&gerber_path)).expect("must parse paper");
    let paper = schematic.screen.paper.as_ref().expect("paper");
    assert_eq!(paper.kind, "GERBER");
    assert_eq!(paper.width, Some(812.8));
    assert_eq!(paper.height, Some(812.8));
    let _ = fs::remove_file(gerber_path);

    let mixed_case_usletter_src = r#"(kicad_sch
  (version 20231120)
  (generator "eeschema")
  (uuid "10000000-0000-0000-0000-00000000000e")
  (paper usletter)
)"#;
    let mixed_case_usletter_path =
        temp_schematic("mixed_case_usletter_paper", mixed_case_usletter_src);
    let schematic = parse_schematic_file(Path::new(&mixed_case_usletter_path))
        .expect("must parse mixed-case paper");
    let paper = schematic.screen.paper.as_ref().expect("paper");
    assert_eq!(paper.kind, "USLetter");
    assert_eq!(paper.width, Some(279.4));
    assert_eq!(paper.height, Some(215.9));
    assert!(!paper.portrait);
    let _ = fs::remove_file(mixed_case_usletter_path);

    let mixed_case_gerber_src = r#"(kicad_sch
  (version 20231120)
  (generator "eeschema")
  (uuid "10000000-0000-0000-0000-00000000000f")
  (paper gerber)
)"#;
    let mixed_case_gerber_path = temp_schematic("mixed_case_gerber_paper", mixed_case_gerber_src);
    let schematic = parse_schematic_file(Path::new(&mixed_case_gerber_path))
        .expect("must parse mixed-case gerber");
    let paper = schematic.screen.paper.as_ref().expect("paper");
    assert_eq!(paper.kind, "GERBER");
    assert_eq!(paper.width, Some(812.8));
    assert_eq!(paper.height, Some(812.8));
    let _ = fs::remove_file(mixed_case_gerber_path);

    let bogus_tail_src = r#"(kicad_sch
  (version 20231120)
  (generator "eeschema")
  (uuid "10000000-0000-0000-0000-000000000010")
  (paper A4 sideways)
)"#;
    let bogus_tail_path = temp_schematic("standard_paper_bad_tail", bogus_tail_src);
    let err = parse_schematic_file(Path::new(&bogus_tail_path))
        .expect_err("must reject non-portrait tail for standard paper");
    assert!(err.to_string().contains("expecting portrait"));
    let _ = fs::remove_file(bogus_tail_path);

    let extra_after_portrait_src = r#"(kicad_sch
  (version 20231120)
  (generator "eeschema")
  (uuid "10000000-0000-0000-0000-000000000011")
  (paper A4 portrait sideways)
)"#;
    let extra_after_portrait_path = temp_schematic(
        "standard_paper_extra_after_portrait",
        extra_after_portrait_src,
    );
    let err = parse_schematic_file(Path::new(&extra_after_portrait_path))
        .expect_err("must reject tokens after portrait");
    assert!(err.to_string().contains("expecting )"));
    let _ = fs::remove_file(extra_after_portrait_path);
}

#[test]
fn structured_diagnostics_tag_expecting_and_unexpected_parser_failures() {
    let expecting_src = r#"(kicad_sch
  (version 20260306)
  (generator "eeschema")
  (uuid "74000000-0000-0000-0000-000000000007")
  (paper "A4")
  (wire (pts (bogus 0 0) (xy 1 1)))
)"#;
    let expecting_path = temp_schematic("structured_expect_diagnostic", expecting_src);
    let err = parse_schematic_file(Path::new(&expecting_path)).expect_err("must reject bad pts");
    assert!(err.to_string().contains("parse error at"));
    assert!(err.to_string().contains("expecting xy"));
    match &err {
        Error::Validation { diagnostic, .. } => {
            assert!(matches!(
                diagnostic.kind,
                DiagnosticKind::Expecting { ref expected } if expected == "xy"
            ));
        }
        other => panic!("expected validation error, got {other:?}"),
    }
    let _ = fs::remove_file(expecting_path);

    let unexpected_src = r#"(kicad_sch
  (version 20250114)
  (generator "eeschema")
  (uuid "74000000-0000-0000-0000-000000000008")
  (paper "A4")
  (text "hello" (property "X" "Y"))
)"#;
    let unexpected_path = temp_schematic("structured_unexpected_diagnostic", unexpected_src);
    let err =
        parse_schematic_file(Path::new(&unexpected_path)).expect_err("must reject bad property");
    assert!(err.to_string().contains("parse error at"));
    assert!(err.to_string().contains("unexpected property"));
    match &err {
        Error::Validation { diagnostic, .. } => {
            assert!(matches!(
                diagnostic.kind,
                DiagnosticKind::Unexpected { ref found } if found == "property"
            ));
        }
        other => panic!("expected validation error, got {other:?}"),
    }
    let _ = fs::remove_file(unexpected_path);
}

#[test]
fn validation_diagnostics_render_with_parse_error_prefix() {
    let src = r#"(kicad_sch
  (version 20250114)
  (generator "eeschema")
  (uuid "74000000-0000-0000-0000-00000000000a")
  (paper "A4")
  (title_block (comment 10 "bad"))
)"#;
    let path = temp_schematic("validation_diagnostic_parse_error_prefix", src);
    let err = parse_schematic_file(Path::new(&path)).expect_err("must reject invalid comment");
    let rendered = err.to_string();
    assert!(rendered.contains("parse error at"));
    assert!(!rendered.contains("validation error at"));
    assert!(rendered.contains("Invalid title block comment number"));
    let _ = fs::remove_file(path);
}

#[test]
fn future_version_generator_version_branch_still_owns_close_first() {
    let src = r#"(kicad_sch
  (version 20990101)
  (generator "eeschema")
  (generator_version "9.0" "trailing")
)"#;
    let path = temp_schematic("future_version_generator_version_trailing", src);
    let err = parse_schematic_file(Path::new(&path))
        .expect_err("bad generator_version trailer should fail before future-version check");
    assert!(err.to_string().contains("expecting )"));
    let _ = fs::remove_file(path);
}

#[test]
fn list_generator_version_payload_fails_at_branch_close() {
    let src = r#"(kicad_sch
  (version 20260306)
  (generator "eeschema")
  (generator_version (bogus))
)"#;
    let path = temp_schematic("list_generator_version_payload", src);
    let err = parse_schematic_file(Path::new(&path))
        .expect_err("list generator_version payload should fail at close like upstream");
    assert!(err.to_string().contains("expecting )"));
    let _ = fs::remove_file(path);
}

#[test]
fn defaults_missing_header_version_and_rejects_late_version_section() {
    let missing_src = r#"(kicad_sch
  (generator "eeschema")
  (uuid "76000000-0000-0000-0000-000000000003")
)"#;
    let missing_path = temp_schematic("missing_header_version", missing_src);
    let schematic = parse_schematic_file(Path::new(&missing_path)).expect("must parse");
    assert_eq!(schematic.version, 20260306);
    let paper = schematic.screen.paper.as_ref().expect("default paper");
    assert_eq!(paper.kind, "A4");
    assert_eq!(paper.width, Some(297.0));
    assert_eq!(paper.height, Some(210.0));
    assert!(!paper.portrait);
    let _ = fs::remove_file(missing_path);

    let explicit_a4_src = r#"(kicad_sch
  (generator "eeschema")
  (uuid "76000000-0000-0000-0000-000000000004")
  (paper "A4")
)"#;
    let explicit_a4_path = temp_schematic("explicit_a4_page", explicit_a4_src);
    let explicit = parse_schematic_file(Path::new(&explicit_a4_path)).expect("must parse");
    assert_eq!(explicit.screen.paper, schematic.screen.paper);
    let _ = fs::remove_file(explicit_a4_path);

    let late_src = r#"(kicad_sch
  (generator "eeschema")
  (version 20250114)
  (uuid "76000000-0000-0000-0000-000000000005")
  (paper "A4")
)"#;
    let late_path = temp_schematic("late_version_section", late_src);
    let err = parse_schematic_file(Path::new(&late_path)).expect_err("must reject late version");
    assert!(
        err.to_string()
            .contains(
                "expecting bitmap, bus, bus_alias, bus_entry, class_label, embedded_files, global_label, hierarchical_label, junction, label, line, no_connect, page, paper, rule_area, sheet, symbol, symbol_instances, text, title_block"
            )
    );
    let _ = fs::remove_file(late_path);
}

#[test]
fn missing_generator_section_is_accepted() {
    let src = r#"(kicad_sch
  (version 20260306)
  (uuid "61000000-0000-0000-0000-000000000011")
)"#;
    let path = temp_schematic("missing_generator_section", src);
    let schematic = parse_schematic_file(Path::new(&path)).expect("must parse");

    assert_eq!(schematic.generator, "");
    assert_eq!(schematic.version, 20260306);
    assert_eq!(
        schematic.root_sheet.uuid.as_deref(),
        Some("61000000-0000-0000-0000-000000000011")
    );
    assert_eq!(
        schematic.screen.uuid.as_deref(),
        Some("61000000-0000-0000-0000-000000000011")
    );

    let _ = fs::remove_file(path);
}

#[test]
fn modern_root_sheet_instance_page_is_stored_on_screen_root_page() {
    let src = r#"(kicad_sch
  (version 20221110)
  (generator "eeschema")
  (uuid "40000000-0000-0000-0000-000000000001")
  (sheet
    (property "Sheetname" "Child")
    (property "Sheetfile" "child.kicad_sch"))
  (sheet_instances
    (path "" (page "7"))
    (path "/40000000-0000-0000-0000-000000000003" (page "2")))
)"#;
    let path = temp_schematic("modern_root_sheet_page", src);
    let schematic = parse_schematic_file(Path::new(&path)).expect("must parse");

    assert_eq!(schematic.screen.file_format_version_at_load, Some(20221110));
    assert_eq!(schematic.screen.root_sheet_page.as_deref(), Some("7"));
    assert!(!schematic.screen.content_modified);
    assert_eq!(schematic.screen.sheet_instances.len(), 1);
    assert_eq!(
        schematic.screen.sheet_instances[0].path,
        "/40000000-0000-0000-0000-000000000003"
    );
    assert_eq!(
        schematic.screen.sheet_instances[0].page.as_deref(),
        Some("2")
    );

    let _ = fs::remove_file(path);
}

#[test]
fn root_symbol_instance_paths_are_prefixed_with_root_uuid() {
    let src = r#"(kicad_sch
  (version 20260306)
  (generator "eeschema")
  (uuid "40000000-0000-0000-0000-000000000002")
  (symbol_instances
    (path "" (reference "R1") (unit 1))
    (path "/40000000-0000-0000-0000-000000000003/40000000-0000-0000-0000-000000000004" (reference "R2") (unit 2)))
)"#;
    let path = temp_schematic("root_symbol_instance_path", src);
    let schematic = parse_schematic_file(Path::new(&path)).expect("must parse");

    assert_eq!(schematic.screen.symbol_instances.len(), 2);
    assert_eq!(
        schematic.screen.symbol_instances[0].path,
        "/40000000-0000-0000-0000-000000000002"
    );
    assert_eq!(
        schematic.screen.symbol_instances[1].path,
        "/40000000-0000-0000-0000-000000000002/40000000-0000-0000-0000-000000000003/40000000-0000-0000-0000-000000000004"
    );

    let _ = fs::remove_file(path);
}

#[test]
fn sheet_page_normalization_only_hashes_truly_empty_tokens() {
    let src = r#"(kicad_sch
  (version 20260306)
  (generator "eeschema")
  (uuid "63000000-0000-0000-0000-00000000000d")
  (sheet
    (property "Sheetname" "Child")
    (property "Sheetfile" "child.kicad_sch")
    (instances
      (project "demo"
        (path "/S" (page "   ")))))
  (sheet_instances
    (path "/S2" (page "")))
)"#;
    let path = temp_schematic("sheet_page_normalization_whitespace", src);
    let schematic = parse_schematic_file(Path::new(&path)).expect("must parse");

    let sheet = schematic
        .screen
        .items
        .iter()
        .find_map(|item| match item {
            SchItem::Sheet(sheet) => Some(sheet),
            _ => None,
        })
        .expect("sheet");
    assert_eq!(sheet.instances[0].page.as_deref(), Some(""));
    assert!(schematic.screen.content_modified);
    assert_eq!(
        schematic.screen.sheet_instances[0].page.as_deref(),
        Some("#")
    );

    let _ = fs::remove_file(path);
}

#[test]
fn load_tree_migrates_mid_v7_pot_pin_names() {
    let src = r#"(kicad_sch
  (version 20260306)
  (generator "eeschema")
  (uuid "40000000-0000-0000-0000-000000000005")
  (paper "A4")
  (symbol
    (lib_id "Device:R")
    (property "Reference" "R?")
    (property "Sim_Device" "R")
    (property "Sim_Type" "POT")
    (property "Sim_Pins" "1=+ 2=- 3=w")
    (at 1 2 0))
)"#;
    let path = temp_schematic("loader_migrates_mid_v7_pot_pin_names", src);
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
        Some("1=r1 2=r0 3=w")
    );
    assert_eq!(
        symbol
            .sim_model
            .as_ref()
            .map(|sim_model| sim_model.pins.clone()),
        Some(BTreeMap::from([
            ("1".to_string(), "r1".to_string()),
            ("2".to_string(), "r0".to_string()),
            ("3".to_string(), "w".to_string()),
        ]))
    );

    let _ = fs::remove_file(path);
}

#[test]
fn load_tree_migrates_mid_v7_random_source_fields() {
    let src = r#"(kicad_sch
  (version 20260306)
  (generator "eeschema")
  (uuid "40000000-0000-0000-0000-000000000006")
  (paper "A4")
  (symbol
    (lib_id "Device:I")
    (property "Reference" "I?")
    (property "Sim_Device" "I")
    (property "Sim_Type" "RANDNORMAL")
    (property "Sim_Params" "MIN=0 MAX=0 DT=2N STDDEV=3 MEAN=4")
    (at 1 2 0))
)"#;
    let path = temp_schematic("loader_migrates_mid_v7_random_source_fields", src);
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
            .find(|property| property.key == "Sim.Type")
            .map(|property| property.value.as_str()),
        Some("RANDGAUSSIAN")
    );
    assert_eq!(
        symbol
            .properties
            .iter()
            .find(|property| property.key == "Sim.Params")
            .map(|property| property.value.as_str()),
        Some("ts=2n stddev=3 mean=4")
    );
    assert_eq!(
        symbol
            .sim_model
            .as_ref()
            .and_then(|sim_model| sim_model.model_type.as_deref()),
        Some("RANDGAUSSIAN")
    );
    assert_eq!(
        symbol
            .sim_model
            .as_ref()
            .and_then(|sim_model| sim_model.params.as_deref()),
        Some("ts=2n stddev=3 mean=4")
    );

    let _ = fs::remove_file(path);
}

#[test]
fn load_tree_migrates_mid_v7_mutual_type_to_device() {
    let src = r#"(kicad_sch
  (version 20260306)
  (generator "eeschema")
  (uuid "40000000-0000-0000-0000-000000000007")
  (paper "A4")
  (symbol
    (lib_id "Device:L")
    (property "Reference" "L?")
    (property "Sim_Device" "L")
    (property "Sim_Type" "MUTUAL")
    (property "Sim_Params" "k=0.8")
    (at 1 2 0))
)"#;
    let path = temp_schematic("loader_migrates_mid_v7_mutual_type", src);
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
        Some("K")
    );
    assert!(
        !symbol
            .properties
            .iter()
            .any(|property| property.key == "Sim.Type")
    );
    assert_eq!(
        symbol
            .sim_model
            .as_ref()
            .and_then(|sim_model| sim_model.device.as_deref()),
        Some("K")
    );
    assert_eq!(
        symbol
            .sim_model
            .as_ref()
            .and_then(|sim_model| sim_model.model_type.as_deref()),
        None
    );

    let _ = fs::remove_file(path);
}

#[test]
fn load_tree_records_warning_for_missing_library_base_model() {
    let src = r#"(kicad_sch
  (version 20260306)
  (generator "eeschema")
  (uuid "40000000-0000-0000-0000-000000000910")
  (paper "A4")
  (embedded_files
    (file
      (name "models.lib")
      (type model)
      (data |.model OTHER NPN (BF=100)|)))
  (symbol
    (lib_id "Device:R")
    (property "Reference" "R?")
    (property "Sim.Device" "SPICE")
    (property "Sim.Library" "models.lib")
    (property "Sim.Name" "MODEL")
    (at 1 2 0))
)"#;
    let path = temp_schematic("loader_warns_missing_base_model", src);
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

    assert!(schematic.screen.parse_warnings.iter().any(|warning| {
        warning.contains("Error loading simulation model: could not find base model 'MODEL'")
            && warning.contains("models.lib")
    }));
    assert_eq!(
        symbol
            .sim_model
            .as_ref()
            .and_then(|sim_model| sim_model.resolved_name.as_deref()),
        Some("MODEL")
    );

    let _ = fs::remove_file(path);
}

#[test]
fn load_tree_hydrates_voltage_controlled_current_source_from_value() {
    let src = r#"(kicad_sch
  (version 20260306)
  (generator "eeschema")
  (uuid "40000000-0000-0000-0000-000000000931")
  (paper "A4")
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
    (at 1 2 0))
)"#;
    let path = temp_schematic(
        "loader_hydrates_voltage_controlled_current_source_from_value",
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
fn load_tree_hydrates_current_controlled_voltage_source_from_value() {
    let src = r#"(kicad_sch
  (version 20260306)
  (generator "eeschema")
  (uuid "40000000-0000-0000-0000-000000000931")
  (paper "A4")
  (lib_symbols
    (symbol "Device:H"
      (symbol "H_1_1"
        (pin passive line (at 0 0 0) (length 2.54)
          (name "+" (effects (font (size 1.27 1.27))))
          (number "1" (effects (font (size 1.27 1.27)))))
        (pin passive line (at 0 0 0) (length 2.54)
          (name "-" (effects (font (size 1.27 1.27))))
          (number "2" (effects (font (size 1.27 1.27))))))))
  (symbol
    (lib_id "Device:H")
    (property "Reference" "H?")
    (property "Value" "7")
    (property "Sim.Device" "H")
    (at 1 2 0))
)"#;
    let path = temp_schematic(
        "loader_hydrates_current_controlled_voltage_source_from_value",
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
        Some("7")
    );
    assert_eq!(
        symbol
            .sim_model
            .as_ref()
            .and_then(|sim_model| sim_model.params.as_deref()),
        Some("gain=7")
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
fn load_tree_keeps_lowercase_inferred_source_prefix_as_raw_dc_value() {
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
    (property "Value" "ac 1")
    (at 1 2 0))
)"#;
    let path = temp_schematic("loader_keeps_lowercase_inferred_source_prefix_raw", src);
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
            .and_then(|sim_model| sim_model.model_type.as_deref()),
        Some("DC")
    );
    assert_eq!(
        symbol
            .sim_model
            .as_ref()
            .and_then(|sim_model| sim_model.params.as_deref()),
        Some("dc=\"ac 1\" ")
    );

    let _ = fs::remove_file(path);
}

#[test]
fn load_tree_normalizes_current_resistor_value_notation() {
    let src = r#"(kicad_sch
  (version 20260306)
  (generator "eeschema")
  (uuid "40000000-0000-0000-0000-000000000933")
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
    (property "Value" "3,300u")
    (property "Sim.Device" "R")
    (at 1 2 0))
)"#;
    let path = temp_schematic("loader_normalizes_current_resistor_value_notation", src);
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
        Some(vec![("r".to_string(), "3300u".to_string())])
    );

    let _ = fs::remove_file(path);
}

#[test]
fn load_tree_normalizes_current_source_value_notation() {
    let src = r#"(kicad_sch
  (version 20260306)
  (generator "eeschema")
  (uuid "40000000-0000-0000-0000-000000000934")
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
    (property "Value" "AC 1Meg")
    (property "Sim.Device" "V")
    (property "Sim.Type" "DC")
    (at 1 2 0))
)"#;
    let path = temp_schematic("loader_normalizes_current_source_value_notation", src);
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
        Some(vec![("ac".to_string(), "1M".to_string())])
    );

    let _ = fs::remove_file(path);
}

#[test]
fn load_tree_fixes_legacy_global_power_symbol_value_from_hidden_power_pin() {
    let src = r##"(kicad_sch
  (version 20230220)
  (generator "eeschema")
  (uuid "40000000-0000-0000-0000-00000000090d")
  (paper "A4")
  (lib_symbols
    (symbol "power:VCC"
      (power)
      (property "Reference" "#PWR")
      (property "Value" "VCC")
      (symbol "VCC_1_1"
        (pin power_in line
          (at 0 0 180)
          (length 2.54)
          (hide yes)
          (name "PWR_FLAG")
          (number "1")))))
  (symbol
    (lib_id "power:VCC")
    (property "Reference" "#PWR?")
    (property "Value" "WRONG")
    (at 1 2 0))
)"##;
    let path = temp_schematic("loader_fixes_legacy_global_power_symbol_value", src);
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
        Some("PWR_FLAG")
    );

    let _ = fs::remove_file(path);
}

#[test]
fn load_tree_leaves_local_power_and_visible_power_pins_untouched() {
    let src = r##"(kicad_sch
  (version 20230220)
  (generator "eeschema")
  (uuid "40000000-0000-0000-0000-00000000090e")
  (paper "A4")
  (lib_symbols
    (symbol "power:LOCAL"
      (power)
      (property "Reference" "#PWR")
      (property "Value" "LOCAL")
      (symbol "LOCAL_1_1"
        (pin power_in line
          (at 0 0 180)
          (length 2.54)
          (hide yes)
          (name "LOCALPIN")
          (number "1"))))
    (symbol "power:VISIBLE"
      (power)
      (property "Reference" "#PWR")
      (property "Value" "VISIBLE")
      (symbol "VISIBLE_1_1"
        (pin power_in line
          (at 0 0 180)
          (length 2.54)
          (name "VISIBLEPIN")
          (number "1")))))
  (symbol
    (lib_id "power:LOCAL")
    (lib_name "LOCAL")
    (property "Reference" "#PWR?")
    (property "Value" "KEEP_LOCAL")
    (at 1 2 0))
  (symbol
    (lib_id "power:VISIBLE")
    (property "Reference" "#PWR?")
    (property "Value" "KEEP_VISIBLE")
    (at 3 4 0))
)"##;
    let path = temp_schematic("loader_leaves_local_and_visible_power_symbols", src);
    let loaded = load_schematic_tree(Path::new(&path)).expect("must load");
    let schematic = loaded
        .schematics
        .iter()
        .find(|schematic| schematic.path == path.canonicalize().unwrap_or(path.clone()))
        .expect("loaded schematic");
    let symbols = schematic
        .screen
        .items
        .iter()
        .filter_map(|item| match item {
            SchItem::Symbol(symbol) => Some(symbol),
            _ => None,
        })
        .collect::<Vec<_>>();

    assert_eq!(symbols.len(), 2);
    assert_eq!(
        symbols[0]
            .properties
            .iter()
            .find(|property| property.kind == PropertyKind::SymbolValue)
            .map(|property| property.value.as_str()),
        Some("KEEP_LOCAL")
    );
    assert_eq!(
        symbols[1]
            .properties
            .iter()
            .find(|property| property.kind == PropertyKind::SymbolValue)
            .map(|property| property.value.as_str()),
        Some("KEEP_VISIBLE")
    );

    let _ = fs::remove_file(path);
}

#[test]
fn load_tree_fixes_legacy_power_symbol_value_for_active_unit_pin() {
    let src = r##"(kicad_sch
  (version 20230220)
  (generator "eeschema")
  (uuid "40000000-0000-0000-0000-00000000090f")
  (paper "A4")
  (lib_symbols
    (symbol "power:MULTI"
      (power)
      (property "Reference" "#PWR")
      (property "Value" "MULTI")
      (symbol "MULTI_1_1"
        (pin power_in line
          (at 0 0 180)
          (length 2.54)
          (hide yes)
          (name "UNIT1")
          (number "1")))
      (symbol "MULTI_2_1"
        (pin power_in line
          (at 0 0 180)
          (length 2.54)
          (hide yes)
          (name "UNIT2")
          (number "1")))))
  (symbol
    (lib_id "power:MULTI")
    (unit 2)
    (property "Reference" "#PWR?")
    (property "Value" "WRONG")
    (at 1 2 0))
)"##;
    let path = temp_schematic("loader_fixes_legacy_power_symbol_active_unit", src);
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
        Some("UNIT2")
    );

    let _ = fs::remove_file(path);
}

#[test]
fn load_tree_migrates_comma_separated_legacy_source_fields() {
    let src = r#"(kicad_sch
  (version 20260306)
  (generator "eeschema")
  (uuid "40000000-0000-0000-0000-000000000308")
  (paper "A4")
  (symbol
    (lib_id "Device:V")
    (property "Reference" "V?")
    (property "Value" "seed")
    (property "Spice_Primitive" "V")
    (property "Spice_Model" "pulse(0,2,1n,2n,3n,4n,5n,6)")
    (at 1 2 0))
)"#;
    let path = temp_schematic("loader_migrates_comma_separated_legacy_source_fields", src);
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
            .find(|property| property.key == "Sim.Type")
            .map(|property| property.value.as_str()),
        Some("PULSE")
    );
    assert_eq!(
        symbol
            .properties
            .iter()
            .find(|property| property.key == "Sim.Params")
            .map(|property| property.value.as_str()),
        Some("y1=0 y2=2 td=1n tr=2n tf=3n tw=4n per=5n np=6")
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
            .and_then(|sim_model| sim_model.params.as_deref()),
        Some("y1=0 y2=2 td=1n tr=2n tf=3n tw=4n per=5n np=6")
    );
    assert_eq!(
        symbol
            .sim_model
            .as_ref()
            .map(|sim_model| sim_model.param_pairs.clone()),
        Some(vec![
            ("y1".to_string(), "0".to_string()),
            ("y2".to_string(), "2".to_string()),
            ("td".to_string(), "1n".to_string()),
            ("tr".to_string(), "2n".to_string()),
            ("tf".to_string(), "3n".to_string()),
            ("tw".to_string(), "4n".to_string()),
            ("per".to_string(), "5n".to_string()),
            ("np".to_string(), "6".to_string()),
        ])
    );
    assert_eq!(
        symbol
            .sim_model
            .as_ref()
            .map(|sim_model| sim_model.param_values.clone()),
        Some(BTreeMap::from([
            ("np".to_string(), "6".to_string()),
            ("per".to_string(), "5n".to_string()),
            ("td".to_string(), "1n".to_string()),
            ("tf".to_string(), "3n".to_string()),
            ("tr".to_string(), "2n".to_string()),
            ("tw".to_string(), "4n".to_string()),
            ("y1".to_string(), "0".to_string()),
            ("y2".to_string(), "2".to_string()),
        ]))
    );

    let _ = fs::remove_file(path);
}

#[test]
fn load_tree_migrates_value_backed_legacy_dc_source_fields_when_not_inferred() {
    let src = r#"(kicad_sch
  (version 20260306)
  (generator "eeschema")
  (uuid "40000000-0000-0000-0000-00000000030c")
  (paper "A4")
  (symbol
    (lib_id "Device:V")
    (property "Reference" "X?")
    (property "Value" "dc(1)")
    (property "Spice_Primitive" "V")
    (at 1 2 0))
)"#;
    let path = temp_schematic("loader_migrates_value_backed_legacy_dc_source_fields", src);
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
        Some("1")
    );
    assert_eq!(
        symbol
            .properties
            .iter()
            .find(|property| property.key == "Sim.Type")
            .map(|property| property.value.as_str()),
        Some("DC")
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

    let _ = fs::remove_file(path);
}

#[test]
fn load_tree_migrates_value_backed_legacy_source_fields_when_not_inferred() {
    let src = r#"(kicad_sch
  (version 20260306)
  (generator "eeschema")
  (uuid "40000000-0000-0000-0000-00000000030d")
  (paper "A4")
  (symbol
    (lib_id "Device:V")
    (property "Reference" "X?")
    (property "Value" "pulse(0 2 1n 2n 3n 4n 5n 6)")
    (property "Spice_Primitive" "V")
    (at 1 2 0))
)"#;
    let path = temp_schematic("loader_migrates_value_backed_legacy_source_fields", src);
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
        Some("${SIM.PARAMS}")
    );
    assert_eq!(
        symbol
            .properties
            .iter()
            .find(|property| property.key == "Sim.Type")
            .map(|property| property.value.as_str()),
        Some("PULSE")
    );
    assert_eq!(
        symbol
            .properties
            .iter()
            .find(|property| property.key == "Sim.Params")
            .map(|property| property.value.as_str()),
        Some("y1=0 y2=2 td=1n tr=2n tf=3n tw=4n per=5n np=6")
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
            .and_then(|sim_model| sim_model.origin),
        Some(SimModelOrigin::BuiltIn)
    );
    assert_eq!(
        symbol
            .sim_model
            .as_ref()
            .and_then(|sim_model| sim_model.value_binding),
        Some(SimValueBinding::Params)
    );

    let _ = fs::remove_file(path);
}

#[test]
fn load_tree_migrates_legacy_dc_source_fields() {
    let src = r#"(kicad_sch
  (version 20260306)
  (generator "eeschema")
  (uuid "40000000-0000-0000-0000-000000000007")
  (paper "A4")
  (symbol
    (lib_id "Device:V")
    (property "Reference" "V?")
    (property "Value" "seed")
    (property "Spice_Primitive" "V")
    (property "Spice_Model" "dc(1)")
    (property "Spice_Node_Sequence" "1 2")
    (at 1 2 0))
)"#;
    let path = temp_schematic("loader_migrates_legacy_dc_source_fields", src);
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
    assert_eq!(
        symbol
            .properties
            .iter()
            .find(|property| property.kind == PropertyKind::SymbolValue)
            .map(|property| property.value.as_str()),
        Some("1")
    );
    assert_eq!(
        symbol
            .properties
            .iter()
            .find(|property| property.key == "Sim.Device")
            .map(|property| property.value.as_str()),
        Some("V")
    );
    assert_eq!(
        symbol
            .properties
            .iter()
            .find(|property| property.key == "Sim.Type")
            .map(|property| property.value.as_str()),
        Some("DC")
    );
    assert_eq!(
        symbol
            .properties
            .iter()
            .find(|property| property.key == "Sim.Pins")
            .map(|property| property.value.as_str()),
        Some("1=1 2=2")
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
        None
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
fn load_tree_migrates_legacy_dc_source_fields_with_whitespace_model() {
    let src = r#"(kicad_sch
  (version 20260306)
  (generator "eeschema")
  (uuid "40000000-0000-0000-0000-000000000207")
  (paper "A4")
  (symbol
    (lib_id "Device:V")
    (property "Reference" "V?")
    (property "Value" "seed")
    (property "Spice_Primitive" "V")
    (property "Spice_Model" "dc(\t1)")
    (property "Spice_Node_Sequence" "1 2")
    (at 1 2 0))
)"#;
    let path = temp_schematic("loader_migrates_legacy_dc_source_fields_whitespace", src);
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
        Some("1")
    );
    assert_eq!(
        symbol
            .properties
            .iter()
            .find(|property| property.key == "Sim.Type")
            .map(|property| property.value.as_str()),
        Some("DC")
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

    let _ = fs::remove_file(path);
}

#[test]
fn load_tree_migrates_mixed_case_legacy_dc_source_fields() {
    let src = r#"(kicad_sch
  (version 20260306)
  (generator "eeschema")
  (uuid "40000000-0000-0000-0000-000000000407")
  (paper "A4")
  (symbol
    (lib_id "Device:V")
    (property "Reference" "V?")
    (property "Value" "seed")
    (property "Spice_Primitive" "V")
    (property "Spice_Model" "Dc(1)")
    (property "Spice_Node_Sequence" "1 2")
    (at 1 2 0))
)"#;
    let path = temp_schematic("loader_migrates_mixed_case_legacy_dc_source_fields", src);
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
        Some("1")
    );
    assert_eq!(
        symbol
            .properties
            .iter()
            .find(|property| property.key == "Sim.Type")
            .map(|property| property.value.as_str()),
        Some("DC")
    );

    let _ = fs::remove_file(path);
}

#[test]
fn load_tree_migrates_legacy_sin_source_fields() {
    let src = r#"(kicad_sch
  (version 20260306)
  (generator "eeschema")
  (uuid "40000000-0000-0000-0000-000000000008")
  (paper "A4")
  (symbol
    (lib_id "Device:V")
    (property "Reference" "V?")
    (property "Value" "seed")
    (property "Spice_Primitive" "V")
    (property "Spice_Model" "sin(0 1 1k 2n)")
    (property "Spice_Node_Sequence" "1 2")
    (at 1 2 0))
)"#;
    let path = temp_schematic("loader_migrates_legacy_sin_source_fields", src);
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
    assert_eq!(
        symbol
            .properties
            .iter()
            .find(|property| property.kind == PropertyKind::SymbolValue)
            .map(|property| property.value.as_str()),
        Some("seed")
    );
    assert_eq!(
        symbol
            .properties
            .iter()
            .find(|property| property.key == "Sim.Device")
            .map(|property| property.value.as_str()),
        Some("V")
    );
    assert_eq!(
        symbol
            .properties
            .iter()
            .find(|property| property.key == "Sim.Type")
            .map(|property| property.value.as_str()),
        Some("SIN")
    );
    assert_eq!(
        symbol
            .properties
            .iter()
            .find(|property| property.key == "Sim.Params")
            .map(|property| property.value.as_str()),
        Some("dc=0 ampl=1 f=1k td=2n")
    );
    assert_eq!(
        symbol
            .properties
            .iter()
            .find(|property| property.key == "Sim.Pins")
            .map(|property| property.value.as_str()),
        Some("1=1 2=2")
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
        Some("SIN")
    );
    assert_eq!(
        symbol
            .sim_model
            .as_ref()
            .and_then(|sim_model| sim_model.params.as_deref()),
        Some("dc=0 ampl=1 f=1k td=2n")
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
fn load_tree_migrates_mixed_case_legacy_source_fields() {
    let src = r#"(kicad_sch
  (version 20260306)
  (generator "eeschema")
  (uuid "40000000-0000-0000-0000-000000000408")
  (paper "A4")
  (symbol
    (lib_id "Device:V")
    (property "Reference" "V?")
    (property "Value" "seed")
    (property "Spice_Primitive" "V")
    (property "Spice_Model" "sIn(0 1 1k 2n)")
    (at 1 2 0))
)"#;
    let path = temp_schematic("loader_migrates_mixed_case_legacy_source_fields", src);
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
            .find(|property| property.key == "Sim.Type")
            .map(|property| property.value.as_str()),
        Some("SIN")
    );
    assert_eq!(
        symbol
            .properties
            .iter()
            .find(|property| property.key == "Sim.Params")
            .map(|property| property.value.as_str()),
        Some("dc=0 ampl=1 f=1k td=2n")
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
        Some("SIN")
    );
    assert_eq!(
        symbol
            .sim_model
            .as_ref()
            .and_then(|sim_model| sim_model.params.as_deref()),
        Some("dc=0 ampl=1 f=1k td=2n")
    );

    let _ = fs::remove_file(path);
}

#[test]
fn load_tree_migrates_legacy_pulse_source_fields() {
    let src = r#"(kicad_sch
  (version 20260306)
  (generator "eeschema")
  (uuid "40000000-0000-0000-0000-000000000009")
  (paper "A4")
  (symbol
    (lib_id "Device:I")
    (property "Reference" "I?")
    (property "Value" "seed")
    (property "Spice_Primitive" "I")
    (property "Spice_Model" "pulse(0 2 1n 2n 3n 4n 5n 6)")
    (at 1 2 0))
)"#;
    let path = temp_schematic("loader_migrates_legacy_pulse_source_fields", src);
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
        Some("I")
    );
    assert_eq!(
        symbol
            .properties
            .iter()
            .find(|property| property.key == "Sim.Type")
            .map(|property| property.value.as_str()),
        Some("PULSE")
    );
    assert_eq!(
        symbol
            .properties
            .iter()
            .find(|property| property.key == "Sim.Params")
            .map(|property| property.value.as_str()),
        Some("y1=0 y2=2 td=1n tr=2n tf=3n tw=4n per=5n np=6")
    );
    assert!(
        !symbol
            .properties
            .iter()
            .any(|property| property.key == "Spice_Primitive" || property.key == "Spice_Model")
    );
    assert_eq!(
        symbol
            .properties
            .iter()
            .find(|property| property.kind == PropertyKind::SymbolValue)
            .map(|property| property.value.as_str()),
        Some("seed")
    );
    assert_eq!(
        symbol
            .sim_model
            .as_ref()
            .and_then(|sim_model| sim_model.device.as_deref()),
        Some("I")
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
            .and_then(|sim_model| sim_model.params.as_deref()),
        Some("y1=0 y2=2 td=1n tr=2n tf=3n tw=4n per=5n np=6")
    );
    assert_eq!(
        symbol
            .sim_model
            .as_ref()
            .map(|sim_model| sim_model.param_values.clone()),
        Some(BTreeMap::from([
            ("np".to_string(), "6".to_string()),
            ("per".to_string(), "5n".to_string()),
            ("td".to_string(), "1n".to_string()),
            ("tf".to_string(), "3n".to_string()),
            ("tr".to_string(), "2n".to_string()),
            ("tw".to_string(), "4n".to_string()),
            ("y1".to_string(), "0".to_string()),
            ("y2".to_string(), "2".to_string()),
        ]))
    );

    let _ = fs::remove_file(path);
}

#[test]
fn load_tree_migrates_legacy_pwl_source_fields() {
    let src = r#"(kicad_sch
  (version 20260306)
  (generator "eeschema")
  (uuid "40000000-0000-0000-0000-00000000090a")
  (paper "A4")
  (symbol
    (lib_id "Device:V")
    (property "Reference" "V?")
    (property "Value" "seed")
    (property "Spice_Primitive" "V")
    (property "Spice_Model" "pwl(0 0 1n 5)")
    (property "Spice_Node_Sequence" "1 2")
    (at 1 2 0))
)"#;
    let path = temp_schematic("loader_migrates_legacy_pwl_source_fields", src);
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
    // upstream: PWL internal-model creation from the legacy token
    //   stream fails and falls back to the raw SPICE model branch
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
            .find(|property| property.key == "Sim.Type")
            .map(|property| property.value.as_str()),
        None
    );
    assert_eq!(
        symbol
            .properties
            .iter()
            .find(|property| property.key == "Sim.Params")
            .map(|property| property.value.as_str()),
        Some(r#"type="V" model="pwl(0 0 1n 5)" lib="""#)
    );
    assert_eq!(
        symbol
            .sim_model
            .as_ref()
            .and_then(|sim_model| sim_model.param_values.get("pwl"))
            .map(|value| value.as_str()),
        None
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
        Some("V")
    );
    assert_eq!(
        symbol
            .properties
            .iter()
            .find(|property| property.key == "Sim.Pins")
            .map(|property| property.value.as_str()),
        Some("1=1 2=2")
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
fn load_tree_migrates_legacy_whitenoise_source_fields() {
    let src = r#"(kicad_sch
  (version 20260306)
  (generator "eeschema")
  (uuid "40000000-0000-0000-0000-00000000090b")
  (paper "A4")
  (symbol
    (lib_id "Device:V")
    (property "Reference" "V?")
    (property "Value" "seed")
    (property "Spice_Primitive" "V")
    (property "Spice_Model" "whitenoise(1 2n)")
    (at 1 2 0))
)"#;
    let path = temp_schematic("loader_migrates_legacy_whitenoise_source_fields", src);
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
            .find(|property| property.key == "Sim.Type")
            .map(|property| property.value.as_str()),
        Some("WHITENOISE")
    );
    assert_eq!(
        symbol
            .properties
            .iter()
            .find(|property| property.key == "Sim.Params")
            .map(|property| property.value.as_str()),
        Some("rms=1 dt=2n")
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
        Some("WHITENOISE")
    );
    assert_eq!(
        symbol
            .sim_model
            .as_ref()
            .and_then(|sim_model| sim_model.params.as_deref()),
        Some("rms=1 dt=2n")
    );
    assert_eq!(
        symbol
            .sim_model
            .as_ref()
            .map(|sim_model| sim_model.param_values.clone()),
        Some(BTreeMap::from([
            ("dt".to_string(), "2n".to_string()),
            ("rms".to_string(), "1".to_string()),
        ]))
    );

    let _ = fs::remove_file(path);
}

#[test]
fn load_tree_migrates_legacy_random_source_fields() {
    let src = r#"(kicad_sch
  (version 20260306)
  (generator "eeschema")
  (uuid "40000000-0000-0000-0000-00000000090c")
  (paper "A4")
  (symbol
    (lib_id "Device:I")
    (property "Reference" "I?")
    (property "Value" "seed")
    (property "Spice_Primitive" "I")
    (property "Spice_Model" "randgaussian(1n 2n 3 4)")
    (at 1 2 0))
)"#;
    let path = temp_schematic("loader_migrates_legacy_random_source_fields", src);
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
        Some("I")
    );
    assert_eq!(
        symbol
            .properties
            .iter()
            .find(|property| property.key == "Sim.Type")
            .map(|property| property.value.as_str()),
        Some("RANDGAUSSIAN")
    );
    assert_eq!(
        symbol
            .properties
            .iter()
            .find(|property| property.key == "Sim.Params")
            .map(|property| property.value.as_str()),
        Some("ts=1n td=2n stddev=3 mean=4")
    );
    assert_eq!(
        symbol
            .sim_model
            .as_ref()
            .and_then(|sim_model| sim_model.device.as_deref()),
        Some("I")
    );
    assert_eq!(
        symbol
            .sim_model
            .as_ref()
            .and_then(|sim_model| sim_model.model_type.as_deref()),
        Some("RANDGAUSSIAN")
    );
    assert_eq!(
        symbol
            .sim_model
            .as_ref()
            .and_then(|sim_model| sim_model.params.as_deref()),
        Some("ts=1n td=2n stddev=3 mean=4")
    );
    assert_eq!(
        symbol
            .sim_model
            .as_ref()
            .map(|sim_model| sim_model.param_values.clone()),
        Some(BTreeMap::from([
            ("mean".to_string(), "4".to_string()),
            ("stddev".to_string(), "3".to_string()),
            ("td".to_string(), "2n".to_string()),
            ("ts".to_string(), "1n".to_string()),
        ]))
    );

    let _ = fs::remove_file(path);
}

#[test]
fn load_tree_defaults_source_pin_map_for_legacy_source_models() {
    let src = r#"(kicad_sch
  (version 20260306)
  (generator "eeschema")
  (uuid "40000000-0000-0000-0000-000000000109")
  (paper "A4")
  (lib_symbols
    (symbol "Device:V"
      (symbol "V_1_1"
        (pin passive line (at 0 0 180) (length 2.54) (name "+") (number "2"))
        (pin passive line (at 10 0 0) (length 2.54) (name "-") (number "1")))))
  (symbol
    (lib_id "Device:V")
    (property "Reference" "V?")
    (property "Value" "seed")
    (property "Spice_Primitive" "V")
    (property "Spice_Model" "pulse(0 2 1n 2n 3n 4n 5n 6)")
    (at 1 2 0))
)"#;
    let path = temp_schematic("loader_defaults_legacy_source_pin_map", src);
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
        Some("V")
    );
    assert_eq!(
        symbol
            .properties
            .iter()
            .find(|property| property.key == "Sim.Type")
            .map(|property| property.value.as_str()),
        Some("PULSE")
    );
    assert_eq!(
        symbol
            .properties
            .iter()
            .find(|property| property.key == "Sim.Pins")
            .map(|property| property.value.as_str()),
        Some("1=+ 2=-")
    );
    assert_eq!(
        symbol
            .sim_model
            .as_ref()
            .map(|sim_model| sim_model.pins.clone()),
        Some(BTreeMap::from([
            ("1".to_string(), "+".to_string()),
            ("2".to_string(), "-".to_string()),
        ]))
    );

    let _ = fs::remove_file(path);
}

#[test]
fn load_tree_migrates_legacy_exp_source_fields() {
    let src = r#"(kicad_sch
  (version 20260306)
  (generator "eeschema")
  (uuid "40000000-0000-0000-0000-00000000000a")
  (paper "A4")
  (symbol
    (lib_id "Device:V")
    (property "Reference" "V?")
    (property "Value" "seed")
    (property "Spice_Primitive" "V")
    (property "Spice_Model" "exp(0 5 1n 2n 3n 4n)")
    (at 1 2 0))
)"#;
    let path = temp_schematic("loader_migrates_legacy_exp_source_fields", src);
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
            .find(|property| property.key == "Sim.Type")
            .map(|property| property.value.as_str()),
        Some("EXP")
    );
    assert_eq!(
        symbol
            .properties
            .iter()
            .find(|property| property.key == "Sim.Params")
            .map(|property| property.value.as_str()),
        Some("y1=0 y2=5 td1=1n tau1=2n td2=3n tau2=4n")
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
        Some("EXP")
    );
    assert_eq!(
        symbol
            .sim_model
            .as_ref()
            .and_then(|sim_model| sim_model.params.as_deref()),
        Some("y1=0 y2=5 td1=1n tau1=2n td2=3n tau2=4n")
    );

    let _ = fs::remove_file(path);
}

#[test]
fn load_tree_migrates_legacy_am_source_fields() {
    let src = r#"(kicad_sch
  (version 20260306)
  (generator "eeschema")
  (uuid "40000000-0000-0000-0000-00000000000b")
  (paper "A4")
  (symbol
    (lib_id "Device:V")
    (property "Reference" "V?")
    (property "Value" "seed")
    (property "Spice_Primitive" "V")
    (property "Spice_Model" "am(1 2 3 4k 5k 6n 7 8)")
    (at 1 2 0))
)"#;
    let path = temp_schematic("loader_migrates_legacy_am_source_fields", src);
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
            .find(|property| property.key == "Sim.Type")
            .map(|property| property.value.as_str()),
        Some("AM")
    );
    assert_eq!(
        symbol
            .properties
            .iter()
            .find(|property| property.key == "Sim.Params")
            .map(|property| property.value.as_str()),
        Some("vo=1 vmo=2 vma=3 fm=4k fc=5k td=6n phasem=7 phasec=8")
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
        Some("AM")
    );
    assert_eq!(
        symbol
            .sim_model
            .as_ref()
            .and_then(|sim_model| sim_model.params.as_deref()),
        Some("vo=1 vmo=2 vma=3 fm=4k fc=5k td=6n phasem=7 phasec=8")
    );

    let _ = fs::remove_file(path);
}

#[test]
fn load_tree_migrates_legacy_sffm_source_fields() {
    let src = r#"(kicad_sch
  (version 20260306)
  (generator "eeschema")
  (uuid "40000000-0000-0000-0000-00000000000c")
  (paper "A4")
  (symbol
    (lib_id "Device:I")
    (property "Reference" "I?")
    (property "Value" "seed")
    (property "Spice_Primitive" "I")
    (property "Spice_Model" "sffm(1 2 3k 4 5k 6 7)")
    (property "Spice_Node_Sequence" "2 1")
    (at 1 2 0))
)"#;
    let path = temp_schematic("loader_migrates_legacy_sffm_source_fields", src);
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
        Some("I")
    );
    assert_eq!(
        symbol
            .properties
            .iter()
            .find(|property| property.key == "Sim.Type")
            .map(|property| property.value.as_str()),
        Some("SFFM")
    );
    assert_eq!(
        symbol
            .properties
            .iter()
            .find(|property| property.key == "Sim.Params")
            .map(|property| property.value.as_str()),
        Some("vo=1 va=2 fm=3k mdi=4 fc=5k phasem=6 phasec=7")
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
        Some("I")
    );
    assert_eq!(
        symbol
            .sim_model
            .as_ref()
            .and_then(|sim_model| sim_model.model_type.as_deref()),
        Some("SFFM")
    );
    assert_eq!(
        symbol
            .sim_model
            .as_ref()
            .and_then(|sim_model| sim_model.params.as_deref()),
        Some("vo=1 va=2 fm=3k mdi=4 fc=5k phasem=6 phasec=7")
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
fn sheet_pin_without_at_keeps_default_geometry() {
    let src = r#"(kicad_sch
  (version 20231120)
  (generator "eeschema")
  (uuid "40000000-0000-0000-0000-00000000000d")
  (paper "A4")
  (sheet
    (property "Sheetname" "Child")
    (property "Sheetfile" "child.kicad_sch")
    (pin "IN" input))
)"#;
    let path = temp_schematic("sheet_pin_without_at", src);
    let schematic = parse_schematic_file(Path::new(&path)).expect("must parse");

    let sheet = schematic
        .screen
        .items
        .iter()
        .find_map(|item| match item {
            SchItem::Sheet(sheet) => Some(sheet),
            _ => None,
        })
        .expect("sheet");
    assert_eq!(sheet.pins.len(), 1);
    assert_eq!(sheet.pins[0].at, [0.0, 0.0]);
    assert_eq!(sheet.pins[0].side, SheetSide::Left);

    let _ = fs::remove_file(path);
}

#[test]
fn sheet_pin_without_at_uses_current_sheet_orientation() {
    let src = r#"(kicad_sch
  (version 20231120)
  (generator "eeschema")
  (uuid "63000000-0000-0000-0000-00000000000e")
  (paper "A4")
  (sheet
    (size 5 20)
    (property "Sheetname" "Child")
    (property "Sheetfile" "child.kicad_sch")
    (pin "IN" input))
)"#;
    let path = temp_schematic("sheet_pin_without_at_vertical_sheet", src);
    let schematic = parse_schematic_file(Path::new(&path)).expect("must parse");

    let sheet = schematic
        .screen
        .items
        .iter()
        .find_map(|item| match item {
            SchItem::Sheet(sheet) => Some(sheet),
            _ => None,
        })
        .expect("sheet");
    assert_eq!(sheet.pins.len(), 1);
    assert_eq!(sheet.pins[0].at, [0.0, 0.0]);
    assert_eq!(sheet.pins[0].side, SheetSide::Top);

    let _ = fs::remove_file(path);
}

#[test]
fn sheet_pin_before_size_keeps_pre_size_default_side() {
    let src = r#"(kicad_sch
  (version 20231120)
  (generator "eeschema")
  (uuid "63000000-0000-0000-0000-00000000000f")
  (paper "A4")
  (sheet
    (property "Sheetname" "Child")
    (property "Sheetfile" "child.kicad_sch")
    (pin "IN" input)
    (size 5 20))
)"#;
    let path = temp_schematic("sheet_pin_before_size_default_side", src);
    let schematic = parse_schematic_file(Path::new(&path)).expect("must parse");

    let sheet = schematic
        .screen
        .items
        .iter()
        .find_map(|item| match item {
            SchItem::Sheet(sheet) => Some(sheet),
            _ => None,
        })
        .expect("sheet");
    assert_eq!(sheet.pins.len(), 1);
    assert_eq!(sheet.pins[0].side, SheetSide::Left);

    let _ = fs::remove_file(path);
}

#[test]
fn sheet_pin_before_at_moves_with_sheet_position() {
    let src = r#"(kicad_sch
  (version 20231120)
  (generator "eeschema")
  (uuid "63000000-0000-0000-0000-000000000010")
  (paper "A4")
  (sheet
    (property "Sheetname" "Child")
    (property "Sheetfile" "child.kicad_sch")
    (pin "IN" input)
    (at 11 22))
)"#;
    let path = temp_schematic("sheet_pin_before_at_moves_with_sheet", src);
    let schematic = parse_schematic_file(Path::new(&path)).expect("must parse");

    let sheet = schematic
        .screen
        .items
        .iter()
        .find_map(|item| match item {
            SchItem::Sheet(sheet) => Some(sheet),
            _ => None,
        })
        .expect("sheet");
    assert_eq!(sheet.pins.len(), 1);
    assert_eq!(sheet.pins[0].at, [11.0, 22.0]);
    assert_eq!(sheet.pins[0].side, SheetSide::Left);

    let _ = fs::remove_file(path);
}

#[test]
fn sheet_pin_at_uses_explicit_side_on_sheet_edge() {
    let src = r#"(kicad_sch
  (version 20231120)
  (generator "eeschema")
  (uuid "63000000-0000-0000-0000-000000000011")
  (paper "A4")
  (sheet
    (at 10 20)
    (size 30 40)
    (property "Sheetname" "Child")
    (property "Sheetfile" "child.kicad_sch")
    (pin "IN" input (at 999 25 0)))
)"#;
    let path = temp_schematic("sheet_pin_at_uses_explicit_side_edge", src);
    let schematic = parse_schematic_file(Path::new(&path)).expect("must parse");

    let sheet = schematic
        .screen
        .items
        .iter()
        .find_map(|item| match item {
            SchItem::Sheet(sheet) => Some(sheet),
            _ => None,
        })
        .expect("sheet");
    assert_eq!(sheet.pins.len(), 1);
    assert_eq!(sheet.pins[0].at, [40.0, 20.0]);
    assert_eq!(sheet.pins[0].side, SheetSide::Right);

    let _ = fs::remove_file(path);
}

#[test]
fn sheet_size_reconstrains_existing_pin_position() {
    let src = r#"(kicad_sch
  (version 20231120)
  (generator "eeschema")
  (uuid "63000000-0000-0000-0000-000000000012")
  (paper "A4")
  (sheet
    (size 50 50)
    (property "Sheetname" "Child")
    (property "Sheetfile" "child.kicad_sch")
    (pin "IN" input (at 0 30 180))
    (size 10 20))
)"#;
    let path = temp_schematic("sheet_size_reconstrains_existing_pin", src);
    let schematic = parse_schematic_file(Path::new(&path)).expect("must parse");

    let sheet = schematic
        .screen
        .items
        .iter()
        .find_map(|item| match item {
            SchItem::Sheet(sheet) => Some(sheet),
            _ => None,
        })
        .expect("sheet");
    assert_eq!(sheet.pins.len(), 1);
    assert_eq!(sheet.pins[0].at, [0.0, 20.0]);
    assert_eq!(sheet.pins[0].side, SheetSide::Left);

    let _ = fs::remove_file(path);
}

#[test]
fn sheet_pin_without_at_uses_sheet_owner_position_defaults() {
    let src = r#"(kicad_sch
  (version 20231120)
  (generator "eeschema")
  (uuid "63000000-0000-0000-0000-000000000013")
  (paper "A4")
  (sheet
    (at 11 22)
    (property "Sheetname" "Child")
    (property "Sheetfile" "child.kicad_sch")
    (pin "IN" input))
)"#;
    let path = temp_schematic("sheet_pin_without_at_owner_position", src);
    let schematic = parse_schematic_file(Path::new(&path)).expect("must parse");

    let sheet = schematic
        .screen
        .items
        .iter()
        .find_map(|item| match item {
            SchItem::Sheet(sheet) => Some(sheet),
            _ => None,
        })
        .expect("sheet");
    assert_eq!(sheet.pins.len(), 1);
    assert_eq!(sheet.pins[0].at, [11.0, 0.0]);
    assert_eq!(sheet.pins[0].side, SheetSide::Left);

    let _ = fs::remove_file(path);
}

#[test]
fn private_only_survives_on_true_user_fields() {
    let src = r#"(kicad_sch
  (version 20250114)
  (generator "eeschema")
  (uuid "77000000-0000-0000-0000-000000000007")
  (paper "A4")
  (symbol (lib_id "Device:R") (at 1 2 0)
    (property private "UserField" "sym"))
  (sheet (at 0 0) (size 10 10)
    (property "Sheetname" "Child")
    (property "Sheetfile" "child.kicad_sch")
    (property private "UserField" "sheet"))
  (global_label "G" (shape input) (at 0 0 0)
    (property private "UserField" "glob"))
)"#;
    let path = temp_schematic("private_true_user_fields", src);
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
    let symbol_user = symbol
        .properties
        .iter()
        .find(|property| property.key == "UserField")
        .expect("symbol user field");
    assert!(symbol_user.is_private);

    let sheet = schematic
        .screen
        .items
        .iter()
        .find_map(|item| match item {
            SchItem::Sheet(sheet) => Some(sheet),
            _ => None,
        })
        .expect("sheet");
    let sheet_user = sheet
        .properties
        .iter()
        .find(|property| property.kind == ki2::model::PropertyKind::SheetUser)
        .expect("sheet user field");
    assert_eq!(sheet_user.id, Some(9));
    assert!(!sheet_user.is_private);

    let global = schematic
        .screen
        .items
        .iter()
        .find_map(|item| match item {
            SchItem::Label(label) if label.kind == LabelKind::Global => Some(label),
            _ => None,
        })
        .expect("global label");
    let global_user = global
        .properties
        .iter()
        .find(|property| property.key == "UserField")
        .expect("global user field");
    assert!(global_user.is_private);

    let _ = fs::remove_file(path);
}

#[test]
fn sheet_user_fields_advance_pending_ordinals() {
    let src = r#"(kicad_sch
  (version 20260306)
  (generator "eeschema")
  (uuid "50000000-0000-0000-0000-000000000002")
  (paper "A4")
  (sheet
    (at 0 0)
    (size 10 10)
    (property "Sheetname" "Child")
    (property "Sheetfile" "child.kicad_sch")
    (property "UserA" "A")
    (property "UserB" "B"))
)"#;
    let path = temp_schematic("sheet_user_field_ordinals", src);
    let schematic = parse_schematic_file(Path::new(&path)).expect("must parse");

    let mut ordinals = schematic
        .screen
        .items
        .iter()
        .find_map(|item| match item {
            SchItem::Sheet(sheet) => Some(
                sheet
                    .properties
                    .iter()
                    .filter(|property| property.kind == PropertyKind::SheetUser)
                    .map(|property| (property.key.as_str(), property.ordinal))
                    .collect::<Vec<_>>(),
            ),
            _ => None,
        })
        .expect("sheet");
    ordinals.sort_by_key(|(key, _)| *key);
    assert_eq!(ordinals, vec![("UserA", 42), ("UserB", 42)]);

    let _ = fs::remove_file(path);
}

#[test]
fn respects_hide_inside_property_effects() {
    let src = r#"(kicad_sch
  (version 20231120)
  (generator "eeschema")
  (uuid "50000000-0000-0000-0000-000000000003")
  (paper "A4")
  (symbol
    (lib_id "Device:R")
    (at 10 20 0)
    (property "UserField" "R1"
      (effects (hide) (font (size 1.27 1.27)))))
)"#;
    let path = temp_schematic("property_effects_hide", src);
    let schematic = parse_schematic_file(Path::new(&path)).expect("must parse");

    let property = schematic
        .screen
        .items
        .iter()
        .find_map(|item| match item {
            SchItem::Symbol(symbol) => symbol
                .properties
                .iter()
                .find(|property| property.key == "UserField"),
            _ => None,
        })
        .expect("property");

    assert!(!property.visible);
    assert!(property.has_effects);
    assert!(property.effects.as_ref().expect("effects").hidden);

    let _ = fs::remove_file(path);
}

#[test]
fn sheet_does_not_require_at_or_size() {
    let src = r#"(kicad_sch
  (version 20231120)
  (generator "eeschema")
  (uuid "50000000-0000-0000-0000-000000000005")
  (paper "A4")
  (sheet
    (property "Sheetname" "Child")
    (property "Sheetfile" "child.kicad_sch"))
)"#;
    let path = temp_schematic("sheet_without_at_or_size", src);
    let schematic =
        parse_schematic_file(Path::new(&path)).expect("must accept sheet without at or size");
    let sheet = schematic
        .screen
        .items
        .iter()
        .find_map(|item| match item {
            SchItem::Sheet(sheet) => Some(sheet),
            _ => None,
        })
        .expect("sheet");
    assert_eq!(sheet.at, [0.0, 0.0]);
    assert_eq!(sheet.size, [0.0, 0.0]);
    assert_eq!(sheet.border_width, 0.0);
    assert_eq!(sheet.border_color, None);
    assert_eq!(sheet.background_color, None);
    let _ = fs::remove_file(path);
}

#[test]
fn canonicalizes_and_replaces_mandatory_properties() {
    let src = r#"(kicad_sch
  (version 20231120)
  (generator "eeschema")
  (uuid "50000000-0000-0000-0000-000000000007")
  (paper "A4")
  (symbol
    (lib_id "Device:R")
    (at 10 20 0)
    (property "Reference" "R1")
    (property "reference" "R2")
    (property "Value" "10k"))
  (sheet (at 0 0) (size 20 10)
    (property "Sheet name" "Legacy Name")
    (property "Sheetname" "New Name")
    (property "Sheet file" "legacy.kicad_sch")
    (property "Sheetfile" "new.kicad_sch"))
)"#;
    let path = temp_schematic("canonical_props", src);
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
    let reference = symbol
        .properties
        .iter()
        .find(|property| property.key == "Reference")
        .expect("reference property");
    assert_eq!(reference.value, "R2");
    assert_eq!(
        symbol
            .properties
            .iter()
            .filter(|property| property.key == "Reference")
            .count(),
        1
    );

    let sheet = schematic
        .screen
        .items
        .iter()
        .find_map(|item| match item {
            SchItem::Sheet(sheet) => Some(sheet),
            _ => None,
        })
        .expect("sheet");
    assert_eq!(sheet.name(), Some("Legacy Name"));
    assert_eq!(sheet.filename().as_deref(), Some("legacy.kicad_sch"));
    assert_eq!(
        sheet
            .properties
            .iter()
            .filter(|property| property.kind == PropertyKind::SheetName)
            .count(),
        2
    );
    assert_eq!(
        sheet
            .properties
            .iter()
            .filter(|property| property.kind == PropertyKind::SheetFile)
            .count(),
        2
    );

    let _ = fs::remove_file(path);
}

#[test]
fn recovers_legacy_sheet_field_ids_during_parse() {
    let src = r#"(kicad_sch
  (version 20200310)
  (generator "eeschema")
  (uuid "63000000-0000-0000-0000-000000000018")
  (paper "A4")
  (sheet
    (property "UserField" "Child" (id 0))
    (property "AnotherField" "child.kicad_sch" (id 0)))
)"#;
    let path = temp_schematic("legacy_sheet_field_ids", src);
    let schematic = parse_schematic_file(Path::new(&path)).expect("must parse");

    let sheet = schematic
        .screen
        .items
        .iter()
        .find_map(|item| match item {
            SchItem::Sheet(sheet) => Some(sheet),
            _ => None,
        })
        .expect("sheet");

    let name = sheet
        .properties
        .iter()
        .find(|property| property.kind == PropertyKind::SheetName)
        .expect("sheet name");
    assert_eq!(name.key, "Sheetname");
    assert_eq!(name.id, Some(7));

    let file = sheet
        .properties
        .iter()
        .find(|property| property.kind == PropertyKind::SheetFile)
        .expect("sheet file");
    assert_eq!(file.key, "Sheetfile");
    assert_eq!(file.id, Some(8));

    let _ = fs::remove_file(path);
}

#[test]
fn raw_shape_and_textbox_uuids_do_not_increment_duplicates() {
    let src = r#"(kicad_sch
  (version 20260306)
  (generator "eeschema")
  (uuid "78000000-0000-0000-0000-000000000004")
  (paper "A4")
  (arc (start 0 0) (mid 1 1) (end 2 0) (uuid "00000000-0000-0000-0000-000000000001"))
  (rectangle (start 0 0) (end 1 1) (uuid "00000000-0000-0000-0000-000000000001"))
  (bezier (pts (xy 0 0) (xy 1 1) (xy 2 1) (xy 3 0)) (uuid "00000000-0000-0000-0000-000000000001"))
  (text_box "A" (at 0 0 0) (size 1 1) (uuid "00000000-0000-0000-0000-000000000002"))
  (text_box "B" (at 2 0 0) (size 1 1) (uuid "00000000-0000-0000-0000-000000000002"))
)"#;
    let path = temp_schematic("raw_shape_textbox_duplicate_uuids", src);
    let schematic = parse_schematic_file(Path::new(&path)).expect("must parse");

    let raw_shape_uuids = schematic
        .screen
        .items
        .iter()
        .filter_map(|item| match item {
            SchItem::Shape(shape) => shape.uuid.clone(),
            _ => None,
        })
        .collect::<Vec<_>>();
    let text_box_uuids = schematic
        .screen
        .items
        .iter()
        .filter_map(|item| match item {
            SchItem::TextBox(text_box) => text_box.uuid.clone(),
            _ => None,
        })
        .collect::<Vec<_>>();

    assert_eq!(
        raw_shape_uuids,
        vec![
            "00000000-0000-0000-0000-000000000001".to_string(),
            "00000000-0000-0000-0000-000000000001".to_string(),
            "00000000-0000-0000-0000-000000000001".to_string(),
        ]
    );
    assert_eq!(
        text_box_uuids,
        vec![
            "00000000-0000-0000-0000-000000000002".to_string(),
            "00000000-0000-0000-0000-000000000002".to_string(),
        ]
    );

    let _ = fs::remove_file(path);
}

#[test]
fn parsed_kiid_branches_still_increment_duplicate_uuids() {
    let src = r#"(kicad_sch
  (version 20260306)
  (generator "eeschema")
  (uuid "00000000-0000-0000-0000-000000000010")
  (paper "A4")
  (junction (at 0 0) (uuid "00000000-0000-0000-0000-000000000011"))
  (junction (at 1 1) (uuid "00000000-0000-0000-0000-000000000011"))
  (polyline (pts (xy 0 0) (xy 1 1) (xy 2 0)) (uuid "00000000-0000-0000-0000-000000000012"))
  (polyline (pts (xy 3 0) (xy 4 1) (xy 5 0)) (uuid "00000000-0000-0000-0000-000000000012"))
)"#;
    let path = temp_schematic("parsed_kiid_duplicate_junction_uuids", src);
    let schematic = parse_schematic_file(Path::new(&path)).expect("must parse");

    let uuids = schematic
        .screen
        .items
        .iter()
        .filter_map(|item| match item {
            SchItem::Junction(junction) => junction.uuid.clone(),
            SchItem::Shape(shape) if shape.kind == ShapeKind::Polyline => shape.uuid.clone(),
            _ => None,
        })
        .collect::<Vec<_>>();

    assert_eq!(
        uuids,
        vec![
            "00000000-0000-0000-0000-000000000011".to_string(),
            "00000000-0000-0000-0000-000000000012".to_string(),
            "00000000-0000-0000-0000-000000000013".to_string(),
            "00000000-0000-0000-0000-000000000014".to_string(),
        ]
    );

    let _ = fs::remove_file(path);
}

#[test]
fn global_label_without_user_fields_keeps_parser_default_autoplace_state() {
    let src = r#"(kicad_sch
  (version 20260306)
  (generator "eeschema")
  (uuid "78000000-0000-0000-0000-000000000005")
  (paper "A4")
  (global_label "GL" (at 1 2 0) (shape input) (uuid "79000000-0000-0000-0000-000000000005"))
)"#;
    let path = temp_schematic("global_label_default_autoplace", src);
    let schematic = parse_schematic_file(Path::new(&path)).expect("must parse");

    let global = schematic
        .screen
        .items
        .iter()
        .find_map(|item| match item {
            SchItem::Label(label) if label.kind == LabelKind::Global => Some(label),
            _ => None,
        })
        .expect("global label");

    assert_eq!(global.fields_autoplaced, FieldAutoplacement::None);
    assert_eq!(global.properties.len(), 1);
    assert_eq!(
        global.properties[0].kind,
        PropertyKind::GlobalLabelIntersheetRefs
    );

    let _ = fs::remove_file(path);
}

#[test]
fn rounds_shared_xy_values_to_integer_schematic_internal_units() {
    let src = r#"(kicad_sch
  (version 20260306)
  (generator "eeschema")
  (uuid "63000000-0000-0000-0000-00000000001e")
  (paper "A4")
  (wire (pts (xy 0.00006 -0.00006) (xy 0.00004 -0.00004))))"#;
    let path = temp_schematic("rounded_shared_xy", src);
    let schematic = parse_schematic_file(Path::new(&path)).expect("must parse");
    let wire = schematic
        .screen
        .items
        .iter()
        .find_map(|item| match item {
            SchItem::Wire(wire) => Some(wire),
            _ => None,
        })
        .expect("wire");

    assert_eq!(wire.points[0], [0.0001, -0.0001]);
    assert_eq!(wire.points[1], [0.0, 0.0]);

    let _ = fs::remove_file(path);
}

#[test]
fn global_label_starts_with_hidden_intersheet_refs_field() {
    let src = r#"(kicad_sch
  (version 20260306)
  (generator "eeschema")
  (uuid "63000000-0000-0000-0000-00000000001f")
  (global_label "GL")
)"#;
    let path = temp_schematic("global_label_default_intersheet_field", src);
    let schematic = parse_schematic_file(Path::new(&path)).expect("must parse");

    let global = schematic
        .screen
        .items
        .iter()
        .find_map(|item| match item {
            SchItem::Label(label) if label.kind == LabelKind::Global => Some(label),
            _ => None,
        })
        .expect("global label");
    let intersheet_refs = global
        .properties
        .iter()
        .find(|property| property.kind == PropertyKind::GlobalLabelIntersheetRefs)
        .expect("intersheet refs field");

    assert_eq!(global.fields_autoplaced, FieldAutoplacement::None);
    assert_eq!(intersheet_refs.id, Some(6));
    assert_eq!(intersheet_refs.key, "Intersheet References");
    assert_eq!(intersheet_refs.value, "${INTERSHEET_REFS}");
    assert_eq!(intersheet_refs.at, Some([0.0, 0.0]));
    assert!(!intersheet_refs.visible);

    let _ = fs::remove_file(path);
}

#[test]
fn global_label_at_moves_default_intersheet_refs_field_during_parse() {
    let src = r#"(kicad_sch
  (version 20260306)
  (generator "eeschema")
  (uuid "63000000-0000-0000-0000-000000000020")
  (paper "A4")
  (global_label "GL" (at 10 20 0))
)"#;
    let path = temp_schematic("global_label_at_moves_default_iref_field", src);
    let schematic = parse_schematic_file(Path::new(&path)).expect("must parse");

    let global = schematic
        .screen
        .items
        .iter()
        .find_map(|item| match item {
            SchItem::Label(label) if label.kind == LabelKind::Global => Some(label),
            _ => None,
        })
        .expect("global label");
    let intersheet_refs = global
        .properties
        .iter()
        .find(|property| property.kind == PropertyKind::GlobalLabelIntersheetRefs)
        .expect("intersheet refs field");

    assert_eq!(intersheet_refs.at, Some([10.0, 20.0]));
    assert!(!intersheet_refs.visible);

    let _ = fs::remove_file(path);
}

#[test]
fn label_at_offsets_existing_fields_during_parse() {
    let src = r#"(kicad_sch
  (version 20260306)
  (generator "eeschema")
  (uuid "60000000-0000-0000-0000-000000000079")
  (paper "A4")
  (label "L"
    (property "User" "V" (at 3 4 0))
    (at 10 20 0))
)"#;
    let path = temp_schematic("label_at_offsets_existing_fields", src);
    let schematic = parse_schematic_file(Path::new(&path)).expect("must parse");

    let label = schematic
        .screen
        .items
        .iter()
        .find_map(|item| match item {
            SchItem::Label(label) if label.kind == LabelKind::Local => Some(label),
            _ => None,
        })
        .expect("label");
    let property = label
        .properties
        .iter()
        .find(|property| property.key == "User")
        .expect("user field");

    assert_eq!(property.at, Some([13.0, 24.0]));

    let _ = fs::remove_file(path);
}

#[test]
fn non_local_labels_do_not_require_shape() {
    let src = r#"(kicad_sch
  (version 20250114)
  (generator "eeschema")
  (uuid "60000000-0000-0000-0000-000000000096")
  (paper "A4")
  (global_label "VCC" (at 5 6 180) (uuid "78000000-0000-0000-0000-00000000000c"))
  (hierarchical_label "NET_A" (at 7 8 90) (uuid "78000000-0000-0000-0000-00000000000d"))
)"#;
    let path = temp_schematic("non_local_labels_without_shape", src);
    let schematic =
        parse_schematic_file(Path::new(&path)).expect("must accept non-local labels without shape");
    let labels: Vec<_> = schematic
        .screen
        .items
        .iter()
        .filter_map(|item| match item {
            SchItem::Label(label) => Some(label),
            _ => None,
        })
        .collect();
    assert_eq!(labels.len(), 2);
    assert_eq!(labels[0].shape, LabelShape::Bidirectional);
    assert_eq!(labels[1].shape, LabelShape::Input);
    let _ = fs::remove_file(path);
}

#[test]
fn passive_label_shape_maps_to_upstream_unspecified_shape() {
    let src = r#"(kicad_sch
  (version 20260306)
  (generator "eeschema")
  (uuid "60000000-0000-0000-0000-000000000003")
  (global_label "VCC" (shape passive))
)"#;
    let path = temp_schematic("passive_label_shape_unspecified", src);
    let schematic = parse_schematic_file(Path::new(&path)).expect("must parse passive label");
    let label = schematic
        .screen
        .items
        .iter()
        .find_map(|item| match item {
            SchItem::Label(label) => Some(label),
            _ => None,
        })
        .expect("global label");
    assert_eq!(label.shape, LabelShape::Unspecified);

    let _ = fs::remove_file(path);
}

#[test]
fn bare_effects_font_payload_cannot_have_trailing_siblings() {
    let src = r#"(kicad_sch
  (version 20260306)
  (generator "eeschema")
  (uuid "60000000-0000-0000-0000-000000000021")
  (text "note" (effects font size 1 1 bold))
)"#;
    let path = temp_schematic("bare_effects_font_trailing", src);
    let err = parse_schematic_file(Path::new(&path))
        .expect_err("bare font payload should close immediately like upstream");
    assert!(err.to_string().contains("expecting )"));
    let _ = fs::remove_file(path);
}

#[test]
fn bare_effects_href_head_cannot_have_trailing_siblings() {
    let src = r#"(kicad_sch
  (version 20260306)
  (generator "eeschema")
  (uuid "60000000-0000-0000-0000-000000000022")
  (text "note" (effects href "https://example.com" hide))
)"#;
    let path = temp_schematic("bare_effects_href_trailing", src);
    let err = parse_schematic_file(Path::new(&path))
        .expect_err("bare href head should close immediately like upstream");
    assert!(err.to_string().contains("expecting )"));
    let _ = fs::remove_file(path);
}

#[test]
fn bare_effects_hide_head_allows_siblings_but_not_bare_bool_payloads() {
    let trailing_src = r#"(kicad_sch
  (version 20260306)
  (generator "eeschema")
  (uuid "60000000-0000-0000-0000-000000000023")
  (text "note" (at 1 2 0) (effects hide (font (size 1 1))))
)"#;
    let trailing_path = temp_schematic("bare_effects_hide_trailing", trailing_src);
    let schematic =
        parse_schematic_file(Path::new(&trailing_path)).expect("must accept bare hide siblings");
    let text = schematic
        .screen
        .items
        .iter()
        .find_map(|item| match item {
            SchItem::Text(text) => Some(text),
            _ => None,
        })
        .expect("text");
    let effects = text.effects.as_ref().expect("effects");
    assert!(effects.hidden);
    assert_eq!(effects.font_size, Some([1.0, 1.0]));
    assert!(text.visible);
    let _ = fs::remove_file(trailing_path);

    for (name, src) in [
        (
            "bare_effects_hide_yes",
            r#"(kicad_sch
  (version 20260306)
  (generator "eeschema")
  (uuid "60000000-0000-0000-0000-000000000024")
  (text "note" (at 1 2 0) (effects hide yes))
)"#,
        ),
        (
            "bare_effects_hide_no",
            r#"(kicad_sch
  (version 20260306)
  (generator "eeschema")
  (uuid "60000000-0000-0000-0000-000000000025")
  (text "note" (at 1 2 0) (effects hide no))
)"#,
        ),
    ] {
        let path = temp_schematic(name, src);
        let err = parse_schematic_file(Path::new(&path))
            .expect_err("bare hide bool payload should fail like native KiCad");
        assert!(
            err.to_string()
                .contains("expecting font, justify, hide or href")
        );
        let _ = fs::remove_file(path);
    }
}

#[test]
fn quoted_demorgan_in_body_styles_is_not_the_keyword_token() {
    let src = r#"(kicad_sch
  (version 20260306)
  (generator "eeschema")
  (uuid "60000000-0000-0000-0000-000000000014")
  (lib_symbols
    (symbol "MyLib:U"
      (body_styles "demorgan" "ALT")))
)"#;
    let path = temp_schematic("quoted_demorgan_body_styles", src);
    let schematic = parse_schematic_file(Path::new(&path)).expect("must parse");

    assert_eq!(schematic.screen.lib_symbols.len(), 1);
    let lib_symbol = &schematic.screen.lib_symbols[0];
    assert!(!lib_symbol.has_demorgan);
    assert_eq!(
        lib_symbol.body_style_names,
        vec!["demorgan".to_string(), "ALT".to_string()]
    );

    let _ = fs::remove_file(path);
}

#[test]
fn labels_do_not_require_at() {
    let src = r#"(kicad_sch
  (version 20250114)
  (generator "eeschema")
  (uuid "60000000-0000-0000-0000-000000000031")
  (paper "A4")
  (label "LOCAL")
  (global_label "GLOBAL" (shape input))
)"#;
    let path = temp_schematic("labels_without_at", src);
    let schematic = parse_schematic_file(Path::new(&path)).expect("must accept labels without at");
    let local = schematic
        .screen
        .items
        .iter()
        .find_map(|item| match item {
            SchItem::Label(label) if label.kind == LabelKind::Local => Some(label),
            _ => None,
        })
        .expect("local label");
    assert_eq!(local.at, [0.0, 0.0]);
    assert_eq!(local.angle, 0.0);

    let global = schematic
        .screen
        .items
        .iter()
        .find_map(|item| match item {
            SchItem::Label(label) if label.kind == LabelKind::Global => Some(label),
            _ => None,
        })
        .expect("global label");
    assert_eq!(global.at, [0.0, 0.0]);
    assert_eq!(global.angle, 0.0);
    let _ = fs::remove_file(path);
}

#[test]
fn library_text_clamps_but_pin_name_and_number_effects_do_not() {
    let src = r#"(kicad_sch
  (version 20260306)
  (generator "eeschema")
  (uuid "60000000-0000-0000-0000-000000000025")
  (lib_symbols
    (symbol "Device:R"
      (symbol "R_1_1"
        (text "TXT" (at 0 0 0) (effects (font (size 0 999))))
        (pin input line
          (name "N" (effects (font (size 0 999))))
          (number "1" (effects (font (size 0 999))))))))
)"#;
    let path = temp_schematic("lib_unclamped_effects_text_size", src);
    let schematic = parse_schematic_file(Path::new(&path)).expect("must parse");

    let lib_unit = schematic
        .screen
        .lib_symbols
        .iter()
        .find(|symbol| symbol.lib_id == "Device:R")
        .expect("lib symbol")
        .units
        .iter()
        .find(|unit| unit.unit_number == 1 && unit.body_style == 1)
        .expect("lib unit");
    let lib_text = lib_unit
        .draw_items
        .iter()
        .find(|item| item.kind == "text")
        .expect("lib text");
    let lib_pin = lib_unit
        .draw_items
        .iter()
        .find(|item| item.kind == "pin")
        .expect("lib pin");

    assert_eq!(
        lib_text
            .effects
            .as_ref()
            .and_then(|effects| effects.font_size),
        Some([250.0, 0.001])
    );
    assert_eq!(
        lib_pin
            .name_effects
            .as_ref()
            .and_then(|effects| effects.font_size),
        Some([0.0, 0.0])
    );
    assert_eq!(
        lib_pin
            .number_effects
            .as_ref()
            .and_then(|effects| effects.font_size),
        Some([0.0, 0.0])
    );

    let _ = fs::remove_file(path);
}

#[test]
fn shared_text_family_forces_visible_after_effects_hide() {
    let src = r#"(kicad_sch
  (version 20231120)
  (generator "eeschema")
  (uuid "60000000-0000-0000-0000-000000000027")
  (paper "A4")
  (global_label "GL" (shape input) (at 1 2 180)
    (effects
      (font (size 1.5 2.5))
      (hide)))
)"#;
    let path = temp_schematic("label_effects_hide", src);
    let schematic = parse_schematic_file(Path::new(&path)).expect("must parse");

    let label = schematic
        .screen
        .items
        .iter()
        .find_map(|item| match item {
            SchItem::Label(label) if label.kind == LabelKind::Global => Some(label),
            _ => None,
        })
        .expect("global label");

    assert!(label.visible);
    assert!(label.effects.as_ref().expect("effects").hidden);

    let _ = fs::remove_file(path);
}

#[test]
fn converts_legacy_overbar_text_and_labels() {
    let src = r#"(kicad_sch
  (version 20210605)
  (generator "eeschema")
  (uuid "60000000-0000-0000-0000-00000000002b")
  (paper "A4")
  (text "~RST~" (at 1 2 180) (effects (font (size 1 1))))
  (global_label "~BUS~" (shape input) (at 5 6 180) (effects (font (size 1 1))))
)"#;
    let path = temp_schematic("legacy_overbar_text", src);
    let schematic = parse_schematic_file(Path::new(&path)).expect("must parse");

    let text = schematic
        .screen
        .items
        .iter()
        .find_map(|item| match item {
            SchItem::Text(text) => Some(text),
            _ => None,
        })
        .expect("text");
    assert_eq!(text.text, "~{RST}");

    let global = schematic
        .screen
        .items
        .iter()
        .find_map(|item| match item {
            SchItem::Label(label) if label.kind == LabelKind::Global => Some(label),
            _ => None,
        })
        .expect("global label");
    assert_eq!(global.text, "~{BUS}");

    let _ = fs::remove_file(path);
}

#[test]
fn converts_legacy_overbar_value_fields_when_effects_are_parsed() {
    let src = r#"(kicad_sch
  (version 20210605)
  (generator "eeschema")
  (uuid "30000000-0000-0000-0000-000000000002")
  (lib_symbols
    (symbol "Device:R"
      (property "Value" "~LIB~" (id 1) (at 0 0 0) (effects (font (size 1 1))))))
  (symbol
    (lib_id "Device:R")
    (property "Value" "~SCH~" (id 1) (at 0 0 0) (effects (font (size 1 1))))
    (uuid "30000000-0000-0000-0000-000000000003"))
)"#;
    let path = temp_schematic("legacy_overbar_value_fields", src);
    let schematic = parse_schematic_file(Path::new(&path)).expect("schematic should parse");

    let lib_symbol = schematic
        .screen
        .lib_symbols
        .iter()
        .find(|symbol| symbol.lib_id == "Device:R")
        .expect("lib symbol");
    let lib_value = lib_symbol
        .properties
        .iter()
        .find(|property| property.kind == PropertyKind::SymbolValue)
        .expect("lib value property");
    assert_eq!(lib_value.value, "~{LIB}");

    let symbol = schematic
        .screen
        .items
        .iter()
        .find_map(|item| match item {
            SchItem::Symbol(symbol) => Some(symbol),
            _ => None,
        })
        .expect("symbol");
    let sch_value = symbol
        .properties
        .iter()
        .find(|property| property.kind == PropertyKind::SymbolValue)
        .expect("schematic value property");
    assert_eq!(sch_value.value, "~{SCH}");

    let _ = fs::remove_file(path);
}

#[test]
fn converts_legacy_overbar_library_text_when_effects_are_parsed() {
    let src = r#"(kicad_sch
  (version 20210605)
  (generator "eeschema")
  (uuid "30000000-0000-0000-0000-000000000004")
  (lib_symbols
    (symbol "Device:R"
      (symbol "R_1_1"
        (text "~LIBTXT~" (at 0 0 0) (effects (font (size 1 1)))))))
)"#;
    let path = temp_schematic("legacy_overbar_lib_text_effects", src);
    let schematic = parse_schematic_file(Path::new(&path)).expect("schematic should parse");

    let lib_symbol = schematic
        .screen
        .lib_symbols
        .iter()
        .find(|symbol| symbol.lib_id == "Device:R")
        .expect("lib symbol");
    let lib_text = lib_symbol
        .units
        .iter()
        .flat_map(|unit| unit.draw_items.iter())
        .find(|item| item.kind == "text")
        .expect("lib text");
    assert_eq!(lib_text.text.as_deref(), Some("~{LIBTXT}"));

    let _ = fs::remove_file(path);
}

#[test]
fn keeps_legacy_overbar_value_raw_without_effects_path() {
    let src = r#"(kicad_sch
  (version 20210605)
  (generator "eeschema")
  (uuid "30000000-0000-0000-0000-000000000005")
  (lib_symbols
    (symbol "Device:R"
      (property "Value" "~LIBRAW~")))
  (symbol
    (lib_id "Device:R")
    (property "Value" "~SCHRAW~")
    (uuid "30000000-0000-0000-0000-000000000006"))
)"#;
    let path = temp_schematic("legacy_overbar_no_effects_path", src);
    let schematic = parse_schematic_file(Path::new(&path)).expect("schematic should parse");

    let lib_symbol = schematic
        .screen
        .lib_symbols
        .iter()
        .find(|symbol| symbol.lib_id == "Device:R")
        .expect("lib symbol");
    let lib_value = lib_symbol
        .properties
        .iter()
        .find(|property| property.kind == PropertyKind::SymbolValue)
        .expect("lib value property");
    assert_eq!(lib_value.value, "~LIBRAW~");

    let symbol = schematic
        .screen
        .items
        .iter()
        .find_map(|item| match item {
            SchItem::Symbol(symbol) => Some(symbol),
            _ => None,
        })
        .expect("symbol");
    let sch_value = symbol
        .properties
        .iter()
        .find(|property| property.kind == PropertyKind::SymbolValue)
        .expect("schematic value property");
    assert_eq!(sch_value.value, "~SCHRAW~");

    let _ = fs::remove_file(path);
}

#[test]
fn allows_properties_on_local_and_hierarchical_labels() {
    let src = r#"(kicad_sch
  (version 20250114)
  (generator "eeschema")
  (uuid "60000000-0000-0000-0000-000000000034")
  (paper "A4")
  (label "LOCAL" (at 1 2 0) (property "User" "L"))
  (hierarchical_label "H" (shape input) (at 3 4 0) (property "User" "H"))
)"#;
    let path = temp_schematic("label_properties", src);
    let schematic = parse_schematic_file(Path::new(&path)).expect("must parse label properties");
    let labels = schematic
        .screen
        .items
        .iter()
        .filter_map(|item| match item {
            SchItem::Label(label) => Some(label),
            _ => None,
        })
        .collect::<Vec<_>>();
    assert_eq!(labels.len(), 2);
    assert_eq!(labels[0].properties.len(), 1);
    assert_eq!(labels[1].properties.len(), 1);
    let _ = fs::remove_file(path);
}

#[test]
fn allows_empty_bus_alias_members_like_upstream() {
    let src = r#"(kicad_sch
  (version 20260306)
  (generator "eeschema")
  (uuid "60000000-0000-0000-0000-000000000030")
  (bus_alias "ADDR" (members))
)"#;
    let path = temp_schematic("empty_bus_alias_members", src);
    let schematic = parse_schematic_file(Path::new(&path)).expect("must accept empty bus alias");
    assert_eq!(schematic.screen.bus_aliases.len(), 1);
    assert_eq!(schematic.screen.bus_aliases[0].name, "ADDR");
    assert!(schematic.screen.bus_aliases[0].members.is_empty());
    let _ = fs::remove_file(path);
}

#[test]
fn line_and_polyline_keep_upstream_error_text() {
    let bad_wire_src = r#"(kicad_sch
  (version 20250114)
  (generator "eeschema")
  (uuid "60000000-0000-0000-0000-000000000036")
  (paper "A4")
  (wire (bogus yes))
)"#;
    let bad_wire_path = temp_schematic("bad_wire_child", bad_wire_src);
    let err =
        parse_schematic_file(Path::new(&bad_wire_path)).expect_err("must reject bad wire child");
    assert!(err.to_string().contains("expecting at, uuid or stroke"));
    let _ = fs::remove_file(bad_wire_path);

    let short_wire_pts_src = r#"(kicad_sch
  (version 20250114)
  (generator "eeschema")
  (uuid "60000000-0000-0000-0000-000000000037")
  (paper "A4")
  (wire (pts (xy 0 0)))
)"#;
    let short_wire_pts_path = temp_schematic("short_wire_pts", short_wire_pts_src);
    let err = parse_schematic_file(Path::new(&short_wire_pts_path))
        .expect_err("must reject one-point wire pts");
    assert!(err.to_string().contains("expecting ("));
    let _ = fs::remove_file(short_wire_pts_path);

    let long_wire_pts_src = r#"(kicad_sch
  (version 20250114)
  (generator "eeschema")
  (uuid "60000000-0000-0000-0000-000000000038")
  (paper "A4")
  (wire (pts (xy 0 0) (xy 1 1) (xy 2 2)))
)"#;
    let long_wire_pts_path = temp_schematic("long_wire_pts", long_wire_pts_src);
    let err = parse_schematic_file(Path::new(&long_wire_pts_path))
        .expect_err("must reject three-point wire pts");
    assert!(err.to_string().contains("expecting )"));
    let _ = fs::remove_file(long_wire_pts_path);

    let short_polyline_src = r#"(kicad_sch
  (version 20250114)
  (generator "eeschema")
  (uuid "60000000-0000-0000-0000-000000000039")
  (paper "A4")
  (polyline (pts (xy 0 0)))
)"#;
    let short_polyline_path = temp_schematic("short_polyline", short_polyline_src);
    let err = parse_schematic_file(Path::new(&short_polyline_path))
        .expect_err("must reject short schematic polyline");
    assert!(
        err.to_string()
            .contains("Schematic polyline has too few points")
    );
    let _ = fs::remove_file(short_polyline_path);

    let bad_polyline_src = r#"(kicad_sch
  (version 20250114)
  (generator "eeschema")
  (uuid "60000000-0000-0000-0000-00000000003a")
  (paper "A4")
  (polyline (bogus yes))
)"#;
    let bad_polyline_path = temp_schematic("bad_polyline_child", bad_polyline_src);
    let err = parse_schematic_file(Path::new(&bad_polyline_path))
        .expect_err("must reject bad polyline child");
    assert!(
        err.to_string()
            .contains("expecting pts, uuid, stroke, or fill")
    );
    let _ = fs::remove_file(bad_polyline_path);
}

#[test]
fn image_does_not_require_at() {
    let src = r#"(kicad_sch
  (version 20250114)
  (generator "eeschema")
  (uuid "60000000-0000-0000-0000-00000000003f")
  (paper "A4")
  (image
    (scale 1.0)
    (data "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAAAAAA6fptVAAAACklEQVR4nGNgAAAAAgABSK+kcQAAAABJRU5ErkJggg==")
    (uuid "60000000-0000-0000-0000-000000000040"))
)"#;
    let path = temp_schematic("image_without_at", src);
    let schematic = parse_schematic_file(Path::new(&path)).expect("must accept image without at");
    let image = schematic
        .screen
        .items
        .iter()
        .find_map(|item| match item {
            SchItem::Image(image) => Some(image),
            _ => None,
        })
        .expect("image");
    assert_eq!(image.at, [0.0, 0.0]);
    let _ = fs::remove_file(path);
}

#[test]
fn repeated_embedded_and_lib_symbol_sections_follow_upstream_accumulation_rules() {
    let src = r#"(kicad_sch
  (version 20240706)
  (generator "eeschema")
  (uuid "60000000-0000-0000-0000-000000000045")
  (paper "A4")
  (embedded_fonts no)
  (embedded_fonts yes)
  (embedded_files (file (name "A.bin") (data |aaa|)))
  (embedded_files (file (name "B.bin") (data |bbb|)))
  (lib_symbols
    (symbol "First:R"))
  (lib_symbols
    (symbol "Second:R"))
)"#;
    let path = temp_schematic("repeated_embedded_and_lib_symbols", src);
    let schematic = parse_schematic_file(Path::new(&path)).expect("must parse");
    assert_eq!(schematic.screen.embedded_fonts, Some(true));
    assert_eq!(schematic.screen.embedded_files.len(), 2);
    assert_eq!(
        schematic
            .screen
            .embedded_files
            .iter()
            .map(|file| file.name.as_deref())
            .collect::<Vec<_>>(),
        vec![Some("A.bin"), Some("B.bin")]
    );
    assert_eq!(schematic.screen.lib_symbols.len(), 2);
    assert_eq!(schematic.screen.lib_symbols[0].lib_id, "First:R");
    assert_eq!(schematic.screen.lib_symbols[0].name, "R");
    assert_eq!(schematic.screen.lib_symbols[1].lib_id, "Second:R");
    assert_eq!(schematic.screen.lib_symbols[1].name, "R");
    let _ = fs::remove_file(path);
}

#[test]
fn skips_empty_embedded_file_blocks_like_kicad() {
    let src = r#"(kicad_sch
  (version 20250114)
  (generator "eeschema")
  (uuid "60000000-0000-0000-0000-000000000048")
  (paper "A4")
  (embedded_files
    (file)
    (file (name "B.bin") (data |bbb|)))
)"#;
    let path = temp_schematic("empty_embedded_file_block", src);
    let schematic = parse_schematic_file(Path::new(&path)).expect("must parse");
    assert_eq!(schematic.screen.embedded_files.len(), 1);
    let file = &schematic.screen.embedded_files[0];
    assert_eq!(file.name.as_deref(), Some("B.bin"));
    assert_eq!(file.data.as_deref(), Some("bbb"));
    let _ = fs::remove_file(path);
}

#[test]
fn computes_text_box_end_from_size_and_defers_groups_until_after_items() {
    let src = r#"(kicad_sch
  (version 20250114)
  (generator "eeschema")
  (uuid "60000000-0000-0000-0000-000000000099")
  (paper "A4")
  (wire (pts (xy 0 0) (xy 1 1)) (uuid "11111111-1111-1111-1111-111111111111"))
  (text_box "body" (at 10 20 90) (size 3 4) (exclude_from_sim yes) (uuid "22222222-2222-2222-2222-222222222222"))
  (group "G" (uuid "33333333-3333-3333-3333-333333333333") (members "11111111-1111-1111-1111-111111111111"))
)"#;
    let path = temp_schematic("textbox_group", src);
    let schematic = parse_schematic_file(Path::new(&path)).expect("must parse");
    let text_box = schematic
        .screen
        .items
        .iter()
        .find_map(|item| match item {
            SchItem::TextBox(text_box) => Some(text_box),
            _ => None,
        })
        .expect("text box");
    assert_eq!(text_box.at, [10.0, 20.0]);
    assert_eq!(text_box.angle, 90.0);
    assert_eq!(text_box.end, [13.0, 24.0]);
    assert!(text_box.excluded_from_sim);
    assert!(matches!(
        schematic.screen.items.last(),
        Some(SchItem::Group(Group { uuid, members, .. }))
            if uuid.as_deref() == Some("33333333-3333-3333-3333-333333333333")
                && members == &vec!["11111111-1111-1111-1111-111111111111".to_string()]
    ));
    let _ = fs::remove_file(path);
}

#[test]
fn repairs_group_membership_cycles_after_deferred_resolution() {
    let src = r#"(kicad_sch
  (version 20260306)
  (generator "eeschema")
  (uuid "63000000-0000-0000-0000-000000000021")
  (group "A" (uuid "63000000-0000-0000-0000-000000000026") (members "63000000-0000-0000-0000-000000000027"))
  (group "B" (uuid "63000000-0000-0000-0000-000000000027") (members "63000000-0000-0000-0000-000000000026"))
)"#;
    let path = temp_schematic("group_cycle_repair", src);
    let schematic = parse_schematic_file(Path::new(&path)).expect("must parse");

    let groups = schematic
        .screen
        .items
        .iter()
        .filter_map(|item| match item {
            SchItem::Group(group) => Some(group),
            _ => None,
        })
        .collect::<Vec<_>>();

    assert_eq!(groups.len(), 1);
    assert_eq!(
        groups[0].uuid.as_deref(),
        Some("63000000-0000-0000-0000-000000000027")
    );
    assert!(groups[0].members.is_empty());

    let _ = fs::remove_file(path);
}

#[test]
fn applies_upstream_default_text_box_margins_when_omitted() {
    let src = r#"(kicad_sch
  (version 20250114)
  (generator "eeschema")
  (uuid "60000000-0000-0000-0000-00000000004d")
  (paper "A4")
  (text_box "body" (at 10 20 90) (size 3 4) (stroke (width 0.2)) (effects (font (size 2 3))) (uuid "60000000-0000-0000-0000-00000000004e"))
)"#;
    let path = temp_schematic("textbox_default_margins", src);
    let schematic = parse_schematic_file(Path::new(&path)).expect("must parse");
    let text_box = schematic
        .screen
        .items
        .iter()
        .find_map(|item| match item {
            SchItem::TextBox(text_box) => Some(text_box),
            _ => None,
        })
        .expect("text box");

    let margins = text_box.margins.expect("default margins");
    assert_eq!(
        text_box.stroke.as_ref().expect("text box stroke").width,
        Some(0.2)
    );
    let expected = 0.2 / 2.0 + 2.0 * 0.75;
    assert!((margins[0] - expected).abs() < 1e-9);
    assert!((margins[1] - expected).abs() < 1e-9);
    assert!((margins[2] - expected).abs() < 1e-9);
    assert!((margins[3] - expected).abs() < 1e-9);

    let _ = fs::remove_file(path);
}

#[test]
fn text_boxes_and_table_cells_keep_constructor_graphic_defaults() {
    let src = r#"(kicad_sch
  (version 20260306)
  (generator "eeschema")
  (uuid "63000000-0000-0000-0000-000000000024")
  (text_box "box" (at 0 0 0) (size 5 5))
  (table
    (column_count 1)
    (column_widths 5)
    (row_heights 5)
    (cells
      (table_cell "cell" (at 0 0 0) (size 5 5))))
)"#;
    let path = temp_schematic("textbox_and_table_cell_defaults", src);
    let schematic = parse_schematic_file(Path::new(&path)).expect("must parse");

    let text_box = schematic
        .screen
        .items
        .iter()
        .find_map(|item| match item {
            SchItem::TextBox(text_box) => Some(text_box),
            _ => None,
        })
        .expect("text box");
    assert_eq!(
        text_box
            .stroke
            .as_ref()
            .expect("default text box stroke")
            .width,
        Some(0.0)
    );
    assert_eq!(
        text_box
            .fill
            .as_ref()
            .expect("default text box fill")
            .fill_type,
        FillType::None
    );

    let table = schematic
        .screen
        .items
        .iter()
        .find_map(|item| match item {
            SchItem::Table(table) => Some(table),
            _ => None,
        })
        .expect("table");
    let cell = table.get_cell(0, 0).expect("table cell");
    assert_eq!(
        cell.stroke
            .as_ref()
            .expect("default table cell stroke")
            .width,
        Some(0.0)
    );
    assert_eq!(
        cell.fill
            .as_ref()
            .expect("default table cell fill")
            .fill_type,
        FillType::None
    );
    assert_eq!(cell.col_span, 1);
    assert_eq!(cell.row_span, 1);

    let _ = fs::remove_file(path);
}

#[test]
fn table_cells_materialize_grid_positions_from_row_spans() {
    let src = r#"(kicad_sch
  (version 20260306)
  (generator "eeschema")
  (uuid "63000000-0000-0000-0000-000000000025")
  (table
    (column_count 2)
    (column_widths 5 5)
    (row_heights 5 5 5)
    (cells
      (table_cell "a" (at 0 0 0) (size 5 10) (span 1 2))
      (table_cell "b" (at 5 0 0) (size 5 5))
      (table_cell "c" (at 5 5 0) (size 5 5))
      (table_cell "d" (at 0 10 0) (size 5 5))))
)"#;
    let path = temp_schematic("table_grid_positions_from_row_spans", src);
    let schematic = parse_schematic_file(Path::new(&path)).expect("must parse");
    let table = schematic
        .screen
        .items
        .iter()
        .find_map(|item| match item {
            SchItem::Table(table) => Some(table),
            _ => None,
        })
        .expect("table");

    assert_eq!(table.row_count(), 3);
    assert_eq!(table.cells[0].row, 0);
    assert_eq!(table.cells[0].column, 0);
    assert_eq!(table.cells[0].col_span, 1);
    assert_eq!(table.cells[0].row_span, 2);
    assert_eq!(table.cells[1].row, 0);
    assert_eq!(table.cells[1].column, 1);
    assert_eq!(table.cells[2].row, 1);
    assert_eq!(table.cells[2].column, 1);
    assert_eq!(table.cells[3].row, 2);
    assert_eq!(table.cells[3].column, 0);
    assert_eq!(
        table.get_cell(1, 0).expect("row-spanned table cell").text,
        "a"
    );

    let _ = fs::remove_file(path);
}

#[test]
fn first_local_symbol_instance_seeds_live_reference_and_unit() {
    let src = r#"(kicad_sch
  (version 20260306)
  (generator "eeschema")
  (uuid "63000000-0000-0000-0000-000000000028")
  (symbol
    (lib_id "Device:R")
    (instances
      (project "demo"
        (path "/A" (reference "R7") (unit 2)))))
)"#;
    let path = temp_schematic("first_local_symbol_instance_updates_live_state", src);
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

    assert_eq!(symbol.instances.len(), 1);
    assert_eq!(symbol.instances[0].reference.as_deref(), Some("R7"));
    assert_eq!(symbol.instances[0].unit, Some(2));
    assert_eq!(
        symbol
            .properties
            .iter()
            .find(|property| property.kind == PropertyKind::SymbolReference)
            .map(|property| property.value.as_str()),
        Some("R7")
    );
    assert_eq!(symbol.unit, Some(2));

    let _ = fs::remove_file(path);
}

#[test]
fn global_label_duplicate_user_properties_are_appended() {
    let src = r#"(kicad_sch
  (version 20260306)
  (generator "eeschema")
  (uuid "60000000-0000-0000-0000-00000000009b")
  (global_label "GL"
    (property "FOO" "first" (at 0 0 0))
    (property "FOO" "second" (at 1 2 0))))
"#;
    let path = temp_schematic("global_label_duplicate_user_property", src);
    let schematic = parse_schematic_file(Path::new(&path)).expect("must parse");

    let label = schematic
        .screen
        .items
        .iter()
        .find_map(|item| match item {
            SchItem::Label(label) if label.kind == LabelKind::Global => Some(label),
            _ => None,
        })
        .expect("global label");

    let foo_properties = label
        .properties
        .iter()
        .filter(|property| property.key == "FOO")
        .collect::<Vec<_>>();
    assert_eq!(foo_properties.len(), 2);
    assert_eq!(foo_properties[0].value, "first");
    assert_eq!(foo_properties[1].value, "second");

    let _ = fs::remove_file(path);
}

#[test]
fn late_variant_name_preserves_provisional_empty_key() {
    let src = r#"(kicad_sch
  (version 20260306)
  (generator "eeschema")
  (uuid "63000000-0000-0000-0000-000000000032")
  (symbol
    (lib_id "Device:R")
    (instances
      (project "demo"
        (path "/A"
          (variant
            (dnp yes)
            (name "ALT"))))))
  (sheet
    (property "Sheetname" "Child")
    (property "Sheetfile" "child.kicad_sch")
    (instances
      (project "demo"
        (path "/S"
          (variant
            (on_board no)
            (name "ASSEMBLY"))))))
)"#;
    let path = temp_schematic("late_variant_name_preserves_empty_key", src);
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
    assert!(symbol.instances[0].variants.contains_key(""));
    assert!(symbol.instances[0].variants.contains_key("ALT"));

    let sheet = schematic
        .screen
        .items
        .iter()
        .find_map(|item| match item {
            SchItem::Sheet(sheet) => Some(sheet),
            _ => None,
        })
        .expect("sheet");
    assert!(sheet.instances[0].variants.contains_key(""));
    assert!(sheet.instances[0].variants.contains_key("ASSEMBLY"));

    let _ = fs::remove_file(path);
}

#[test]
fn deduplicates_lib_jumper_pin_group_members_like_upstream_sets() {
    let src = r#"(kicad_sch
  (version 20260306)
  (generator "eeschema")
  (uuid "63000000-0000-0000-0000-00000000006c")
  (lib_symbols
    (symbol "Device:R"
      (jumper_pin_groups ("2" "1" "2"))))
)"#;
    let path = temp_schematic("lib_jumper_pin_group_sets", src);
    let schematic = parse_schematic_file(Path::new(&path)).expect("schematic must parse");
    let lib_symbol = schematic
        .screen
        .lib_symbols
        .first()
        .expect("lib symbol should parse");
    assert_eq!(lib_symbol.jumper_pin_groups.len(), 1);
    assert_eq!(
        lib_symbol.jumper_pin_groups[0],
        BTreeSet::from(["1".to_string(), "2".to_string()])
    );
    let _ = fs::remove_file(path);
}

#[test]
fn bus_entry_size_uses_distinct_height_and_width_errors() {
    let bad_height = r#"(kicad_sch
  (version 20260306)
  (generator "eeschema")
  (uuid "63000000-0000-0000-0000-000000000078")
  (bus_entry (size (bogus) 2))
)"#;
    let bad_height_path = temp_schematic("bad_bus_entry_height", bad_height);
    let err = parse_schematic_file(Path::new(&bad_height_path))
        .expect_err("must reject bad bus entry height");
    assert!(err.to_string().contains("missing bus entry height"));

    let bad_width = r#"(kicad_sch
  (version 20260306)
  (generator "eeschema")
  (uuid "63000000-0000-0000-0000-000000000079")
  (bus_entry (size 2 (bogus)))
)"#;
    let bad_width_path = temp_schematic("bad_bus_entry_width", bad_width);
    let err = parse_schematic_file(Path::new(&bad_width_path))
        .expect_err("must reject bad bus entry width");
    assert!(err.to_string().contains("missing bus entry width"));

    let _ = fs::remove_file(bad_height_path);
    let _ = fs::remove_file(bad_width_path);
}

#[test]
fn junction_no_connect_and_bus_entry_do_not_require_geometry_tokens() {
    let src = r#"(kicad_sch
  (version 20250114)
  (generator "eeschema")
  (uuid "60000000-0000-0000-0000-00000000005a")
  (paper "A4")
  (junction)
  (no_connect)
  (bus_entry)
)"#;
    let path = temp_schematic("default_point_items", src);
    let schematic = parse_schematic_file(Path::new(&path))
        .expect("must accept missing geometry on point-style items");

    let junction = schematic
        .screen
        .items
        .iter()
        .find_map(|item| match item {
            SchItem::Junction(junction) => Some(junction),
            _ => None,
        })
        .expect("junction");
    assert_eq!(junction.at, [0.0, 0.0]);

    let no_connect = schematic
        .screen
        .items
        .iter()
        .find_map(|item| match item {
            SchItem::NoConnect(no_connect) => Some(no_connect),
            _ => None,
        })
        .expect("no_connect");
    assert_eq!(no_connect.at, [0.0, 0.0]);
    assert_eq!(no_connect.size, 1.2192);

    let bus_entry = schematic
        .screen
        .items
        .iter()
        .find_map(|item| match item {
            SchItem::BusEntry(bus_entry) => Some(bus_entry),
            _ => None,
        })
        .expect("bus_entry");
    assert_eq!(bus_entry.at, [0.0, 0.0]);
    assert_eq!(bus_entry.size, [2.54, 2.54]);
    assert_eq!(
        bus_entry
            .stroke
            .as_ref()
            .expect("default bus_entry stroke")
            .width,
        Some(0.0)
    );

    let _ = fs::remove_file(path);
}

#[test]
fn wire_and_bus_do_not_require_pts() {
    let src = r#"(kicad_sch
  (version 20250114)
  (generator "eeschema")
  (uuid "60000000-0000-0000-0000-00000000005b")
  (paper "A4")
  (wire)
  (bus)
)"#;
    let path = temp_schematic("default_wire_bus", src);
    let schematic =
        parse_schematic_file(Path::new(&path)).expect("must accept wire/bus without pts");

    let lines: Vec<_> = schematic
        .screen
        .items
        .iter()
        .filter_map(|item| match item {
            SchItem::Wire(line) | SchItem::Bus(line) => Some(line),
            _ => None,
        })
        .collect();
    assert_eq!(lines.len(), 2);
    assert!(
        lines
            .iter()
            .all(|line| line.points == vec![[0.0, 0.0], [0.0, 0.0]])
    );

    let _ = fs::remove_file(path);
}

#[test]
fn rule_area_does_not_require_three_points() {
    let src = r#"(kicad_sch
  (version 20250114)
  (generator "eeschema")
  (uuid "60000000-0000-0000-0000-00000000005e")
  (paper "A4")
  (rule_area (polyline (pts (xy 0 0) (xy 1 0))))
)"#;
    let path = temp_schematic("rule_area_two_points", src);
    let schematic =
        parse_schematic_file(Path::new(&path)).expect("must accept short rule_area polyline");
    let rule_area = schematic
        .screen
        .items
        .iter()
        .find_map(|item| match item {
            SchItem::Shape(shape) if shape.kind == ShapeKind::RuleArea => Some(shape),
            _ => None,
        })
        .expect("rule area");
    assert_eq!(rule_area.points, vec![[0.0, 0.0], [1.0, 0.0]]);
    let _ = fs::remove_file(path);
}

#[test]
fn rectangle_uses_upstream_safe_defaults() {
    let src = r#"(kicad_sch
  (version 20250114)
  (generator "eeschema")
  (uuid "60000000-0000-0000-0000-00000000005f")
  (paper "A4")
  (rectangle)
)"#;
    let path = temp_schematic("default_rectangle", src);
    let schematic =
        parse_schematic_file(Path::new(&path)).expect("must accept rectangle without start/end");
    let rectangle = schematic
        .screen
        .items
        .iter()
        .find_map(|item| match item {
            SchItem::Shape(shape) if shape.kind == ShapeKind::Rectangle => Some(shape),
            _ => None,
        })
        .expect("rectangle");
    assert_eq!(rectangle.points, vec![[0.0, 0.0], [0.0, 0.0]]);
    let _ = fs::remove_file(path);
}

#[test]
fn omits_redundant_symbol_lib_name_but_keeps_overrides() {
    let redundant_src = r#"(kicad_sch
  (version 20250114)
  (generator "eeschema")
  (uuid "60000000-0000-0000-0000-000000000071")
  (paper "A4")
  (symbol (lib_id "Device:R") (lib_name "Device:R") (at 1 2 0))
)"#;
    let redundant_path = temp_schematic("redundant_symbol_lib_name", redundant_src);
    let schematic = parse_schematic_file(Path::new(&redundant_path)).expect("must parse");
    let symbol = schematic
        .screen
        .items
        .iter()
        .find_map(|item| match item {
            SchItem::Symbol(symbol) => Some(symbol),
            _ => None,
        })
        .expect("symbol");
    assert_eq!(symbol.lib_name, None);
    let _ = fs::remove_file(redundant_path);

    let override_src = r#"(kicad_sch
  (version 20250114)
  (generator "eeschema")
  (uuid "60000000-0000-0000-0000-000000000072")
  (paper "A4")
  (symbol (lib_id "Device:R") (lib_name "Local{slash}R") (at 1 2 0))
)"#;
    let override_path = temp_schematic("override_symbol_lib_name", override_src);
    let schematic = parse_schematic_file(Path::new(&override_path)).expect("must parse");
    let symbol = schematic
        .screen
        .items
        .iter()
        .find_map(|item| match item {
            SchItem::Symbol(symbol) => Some(symbol),
            _ => None,
        })
        .expect("symbol");
    assert_eq!(symbol.lib_name.as_deref(), Some("Local/R"));
    let _ = fs::remove_file(override_path);
}

#[test]
fn links_symbols_to_local_lib_symbols_and_hydrates_embedded_files() {
    let src = r#"(kicad_sch
  (version 20250114)
  (generator "eeschema")
  (uuid "60000000-0000-0000-0000-000000000073")
  (paper "A4")
  (embedded_files (file (name "shared.bin") (checksum "sha256:123") (type font) (data |abc123|)))
  (lib_symbols
    (symbol "Local:R"
      (embedded_files (file (name "shared.bin")))))
  (symbol (lib_id "Device:R") (lib_name "Local:R") (at 1 2 0))
)"#;
    let path = temp_schematic("linked_local_lib_symbol", src);
    let schematic = parse_schematic_file(Path::new(&path)).expect("must parse");

    let lib_symbol = &schematic.screen.lib_symbols[0];
    assert_eq!(
        lib_symbol.embedded_files[0].checksum.as_deref(),
        Some("sha256:123")
    );
    assert_eq!(
        lib_symbol.embedded_files[0].file_type,
        Some(EmbeddedFileType::Font)
    );
    assert_eq!(lib_symbol.embedded_files[0].data.as_deref(), Some("abc123"));

    let symbol = schematic
        .screen
        .items
        .iter()
        .find_map(|item| match item {
            SchItem::Symbol(symbol) => Some(symbol),
            _ => None,
        })
        .expect("symbol");
    let linked = symbol.lib_symbol.as_ref().expect("linked local lib symbol");
    assert_eq!(
        linked.embedded_files[0].checksum.as_deref(),
        Some("sha256:123")
    );
    assert_eq!(
        linked.embedded_files[0].file_type,
        Some(EmbeddedFileType::Font)
    );
    assert_eq!(linked.embedded_files[0].data.as_deref(), Some("abc123"));

    let _ = fs::remove_file(path);
}

#[test]
fn accumulates_repeated_lib_symbol_embedded_files_sections() {
    let src = r#"(kicad_sch
  (version 20250114)
  (generator "eeschema")
  (uuid "60000000-0000-0000-0000-000000000075")
  (paper "A4")
  (lib_symbols
    (symbol "Local:R"
      (embedded_files (file (name "A.bin") (data |aaa|)))
      (embedded_files (file (name "B.bin") (data |bbb|))))))
"#;
    let path = temp_schematic("repeated_lib_symbol_embedded_files", src);
    let schematic = parse_schematic_file(Path::new(&path)).expect("must parse");

    assert_eq!(schematic.screen.lib_symbols[0].embedded_files.len(), 2);
    assert_eq!(
        schematic.screen.lib_symbols[0].embedded_files[0]
            .name
            .as_deref(),
        Some("A.bin")
    );
    assert_eq!(
        schematic.screen.lib_symbols[0].embedded_files[1]
            .name
            .as_deref(),
        Some("B.bin")
    );

    let _ = fs::remove_file(path);
}

#[test]
fn resolves_groups_after_items_and_drops_unknown_members() {
    let src = r#"(kicad_sch
  (version 20250114)
  (generator "eeschema")
  (uuid "60000000-0000-0000-0000-000000000085")
  (paper "A4")
  (wire (pts (xy 0 0) (xy 1 1)) (uuid "11111111-1111-1111-1111-111111111111"))
  (group "G1" (uuid "22222222-2222-2222-2222-222222222222") (members "11111111-1111-1111-1111-111111111111" "missing"))
  (group "G2" (uuid "33333333-3333-3333-3333-333333333333") (members "22222222-2222-2222-2222-222222222222" "missing-2"))
)"#;
    let path = temp_schematic("resolved_groups", src);
    let schematic = parse_schematic_file(Path::new(&path)).expect("must parse");

    let groups: Vec<&Group> = schematic
        .screen
        .items
        .iter()
        .filter_map(|item| match item {
            SchItem::Group(group) => Some(group),
            _ => None,
        })
        .collect();

    assert_eq!(groups.len(), 2);
    assert_eq!(
        groups[0].members,
        vec!["11111111-1111-1111-1111-111111111111"]
    );
    assert_eq!(
        groups[1].members,
        vec!["22222222-2222-2222-2222-222222222222"]
    );

    let _ = fs::remove_file(path);
}

#[test]
fn group_members_follow_shared_uuid_normalization() {
    let src = r#"(kicad_sch
  (version 20260306)
  (generator "eeschema")
  (uuid "63000000-0000-0000-0000-00000000007a")
  (wire
    (pts (xy 0 0) (xy 10 0))
    (uuid "1"))
  (group "G1" (uuid "63000000-0000-0000-0000-00000000007c") (members "1"))
)"#;
    let path = temp_schematic("group_member_uuid_normalization", src);
    let schematic = parse_schematic_file(Path::new(&path)).expect("must parse");
    let group = schematic
        .screen
        .items
        .iter()
        .find_map(|item| match item {
            SchItem::Group(group) => Some(group),
            _ => None,
        })
        .expect("group");

    assert_eq!(
        group.members,
        vec!["00000000-0000-0000-0000-000000000001".to_string()]
    );

    let _ = fs::remove_file(path);
}

#[test]
fn group_members_accept_number_tokens_and_drop_unknown_entries_later() {
    let src = r#"(kicad_sch
  (version 20260306)
  (generator "eeschema")
  (uuid "63000000-0000-0000-0000-00000000007b")
  (wire (pts (xy 0 0) (xy 1 0)) (uuid "11111111-1111-1111-1111-111111111111"))
  (group "G1" (uuid "22222222-2222-2222-2222-222222222222") (members 123 "11111111-1111-1111-1111-111111111111"))
)"#;
    let path = temp_schematic("group_number_member", src);
    let schematic = parse_schematic_file(Path::new(&path)).expect("must parse");

    let group = schematic
        .screen
        .items
        .iter()
        .find_map(|item| match item {
            SchItem::Group(group) => Some(group),
            _ => None,
        })
        .expect("group");

    assert_eq!(group.members, vec!["11111111-1111-1111-1111-111111111111"]);

    let _ = fs::remove_file(path);
}

#[test]
fn hidden_lib_text_converts_to_named_user_field() {
    let src = r#"(kicad_sch
  (version 20260306)
  (generator "eeschema")
  (uuid "63000000-0000-0000-0000-00000000007c")
  (paper "A4")
  (lib_symbols
    (symbol "Device:R"
      (text "A" (at 1 2 90) (effects (font (size 1 1)) (hide)))
      (text "B" (at 3 4 90) (effects (font (size 1 1)) (hide)))))
)"#;
    let path = temp_schematic("hidden_lib_text_named_field", src);
    let schematic = parse_schematic_file(Path::new(&path)).expect("must parse");
    let unit = &schematic.screen.lib_symbols[0].units[0];
    let extra_fields = unit
        .draw_items
        .iter()
        .filter(|item| item.kind == "field")
        .collect::<Vec<_>>();

    assert_eq!(extra_fields.len(), 2);
    assert_eq!(extra_fields[0].name.as_deref(), Some("Field"));
    assert_eq!(extra_fields[0].text.as_deref(), Some("A"));
    assert_eq!(extra_fields[0].field_id, Some(0));
    assert_eq!(extra_fields[0].field_ordinal, Some(42));
    assert_eq!(extra_fields[1].name.as_deref(), Some("Field"));
    assert_eq!(extra_fields[1].text.as_deref(), Some("B"));
    assert_eq!(extra_fields[1].field_id, Some(0));
    assert_eq!(extra_fields[1].field_ordinal, Some(43));

    let _ = fs::remove_file(path);
}

#[test]
fn library_coordinates_use_kicad_inverted_y_axis() {
    let src = r#"(kicad_sch
  (version 20250114)
  (generator "eeschema")
  (uuid "60000000-0000-0000-0000-00000000008e")
  (paper "A4")
  (lib_symbols
    (symbol "Device:R"
      (property "Reference" "R" (at 1 2 0))
      (symbol "R_1_1"
        (polyline (pts (xy 1 2) (xy 3 4)))
        (rectangle (start 5 6) (end 7 8))
        (text "TXT" (at 9 10 90) (effects (font (size 1 1))))
        (text_box "TB" (at 11 12 0) (size 3 4))
        (pin input line (at 13 14 180) (name "P") (number "1")))))
)"#;
    let path = temp_schematic("lib_inverted_y_coordinates", src);
    let schematic = parse_schematic_file(Path::new(&path)).expect("must parse");
    let lib_symbol = &schematic.screen.lib_symbols[0];

    let reference = lib_symbol
        .properties
        .iter()
        .find(|property| property.kind == PropertyKind::SymbolReference)
        .expect("reference property");
    assert_eq!(reference.at, Some([1.0, -2.0]));

    let unit = &lib_symbol.units[0];
    let polyline = unit
        .draw_items
        .iter()
        .find(|item| item.kind == "polyline")
        .expect("polyline");
    assert_eq!(polyline.points, vec![[1.0, -2.0], [3.0, -4.0]]);

    let rectangle = unit
        .draw_items
        .iter()
        .find(|item| item.kind == "rectangle")
        .expect("rectangle");
    assert_eq!(rectangle.points, vec![[5.0, -6.0]]);
    assert_eq!(rectangle.end, Some([7.0, -8.0]));

    let text = unit
        .draw_items
        .iter()
        .find(|item| item.kind == "text")
        .expect("text");
    assert_eq!(text.at, Some([9.0, -10.0]));
    assert_eq!(text.angle, Some(9.0));

    let text_box = unit
        .draw_items
        .iter()
        .find(|item| item.kind == "text_box")
        .expect("text_box");
    assert_eq!(text_box.at, Some([11.0, -12.0]));
    assert_eq!(text_box.end, Some([14.0, -16.0]));

    let pin = unit
        .draw_items
        .iter()
        .find(|item| item.kind == "pin")
        .expect("pin");
    assert_eq!(pin.at, Some([13.0, -14.0]));
    assert_eq!(pin.angle, Some(180.0));

    let _ = fs::remove_file(path);
}

#[test]
fn mandatory_properties_keep_default_kicad_field_ids() {
    let src = r#"(kicad_sch
  (version 20260306)
  (generator "eeschema")
  (uuid "60000000-0000-0000-0000-000000000092")
  (paper "A4")
  (global_label "GL" (at 1 2 0) (shape input) (iref 3 4))
  (sheet
    (at 10 20)
    (size 30 40)
    (property "Sheetname" "Child")
    (property "Sheetfile" "child.kicad_sch"))
  (symbol
    (lib_id "Device:R")
    (at 5 6 0)
    (property "Reference" "R1" (id 0))
    (property "Value" "10k")
    (property "Footprint" "Resistor_SMD:R_0603_1608Metric")
    (property "Datasheet" "ds")))
"#;
    let path = temp_schematic("mandatory_property_ids", src);
    let schematic = parse_schematic_file(Path::new(&path)).expect("must parse");

    let global = schematic
        .screen
        .items
        .iter()
        .find_map(|item| match item {
            SchItem::Label(label) if label.kind == LabelKind::Global => Some(label),
            _ => None,
        })
        .expect("global label");
    let irefs = global
        .properties
        .iter()
        .find(|property| property.kind == PropertyKind::GlobalLabelIntersheetRefs)
        .expect("iref property");
    assert_eq!(irefs.id, Some(6));

    let sheet = schematic
        .screen
        .items
        .iter()
        .find_map(|item| match item {
            SchItem::Sheet(sheet) => Some(sheet),
            _ => None,
        })
        .expect("sheet");
    assert_eq!(
        sheet
            .properties
            .iter()
            .find(|property| property.kind == PropertyKind::SheetName)
            .and_then(|property| property.id),
        Some(7)
    );
    assert_eq!(
        sheet
            .properties
            .iter()
            .find(|property| property.kind == PropertyKind::SheetFile)
            .and_then(|property| property.id),
        Some(8)
    );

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
            .find(|property| property.kind == PropertyKind::SymbolReference)
            .and_then(|property| property.id),
        Some(1)
    );
    assert_eq!(
        symbol
            .properties
            .iter()
            .find(|property| property.kind == PropertyKind::SymbolValue)
            .and_then(|property| property.id),
        Some(2)
    );
    assert_eq!(
        symbol
            .properties
            .iter()
            .find(|property| property.kind == PropertyKind::SymbolFootprint)
            .and_then(|property| property.id),
        Some(3)
    );
    assert_eq!(
        symbol
            .properties
            .iter()
            .find(|property| property.kind == PropertyKind::SymbolDatasheet)
            .and_then(|property| property.id),
        Some(4)
    );
    assert_eq!(
        symbol
            .properties
            .iter()
            .find(|property| property.kind == PropertyKind::SymbolDescription)
            .and_then(|property| property.id),
        Some(5)
    );

    let _ = fs::remove_file(path);
}

#[test]
fn sheetfile_properties_normalize_to_forward_slashes() {
    let src = r#"(kicad_sch
  (version 20260306)
  (generator "eeschema")
  (uuid "60000000-0000-0000-0000-000000000093")
  (paper "A4")
  (sheet
    (at 10 20)
    (size 30 40)
    (property "Sheetname" "Child")
    (property "Sheetfile" "dir\\child.kicad_sch")))"#;
    let path = temp_schematic("sheetfile_forward_slashes", src);
    let schematic = parse_schematic_file(Path::new(&path)).expect("must parse");

    let sheet = schematic
        .screen
        .items
        .iter()
        .find_map(|item| match item {
            SchItem::Sheet(sheet) => Some(sheet),
            _ => None,
        })
        .expect("sheet");

    assert_eq!(sheet.filename().as_deref(), Some("dir/child.kicad_sch"));

    let _ = fs::remove_file(path);
}

#[test]
fn sheet_preserves_duplicate_mandatory_properties_in_parse_order() {
    let src = r#"(kicad_sch
  (version 20260306)
  (generator "eeschema")
  (uuid "60000000-0000-0000-0000-000000000094")
  (paper "A4")
  (sheet
    (at 10 20)
    (size 30 40)
    (property "Sheetname" "First")
    (property "Sheetfile" "first.kicad_sch")
    (property "Sheetname" "Second")
    (property "Sheetfile" "second.kicad_sch")))"#;
    let path = temp_schematic("sheet_duplicate_mandatory_properties", src);
    let schematic = parse_schematic_file(Path::new(&path)).expect("must parse");

    let sheet = schematic
        .screen
        .items
        .iter()
        .find_map(|item| match item {
            SchItem::Sheet(sheet) => Some(sheet),
            _ => None,
        })
        .expect("sheet");

    assert_eq!(sheet.name(), Some("First"));
    assert_eq!(sheet.filename().as_deref(), Some("first.kicad_sch"));
    assert_eq!(
        sheet
            .properties
            .iter()
            .filter(|property| property.kind == PropertyKind::SheetName)
            .count(),
        2
    );
    assert_eq!(
        sheet
            .properties
            .iter()
            .filter(|property| property.kind == PropertyKind::SheetFile)
            .count(),
        2
    );

    let _ = fs::remove_file(path);
}

#[test]
fn global_label_iref_preserves_existing_intersheet_property_text() {
    let src = r#"(kicad_sch
  (version 20260306)
  (generator "eeschema")
  (uuid "60000000-0000-0000-0000-000000000095")
  (paper "A4")
  (global_label "GL"
    (at 1 2 0)
    (shape input)
    (property "Intersheet References" "keep-me" (at 8 9 0) (hide yes))
    (iref 3 4)))
"#;
    let path = temp_schematic("global_label_iref_preserves_property", src);
    let schematic = parse_schematic_file(Path::new(&path)).expect("must parse");

    let global = schematic
        .screen
        .items
        .iter()
        .find_map(|item| match item {
            SchItem::Label(label) if label.kind == LabelKind::Global => Some(label),
            _ => None,
        })
        .expect("global label");
    let property = global
        .properties
        .iter()
        .find(|property| property.kind == PropertyKind::GlobalLabelIntersheetRefs)
        .expect("iref property");

    assert_eq!(property.value, "keep-me");
    assert_eq!(property.at, Some([3.0, 4.0]));
    assert!(property.visible);

    let _ = fs::remove_file(path);
}

#[test]
fn rule_area_containment_uses_insert_time_shown_field_text() {
    // upstream: SCH_FIELD::GetBoundingBox caches EDA_TEXT::GetTextBox at
    //   parse-insert time with the then-resolvable shown text: own
    //   EXCLUDE_FROM_*/DNP tokens resolve from the symbol's own flags
    //   (rule areas are not yet in any cache), so an outside symbol whose
    //   raw token text is long does NOT enter the area. Native-verified
    //   with kicad-cli 10.0.0: inside symbol resolves
    //   "DNP|Excluded from board|Excluded from BOM|" and is excluded;
    //   outside symbol resolves "|||" and stays.
    let dir = env::temp_dir().join(format!(
        "ki2_rule_area_insert_time_{}",
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("clock")
            .as_nanos()
    ));
    fs::create_dir_all(&dir).expect("mkdir");
    let root_path = dir.join("root.kicad_sch");
    let token_value = "${DNP}|${EXCLUDE_FROM_BOARD}|${EXCLUDE_FROM_BOM}|${EXCLUDE_FROM_SIM}";
    let symbol = |reference: &str, uuid: &str, x: i32| {
        format!(
            r#"  (symbol (lib_id "TEST:R") (at {x} 10 0) (unit 1) (uuid "{uuid}")
    (property "Reference" "{reference}" (id 0) (at {x} 8 0) (effects (font (size 1 1))))
    (property "Value" "{token_value}" (id 1) (at {x} 12 0) (effects (font (size 1 1))))
    (instances (project "probe" (path "/74000000-0000-0000-0000-000000000001/{uuid}" (reference "{reference}") (unit 1)))))"#
        )
    };
    let src = format!(
        r##"(kicad_sch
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
  (rule_area (polyline (pts (xy 0 0) (xy 30 0) (xy 30 20) (xy 0 20)) (stroke (width 0) (type dash)) (fill (type none)) (uuid "74000000-0000-0000-0000-0000000000aa")) (in_bom no) (on_board no) (dnp yes))
{}
{}
)"##,
        symbol("R1", "74000000-0000-0000-0000-0000000000a1", 10),
        symbol("R2", "74000000-0000-0000-0000-0000000000a2", 60),
    );
    fs::write(&root_path, src).expect("write root");

    let xml_path = dir.join("root.xml");
    let output = ki2_command()
        .args([
            "netlist",
            "--format",
            "xml",
            "--output",
            xml_path.to_str().expect("path string"),
            root_path.to_str().expect("path string"),
        ])
        .output()
        .expect("run ki2 netlist");
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let xml = fs::read_to_string(&xml_path).expect("read netlist");
    assert!(
        xml.contains("<value>DNP|Excluded from board|Excluded from BOM|</value>"),
        "{xml}"
    );
    assert!(xml.contains("<value>|||</value>"), "{xml}");

    let csv_path = root_path.with_extension("csv");
    let output = ki2_command()
        .args(["bom", root_path.to_str().expect("path string")])
        .output()
        .expect("run ki2 bom");
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let csv = fs::read_to_string(&csv_path).expect("read bom");
    assert!(!csv.contains("\"R1\""), "{csv}");
    assert!(csv.contains("\"R2\",\"|||\""), "{csv}");

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn sheet_rule_area_containment_uses_insert_time_field_text() {
    // upstream: SCH_SHEET::ResolveTextVar resolves own EXCLUDE_FROM_*
    //   tokens from the sheet's own flags at parse-insert time, so a
    //   Sheetname field of long raw token text measures empty and the
    //   sheet does not enter the rule area; a long literal name does.
    //   Native-verified with kicad-cli 10.0.0 netlist component classes
    //   (directive "Component Class" on the area border): literal long
    //   name -> SHEETCLASS present, token name -> absent, on both
    //   binaries.
    let run_case = |sheetname: &str| -> String {
        let dir = env::temp_dir().join(format!(
            "ki2_sheet_insert_time_{}",
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .expect("clock")
                .as_nanos()
        ));
        fs::create_dir_all(&dir).expect("mkdir");
        let root_path = dir.join("root.kicad_sch");
        let child_src = r#"(kicad_sch
  (version 20260306)
  (generator "eeschema")
  (uuid "74000000-0000-0000-0000-000000000111")
  (paper "A4")
  (lib_symbols
    (symbol "TEST:R"
      (property "Reference" "R" (id 0) (at 0 0 0) (effects (font (size 1 1))))
      (property "Value" "R" (id 1) (at 0 0 0) (effects (font (size 1 1))))
      (symbol "R_1_1"
        (pin passive line (at 5.08 0 0) (length 2.54) (name "1" (effects (font (size 1 1)))) (number "1" (effects (font (size 1 1))))))))
  (symbol (lib_id "TEST:R") (at 20 20 0) (unit 1) (uuid "74000000-0000-0000-0000-0000000000a1")
    (property "Reference" "R1" (id 0) (at 20 18 0) (effects (font (size 1 1))))
    (property "Value" "10k" (id 1) (at 20 22 0) (effects (font (size 1 1))))
    (instances (project "probe" (path "/74000000-0000-0000-0000-000000000102/74000000-0000-0000-0000-0000000000a1" (reference "R1") (unit 1)))))
)"#;
        let root_src = format!(
            r##"(kicad_sch
  (version 20260306)
  (generator "eeschema")
  (uuid "74000000-0000-0000-0000-000000000001")
  (paper "A4")
  (rule_area (polyline (pts (xy 0 0) (xy 30 0) (xy 30 20) (xy 0 20)) (stroke (width 0) (type dash)) (fill (type none)) (uuid "74000000-0000-0000-0000-0000000000aa")))
  (directive_label "DIR" (at 15 0 90) (effects (font (size 1 1))) (uuid "74000000-0000-0000-0000-0000000000bb") (property "Component Class" "SHEETCLASS"))
  (sheet (at 40 5) (size 12 12) (uuid "74000000-0000-0000-0000-000000000102")
    (property "Sheetname" "{sheetname}" (at 44 5 0) (effects (font (size 1.27 1.27)) (justify right)))
    (property "Sheetfile" "child.kicad_sch" (at 44 19 0) (effects (font (size 1 1)) (justify left))))
  (sheet_instances (path "" (page "1")) (path "/74000000-0000-0000-0000-000000000102" (page "2")))
)"##
        );
        fs::write(dir.join("child.kicad_sch"), child_src).expect("write child");
        fs::write(&root_path, root_src).expect("write root");
        let xml_path = dir.join("root.xml");
        let output = ki2_command()
            .args([
                "netlist",
                "--format",
                "xml",
                "--output",
                xml_path.to_str().expect("path string"),
                root_path.to_str().expect("path string"),
            ])
            .output()
            .expect("run ki2 netlist");
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        let xml = fs::read_to_string(&xml_path).expect("read netlist");
        let _ = fs::remove_dir_all(&dir);
        xml
    };

    let literal = run_case("VERYLONG SHEETNAME STRINGGGG");
    assert!(literal.contains("<class>SHEETCLASS</class>"), "{literal}");
    let tokens = run_case("${EXCLUDE_FROM_BOM}${EXCLUDE_FROM_BOM}${EXCLUDE_FROM_BOM}");
    assert!(!tokens.contains("SHEETCLASS"), "{tokens}");
}

// upstream: qa/tests/eeschema/test_multi_top_level_sheets.cpp::TestAddTopLevelSheet
//   ::TestAddMultipleTopLevelSheets ::TestBuildSheetListWithMultipleRoots and
//   test_flat_hierarchy.cpp::TestAddTopLevelSheets ::TestBuildSheetList
//   (SCHEMATIC::SetTopLevelSheets / BuildSheetListSortedByPageNumbers over
//   multiple roots; see TEST_PARITY.md)
#[test]
fn multi_top_level_sheets_build_combined_hierarchy_over_multiple_roots() {
    let dir =
        std::env::temp_dir().join(format!("ki2_multi_top_level_sheets_{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).expect("mkdir");

    const ROOT1_UUID: &str = "10000000-0000-0000-0000-000000000001";
    const CHILD_A_UUID: &str = "10000000-0000-0000-0000-000000000002";
    const ROOT2_UUID: &str = "20000000-0000-0000-0000-000000000001";
    const CHILD_B_UUID: &str = "20000000-0000-0000-0000-000000000002";

    let root1_path = dir.join("root_one.kicad_sch");
    let root2_path = dir.join("root_two.kicad_sch");
    let child_a_path = dir.join("child_a.kicad_sch");
    let child_b_path = dir.join("child_b.kicad_sch");

    fs::write(
        &root1_path,
        format!(
            r#"(kicad_sch
  (version 20231120)
  (generator "ki2")
  (uuid "{ROOT1_UUID}")
  (paper "A4")
  (sheet (at 0 0) (size 10 10) (uuid "{CHILD_A_UUID}")
    (property "Sheetname" "ChildA")
    (property "Sheetfile" "child_a.kicad_sch"))
  (sheet_instances
    (path "" (page "1"))
    (path "/{ROOT1_UUID}/{CHILD_A_UUID}" (page "2"))))
"#
        ),
    )
    .expect("write root1");
    fs::write(
        &root2_path,
        format!(
            r#"(kicad_sch
  (version 20231120)
  (generator "ki2")
  (uuid "{ROOT2_UUID}")
  (paper "A4")
  (sheet (at 0 0) (size 10 10) (uuid "{CHILD_B_UUID}")
    (property "Sheetname" "ChildB")
    (property "Sheetfile" "child_b.kicad_sch"))
  (sheet_instances
    (path "" (page "3"))
    (path "/{ROOT2_UUID}/{CHILD_B_UUID}" (page "4"))))
"#
        ),
    )
    .expect("write root2");
    fs::write(
        &child_a_path,
        format!(
            r#"(kicad_sch
  (version 20231120)
  (generator "ki2")
  (uuid "{CHILD_A_UUID}")
  (paper "A4"))"#
        ),
    )
    .expect("write child a");
    fs::write(
        &child_b_path,
        format!(
            r#"(kicad_sch
  (version 20231120)
  (generator "ki2")
  (uuid "{CHILD_B_UUID}")
  (paper "A4"))"#
        ),
    )
    .expect("write child b");

    // The loader canonicalizes fixture paths (macOS /private/var prefix).
    let root1_path = root1_path.canonicalize().expect("canonicalize root1");
    let root2_path = root2_path.canonicalize().expect("canonicalize root2");
    let child_a_path = child_a_path.canonicalize().expect("canonicalize child a");
    let child_b_path = child_b_path.canonicalize().expect("canonicalize child b");

    let loaded = load_schematic_trees(&[&root1_path, &root2_path]).expect("load both roots");

    // Two top-level sheets plus one child each: 4 sheet paths, matching the
    // upstream TestBuildSheetListWithMultipleRoots count of
    // 2 top-level + 2 children.
    assert_eq!(loaded.schematics.len(), 4);
    assert_eq!(loaded.sheet_paths.len(), 4);

    // upstream: GetTopLevelSheets() keeps registration order; RootScreen()
    // is the first top-level sheet's screen.
    assert_eq!(loaded.top_level_sheets.len(), 2);
    assert_eq!(loaded.top_level_sheets[0].schematic_path, root1_path);
    assert_eq!(loaded.top_level_sheets[0].uuid.as_deref(), Some(ROOT1_UUID));
    assert_eq!(loaded.top_level_sheets[0].name, "root_one");
    assert_eq!(loaded.top_level_sheets[1].schematic_path, root2_path);
    assert_eq!(loaded.top_level_sheets[1].uuid.as_deref(), Some(ROOT2_UUID));
    assert_eq!(
        loaded
            .root_screen()
            .map(|schematic| schematic.path.as_path()),
        Some(root1_path.as_path())
    );

    // The first root keeps the empty instance path (upstream: the virtual
    // root is stripped from SCH_SHEET_PATH::Path() and the root occurrence
    // carries the root instance); the second root keeps its own uuid as the
    // first path segment.
    let root1_occurrence = loaded
        .sheet_paths
        .iter()
        .find(|sheet_path| sheet_path.schematic_path == root1_path)
        .expect("root1 occurrence");
    assert_eq!(root1_occurrence.instance_path, "");
    assert_eq!(root1_occurrence.page.as_deref(), Some("1"));
    let root2_occurrence = loaded
        .sheet_paths
        .iter()
        .find(|sheet_path| sheet_path.schematic_path == root2_path)
        .expect("root2 occurrence");
    assert_eq!(root2_occurrence.instance_path, format!("/{ROOT2_UUID}"));
    // upstream: the root occurrence of each top-level sheet keeps its own
    // file's root sheet instance (parseSheetInstanceData maps the file-level
    // root instance to the empty KIID path), so root2's `(path "" (page
    // "3"))` gives its occurrence page "3" even though
    // UpdateSheetInstanceData reads only RootScreen()'s sheet_instances for
    // child pages.
    assert_eq!(root2_occurrence.page.as_deref(), Some("3"));

    let child_a_occurrence = loaded
        .sheet_paths
        .iter()
        .find(|sheet_path| sheet_path.schematic_path == child_a_path)
        .expect("child a occurrence");
    assert_eq!(
        child_a_occurrence.instance_path,
        format!("/{ROOT1_UUID}/{CHILD_A_UUID}")
    );
    assert_eq!(child_a_occurrence.page.as_deref(), Some("2"));
    let child_b_occurrence = loaded
        .sheet_paths
        .iter()
        .find(|sheet_path| sheet_path.schematic_path == child_b_path)
        .expect("child b occurrence");
    assert_eq!(
        child_b_occurrence.instance_path,
        format!("/{ROOT2_UUID}/{CHILD_B_UUID}")
    );
    assert_eq!(child_b_occurrence.page, None);

    // Page ordering sorts the concatenated per-root lists once
    // (upstream SortByPageNumbers over the combined list).
    let ordered_paths: Vec<String> = loaded
        .sheet_paths
        .iter()
        .map(|sheet_path| sheet_path.instance_path.clone())
        .collect();
    assert_eq!(
        ordered_paths,
        vec![
            "".to_string(),
            format!("/{ROOT1_UUID}/{CHILD_A_UUID}"),
            format!("/{ROOT2_UUID}"),
            format!("/{ROOT2_UUID}/{CHILD_B_UUID}"),
        ]
    );

    // Contiguous sheet numbering across the combined hierarchy
    // (upstream SetSheetNumberAndCount runs over the full list).
    assert_eq!(
        loaded
            .sheet_paths
            .iter()
            .map(|sheet_path| sheet_path.sheet_number)
            .collect::<Vec<_>>(),
        vec![1, 2, 3, 4]
    );
    assert!(
        loaded
            .sheet_paths
            .iter()
            .all(|sheet_path| sheet_path.sheet_count == 4)
    );

    // Parent ownership: each child's parent is its own root occurrence, and
    // both root occurrences are parentless (upstream IsTopLevelSheet()).
    let project = SchematicProject::from_load_result(loaded);
    assert_eq!(
        project
            .parent_sheet_path(&format!("/{ROOT1_UUID}/{CHILD_A_UUID}"))
            .map(|sheet_path| sheet_path.instance_path.as_str()),
        Some("")
    );
    assert_eq!(
        project
            .parent_sheet_path(&format!("/{ROOT2_UUID}/{CHILD_B_UUID}"))
            .map(|sheet_path| sheet_path.instance_path.as_str()),
        Some(format!("/{ROOT2_UUID}").as_str())
    );
    assert!(
        project
            .parent_sheet_path(&format!("/{ROOT2_UUID}"))
            .is_none()
    );
    assert!(project.is_top_level_schematic(&root1_path));
    assert!(project.is_top_level_schematic(&root2_path));
    assert!(!project.is_top_level_schematic(&child_a_path));

    let _ = fs::remove_dir_all(&dir);
}

// upstream: qa/tests/eeschema/test_multi_top_level_sheets.cpp
//   ::TestHierarchyUpdatesOnSheetOperations ::TestRemoveTopLevelSheet and
//   test_flat_hierarchy.cpp::TestRemoveTopLevelSheet (root reordering /
//   removal rebuild the hierarchy; the final top-level sheet cannot be
//   removed). See TEST_PARITY.md.
#[test]
fn multi_top_level_sheets_reorder_and_shrink_rebuild_hierarchy() {
    let dir = std::env::temp_dir().join(format!(
        "ki2_multi_top_level_reorder_{}",
        std::process::id()
    ));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).expect("mkdir");

    let base_path = dir.join("base.kicad_sch");
    let copy_path = dir.join("copy.kicad_sch");
    for (path, uuid) in [
        (&base_path, "30000000-0000-0000-0000-000000000001"),
        (&copy_path, "30000000-0000-0000-0000-000000000002"),
    ] {
        fs::write(
            path,
            format!(
                r#"(kicad_sch
  (version 20231120)
  (generator "ki2")
  (uuid "{uuid}")
  (paper "A4"))"#
            ),
        )
        .expect("write root");
    }
    let base_path = base_path.canonicalize().expect("canonicalize base");
    let copy_path = copy_path.canonicalize().expect("canonicalize copy");

    // Reordering the requested roots moves RootScreen() to the new first
    // entry while the combined hierarchy keeps both trees.
    let reordered = load_schematic_trees(&[&copy_path, &base_path]).expect("load reordered");
    assert_eq!(reordered.sheet_paths.len(), 2);
    assert_eq!(
        reordered
            .top_level_sheets
            .first()
            .map(|sheet| sheet.name.as_str()),
        Some("copy")
    );
    assert_eq!(
        reordered
            .root_screen()
            .map(|schematic| schematic.path.as_path()),
        Some(copy_path.as_path())
    );

    // Removing one top-level sheet keeps the remaining hierarchy valid;
    // the single remaining entry backs RootScreen().
    let removed = load_schematic_trees(&[&copy_path]).expect("load single root");
    assert_eq!(removed.sheet_paths.len(), 1);
    assert_eq!(
        removed
            .top_level_sheets
            .first()
            .map(|sheet| sheet.name.as_str()),
        Some("copy")
    );

    // upstream: RemoveTopLevelSheet refuses to remove the final remaining
    // sheet and SetTopLevelSheets rejects an empty list (wxCHECK_RET).
    assert!(load_schematic_trees(&[]).is_err());

    let _ = fs::remove_dir_all(&dir);
}

// upstream: qa/tests/eeschema/test_multi_top_level_sheets.cpp
//   ::TestTopLevelSheetInfoSerialization and
//   test_flat_hierarchy.cpp::TestProjectFileSerialization
//   (TOP_LEVEL_SHEET_INFO equality + PROJECT_FILE
//   "schematic.top_level_sheets" param with the LoadFromFile migration and
//   stale-reference fixing). See TEST_PARITY.md.
#[test]
fn top_level_sheet_info_serialization_matches_project_file_param() {
    // Struct equality over all three fields (upstream operator==/!=).
    let info = ki2::loader::TopLevelSheetInfo {
        uuid: Some("40000000-0000-0000-0000-000000000001".to_string()),
        name: "TestSheet".to_string(),
        filename: "test_sheet.kicad_sch".to_string(),
    };
    assert_eq!(
        info,
        ki2::loader::TopLevelSheetInfo {
            uuid: info.uuid.clone(),
            name: "TestSheet".to_string(),
            filename: "test_sheet.kicad_sch".to_string(),
        }
    );
    assert_ne!(
        info,
        ki2::loader::TopLevelSheetInfo {
            uuid: None,
            name: "OtherSheet".to_string(),
            filename: "other_sheet.kicad_sch".to_string(),
        }
    );

    let dir = std::env::temp_dir().join(format!("ki2_top_level_sheet_info_{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).expect("mkdir");
    let root_path = dir.join("proj.kicad_sch");
    fs::write(
        &root_path,
        r#"(kicad_sch (version 20231120) (generator "ki2"))"#,
    )
    .expect("write schematic");
    let root_path = root_path.canonicalize().expect("canonicalize root");

    // Explicit entries round-trip uuid/name/filename exactly. The referenced
    // files must exist, otherwise upstream's stale-reference fix
    // (project_file.cpp:727-745) would rewrite them to proj.kicad_sch.
    for name in ["main.kicad_sch", "power.kicad_sch", "interface.kicad_sch"] {
        fs::write(
            dir.join(name),
            r#"(kicad_sch (version 20231120) (generator "ki2"))"#,
        )
        .expect("write referenced sheet");
    }
    let project_path = dir.join("proj.kicad_pro");
    fs::write(
        &project_path,
        r#"{
  "schematic": {
    "top_level_sheets": [
      {"uuid": "40000000-0000-0000-0000-000000000001", "name": "Main Sheet", "filename": "main.kicad_sch"},
      {"uuid": "40000000-0000-0000-0000-000000000002", "name": "Power Sheet", "filename": "power.kicad_sch"},
      {"name": "Interface Sheet", "filename": "interface.kicad_sch"}
    ]
  }
}"#,
    )
    .expect("write project");
    let loaded = load_schematic_tree(&root_path).expect("load tree");
    let project = loaded.project.as_ref().expect("companion project");
    let sheets = &project.schematic.top_level_sheets;
    assert_eq!(sheets.len(), 3);
    assert_eq!(sheets[0].name, "Main Sheet");
    assert_eq!(sheets[0].filename, "main.kicad_sch");
    assert_eq!(
        sheets[0].uuid.as_deref(),
        Some("40000000-0000-0000-0000-000000000001")
    );
    assert_eq!(sheets[1].name, "Power Sheet");
    assert_eq!(sheets[1].filename, "power.kicad_sch");
    // upstream from_json reads each key only when present.
    assert_eq!(sheets[2].uuid, None);
    assert_eq!(sheets[2].name, "Interface Sheet");

    // Migration: a .kicad_pro without top_level_sheets gets the default
    // single entry keyed by the project name with the niluuid.
    let migration_dir = dir.join("migration");
    fs::create_dir_all(&migration_dir).expect("mkdir");
    let migrated_root = migration_dir.join("myproj.kicad_sch");
    fs::write(
        &migrated_root,
        r#"(kicad_sch (version 20231120) (generator "ki2"))"#,
    )
    .expect("write schematic");
    let migrated_root = migrated_root
        .canonicalize()
        .expect("canonicalize migrated root");
    fs::write(migration_dir.join("myproj.kicad_pro"), r#"{ "meta": {} }"#).expect("write project");
    let migrated = load_schematic_tree(&migrated_root).expect("load migrated tree");
    let migrated_sheets = &migrated
        .project
        .as_ref()
        .expect("companion project")
        .schematic
        .top_level_sheets;
    assert_eq!(
        migrated_sheets,
        &vec![ki2::loader::TopLevelSheetInfo {
            uuid: None,
            name: "myproj".to_string(),
            filename: "myproj.kicad_sch".to_string(),
        }]
    );

    // Stale-reference fixing: a template-copied .kicad_pro referencing a
    // filename that does not exist is rewritten to the project-named file.
    let stale_dir = dir.join("stale");
    fs::create_dir_all(&stale_dir).expect("mkdir");
    let stale_root = stale_dir.join("renamed.kicad_sch");
    fs::write(
        &stale_root,
        r#"(kicad_sch (version 20231120) (generator "ki2"))"#,
    )
    .expect("write schematic");
    let stale_root = stale_root.canonicalize().expect("canonicalize stale root");
    fs::write(
        stale_dir.join("renamed.kicad_pro"),
        r#"{
  "schematic": {
    "top_level_sheets": [
      {"uuid": "40000000-0000-0000-0000-000000000003", "name": "Template", "filename": "template.kicad_sch"}
    ]
  }
}"#,
    )
    .expect("write project");
    let stale = load_schematic_tree(&stale_root).expect("load stale tree");
    let stale_sheets = &stale
        .project
        .as_ref()
        .expect("companion project")
        .schematic
        .top_level_sheets;
    assert_eq!(stale_sheets.len(), 1);
    assert_eq!(stale_sheets[0].name, "renamed");
    assert_eq!(stale_sheets[0].filename, "renamed.kicad_sch");

    let _ = fs::remove_dir_all(&dir);
}

// upstream: SCH_IO_KICAD_SEXPR::loadHierarchy via SearchHierarchy +
// m_loadedRootSheets (sch_io_kicad_sexpr.cpp:103-290), exercised by
// test_issue23403_shared_subsheet_screen.cpp::SharedSubSheetScreenReuse:
// two root sheets referencing the same sub-sheet file must load the shared
// screen exactly once and reuse it for the second root.
// parity_status: same
// local_kind: upstream-native
// divergence: none for the CLI-reachable screen-reuse behavior; upstream's
// SCH_SCREEN object identity maps to ki2's per-path schematic entries.
#[test]
fn load_two_roots_reuse_shared_subsheet_screen_issue23403() {
    let fixture_dir = Path::new("tests/upstream/kicad/qa/data/eeschema/issue23403");
    let root_a = fixture_dir.join("issue23403.kicad_sch");
    let root_b = fixture_dir.join("top_level_sheet_1.kicad_sch");

    let loaded = load_schematic_trees(&[&root_a, &root_b]).expect("load both roots");

    // Each root plus exactly ONE loaded copy of the shared sub-sheet
    // screen shared1.kicad_sch.
    assert_eq!(loaded.schematics.len(), 3);
    assert_eq!(
        loaded
            .schematics
            .iter()
            .filter(|schematic| schematic.path.ends_with("shared1.kicad_sch"))
            .count(),
        1
    );

    // Both roots carry a link into the shared sub-sheet; the second
    // resolution reuses the already-loaded child (upstream SearchHierarchy
    // hit on m_loadedRootSheets).
    assert_eq!(loaded.links.len(), 2);
    assert!(
        loaded
            .links
            .iter()
            .all(|link| link.child_path.ends_with("shared1.kicad_sch"))
    );
    assert_eq!(
        loaded
            .links
            .iter()
            .filter(|link| link.reused_existing_child)
            .count(),
        1
    );

    // The shared screen appears as an occurrence under both top-level
    // hierarchies: 2 roots + 2 shared1 occurrences.
    assert_eq!(loaded.top_level_sheets.len(), 2);
    assert_eq!(loaded.sheet_paths.len(), 4);
    assert_eq!(
        loaded
            .sheet_paths
            .iter()
            .filter(|sheet_path| sheet_path.schematic_path.ends_with("shared1.kicad_sch"))
            .count(),
        2
    );
}

// upstream: SCH_SHEET_PATH::PathHumanReadable (sch_sheet_path.cpp) as
// consumed by CLI net naming; exercised by
// test_sch_sheet_path.cpp::PathHumanReadableWithSlashes (issue #21878).
// parity_status: same
// local_kind: upstream-native
// divergence: the upstream unit test also asserts the aEscapeSheetNames=true
// `{slash}` form, whose only consumer (SCH_CONNECTION::recacheName
// prepend_path for local power pins, sch_connection.cpp:423) requires
// ENTRY_LOCAL_POWER lib symbols that no file token can produce (set only via
// the GUI property editor, lib_symbol.cpp), so it is unreachable from the
// Phase 1 CLI; the CLI-reachable unescaped net name matches native kicad-cli
// (probe: sheet named "Power/Supply" yields net "/Power/Supply/NETA" and
// sheetpath names="/Power/Supply/" in both native and ki2 XML exports).
#[test]
fn load_slash_named_sheet_yields_upstream_sheet_path_in_netlist() {
    let dir = env::temp_dir().join(format!(
        "ki2_slash_sheet_{}",
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("clock")
            .as_nanos()
    ));
    fs::create_dir_all(&dir).expect("mkdir");

    const ROOT_UUID: &str = "31000000-0000-0000-0000-000000000001";
    const SHEET_UUID: &str = "31000000-0000-0000-0000-000000000002";
    const SUB_UUID: &str = "31000000-0000-0000-0000-000000000003";

    let lib_symbols = r#"(lib_symbols
    (symbol "Device:R"
      (symbol "R_0_1"
        (rectangle (start -1.016 -2.54) (end 1.016 2.54)
          (stroke (width 0.254) (type default))
          (fill (type none)))
        (pin passive line (at -3.81 0 0) (length 2.794)
          (name "~" (effects (font (size 1.27 1.27))))
          (number "1" (effects (font (size 1.27 1.27)))))
        (pin passive line (at 3.81 0 180) (length 2.794)
          (name "~" (effects (font (size 1.27 1.27))))
          (number "2" (effects (font (size 1.27 1.27))))))))"#;

    let root_path = dir.join("root.kicad_sch");
    fs::write(
        &root_path,
        format!(
            r#"(kicad_sch
  (version 20231120)
  (generator "ki2")
  (uuid "{ROOT_UUID}")
  (paper "A4")
  {lib_symbols}
  (sheet (at 0 0) (size 10 10) (uuid "{SHEET_UUID}")
    (property "Sheetname" "Power/Supply")
    (property "Sheetfile" "sub.kicad_sch"))
  (sheet_instances
    (path "" (page "1"))
    (path "/{ROOT_UUID}/{SHEET_UUID}" (page "2"))))
"#
        ),
    )
    .expect("write root");

    let sub_path = dir.join("sub.kicad_sch");
    fs::write(
        &sub_path,
        format!(
            r#"(kicad_sch
  (version 20231120)
  (generator "ki2")
  (uuid "{SUB_UUID}")
  (paper "A4")
  {lib_symbols}
  (symbol (lib_id "Device:R") (at 10 10 0) (unit 1)
    (uuid "31000000-0000-0000-0000-000000000004")
    (property "Reference" "R1" (at 10 12 0) (effects (font (size 1.27 1.27))))
    (property "Value" "R" (at 10 8 0) (effects (font (size 1.27 1.27))))
    (property "Footprint" "" (at 10 10 0) (effects (font (size 1.27 1.27)) hide))
    (property "Datasheet" "~" (at 10 10 0) (effects (font (size 1.27 1.27)) hide))
    (instances (project "slash" (path "/{ROOT_UUID}/{SHEET_UUID}" (reference "R1") (unit 1)))))
  (wire (pts (xy 13.81 10) (xy 22 10)) (stroke (width 0) (type default)) (uuid "31000000-0000-0000-0000-000000000010"))
  (label "NETA" (at 18 10 0) (effects (font (size 1.27 1.27))) (uuid "31000000-0000-0000-0000-000000000011"))
  (sheet_instances (path "" (page "2"))))
"#
        ),
    )
    .expect("write sub");

    // upstream: PathHumanReadable joins sheet names with '/' without
    // escaping for the CLI naming path; the loader must keep the slash
    // inside the sheet name verbatim so the downstream net name is
    // "/Power/Supply/NETA" (verified identical against native kicad-cli).
    let loaded = load_schematic_tree(&root_path).expect("load slash fixture");
    let project = SchematicProject::from_load_result(loaded);
    let xml = render_reduced_xml_netlist(&project);
    assert!(
        xml.contains(r#"sheetpath names="/Power/Supply/""#),
        "sheetpath must keep the slash sheet name verbatim: {xml}"
    );
    assert!(
        xml.contains(r#"name="/Power/Supply/NETA""#),
        "net name must embed the unescaped human-readable path: {xml}"
    );

    let _ = fs::remove_dir_all(&dir);
}

// upstream: EESCHEMA_HELPERS::FixLegacyPowerSymbolMismatches
// (eeschema_helpers.cpp, version gate < 20230221) on the bundled
// netlists/legacy_power fixture exercised by
// test_legacy_power_symbols.cpp::LegacyPowerFixup.
// parity_status: same
// local_kind: upstream-native
// divergence: none; the bundled fixture's power symbols (power:GND,
// power:+3.3V with per-unit values) already carry post-fixup values equal
// to their active-unit hidden power pin names.
#[test]
fn load_bundled_legacy_power_fixture_values_match_active_unit_pins() {
    let path = Path::new(
        "tests/upstream/kicad/qa/data/eeschema/netlists/legacy_power/legacy_power.kicad_sch",
    );
    let loaded = load_schematic_tree(path).expect("load bundled fixture");

    let mut checked = 0;
    for schematic in &loaded.schematics {
        for item in &schematic.screen.items {
            let SchItem::Symbol(symbol) = item else {
                continue;
            };
            if !symbol.lib_id.starts_with("power:") {
                continue;
            }
            let Some(lib_symbol) = symbol.lib_symbol.as_ref() else {
                continue;
            };
            if !lib_symbol.power {
                continue;
            }
            let unit_number = symbol.unit.unwrap_or(1);
            let body_style = symbol.body_style.unwrap_or(1);
            let pin_name = lib_symbol
                .units
                .iter()
                .filter(|unit| unit.unit_number == unit_number && unit.body_style == body_style)
                .flat_map(|unit| unit.draw_items.iter())
                .find(|draw_item| draw_item.kind == "pin")
                .and_then(|pin| pin.name.clone())
                .expect("power pin name");
            let value = symbol
                .properties
                .iter()
                .find(|property| property.kind == PropertyKind::SymbolValue)
                .map(|property| property.value.as_str())
                .expect("power symbol value");
            // After FixLegacyPowerSymbolMismatches the visible Value equals
            // the hidden power pin name of the symbol's active unit.
            assert_eq!(value, pin_name, "power symbol {}", symbol.lib_id);
            checked += 1;
        }
    }
    assert!(
        checked >= 2,
        "expected bundled power symbols, got {checked}"
    );
}

// upstream: SCH_SHEET_LIST::BuildSheetListSortedByPageNumbers + GetPageNumber
// over the complex_hierarchy_shared fixture, exercised by
// test_sch_sheet_list.cpp::TestEditPageNumbersInSharedDesign (read-only half).
// parity_status: partial
// local_kind: upstream-native
// divergence: the CLI-reachable read-only assertions (standalone sub-sheet
// load pages i/ii over 2 paths; root load pages 1..5 over 5 paths) are
// covered below; the test's second half (SetPageNumber mutation +
// SCH_IO_KICAD_SEXPR::SaveSchematicFile + reload) is the schematic writer,
// which Phase 1 excludes (no save/save-as).
#[test]
fn load_shared_screen_design_keeps_upstream_page_numbers() {
    // Standalone load of the shared sub-sheet: its own sheet_instances
    // give roman-numeral pages.
    let ampli_ht = Path::new(
        "tests/upstream/kicad/qa/data/eeschema/netlists/complex_hierarchy_shared/ampli_ht/ampli_ht.kicad_sch",
    );
    let loaded = load_schematic_tree(ampli_ht).expect("load ampli_ht");
    assert_eq!(loaded.sheet_paths.len(), 2);
    let mut pages: Vec<Option<&str>> = loaded
        .sheet_paths
        .iter()
        .map(|sheet_path| sheet_path.page.as_deref())
        .collect();
    pages.sort();
    assert_eq!(pages, vec![Some("i"), Some("ii")]);

    // Root load: shared screen appears under both branches, pages 1..5
    // from the root file's sheet_instances.
    let root = Path::new(
        "tests/upstream/kicad/qa/data/eeschema/netlists/complex_hierarchy_shared/complex_hierarchy.kicad_sch",
    );
    let loaded = load_schematic_tree(root).expect("load complex_hierarchy");
    assert_eq!(loaded.sheet_paths.len(), 5);
    let mut pages: Vec<Option<&str>> = loaded
        .sheet_paths
        .iter()
        .map(|sheet_path| sheet_path.page.as_deref())
        .collect();
    pages.sort();
    assert_eq!(
        pages,
        vec![Some("1"), Some("2"), Some("3"), Some("4"), Some("5")]
    );
}
