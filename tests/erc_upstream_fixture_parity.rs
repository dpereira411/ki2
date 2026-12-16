//! Upstream fixture-level ERC regressions for the `erc/` QA battery mapped in
//! TEST_PARITY.md. Each test replays a bundled upstream QA fixture
//! (`tests/upstream/kicad/qa/data/eeschema/`) through the full `erc::run`
//! battery (the `JobSchErc` path) and asserts the upstream case's expected
//! counts. Upstream QA cases configure severities on `ERC_SETTINGS` and call
//! tester subsets; here the same effect is achieved either by writing the
//! equivalent `rule_severities` into a companion `.kicad_pro` (temp copy) or by
//! filtering the reported codes, mirroring the upstream `RPT_SEVERITY_IGNORE`
//! configuration. Lib-symbol findings depend on the installed KiCad symbol
//! libraries, so every total excludes the two `erc-lib-symbol-*` codes, exactly
//! like the upstream cases that ignore them.
#![allow(clippy::approx_constant)]
#![allow(unused_imports)]

mod support;
#[path = "support/integration.rs"]
mod integration;

use integration::temp_dir_path;
use std::fs;
use std::path::Path;

use ki2::core::SchematicProject;
use ki2::diagnostic::{Diagnostic, Severity};
use ki2::erc;
use ki2::loader::load_schematic_tree;
use support::upstream_fixture;

fn run_erc(fixture_relative_path: &str) -> Vec<Diagnostic> {
    let path = upstream_fixture(fixture_relative_path);
    let loaded = load_schematic_tree(&path).expect("load bundled upstream fixture");
    let project = SchematicProject::from_load_result(loaded);
    erc::run(&project)
}

/// Codes excluding the library-environment-dependent findings, mirroring the
/// upstream QA cases: they set `ERCE_LIB_SYMBOL_ISSUES` /
/// `ERCE_LIB_SYMBOL_MISMATCH` to `RPT_SEVERITY_IGNORE` (presence depends on
/// installed KiCad libraries) and their subset batteries never call
/// `TestFootprintFilters` (upstream also gates it on `aCvPcb`).
fn non_lib_symbol_codes(diagnostics: &[Diagnostic]) -> Vec<&str> {
    let mut codes: Vec<&str> = diagnostics
        .iter()
        .map(|diagnostic| diagnostic.code)
        .filter(|code| {
            !matches!(
                *code,
                "erc-lib-symbol-issues" | "erc-lib-symbol-mismatch" | "erc-footprint-link-issues"
            )
        })
        .collect();
    codes.sort_unstable();
    codes
}

fn count_code(diagnostics: &[Diagnostic], code: &str) -> usize {
    diagnostics
        .iter()
        .filter(|diagnostic| diagnostic.code == code)
        .count()
}

