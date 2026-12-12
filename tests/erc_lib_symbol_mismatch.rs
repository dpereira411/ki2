mod support;

use std::process::Command;

fn ki2_binary() -> &'static str {
    env!("CARGO_BIN_EXE_ki2")
}

#[test]
#[ignore = "requires upstream KiCad QA fixtures and the KiCad Device symbol library"]
fn cli_erc_accepts_legacy_resistor_graphics() {
    let path = support::upstream_fixture("netlists/bus_entries/bus_entries.kicad_sch");
    let report_path = std::env::temp_dir().join(format!("ki2-erc-{}.json", uuid::Uuid::new_v4()));
    let output = Command::new(ki2_binary())
        .arg("erc")
        .arg(path)
        .args(["--format", "json", "--output"])
        .arg(&report_path)
        .output()
        .expect("run ki2 erc");
    assert!(output.status.success(), "{output:#?}");
    let report = std::fs::read_to_string(&report_path).expect("erc json report");
    let json: serde_json::Value = serde_json::from_str(&report).expect("json report");
    std::fs::remove_file(report_path).expect("remove checked JSON report");
    assert_eq!(json["violations"], serde_json::json!([]));
}

#[test]
#[ignore = "requires upstream KiCad QA fixtures and the KiCad power symbol library"]
fn cli_erc_reports_top_level_hier_gnd_library_mismatches() {
    let path =
        support::upstream_fixture("netlists/top_level_hier_pins/top_level_hier_pins.kicad_sch");
    let reports = std::env::temp_dir().join(format!("ki2-hierarchy-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir(&reports).expect("create report directory");
    let report_path = reports.join("erc.json");
    let text_path = reports.join("erc.rpt");
    for attempt in 1..=5 {
        for (format, destination) in [("json", &report_path), ("report", &text_path)] {
            let output = Command::new(ki2_binary())
                .arg("erc")
                .arg(&path)
                .args(["--format", format, "--output"])
                .arg(destination)
                .output()
                .expect("run ki2 erc");
            assert!(
                output.status.success(),
                "attempt {attempt}, {format}: {}\n{}",
                output.status,
                String::from_utf8_lossy(&output.stderr)
            );
            assert!(
                destination.metadata().expect("ERC report exists").len() > 0,
                "empty {format} report"
            );
            if format == "report" {
                std::fs::remove_file(destination).expect("remove checked text report");
            } else if attempt < 5 {
                std::fs::remove_file(destination).expect("remove checked JSON report");
            }
        }
    }

    let report = std::fs::read_to_string(&report_path).expect("erc json report");
    let json: serde_json::Value = serde_json::from_str(&report).expect("json report");
    let mismatches = json["violations"]
        .as_array()
        .expect("violations array")
        .iter()
        .filter(|violation| violation["code"] == "erc-lib-symbol-mismatch")
        .collect::<Vec<_>>();

    assert_eq!(mismatches.len(), 2, "{mismatches:#?}");
    assert!(mismatches.iter().all(|violation| {
        violation["severity"] == "Warning"
            && violation["message"] == "Symbol 'GND' doesn't match copy in library 'power'"
    }));

    std::fs::remove_file(report_path).expect("remove checked JSON report");
    std::fs::remove_dir(reports).expect("remove empty report directory");
}

#[test]
#[ignore = "requires upstream KiCad QA fixtures"]
fn cli_erc_reports_missing_configured_library_file() {
    let path = support::upstream_fixture("legacy_hierarchy/legacy_hierarchy.kicad_sch");
    let library_path = path
        .canonicalize()
        .expect("canonical fixture path")
        .with_file_name("complex_hierarchy.kicad_sym");
    let expected = format!(
        "The symbol library 'complex_hierarchy' was not found at '{}'",
        library_path.display()
    );
    let report_path = std::env::temp_dir().join(format!("ki2-erc-{}.json", uuid::Uuid::new_v4()));

    let output = Command::new(ki2_binary())
        .arg("erc")
        .arg(path)
        .args(["--format", "json", "--output"])
        .arg(&report_path)
        .output()
        .expect("run ki2 erc");

    assert!(output.status.success(), "{output:#?}");

    let report = std::fs::read_to_string(&report_path).expect("erc json report");
    let json: serde_json::Value = serde_json::from_str(&report).expect("json report");
    let issues = json["violations"]
        .as_array()
        .expect("violations array")
        .iter()
        .filter(|violation| violation["code"] == "erc-lib-symbol-issues")
        .collect::<Vec<_>>();

    assert!(!issues.is_empty(), "{issues:#?}");
    assert!(issues.iter().all(|violation| {
        violation["severity"] == "Warning" && violation["message"] == expected
    }));

    let _ = std::fs::remove_file(report_path);
}

#[test]
#[ignore = "requires upstream KiCad QA fixtures"]
fn cli_erc_reports_missing_symbol_in_existing_library() {
    let path = support::upstream_fixture("issue17771/issue1771.kicad_sch");
    let report_path = std::env::temp_dir().join(format!("ki2-erc-{}.json", uuid::Uuid::new_v4()));

    let output = Command::new(ki2_binary())
        .arg("erc")
        .arg(path)
        .args(["--format", "json", "--output"])
        .arg(&report_path)
        .output()
        .expect("run ki2 erc");

    assert!(output.status.success(), "{output:#?}");

    let report = std::fs::read_to_string(&report_path).expect("erc json report");
    let json: serde_json::Value = serde_json::from_str(&report).expect("json report");
    let issues = json["violations"]
        .as_array()
        .expect("violations array")
        .iter()
        .filter(|violation| violation["code"] == "erc-lib-symbol-issues")
        .collect::<Vec<_>>();

    assert!(!issues.is_empty(), "{issues:#?}");
    assert!(issues.iter().all(|violation| {
        violation["severity"] == "Warning"
            && violation["message"] == "Symbol 'TST-01025' not found in symbol library 'Mechanical'"
    }));

    let _ = std::fs::remove_file(report_path);
}