/// Copies the given fixture files next to each other in a temp dir, writes a
/// root `.kicad_pro` carrying the given `rule_severities` JSON object, and runs
/// the full ERC battery on the first (root) schematic.
fn run_erc_with_rule_severities(
    fixture_relative_paths: &[&str],
    rule_severities: &str,
) -> Vec<Diagnostic> {
    let dir = temp_dir_path("erc_upstream_fixture_parity");
    fs::create_dir_all(&dir).expect("create temp dir");
    let root = upstream_fixture(fixture_relative_paths[0]);
    for relative_path in fixture_relative_paths {
        let source = upstream_fixture(relative_path);
        let destination = dir.join(source.file_name().expect("fixture file name"));
        fs::copy(&source, &destination).expect("copy fixture into temp dir");
    }
    let stem = root.file_stem().expect("fixture stem").to_string_lossy();
    fs::write(
        dir.join(format!("{stem}.kicad_pro")),
        format!(r#"{{"erc": {{"rule_severities": {rule_severities}}}}}"#),
    )
    .expect("write project severities");
    let loaded = load_schematic_tree(&dir.join(root.file_name().expect("fixture file name")))
        .expect("load copied fixture tree");
    let project = SchematicProject::from_load_result(loaded);
    let diagnostics = erc::run(&project);
    let _ = fs::remove_dir_all(&dir);
    diagnostics
}

// upstream: qa/tests/eeschema/erc/test_erc_ground_pins.cpp::ERCGroundPinMismatch
//   ::ERCGroundPinCorrect ::ERCGroundPinMixed ::ERCGroundPinNoGroundNet
//   ::ERCGroundPinComprehensive (owning routine ERC_TESTER::TestGroundPins,
//   eeschema/erc/erc.cpp:1376; see TEST_PARITY.md)
#[test]
fn upstream_ground_pin_fixture_matrix_reports_expected_ground_pin_counts() {
    const EXPECTED: [(&str, usize); 4] = [
        ("ground_pin_test_error.kicad_sch", 1),
        ("ground_pin_test_ok.kicad_sch", 0),
        ("ground_pin_test_mixed.kicad_sch", 1),
        ("ground_pin_test_no_ground_net.kicad_sch", 0),
    ];

    for (fixture, expected) in EXPECTED {
        let diagnostics = run_erc(fixture);
        assert_eq!(
            count_code(&diagnostics, "erc-ground-pin-not-ground"),
            expected,
            "fixture {fixture}: expected {expected} ground-pin findings"
        );
    }
}

// upstream: qa/tests/eeschema/erc/test_erc_ground_pins.cpp::ERCGroundPinToggle
//   (owning dispatch gate `m_settings.IsTestEnabled(ERCE_GROUND_PIN_NOT_GROUND)`,
//   eeschema/erc/erc.cpp:2121-2122; severity ownership in
//   `configured_rule_severity`/`apply_configured_rule_severity`, src/erc.rs;
//   see TEST_PARITY.md)
#[test]
fn upstream_ground_pin_rule_toggle_gates_reported_severity() {
    const IGNORED: &str =
        r#"{"ground_pin_not_ground": "ignore"}"#;
    const AS_ERROR: &str = r#"{"ground_pin_not_ground": "error"}"#;

    let ignored = run_erc_with_rule_severities(
        &["ground_pin_test_error.kicad_sch"],
        IGNORED,
    );
    assert_eq!(
        count_code(&ignored, "erc-ground-pin-not-ground"),
        0,
        "rule ignored: no ground-pin findings may be reported"
    );

    let errored = run_erc_with_rule_severities(
        &["ground_pin_test_error.kicad_sch"],
        AS_ERROR,
    );
    assert_eq!(
        count_code(&errored, "erc-ground-pin-not-ground"),
        1,
        "rule re-enabled as error: the GND pin on VCC is reported once"
    );
    assert!(
        errored
            .iter()
            .any(|diagnostic| diagnostic.code == "erc-ground-pin-not-ground"
                && diagnostic.severity == Severity::Error)
    );
}

// upstream: qa/tests/eeschema/erc/test_erc_no_connect.cpp::ERCNoConnect
//   (owning routines ERC_TESTER::TestNoConnectPins, eeschema/erc/erc.cpp:892,
//   and CONNECTION_GRAPH::ercCheckNoConnects,
//   eeschema/connection_graph.cpp:3741; upstream asserts this exact
//   {fixture, total} table with default severities; see TEST_PARITY.md)
#[test]
fn upstream_no_connect_fixture_totals_match_upstream_table() {
    const EXPECTED: [(&str, &[&str]); 7] = [
        ("NoConnectOnPin.kicad_sch", &[]),
        ("NoConnectOnLine.kicad_sch", &[]),
        ("NoConnectOnLineWithLabel.kicad_sch", &["erc-label-dangling"]),
        (
            "NoConnectOnLineWithGlobalLabel.kicad_sch",
            &["erc-label-dangling"],
        ),
        (
            "NoConnectOnLineWithHierarchicalLabel.kicad_sch",
            &[
                "erc-label-dangling",
                "erc-pin-not-connected",
                "erc-pin-not-connected",
            ],
        ),
        (
            "NoConnectPinsConnectedByLine.kicad_sch",
            &["erc-no-connect-connected"],
        ),
        (
            "NoConnectPinsConnectedByLabel.kicad_sch",
            &["erc-no-connect-connected"],
        ),
    ];

    for (fixture, expected) in EXPECTED {
        let diagnostics = run_erc(fixture);
        assert_eq!(
            non_lib_symbol_codes(&diagnostics),
            expected,
            "fixture {fixture}: code multiset differs from the upstream table"
        );
    }
}

// upstream: qa/tests/eeschema/erc/test_erc_global_labels.cpp::ERCSingleGlobalLabels
//   (owning routine CONNECTION_GRAPH::ercCheckSingleGlobalLabel,
//   eeschema/connection_graph.cpp:4318; upstream configures
//   ERCE_SINGLE_GLOBAL_LABEL=ERROR, ignores LABEL_SINGLE_PIN and
//   UNCONNECTED_WIRE_ENDPOINT, and expects issue13212 -> 3, erc_label_test -> 7;
//   see TEST_PARITY.md)
#[test]
fn upstream_single_global_label_fixtures_match_upstream_counts() {
    const SEVERITIES: &str = r#"{
        "lib_symbol_issues": "ignore",
        "lib_symbol_mismatch": "ignore",
        "isolated_pin_label": "ignore",
        "single_global_label": "error",
        "unconnected_wire_endpoint": "ignore"
    }"#;

    let issue13212 = run_erc_with_rule_severities(
        &[
            "issue13212.kicad_sch",
            "issue13212_subsheet_1.kicad_sch",
            "issue13212_subsheet_2.kicad_sch",
        ],
        SEVERITIES,
    );
    assert_eq!(
        non_lib_symbol_codes(&issue13212),
        vec![
            "erc-single-global-label",
            "erc-single-global-label",
            "erc-single-global-label"
        ],
        "issue13212: upstream expects exactly 3 findings, all single-global-label"
    );

    let label_test = run_erc_with_rule_severities(&["erc_label_test.kicad_sch"], SEVERITIES);
    assert_eq!(
        non_lib_symbol_codes(&label_test).len(),
        7,
        "erc_label_test: upstream expects exactly 7 findings"
    );
    assert_eq!(count_code(&label_test, "erc-single-global-label"), 4);
    assert_eq!(count_code(&label_test, "erc-label-dangling"), 3);
}

// upstream: qa/tests/eeschema/erc/test_erc_global_labels.cpp::ERCGlobalLabels
//   (whole-fixture battery over CONNECTION_GRAPH::RunERC plus the
//   TestMultUnitPinConflicts/TestMultiunitFootprints/TestNoConnectPins/
//   TestPinToPin/TestSimilarLabels subset; upstream ignores lib-symbol codes
//   and UNCONNECTED_WIRE_ENDPOINT and expects issue9367 -> 13. The upstream
//   battery subset does not call TestSameLocalGlobalLabel, so its one
//   same-local-global finding is ignored here the same way; ki2's full
//   JobSchErc battery keeps it. See TEST_PARITY.md.)
#[test]
fn upstream_global_labels_issue9367_matches_upstream_count() {
    const SEVERITIES: &str = r#"{
        "lib_symbol_issues": "ignore",
        "lib_symbol_mismatch": "ignore",
        "unconnected_wire_endpoint": "ignore",
        "same_local_global_label": "ignore"
    }"#;

    let diagnostics = run_erc_with_rule_severities(&["issue9367.kicad_sch"], SEVERITIES);
    assert_eq!(
        non_lib_symbol_codes(&diagnostics).len(),
        13,
        "issue9367: upstream expects exactly 13 findings"
    );
    assert_eq!(count_code(&diagnostics, "erc-label-dangling"), 8);
    assert_eq!(count_code(&diagnostics, "erc-isolated-pin-label"), 2);
    assert_eq!(count_code(&diagnostics, "erc-pin-not-connected"), 1);
    assert_eq!(count_code(&diagnostics, "erc-multiple-net-names"), 2);
}

// upstream: qa/tests/eeschema/erc/test_erc_label_names.cpp::ERCLabelCapitalization
//   (owning routine ERC_TESTER::TestSimilarLabels, eeschema/erc/erc.cpp:1531;
//   upstream sets all three similar-label severities to ERROR and expects
//   issue16897 -> 3. Native kicad-cli 10.0.0 on this fixture reports ki2's
//   full multiset including the 4 power_pin_not_driven findings, so the
//   upstream QA total of 3 covers only the similar-label rules under test;
//   asserted here. See TEST_PARITY.md.)
#[test]
fn upstream_label_capitalization_issue16897_reports_three_similar_markers() {
    const SEVERITIES: &str = r#"{
        "lib_symbol_issues": "ignore",
        "lib_symbol_mismatch": "ignore",
        "similar_labels": "error",
        "similar_power": "error",
        "similar_label_and_power": "error"
    }"#;

    let diagnostics = run_erc_with_rule_severities(&["issue16897.kicad_sch"], SEVERITIES);
    let similar: Vec<&str> = diagnostics
        .iter()
        .map(|diagnostic| diagnostic.code)
        .filter(|code| {
            matches!(
                *code,
                "erc-similar-labels" | "erc-similar-power" | "erc-similar-label-and-power"
            )
        })
        .collect();
    let mut similar = similar;
    similar.sort_unstable();
    assert_eq!(
        similar,
        vec![
            "erc-similar-label-and-power",
            "erc-similar-labels",
            "erc-similar-power"
        ],
        "issue16897: one marker per similar-label rule"
    );
    for code in similar {
        assert!(
            diagnostics
                .iter()
                .any(|diagnostic| diagnostic.code == code
                    && diagnostic.severity == Severity::Error),
            "rule {code} was configured as error"
        );
    }
}

// upstream: qa/tests/eeschema/erc/test_erc_label_not_connected.cpp::ERCLabelNotConnected
//   (owning routine CONNECTION_GRAPH::ercCheckLabels,
//   eeschema/connection_graph.cpp:4116; upstream ignores lib-symbol codes and
//   expects erc_pin_not_connected_basic -> 2, issue7203 -> 4, issue11926 -> 2,
//   issue10430 -> 8, erc_directive_label_not_connected -> 1,
//   issue23346/issue23346 -> 1. issue11926 is additionally covered by
//   tests/erc.rs::erc_reports_dangling_symbol_pins_in_issue11926_fixture. The
//   directive-label fixture also fires 2 undefined-netclass findings from the
//   full battery's TestMissingNetclasses, which the upstream subset battery
//   does not call; ignored here the same way. See TEST_PARITY.md.)
#[test]
fn upstream_label_not_connected_fixture_totals_match_upstream_table() {
    const EXPECTED: [(&str, &[&str]); 5] = [
        (
            "erc_pin_not_connected_basic.kicad_sch",
            &["erc-pin-not-connected", "erc-pin-not-connected"],
        ),
        (
            "issue7203.kicad_sch",
            &[
                "erc-isolated-pin-label",
                "erc-isolated-pin-label",
                "erc-isolated-pin-label",
                "erc-pin-not-connected",
            ],
        ),
        (
            "issue10430.kicad_sch",
            &[
                "erc-isolated-pin-label",
                "erc-pin-not-connected",
                "erc-pin-not-connected",
                "erc-pin-not-connected",
                "erc-pin-not-connected",
                "erc-pin-not-driven",
                "erc-power-pin-not-driven",
                "erc-power-pin-not-driven",
            ],
        ),
        ("erc_directive_label_not_connected.kicad_sch", &["erc-label-dangling"]),
        ("issue23346/issue23346.kicad_sch", &["erc-label-dangling"]),
    ];

    for (fixture, expected) in EXPECTED {
        let diagnostics = run_erc(fixture);
        let mut codes = non_lib_symbol_codes(&diagnostics);
        // The upstream subset battery omits TestMissingNetclasses.
        codes.retain(|code| *code != "erc-undefined-netclass");
        assert_eq!(
            codes, expected,
            "fixture {fixture}: code multiset differs from the upstream table"
        );
    }
}

// upstream: qa/tests/eeschema/erc/test_erc_unconnected_wire_endpoints.cpp
//   ::ERCUnconnectedWireEndpoints (owning routine
//   CONNECTION_GRAPH::ercCheckDanglingWireEndpoints,
//   eeschema/connection_graph.cpp:4009; upstream sets
//   ERCE_UNCONNECTED_WIRE_ENDPOINT=ERROR, ignores ERCE_WIRE_DANGLING, and
//   expects erc_wire_endpoints -> 4. See TEST_PARITY.md.)
#[test]
fn upstream_unconnected_wire_endpoints_fixture_reports_four() {
    let diagnostics = run_erc("erc_wire_endpoints.kicad_sch");
    assert_eq!(
        count_code(&diagnostics, "erc-unconnected-wire-endpoint"),
        4,
        "erc_wire_endpoints: upstream expects exactly 4 unconnected wire endpoints"
    );
    // ki2 additionally reports 1 dangling wire on this fixture, which the
    // upstream case ignores; it stays visible here to pin the full battery.
    assert_eq!(count_code(&diagnostics, "erc-wire-dangling"), 1);
}

// upstream: qa/tests/eeschema/erc/test_erc_multiple_pin_to_pin.cpp::ERCMultiplePinToPin
//   (owning routines ERC_TESTER::TestPinToPin, eeschema/erc/erc.cpp:983, and
//   ERC_TESTER::TestMultUnitPinConflicts, eeschema/erc/erc.cpp:1243; upstream
//   ignores lib-symbol severities and expects erc_multiple_pin_to_pin -> 2.
//   See TEST_PARITY.md.)
#[test]
fn upstream_multiple_pin_to_pin_fixture_reports_two_conflicts() {
    let diagnostics = run_erc("erc_multiple_pin_to_pin.kicad_sch");
    assert_eq!(
        count_code(&diagnostics, "erc-pin-to-pin"),
        2,
        "erc_multiple_pin_to_pin: upstream expects exactly 2 pin-to-pin findings"
    );
    for diagnostic in diagnostics
        .iter()
        .filter(|diagnostic| diagnostic.code == "erc-pin-to-pin")
    {
        assert_eq!(
            diagnostic.message,
            "Pins of type Unspecified and Power input are connected"
        );
    }
}

// upstream: qa/tests/eeschema/erc/test_erc_hierarchical_schematics.cpp
//   ::ERCHierarchicalSchematics (whole-fixture battery; upstream ignores
//   lib-symbol codes and expects issue10926_1 -> 3, issue12814 -> 0,
//   ERC_dynamic_power_symbol_test -> 2. The lib-symbol-only residue on
//   issue10926_1 (2x) and issue12814 (3x) depends on the installed KiCad
//   libraries and is excluded exactly like upstream. See TEST_PARITY.md.)
#[test]
fn upstream_hierarchical_fixture_totals_match_upstream_table() {
    let issue10926 = run_erc("issue10926_1.kicad_sch");
    assert_eq!(
        non_lib_symbol_codes(&issue10926),
        vec![
            "erc-pin-to-pin",
            "erc-pin-to-pin",
            "erc-pin-to-pin"
        ],
        "issue10926_1: upstream expects exactly 3 findings"
    );

    let issue12814 = run_erc("issue12814.kicad_sch");
    assert_eq!(
        non_lib_symbol_codes(&issue12814),
        Vec::<&str>::new(),
        "issue12814: upstream expects a clean report"
    );

    let dynamic_power = run_erc("ERC_dynamic_power_symbol_test.kicad_sch");
    assert_eq!(
        non_lib_symbol_codes(&dynamic_power),
        vec!["erc-hier-label-mismatch", "erc-multiple-net-names"],
        "ERC_dynamic_power_symbol_test: upstream expects exactly 2 findings"
    );
}

// upstream: qa/tests/eeschema/erc/test_erc_bus_member_label_local_pins.cpp
//   ::ERCBusMemberLabelLocalPins (owning routine CONNECTION_GRAPH::ercCheckLabels
//   issue19646 branch, eeschema/connection_graph.cpp:4300-4308, with
//   hasLocalHierarchy bus-parent inheritance from :4260-4280; upstream expects
//   exactly 5 ERCE_LABEL_NOT_CONNECTED for the bus-member labels. The fixture's
//   110 footprint-link findings come from the full battery's
//   TestFootprintFilters, absent from the upstream subset battery. See
//   TEST_PARITY.md.)
#[test]
fn upstream_bus_member_label_local_pins_issue19646_reports_five() {
    let diagnostics = run_erc("issue19646/issue19646.kicad_sch");
    assert_eq!(
        count_code(&diagnostics, "erc-label-dangling"),
        5,
        "issue19646: upstream expects exactly 5 label-not-connected findings"
    );
}
