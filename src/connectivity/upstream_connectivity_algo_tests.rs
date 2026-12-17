// Upstream: qa/tests/eeschema/test_connectivity_algo.cpp
// (BOOST_FIXTURE_TEST_CASE CheckNetCounts / Issue17771), bundled under
// tests/upstream/kicad/; see TEST_PARITY.md.
use std::collections::BTreeMap;

fn load_graph(fixture: &str) -> std::rc::Rc<crate::connectivity::ReducedProjectNetGraph> {
    let path = std::path::Path::new(fixture);
    let loaded = crate::loader::load_schematic_tree(path).expect("load fixture");
    let project = crate::core::SchematicProject::from_load_result(loaded);
    project.reduced_project_net_graph(false)
}

#[test]
fn upstream_connectivity_algo_check_net_counts_issue18092() {
    let graph = load_graph("tests/upstream/kicad/qa/data/eeschema/issue18092/issue18092.kicad_sch");
    // Upstream asserts GetNetMap().size() == 1 for this fixture.
    let named_codes: std::collections::BTreeSet<(usize, String)> = graph
        .subgraphs
        .iter()
        .filter(|sg| !sg.name.is_empty())
        .map(|sg| (sg.code, sg.name.clone()))
        .collect();
    assert_eq!(
        named_codes.len(),
        1,
        "expected a single net identity, got {named_codes:?}"
    );
}

// Upstream: qa/tests/eeschema/test_crossing_label.cpp
// (LabelDrivesCrossingWires): a label at a wire crossing with no
// junction drives both wires as one subgraph.
#[test]
fn upstream_crossing_label_drives_crossing_wires() {
    use std::env;
    use std::time::{SystemTime, UNIX_EPOCH};
    let path = env::temp_dir().join(format!(
        "ki2_crossing_label_{}.kicad_sch",
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("clock")
            .as_nanos()
    ));
    std::fs::write(
        &path,
        r#"(kicad_sch
  (version 20260306)
  (generator "ki2")
  (paper "A4")
  (wire (pts (xy -10 0) (xy 10 0)))
  (wire (pts (xy 0 -10) (xy 0 10)))
  (label "N" (at 0 0 0) (effects (font (size 1 1)))))"#,
    )
    .expect("write schematic");
    let loaded = crate::loader::load_schematic_tree(&path).expect("load tree");
    let project = crate::core::SchematicProject::from_load_result(loaded);
    let graph = project.reduced_project_net_graph(false);
    let _ = std::fs::remove_file(&path);

    let h_start = super::point_key([-10.0, 0.0]);
    let v_start = super::point_key([0.0, -10.0]);
    let owners: Vec<&crate::connectivity::ReducedProjectSubgraphEntry> = graph
        .subgraphs
        .iter()
        .filter(|sg| sg.points.contains(&h_start) || sg.points.contains(&v_start))
        .collect();
    assert_eq!(
        owners.len(),
        1,
        "crossing wires should share one subgraph: {owners:?}"
    );
    let sg = owners[0];
    assert!(
        sg.drivers.iter().any(
            |d| d.kind == crate::connectivity::ReducedProjectDriverKind::Label
                && d.connection.local_name == "N"
        ),
        "label N should drive the crossing subgraph: {:?}",
        sg.drivers
    );
    assert_eq!(sg.name, "/N");
}

// Upstream: qa/tests/eeschema/test_issue23143_junction_midpoint.cpp
// (JunctionAtWireMidpointConnectsNet): a junction at the midpoint of
// an unsplit wire connects a wire terminating there to the same net.
#[test]
fn upstream_junction_at_wire_midpoint_connects_net() {
    use std::env;
    use std::time::{SystemTime, UNIX_EPOCH};
    let path = env::temp_dir().join(format!(
        "ki2_junction_midpoint_{}.kicad_sch",
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("clock")
            .as_nanos()
    ));
    std::fs::write(
        &path,
        r#"(kicad_sch
  (version 20260306)
  (generator "ki2")
  (uuid "23143000-0000-0000-0000-000000000001")
  (paper "A4")
  (wire (pts (xy -10 0) (xy 10 0)))
  (junction (at 0 0) (diameter 0) (color 0 0 0 0))
  (wire (pts (xy 0 0) (xy 0 -10))))"#,
    )
    .expect("write schematic");
    let loaded = crate::loader::load_schematic_tree(&path).expect("load tree");
    let project = crate::core::SchematicProject::from_load_result(loaded);
    let graph = project.reduced_project_net_graph(false);
    let _ = std::fs::remove_file(&path);

    let h_start = super::point_key([-10.0, 0.0]);
    let v_end = super::point_key([0.0, -10.0]);
    let junction_point = super::point_key([0.0, 0.0]);
    let owners: Vec<&crate::connectivity::ReducedProjectSubgraphEntry> = graph
        .subgraphs
        .iter()
        .filter(|sg| {
            sg.points.contains(&h_start)
                || sg.points.contains(&v_end)
                || sg.points.contains(&junction_point)
        })
        .collect();
    assert_eq!(
        owners.len(),
        1,
        "junction at wire midpoint should connect all wires into one subgraph: {owners:?}"
    );
}

// Upstream: qa/tests/eeschema/test_bus_net_name_determinism.cpp
// (ShortedBusNetsHaveDeterministicName, issue 18606): shorted bus
// member nets A0..A3 deterministically take the alphabetically
// first name /A0 at the parent level, across repeated loads.
#[test]
fn upstream_bus_net_name_determinism_issue18606() {
    for _iteration in 0..3 {
        let graph =
            load_graph("tests/upstream/kicad/qa/data/eeschema/issue18606/issue18606.kicad_sch");
        let mut r201_names = Vec::<String>::new();
        for sg in &graph.subgraphs {
            for bp in &sg.base_pins {
                if bp.reference.as_deref() == Some("R201") {
                    r201_names.push(sg.name.clone());
                }
            }
        }
        assert!(
            r201_names.iter().any(|name| name == "/A0"),
            "R201 net name should be /A0, got {r201_names:?}"
        );
        // Upstream checks the first pin with a connection; the
        // shorted A0..A3 nets must not surface under A1/A2/A3 names.
        assert!(
            r201_names
                .iter()
                .all(|name| name == "/A0" || name.starts_with("unconnected-")),
            "shorted bus nets should surface as /A0, got {r201_names:?}"
        );
    }
}

// Upstream: qa/tests/eeschema/test_nc_pin_connectivity.cpp
// (StackedNCPins / NCPinStackedWithNormalPin): PT_NC pins do not
// propagate connectivity (SCH_PIN::ConnectionPropagatesTo), so
// stacked NC pins at one point stay in different subgraphs.
#[test]
fn upstream_stacked_nc_pins_not_connected() {
    use std::env;
    use std::time::{SystemTime, UNIX_EPOCH};
    let path = env::temp_dir().join(format!(
        "ki2_stacked_nc_{}.kicad_sch",
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("clock")
            .as_nanos()
    ));
    std::fs::write(
        &path,
        r#"(kicad_sch
  (version 20260306)
  (generator "ki2")
  (uuid "53058000-0000-0000-0000-000000000001")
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
(property "Value" "symnc" (at 10 10 0) (effects (font (size 1 1)))))
  (symbol (lib_id "TEST:symnc") (at 10 10 0) (unit 1)
(uuid "53058000-0000-0000-0000-0000000000bb")
(property "Reference" "U2" (at 10 10 0) (effects (font (size 1 1))))
(property "Value" "symnc" (at 10 10 0) (effects (font (size 1 1)))))
  (symbol (lib_id "TEST:symnorm") (at 10 10 0) (unit 1)
(uuid "53058000-0000-0000-0000-0000000000cc")
(property "Reference" "U3" (at 10 10 0) (effects (font (size 1 1))))
(property "Value" "symnorm" (at 10 10 0) (effects (font (size 1 1))))))"#,
    )
    .expect("write schematic");
    let loaded = crate::loader::load_schematic_tree(&path).expect("load tree");
    let project = crate::core::SchematicProject::from_load_result(loaded);
    let graph = project.reduced_project_net_graph(false);
    let _ = std::fs::remove_file(&path);

    let owner_of = |reference: &str| {
        graph
            .subgraphs
            .iter()
            .position(|sg| {
                sg.base_pins
                    .iter()
                    .any(|bp| bp.reference.as_deref() == Some(reference))
            })
            .unwrap_or_else(|| panic!("no subgraph for {reference}"))
    };
    let u1 = owner_of("U1");
    let u2 = owner_of("U2");
    let u3 = owner_of("U3");
    assert_ne!(u1, u2, "stacked NC pins should be in different subgraphs");
    assert_ne!(
        u3, u1,
        "normal pin stacked with NC pin should not connect to it"
    );
    assert_ne!(
        u3, u2,
        "normal pin stacked with NC pin should not connect to it"
    );
}

// Upstream: qa/tests/eeschema/test_nc_pin_connectivity.cpp
// ::StackedNCPinsOnSameSymbol (two PT_NC pins, numbers 1 and 2, at the
// same position on one symbol land in different subgraphs) and
// ::StackedNCPinsOnSameSymbolERC (no pin-to-pin / no-connect-connected
// findings).
#[test]
fn upstream_stacked_nc_pins_on_same_symbol_not_connected() {
    use std::env;
    use std::time::{SystemTime, UNIX_EPOCH};
    let path = env::temp_dir().join(format!(
        "ki2_stacked_nc_same_symbol_{}.kicad_sch",
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("clock")
            .as_nanos()
    ));
    std::fs::write(
        &path,
        r#"(kicad_sch
  (version 20260306)
  (generator "ki2")
  (uuid "53059000-0000-0000-0000-000000000001")
  (paper "A4")
  (lib_symbols
(symbol "TEST:symnc2"
  (pin_names (offset 0.127))
  (in_bom yes) (on_board yes)
  (property "Reference" "U" (id 0) (at 0 0 0) (effects (font (size 1 1))))
  (property "Value" "symnc2" (id 1) (at 0 0 0) (effects (font (size 1 1))))
  (symbol "symnc2_1_1"
    (pin no_connect line (at 0 0 180) (length 2.54)
      (name "NC1" (effects (font (size 1 1))))
      (number "1" (effects (font (size 1 1)))))
    (pin no_connect line (at 0 0 180) (length 2.54)
      (name "NC2" (effects (font (size 1 1))))
      (number "2" (effects (font (size 1 1))))))))
  (symbol (lib_id "TEST:symnc2") (at 10 10 0) (unit 1)
(uuid "53059000-0000-0000-0000-0000000000aa")
(property "Reference" "U1" (at 10 10 0) (effects (font (size 1 1))))
(property "Value" "symnc2" (at 10 10 0) (effects (font (size 1 1))))))"#,
    )
    .expect("write schematic");
    let loaded = crate::loader::load_schematic_tree(&path).expect("load tree");
    let project = crate::core::SchematicProject::from_load_result(loaded);
    let graph = project.reduced_project_net_graph(false);

    let owner_of = |number: &str| {
        graph
            .subgraphs
            .iter()
            .position(|sg| {
                sg.base_pins.iter().any(|bp| {
                    bp.reference.as_deref() == Some("U1") && bp.number.as_deref() == Some(number)
                })
            })
            .unwrap_or_else(|| panic!("no subgraph for U1 pin {number}"))
    };
    assert_ne!(
        owner_of("1"),
        owner_of("2"),
        "stacked NC pins on same symbol should be in different subgraphs"
    );

    let diagnostics = crate::erc::run(&project);
    let _ = std::fs::remove_file(&path);
    assert!(
        diagnostics
            .iter()
            .all(|d| { d.code != "erc-no-connect-connected" && d.code != "erc-pin-to-pin" }),
        "stacked NC pins on same symbol must not raise pin-to-pin/no-connect findings: {:?}",
        diagnostics
            .iter()
            .filter(|d| d.code.contains("no-connect") || d.code.contains("pin-to-pin"))
            .collect::<Vec<_>>()
    );
}

// Upstream: CONNECTION_GRAPH::ercCheckNoConnects suppression via
// SCH_SYMBOL::GetPin(position) (connection_graph.cpp) — a no-connect
// flag on a multi-pin named net is suppressed only when some
// symbol's FIRST pin at the flag position (m_pins order =
// StrNumCmp number order for same-position pins after UpdatePins)
// is PT_NC. Native-verified with kicad-cli 10.0.0 synthetic probes
// (passive-first fires ERCE_NOCONNECT_CONNECTED, NC-first does not;
// erc-nc-pin-connected fires in both directions).
#[test]
fn upstream_no_connect_flag_suppressed_only_by_first_pin_at_position() {
    use std::env;
    use std::time::{SystemTime, UNIX_EPOCH};
    let run_case = |passive_first: bool| -> Vec<String> {
        let stamp = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("clock")
            .as_nanos();
        let path = env::temp_dir().join(format!(
            "ki2_nc_flag_first_pin_{passive_first}_{stamp}.kicad_sch"
        ));
        let (second_type, third_type) = if passive_first {
            ("passive", "no_connect")
        } else {
            ("no_connect", "passive")
        };
        let pin = |typ: &str, num: &str, x: f64, angle: i32| {
            format!(
                "(pin {typ} line (at {x} 0 {angle}) (length 2.54) (name \"{num}\" (effects (font (size 1 1)))) (number \"{num}\" (effects (font (size 1 1)))))"
            )
        };
        let sch = format!(
            r#"(kicad_sch (version 20260306) (generator "eeschema") (uuid "74000000-0000-0000-0000-000000000001") (paper "A4")
  (lib_symbols
(symbol "TEST:ux"
  (property "Reference" "U" (id 0) (at 0 0 0) (effects (font (size 1 1))))
  (property "Value" "ux" (id 1) (at 0 0 0) (effects (font (size 1 1))))
  (symbol "ux_1_1"
    {}
    {}
    {}))
(symbol "TEST:uy"
  (property "Reference" "U" (id 0) (at 0 0 0) (effects (font (size 1 1))))
  (property "Value" "uy" (id 1) (at 0 0 0) (effects (font (size 1 1))))
  (symbol "uy_1_1"
    {})))
  (symbol (lib_id "TEST:ux") (at 20 20 0) (unit 1) (uuid "74000000-0000-0000-0000-0000000000a1")
(property "Reference" "U1" (id 0) (at 20 20 0) (effects (font (size 1 1))))
(property "Value" "ux" (id 1) (at 20 20 0) (effects (font (size 1 1))))
(instances (project "probe" (path "/74000000-0000-0000-0000-0000000000a1" (reference "U1") (unit 1)))))
  (symbol (lib_id "TEST:uy") (at 40 20 0) (unit 1) (uuid "74000000-0000-0000-0000-0000000000a2")
(property "Reference" "U2" (id 0) (at 40 20 0) (effects (font (size 1 1))))
(property "Value" "uy" (id 1) (at 40 20 0) (effects (font (size 1 1))))
(instances (project "probe" (path "/74000000-0000-0000-0000-0000000000a2" (reference "U2") (unit 1)))))
  (symbol (lib_id "TEST:uy") (at 20 40 0) (unit 1) (uuid "74000000-0000-0000-0000-0000000000a3")
(property "Reference" "U3" (id 0) (at 20 40 0) (effects (font (size 1 1))))
(property "Value" "uy" (id 1) (at 20 40 0) (effects (font (size 1 1))))
(instances (project "probe" (path "/74000000-0000-0000-0000-0000000000a3" (reference "U3") (unit 1)))))
  (wire (pts (xy 25.08 20) (xy 34.92 20)) (stroke (width 0) (type default)) (uuid "74000000-0000-0000-0000-0000000000b1"))
  (wire (pts (xy 14.92 40) (xy 24 40)) (stroke (width 0) (type default)) (uuid "74000000-0000-0000-0000-0000000000b2"))
  (label "NET1" (at 30 20 0) (effects (font (size 1 1)) (justify left bottom)) (uuid "74000000-0000-0000-0000-0000000000c1"))
  (label "NET1" (at 20 40 0) (effects (font (size 1 1)) (justify left bottom)) (uuid "74000000-0000-0000-0000-0000000000c2"))
  (no_connect (at 25.08 20) (uuid "74000000-0000-0000-0000-0000000000d1"))
)"#,
            pin("passive", "1", -5.08, 180),
            pin(second_type, "2", 5.08, 0),
            pin(third_type, "3", 5.08, 0),
            pin("passive", "1", -5.08, 180),
        );
        std::fs::write(&path, sch).expect("write schematic");
        let loaded = crate::loader::load_schematic_tree(&path).expect("load tree");
        let project = crate::core::SchematicProject::from_load_result(loaded);
        let diagnostics = crate::erc::run(&project);
        let _ = std::fs::remove_file(&path);
        diagnostics
            .iter()
            .filter(|d| d.code == "erc-no-connect-connected")
            .map(|d| d.code.to_string())
            .collect()
    };
    assert_eq!(
        run_case(true).len(),
        1,
        "passive pin first at the flag position must not suppress"
    );
    assert_eq!(
        run_case(false).len(),
        0,
        "PT_NC pin first at the flag position must suppress (GetPin(pos))"
    );
}

// Upstream: SCH_PIN::IsStacked() type compatibility is
// PT_PASSIVE or PT_NIC ("free") as wildcard — NOT PT_NC. A
// jumper-linked input pin and PT_NC pin sharing name+position
// are therefore NOT stacked, so ercCheckNoConnects counts two
// unique pins and fires ERCE_NOCONNECT_CONNECTED for a flag at
// that position. Native-verified with kicad-cli 10.0.0.
#[test]
fn upstream_jumper_input_and_nc_same_name_pos_are_not_stacked() {
    use std::env;
    use std::time::{SystemTime, UNIX_EPOCH};
    let path = env::temp_dir().join(format!(
        "ki2_nc_jumper_stack_{}.kicad_sch",
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("clock")
            .as_nanos()
    ));
    std::fs::write(
        &path,
        r#"(kicad_sch (version 20260306) (generator "eeschema") (uuid "74000000-0000-0000-0000-000000000001") (paper "A4")
  (lib_symbols
(symbol "TEST:jx"
  (property "Reference" "U" (id 0) (at 0 0 0) (effects (font (size 1 1))))
  (property "Value" "jx" (id 1) (at 0 0 0) (effects (font (size 1 1))))
  (jumper_pin_groups ("1" "2"))
  (symbol "jx_1_1"
    (pin input line (at 5.08 0 0) (length 2.54) (name "IO" (effects (font (size 1 1)))) (number "1" (effects (font (size 1 1)))))
    (pin no_connect line (at 5.08 0 0) (length 2.54) (name "IO" (effects (font (size 1 1)))) (number "2" (effects (font (size 1 1))))))))
  (symbol (lib_id "TEST:jx") (at 20 20 0) (unit 1) (uuid "74000000-0000-0000-0000-0000000000a1")
(property "Reference" "U1" (id 0) (at 20 20 0) (effects (font (size 1 1))))
(property "Value" "jx" (id 1) (at 20 20 0) (effects (font (size 1 1))))
(instances (project "probe" (path "/74000000-0000-0000-0000-0000000000a1" (reference "U1") (unit 1)))))
  (wire (pts (xy 25.08 20) (xy 34.92 20)) (stroke (width 0) (type default)) (uuid "74000000-0000-0000-0000-0000000000b1"))
  (label "NET1" (at 30 20 0) (effects (font (size 1 1)) (justify left bottom)) (uuid "74000000-0000-0000-0000-0000000000c1"))
  (no_connect (at 25.08 20) (uuid "74000000-0000-0000-0000-0000000000d1"))
)"#,
    )
    .expect("write schematic");
    let loaded = crate::loader::load_schematic_tree(&path).expect("load tree");
    let project = crate::core::SchematicProject::from_load_result(loaded);
    let diagnostics = crate::erc::run(&project);
    let _ = std::fs::remove_file(&path);
    assert!(
        diagnostics
            .iter()
            .any(|d| d.code == "erc-no-connect-connected"),
        "input+PT_NC same name/pos must count as two unique pins: {:?}",
        diagnostics
            .iter()
            .filter(|d| d.code.contains("no-connect"))
            .collect::<Vec<_>>()
    );
}

// Upstream: CONNECTION_GRAPH::ercCheckNoConnects pin-not-connected
// branch skips PT_NC and PT_NIC ("free") pins. ki2 gated on a dead
// "not_connected" string instead of canonical "free", so lone free
// pins incorrectly fired erc-pin-not-connected. Native-verified
// with kicad-cli 10.0.0 (free/NC silent, passive fires).
#[test]
fn upstream_free_pin_skips_pin_not_connected() {
    use std::env;
    use std::time::{SystemTime, UNIX_EPOCH};
    let run_case = |pin_type: &str| -> usize {
        let stamp = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("clock")
            .as_nanos();
        let path = env::temp_dir().join(format!("ki2_free_pin_{pin_type}_{stamp}.kicad_sch"));
        let sch = format!(
            r#"(kicad_sch (version 20260306) (generator "eeschema") (uuid "74000000-0000-0000-0000-000000000001") (paper "A4")
  (lib_symbols
(symbol "TEST:one"
  (property "Reference" "U" (id 0) (at 0 0 0) (effects (font (size 1 1))))
  (property "Value" "one" (id 1) (at 0 0 0) (effects (font (size 1 1))))
  (symbol "one_1_1"
    (pin {pin_type} line (at 5.08 0 0) (length 2.54) (name "1" (effects (font (size 1 1)))) (number "1" (effects (font (size 1 1))))))))
  (symbol (lib_id "TEST:one") (at 20 20 0) (unit 1) (uuid "74000000-0000-0000-0000-0000000000a1")
(property "Reference" "U1" (id 0) (at 20 20 0) (effects (font (size 1 1))))
(property "Value" "one" (id 1) (at 20 20 0) (effects (font (size 1 1))))
(instances (project "probe" (path "/74000000-0000-0000-0000-0000000000a1" (reference "U1") (unit 1)))))
)"#
        );
        std::fs::write(&path, sch).expect("write schematic");
        let loaded = crate::loader::load_schematic_tree(&path).expect("load tree");
        let project = crate::core::SchematicProject::from_load_result(loaded);
        let diagnostics = crate::erc::run(&project);
        let _ = std::fs::remove_file(&path);
        diagnostics
            .iter()
            .filter(|d| d.code == "erc-pin-not-connected")
            .count()
    };
    assert_eq!(run_case("free"), 0, "PT_NIC (free) pin must be skipped");
    assert_eq!(run_case("no_connect"), 0, "PT_NC pin must be skipped");
    assert_eq!(run_case("passive"), 1, "passive pin must fire");
}

// Upstream: ERC_TESTER::TestDuplicatePinNets() message ends with
// pinNetPairs[1]'s net (not the first differing pin's), unnamed
// nets render as "<no net>", and the marker sits at the first
// pin's position. Native-verified with kicad-cli 10.0.0 (three
// same-number pins: NET_A, unnamed, NET_B ->
// "different nets: /NET_A and <no net>").
#[test]
fn upstream_duplicate_pin_nets_message_uses_second_pin_net() {
    use std::env;
    use std::time::{SystemTime, UNIX_EPOCH};
    let path = env::temp_dir().join(format!(
        "ki2_dup_pin_nets_{}.kicad_sch",
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("clock")
            .as_nanos()
    ));
    std::fs::write(
        &path,
        r#"(kicad_sch (version 20260306) (generator "eeschema") (uuid "74000000-0000-0000-0000-000000000001") (paper "A4")
  (lib_symbols
(symbol "TEST:dup3"
  (property "Reference" "U" (id 0) (at 0 0 0) (effects (font (size 1 1))))
  (property "Value" "dup3" (id 1) (at 0 0 0) (effects (font (size 1 1))))
  (symbol "dup3_1_1"
    (pin passive line (at -5.08 0 180) (length 2.54) (name "A" (effects (font (size 1 1)))) (number "1" (effects (font (size 1 1)))))
    (pin passive line (at 0 -5.08 90) (length 2.54) (name "B" (effects (font (size 1 1)))) (number "1" (effects (font (size 1 1)))))
    (pin passive line (at 5.08 0 0) (length 2.54) (name "C" (effects (font (size 1 1)))) (number "1" (effects (font (size 1 1))))))))
  (symbol (lib_id "TEST:dup3") (at 20 20 0) (unit 1) (uuid "74000000-0000-0000-0000-0000000000a1")
(property "Reference" "U1" (id 0) (at 20 20 0) (effects (font (size 1 1))))
(property "Value" "dup3" (id 1) (at 20 20 0) (effects (font (size 1 1))))
(instances (project "probe" (path "/74000000-0000-0000-0000-0000000000a1" (reference "U1") (unit 1)))))
  (wire (pts (xy 14.92 20) (xy 12 20)) (stroke (width 0) (type default)) (uuid "74000000-0000-0000-0000-0000000000b1"))
  (wire (pts (xy 20 14.92) (xy 20 12)) (stroke (width 0) (type default)) (uuid "74000000-0000-0000-0000-0000000000b2"))
  (wire (pts (xy 25.08 20) (xy 28 20)) (stroke (width 0) (type default)) (uuid "74000000-0000-0000-0000-0000000000b3"))
  (label "NET_A" (at 13 20 0) (effects (font (size 1 1)) (justify left bottom)) (uuid "74000000-0000-0000-0000-0000000000c1"))
  (label "NET_A" (at 20 13 0) (effects (font (size 1 1)) (justify left bottom)) (uuid "74000000-0000-0000-0000-0000000000c2"))
  (label "NET_B" (at 27 20 0) (effects (font (size 1 1)) (justify left bottom)) (uuid "74000000-0000-0000-0000-0000000000c3"))
)"#,
    )
    .expect("write schematic");
    let loaded = crate::loader::load_schematic_tree(&path).expect("load tree");
    let project = crate::core::SchematicProject::from_load_result(loaded);
    let diagnostics = crate::erc::run(&project);
    let _ = std::fs::remove_file(&path);
    let messages: Vec<&str> = diagnostics
        .iter()
        .filter(|d| d.code == "erc-duplicate-pin-nets")
        .map(|d| d.message.as_str())
        .collect();
    assert_eq!(
        messages,
        vec!["Pin 1 on symbol 'U1' is connected to different nets: /NET_A and <no net>"]
    );
}

// Upstream: ERC_TESTER::TestGroundPins() — a GND-named power pin
// on an unnamed (unconnected) net still mismatches when another
// power pin of the symbol sits on a real ground net; the marker
// sits at the mismatched pin. Native-verified with kicad-cli
// 10.0.0 (both wired-to-other-net and unconnected variants).
#[test]
fn upstream_ground_pin_mismatch_includes_unconnected_gnd_pin() {
    use std::env;
    use std::time::{SystemTime, UNIX_EPOCH};
    let path = env::temp_dir().join(format!(
        "ki2_gnd_pin_{}.kicad_sch",
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("clock")
            .as_nanos()
    ));
    std::fs::write(
        &path,
        r#"(kicad_sch (version 20260306) (generator "eeschema") (uuid "74000000-0000-0000-0000-000000000001") (paper "A4")
  (lib_symbols
(symbol "TEST:gndsym"
  (property "Reference" "U" (id 0) (at 0 0 0) (effects (font (size 1 1))))
  (property "Value" "gndsym" (id 1) (at 0 0 0) (effects (font (size 1 1))))
  (symbol "gndsym_1_1"
    (pin power_in line (at -5.08 0 180) (length 2.54) (name "GND" (effects (font (size 1 1)))) (number "1" (effects (font (size 1 1)))))
    (pin power_in line (at 5.08 0 0) (length 2.54) (name "AGND" (effects (font (size 1 1)))) (number "2" (effects (font (size 1 1))))))))
  (symbol (lib_id "TEST:gndsym") (at 20 20 0) (unit 1) (uuid "74000000-0000-0000-0000-0000000000a1")
(property "Reference" "U1" (id 0) (at 20 20 0) (effects (font (size 1 1))))
(property "Value" "gndsym" (id 1) (at 20 20 0) (effects (font (size 1 1))))
(instances (project "probe" (path "/74000000-0000-0000-0000-0000000000a1" (reference "U1") (unit 1)))))
  (wire (pts (xy 14.92 20) (xy 12 20)) (stroke (width 0) (type default)) (uuid "74000000-0000-0000-0000-0000000000b1"))
  (label "GND" (at 13 20 0) (effects (font (size 1 1)) (justify left bottom)) (uuid "74000000-0000-0000-0000-0000000000c1"))
)"#,
    )
    .expect("write schematic");
    let loaded = crate::loader::load_schematic_tree(&path).expect("load tree");
    let project = crate::core::SchematicProject::from_load_result(loaded);
    let diagnostics = crate::erc::run(&project);
    let _ = std::fs::remove_file(&path);
    let messages: Vec<&str> = diagnostics
        .iter()
        .filter(|d| d.code == "erc-ground-pin-not-ground")
        .map(|d| d.message.as_str())
        .collect();
    assert_eq!(messages, vec!["Pin AGND not connected to ground net"]);
}

// Upstream: ERC_TESTER::TestStackedPinNotation() emits one
// warning per invalid pin with the ERC_ITEM default message
// "Pin name resembles stacked pin" (valid "[1-3]" pins are
// silent). Native-verified with kicad-cli 10.0.0.
#[test]
fn upstream_stacked_pin_notation_warns_per_invalid_pin() {
    use std::env;
    use std::time::{SystemTime, UNIX_EPOCH};
    let path = env::temp_dir().join(format!(
        "ki2_stacked_notation_{}.kicad_sch",
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("clock")
            .as_nanos()
    ));
    std::fs::write(
        &path,
        r#"(kicad_sch (version 20260306) (generator "eeschema") (uuid "74000000-0000-0000-0000-000000000001") (paper "A4")
  (lib_symbols
(symbol "TEST:stk"
  (property "Reference" "U" (id 0) (at 0 0 0) (effects (font (size 1 1))))
  (property "Value" "stk" (id 1) (at 0 0 0) (effects (font (size 1 1))))
  (symbol "stk_1_1"
    (pin passive line (at -5.08 0 180) (length 2.54) (name "A" (effects (font (size 1 1)))) (number "[1-]" (effects (font (size 1 1)))))
    (pin passive line (at 0 30.48 270) (length 2.54) (name "B" (effects (font (size 1 1)))) (number "[3-1]" (effects (font (size 1 1)))))
    (pin passive line (at 5.08 0 0) (length 2.54) (name "C" (effects (font (size 1 1)))) (number "[1-3]" (effects (font (size 1 1))))))))
  (symbol (lib_id "TEST:stk") (at 20 20 0) (unit 1) (uuid "74000000-0000-0000-0000-0000000000a1")
(property "Reference" "U1" (id 0) (at 20 20 0) (effects (font (size 1 1))))
(property "Value" "stk" (id 1) (at 20 20 0) (effects (font (size 1 1))))
(instances (project "probe" (path "/74000000-0000-0000-0000-0000000000a1" (reference "U1") (unit 1)))))
)"#,
    )
    .expect("write schematic");
    let loaded = crate::loader::load_schematic_tree(&path).expect("load tree");
    let project = crate::core::SchematicProject::from_load_result(loaded);
    let diagnostics = crate::erc::run(&project);
    let _ = std::fs::remove_file(&path);
    let messages: Vec<&str> = diagnostics
        .iter()
        .filter(|d| d.code == "erc-stacked-pin-syntax")
        .map(|d| d.message.as_str())
        .collect();
    assert_eq!(
        messages,
        vec![
            "Pin name resembles stacked pin",
            "Pin name resembles stacked pin"
        ]
    );
}

// Upstream: ERC_TESTER::TestSameLocalGlobalLabel() — same shown
// text on a local and a global label fires once with the marker
// at the global label. Native-verified with kicad-cli 10.0.0.
#[test]
fn upstream_same_local_global_label_fires_once() {
    use std::env;
    use std::time::{SystemTime, UNIX_EPOCH};
    let path = env::temp_dir().join(format!(
        "ki2_same_local_global_{}.kicad_sch",
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("clock")
            .as_nanos()
    ));
    std::fs::write(
        &path,
        r#"(kicad_sch (version 20260306) (generator "eeschema") (uuid "74000000-0000-0000-0000-000000000001") (paper "A4")
  (wire (pts (xy 10 10) (xy 20 10)) (stroke (width 0) (type default)) (uuid "74000000-0000-0000-0000-0000000000b1"))
  (wire (pts (xy 10 20) (xy 20 20)) (stroke (width 0) (type default)) (uuid "74000000-0000-0000-0000-0000000000b2"))
  (global_label "FOO" (shape input) (at 15 10 0) (effects (font (size 1 1)) (justify left bottom)) (uuid "74000000-0000-0000-0000-0000000000c1") (property "Intersheet References" "${INTERSHEET_REFS}" (id 0) (at 15 10 0) (effects (font (size 1 1)) hide)))
  (label "FOO" (at 15 20 0) (effects (font (size 1 1)) (justify left bottom)) (uuid "74000000-0000-0000-0000-0000000000c2"))
)"#,
    )
    .expect("write schematic");
    let loaded = crate::loader::load_schematic_tree(&path).expect("load tree");
    let project = crate::core::SchematicProject::from_load_result(loaded);
    let diagnostics = crate::erc::run(&project);
    let _ = std::fs::remove_file(&path);
    let found: Vec<&str> = diagnostics
        .iter()
        .filter(|d| d.code == "erc-same-local-global-label")
        .map(|d| d.message.as_str())
        .collect();
    assert_eq!(found, vec!["Local and global labels have same name"]);
}

// Upstream: ERC_TESTER::TestSimilarLabels() — labels and power
// pins sharing a lowercase-normalized shown text with differing
// case fire similar-labels / similar-power /
// similar-label-and-power warnings with ERC_ITEM default
// messages. Native-verified with kicad-cli 10.0.0 (2x
// label-and-power + 1x power for GND/gnd pins + GnD label).
#[test]
fn upstream_similar_labels_and_power_pins_warn_by_case_pair() {
    use std::env;
    use std::time::{SystemTime, UNIX_EPOCH};
    let path = env::temp_dir().join(format!(
        "ki2_similar_labels_{}.kicad_sch",
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("clock")
            .as_nanos()
    ));
    let pwrlib = |name: &str, val: &str| {
        format!(
            r##"    (symbol "{name}"
  (power)
  (property "Reference" "#PWR" (id 0) (at 0 0 0) (effects (font (size 1 1)) hide))
  (property "Value" "{val}" (id 1) (at 0 0 0) (effects (font (size 1 1))))
  (symbol "{}_1_1"
    (pin power_in line (at 0 0 0) (length 0) (name "{val}" (effects (font (size 1 1)) hide)) (number "1" (effects (font (size 1 1)))))))"##,
            name.split(':').nth(1).unwrap()
        )
    };
    let sch = format!(
        r##"(kicad_sch (version 20260306) (generator "eeschema") (uuid "74000000-0000-0000-0000-000000000001") (paper "A4")
  (lib_symbols
{}
{}
  )
  (symbol (lib_id "TEST:pwrA") (at 20 20 0) (unit 1) (uuid "74000000-0000-0000-0000-0000000000a1")
(property "Reference" "#PWR01" (id 0) (at 20 20 0) (effects (font (size 1 1)) hide))
(property "Value" "GND" (id 1) (at 20 20 0) (effects (font (size 1 1))))
(instances (project "probe" (path "/74000000-0000-0000-0000-0000000000a1" (reference "#PWR01") (unit 1)))))
  (symbol (lib_id "TEST:pwrB") (at 50 20 0) (unit 1) (uuid "74000000-0000-0000-0000-0000000000a2")
(property "Reference" "#PWR02" (id 0) (at 50 20 0) (effects (font (size 1 1)) hide))
(property "Value" "gnd" (id 1) (at 50 20 0) (effects (font (size 1 1))))
(instances (project "probe" (path "/74000000-0000-0000-0000-0000000000a2" (reference "#PWR02") (unit 1)))))
  (wire (pts (xy 30 40) (xy 40 40)) (stroke (width 0) (type default)) (uuid "74000000-0000-0000-0000-0000000000b1"))
  (label "GnD" (at 35 40 0) (effects (font (size 1 1)) (justify left bottom)) (uuid "74000000-0000-0000-0000-0000000000c1"))
)"##,
        pwrlib("TEST:pwrA", "GND"),
        pwrlib("TEST:pwrB", "gnd"),
    );
    std::fs::write(&path, sch).expect("write schematic");
    let loaded = crate::loader::load_schematic_tree(&path).expect("load tree");
    let project = crate::core::SchematicProject::from_load_result(loaded);
    let diagnostics = crate::erc::run(&project);
    let _ = std::fs::remove_file(&path);
    let mut codes: Vec<&str> = diagnostics
        .iter()
        .filter(|d| d.code.starts_with("erc-similar"))
        .map(|d| d.code)
        .collect();
    codes.sort_unstable();
    assert_eq!(
        codes,
        vec![
            "erc-similar-label-and-power",
            "erc-similar-label-and-power",
            "erc-similar-power"
        ]
    );
    // The similar-marker side is the item processed later across nets.
    // Upstream's m_nets unordered_map iteration order is platform
    // non-determinism (determinism.md #1, retired); ki2 visits nets in
    // deterministic sorted name order ("/GnD" < "GND" < "gnd"), so the
    // label-and-power markers sit at the power pins (20mm/50mm, 20mm) and
    // the power marker at the second pin (50mm, 20mm). The finding multiset
    // is order-invariant.
    let mut positions: Vec<(i32, i32)> = diagnostics
        .iter()
        .filter(|d| d.code.starts_with("erc-similar"))
        .filter_map(|d| d.marker_position_iu)
        .collect();
    positions.sort_unstable();
    assert_eq!(
        positions,
        vec![(200000, 200000), (500000, 200000), (500000, 200000)]
    );
}

// Upstream: ERC_TESTER::TestFieldNameWhitespace() — placed
// symbol fields and sheet fields whose names carry leading or
// trailing whitespace warn with the field name in the message.
// Native-verified with kicad-cli 10.0.0 (symbol " Bad" and sheet
// "Trail " both fire).
#[test]
fn upstream_field_name_whitespace_warns_on_symbol_and_sheet() {
    use std::env;
    use std::time::{SystemTime, UNIX_EPOCH};
    let dir = env::temp_dir().join(format!(
        "ki2_field_ws_{}",
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("clock")
            .as_nanos()
    ));
    std::fs::create_dir_all(&dir).expect("mkdir");
    let root = dir.join("root.kicad_sch");
    std::fs::write(
        dir.join("child.kicad_sch"),
        r#"(kicad_sch (version 20260306) (generator "eeschema") (uuid "74000000-0000-0000-0000-0000000000e1") (paper "A4"))"#,
    )
    .expect("write child");
    std::fs::write(
        &root,
        r#"(kicad_sch (version 20260306) (generator "eeschema") (uuid "74000000-0000-0000-0000-000000000001") (paper "A4")
  (lib_symbols
(symbol "TEST:one"
  (property "Reference" "U" (id 0) (at 0 0 0) (effects (font (size 1 1))))
  (property "Value" "one" (id 1) (at 0 0 0) (effects (font (size 1 1))))
  (symbol "one_1_1"
    (pin passive line (at 5.08 0 0) (length 2.54) (name "1" (effects (font (size 1 1)))) (number "1" (effects (font (size 1 1))))))))
  (symbol (lib_id "TEST:one") (at 20 20 0) (unit 1) (uuid "74000000-0000-0000-0000-0000000000a1")
(property "Reference" "U1" (id 0) (at 20 20 0) (effects (font (size 1 1))))
(property "Value" "one" (id 1) (at 20 20 0) (effects (font (size 1 1))))
(property " Bad" "x" (id 2) (at 21 22 0) (effects (font (size 1 1))))
(instances (project "probe" (path "/74000000-0000-0000-0000-0000000000a1" (reference "U1") (unit 1)))))
  (sheet (at 40 10) (size 20 20)
(uuid "74000000-0000-0000-0000-0000000000e1")
(property "Sheetname" "Child" (id 0) (at 40 10 0) (effects (font (size 1 1))))
(property "Sheetfile" "child.kicad_sch" (id 1) (at 40 10 0) (effects (font (size 1 1))))
(property "Trail " "y" (id 2) (at 41 12 0) (effects (font (size 1 1)))))
)"#,
    )
    .expect("write root");
    let loaded = crate::loader::load_schematic_tree(&root).expect("load tree");
    let project = crate::core::SchematicProject::from_load_result(loaded);
    let diagnostics = crate::erc::run(&project);
    let _ = std::fs::remove_dir_all(&dir);
    let messages: Vec<&str> = diagnostics
        .iter()
        .filter(|d| d.code == "erc-field-name-whitespace")
        .map(|d| d.message.as_str())
        .collect();
    assert_eq!(
        messages,
        vec![
            "Field name has leading or trailing whitespace: ' Bad'",
            "Field name has leading or trailing whitespace: 'Trail '",
        ]
    );
}

// Upstream: SCH_IO_KICAD_SEXPR::loadHierarchy catches IO_ERROR
// per subsheet (root rethrows), queues it, and continues with the
// fresh empty screen. A missing child sheet file must not fail
// the whole load. Native-verified with kicad-cli 10.0.0 (ERC
// completes; root-sheet findings still reported).
#[test]
fn upstream_missing_child_sheet_loads_as_empty_screen() {
    use std::env;
    use std::time::{SystemTime, UNIX_EPOCH};
    let dir = env::temp_dir().join(format!(
        "ki2_missing_child_{}",
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("clock")
            .as_nanos()
    ));
    std::fs::create_dir_all(&dir).expect("mkdir");
    let root = dir.join("root.kicad_sch");
    std::fs::write(
        &root,
        r#"(kicad_sch (version 20260306) (generator "eeschema") (uuid "74000000-0000-0000-0000-000000000001") (paper "A4")
  (sheet (at 40 10) (size 20 20)
(uuid "74000000-0000-0000-0000-0000000000e1")
(property "Sheetname" "Child" (id 0) (at 40 10 0) (effects (font (size 1 1))))
(property "Sheetfile" "missing_child.kicad_sch" (id 1) (at 40 10 0) (effects (font (size 1 1)))))
  (sheet_instances
(path "/"
  (page "1"))
(path "/74000000-0000-0000-0000-0000000000e1"
  (page "2"))))"#,
    )
    .expect("write root");
    let loaded =
        crate::loader::load_schematic_tree(&root).expect("missing child must not fail load");
    let project = crate::core::SchematicProject::from_load_result(loaded);
    assert!(
        project
            .sheet_paths
            .iter()
            .any(|path| path.schematic_path.ends_with("missing_child.kicad_sch")),
        "child sheet path must exist with an empty screen: {:?}",
        project
            .sheet_paths
            .iter()
            .map(|path| path.schematic_path.display().to_string())
            .collect::<Vec<_>>()
    );
    let _ = std::fs::remove_dir_all(&dir);
}

// Upstream: ERC_TESTER::TestMultiunitFootprints() message uses
// SCH_SYMBOL::GetRef(sheet, true) names (unit sub-references
// appended for multi-unit symbols): "Different footprints
// assigned to U1A and U1B". Native-verified with kicad-cli 10.0.0.
#[test]
fn upstream_multiunit_footprint_message_uses_unit_refs() {
    use std::env;
    use std::time::{SystemTime, UNIX_EPOCH};
    let path = env::temp_dir().join(format!(
        "ki2_mu_fp_{}.kicad_sch",
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("clock")
            .as_nanos()
    ));
    std::fs::write(
        &path,
        r#"(kicad_sch (version 20260306) (generator "eeschema") (uuid "74000000-0000-0000-0000-000000000001") (paper "A4")
  (lib_symbols
(symbol "TEST:mu"
  (property "Reference" "U" (id 0) (at 0 0 0) (effects (font (size 1 1))))
  (property "Value" "mu" (id 1) (at 0 0 0) (effects (font (size 1 1))))
  (property "Footprint" "" (id 2) (at 0 0 0) (effects (font (size 1 1)) hide))
  (symbol "mu_1_1"
    (pin passive line (at 5.08 0 0) (length 2.54) (name "1" (effects (font (size 1 1)))) (number "1" (effects (font (size 1 1))))))
  (symbol "mu_2_1"
    (pin passive line (at 5.08 0 0) (length 2.54) (name "1" (effects (font (size 1 1)))) (number "1" (effects (font (size 1 1))))))
))
  (symbol (lib_id "TEST:mu") (at 20 20 0) (unit 1) (uuid "74000000-0000-0000-0000-0000000000a1")
(property "Reference" "U1" (id 0) (at 20 20 0) (effects (font (size 1 1))))
(property "Value" "mu" (id 1) (at 20 20 0) (effects (font (size 1 1))))
(property "Footprint" "Lib:FP_A" (id 2) (at 20 20 0) (effects (font (size 1 1)) hide))
(instances (project "probe" (path "/74000000-0000-0000-0000-0000000000a1" (reference "U1") (unit 1)))))
  (symbol (lib_id "TEST:mu") (at 40 20 0) (unit 2) (uuid "74000000-0000-0000-0000-0000000000a2")
(property "Reference" "U1" (id 0) (at 40 20 0) (effects (font (size 1 1))))
(property "Value" "mu" (id 1) (at 40 20 0) (effects (font (size 1 1))))
(property "Footprint" "Lib:FP_B" (id 2) (at 40 20 0) (effects (font (size 1 1)) hide))
(instances (project "probe" (path "/74000000-0000-0000-0000-0000000000a2" (reference "U1") (unit 2)))))
)"#,
    )
    .expect("write schematic");
    let loaded = crate::loader::load_schematic_tree(&path).expect("load tree");
    let project = crate::core::SchematicProject::from_load_result(loaded);
    let diagnostics = crate::erc::run(&project);
    let _ = std::fs::remove_file(&path);
    let messages: Vec<&str> = diagnostics
        .iter()
        .filter(|d| d.code == "erc-different-unit-footprint")
        .map(|d| d.message.as_str())
        .collect();
    assert_eq!(
        messages,
        vec!["Different footprints assigned to U1A and U1B"]
    );
}

// Upstream: ERC_TESTER::TestDuplicateSheetNames() — case-
// insensitive same-screen sheet-name comparison with the
// ERC_ITEM default message. Native-verified with kicad-cli
// 10.0.0 ("Duplicate sheet names within a given sheet" at the
// first sheet's position).
#[test]
fn upstream_duplicate_sheet_names_case_insensitive() {
    use std::env;
    use std::time::{SystemTime, UNIX_EPOCH};
    let dir = env::temp_dir().join(format!(
        "ki2_dup_sheet_{}",
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("clock")
            .as_nanos()
    ));
    std::fs::create_dir_all(&dir).expect("mkdir");
    std::fs::write(
        dir.join("child.kicad_sch"),
        r#"(kicad_sch (version 20260306) (generator "eeschema") (uuid "74000000-0000-0000-0000-0000000000e1") (paper "A4"))"#,
    )
    .expect("write child");
    let sheet = |name: &str, at: &str, uuid: &str| {
        format!(
            r#"  (sheet (at {at}) (size 20 20)
(uuid "{uuid}")
(property "Sheetname" "{name}" (id 0) (at {at} 0) (effects (font (size 1 1))))
(property "Sheetfile" "child.kicad_sch" (id 1) (at {at} 0) (effects (font (size 1 1)))))"#
        )
    };
    let sch = format!(
        "(kicad_sch (version 20260306) (generator \"eeschema\") (uuid \"74000000-0000-0000-0000-000000000001\") (paper \"A4\")\n{}\n{}\n)",
        sheet("Child", "10 10", "74000000-0000-0000-0000-0000000000e1"),
        sheet("child", "40 30", "74000000-0000-0000-0000-0000000000e2"),
    );
    let root = dir.join("root.kicad_sch");
    std::fs::write(&root, sch).expect("write root");
    let loaded = crate::loader::load_schematic_tree(&root).expect("load tree");
    let project = crate::core::SchematicProject::from_load_result(loaded);
    let diagnostics = crate::erc::run(&project);
    let _ = std::fs::remove_dir_all(&dir);
    let messages: Vec<&str> = diagnostics
        .iter()
        .filter(|d| d.code == "erc-duplicate-sheet-name")
        .map(|d| d.message.as_str())
        .collect();
    assert_eq!(messages, vec!["Duplicate sheet names within a given sheet"]);
}

// Upstream: ERCE_NOCONNECT_NOT_CONNECTED ("no_connect_dangling")
// defaults to WARNING in ERC_SETTINGS. Native-verified with
// kicad-cli 10.0.0 (lone no-connect flag -> warning).
#[test]
fn upstream_dangling_no_connect_flag_is_warning() {
    use std::env;
    use std::time::{SystemTime, UNIX_EPOCH};
    let path = env::temp_dir().join(format!(
        "ki2_dangle_nc_{}.kicad_sch",
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("clock")
            .as_nanos()
    ));
    std::fs::write(
        &path,
        r#"(kicad_sch (version 20260306) (generator "eeschema") (uuid "74000000-0000-0000-0000-000000000001") (paper "A4")
  (no_connect (at 25.08 20) (uuid "74000000-0000-0000-0000-0000000000d1"))
)"#,
    )
    .expect("write schematic");
    let loaded = crate::loader::load_schematic_tree(&path).expect("load tree");
    let project = crate::core::SchematicProject::from_load_result(loaded);
    let diagnostics = crate::erc::run(&project);
    let _ = std::fs::remove_file(&path);
    let found: Vec<_> = diagnostics
        .iter()
        .filter(|d| d.code == "erc-no-connect-dangling")
        .collect();
    assert_eq!(found.len(), 1);
    assert_eq!(found[0].severity, crate::diagnostic::Severity::Warning);
    assert_eq!(found[0].message, "Unconnected \"no connection\" flag");
}

// Upstream: ERC_TESTER::TestFourWayJunction() and
// TestLabelMultipleWires() messages carry IU integer
// coordinates. Native-verified with kicad-cli 10.0.0
// ("Four items connected at 200000, 200000" with the rule
// enabled; "Label connects more than one wire at 200000, 200000").
#[test]
fn upstream_four_way_and_label_multiple_wire_messages_use_iu() {
    use std::env;
    use std::time::{SystemTime, UNIX_EPOCH};
    let stamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .expect("clock")
        .as_nanos();
    let dir = env::temp_dir().join(format!("ki2_fourway_{stamp}"));
    std::fs::create_dir_all(&dir).expect("mkdir");
    let wire = |x1: i32, y1: i32, x2: i32, y2: i32, u: &str| {
        format!(
            r#"  (wire (pts (xy {x1} {y1}) (xy {x2} {y2})) (stroke (width 0) (type default)) (uuid "{u}"))"#
        )
    };
    let pro = r#"{ "meta": { "filename": "root.kicad_pro", "version": 1 }, "erc": { "rule_severities": { "four_way_junction": "error" } }, "net_settings": { "classes": [{ "name": "Default", "priority": 2147483647 }], "meta": { "version": 3 }, "netclass_assignments": {}, "netclass_patterns": [] }, "sheets": [["74000000-0000-0000-0000-000000000001", "root"]] }"#;

    let run = |name: &str, items: String| {
        let sub = dir.join(name);
        std::fs::create_dir_all(&sub).expect("mkdir");
        std::fs::write(
            sub.join("root.kicad_sch"),
            format!(
                "(kicad_sch (version 20260306) (generator \"eeschema\") (uuid \"74000000-0000-0000-0000-000000000001\") (paper \"A4\")\n{items}\n)"
            ),
        )
        .expect("write schematic");
        std::fs::write(sub.join("root.kicad_pro"), pro).expect("write project");
        let loaded =
            crate::loader::load_schematic_tree(&sub.join("root.kicad_sch")).expect("load tree");
        let project = crate::core::SchematicProject::from_load_result(loaded);
        crate::erc::run(&project)
    };

    let four_way = [
        wire(10, 20, 20, 20, "74000000-0000-0000-0000-0000000000b1"),
        wire(30, 20, 20, 20, "74000000-0000-0000-0000-0000000000b2"),
        wire(20, 10, 20, 20, "74000000-0000-0000-0000-0000000000b3"),
        wire(20, 30, 20, 20, "74000000-0000-0000-0000-0000000000b4"),
    ]
    .join("\n");
    let diagnostics = run("four", four_way);
    assert!(
        diagnostics.iter().any(|d| {
            d.code == "erc-four-way-junction"
                && d.message == "Four items connected at 200000, 200000"
        }),
        "{diagnostics:#?}"
    );

    let label_multi = format!(
        "{}\n{}\n  (label \"NET1\" (at 20 20 0) (effects (font (size 1 1)) (justify left bottom)) (uuid \"74000000-0000-0000-0000-0000000000c1\"))",
        wire(10, 20, 30, 20, "74000000-0000-0000-0000-0000000000b1"),
        wire(20, 10, 20, 30, "74000000-0000-0000-0000-0000000000b2"),
    );
    let diagnostics = run("labelmulti", label_multi);
    assert!(
        diagnostics.iter().any(|d| {
            d.code == "erc-label-multiple-wires"
                && d.message == "Label connects more than one wire at 200000, 200000"
        }),
        "{diagnostics:#?}"
    );

    let _ = std::fs::remove_dir_all(&dir);
}

// Upstream: ERC_TESTER::TestFootprintFilters() findings carry
// ERCE_FOOTPRINT_LINK_ISSUES with the symbol as sole item, gated
// by ERCE_FOOTPRINT_FILTERS (default ignore). When the footprint
// library is missing, the link-issues marker at the same symbol
// suppresses the filter marker in visitMarkers' ordered set;
// with the library present the filter finding fires.
// Native-verified with kicad-cli 10.0.0.
#[test]
fn upstream_footprint_filter_marker_suppressed_by_link_issue() {
    use std::env;
    use std::time::{SystemTime, UNIX_EPOCH};
    let stamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .expect("clock")
        .as_nanos();
    let dir = env::temp_dir().join(format!("ki2_fp_filter_{stamp}"));
    std::fs::create_dir_all(&dir).expect("mkdir");
    let sch = r#"(kicad_sch (version 20260306) (generator "eeschema") (uuid "74000000-0000-0000-0000-000000000001") (paper "A4")
  (lib_symbols
(symbol "TEST:R"
  (property "Reference" "R" (id 0) (at 0 0 0) (effects (font (size 1 1))))
  (property "Value" "R" (id 1) (at 0 0 0) (effects (font (size 1 1))))
  (property "Footprint" "" (id 2) (at 0 0 0) (effects (font (size 1 1)) hide))
  (property "ki_fp_filters" "R_*" (id 4) (at 0 0 0) (effects (font (size 1 1)) hide))
  (symbol "R_1_1"
    (pin passive line (at 5.08 0 0) (length 2.54) (name "1" (effects (font (size 1 1)))) (number "1" (effects (font (size 1 1))))))))
  (symbol (lib_id "TEST:R") (at 20 20 0) (unit 1) (uuid "74000000-0000-0000-0000-0000000000a1")
(property "Reference" "R1" (id 0) (at 20 20 0) (effects (font (size 1 1))))
(property "Value" "10k" (id 1) (at 20 20 0) (effects (font (size 1 1))))
(property "Footprint" "Package_SO:SOIC-8" (id 2) (at 20 20 0) (effects (font (size 1 1)) hide))
(instances (project "probe" (path "/74000000-0000-0000-0000-0000000000a1" (reference "R1") (unit 1)))))
)"#;
    std::fs::write(dir.join("root.kicad_sch"), sch).expect("write schematic");
    std::fs::write(
        dir.join("root.kicad_pro"),
        r#"{ "meta": { "filename": "root.kicad_pro", "version": 1 }, "erc": { "rule_severities": { "footprint_filter": "error" } }, "sheets": [["74000000-0000-0000-0000-000000000001", "root"]] }"#,
    )
    .expect("write project");
    let run = |dir: &std::path::Path| {
        let loaded = crate::loader::load_schematic_tree(&dir.join("root.kicad_sch")).expect("load");
        let project = crate::core::SchematicProject::from_load_result(loaded);
        crate::erc::run(&project)
            .into_iter()
            .filter(|d| d.code == "erc-footprint-link-issues")
            .map(|d| d.message.clone())
            .collect::<Vec<_>>()
    };
    let pretty = dir.join("Package_SO.pretty");
    std::fs::create_dir_all(&pretty).expect("mkdir pretty");
    std::fs::write(
        dir.join("fp-lib-table"),
        r#"(fp_lib_table (lib (name "Package_SO")(type "KiCad")(uri "Package_SO.pretty")(options "")(descr "")))"#,
    )
    .expect("write fp-lib-table");
    assert_eq!(
        run(&dir),
        vec!["Footprint 'SOIC-8' not found in library 'Package_SO'"],
        "missing fp library: filter marker suppressed by link marker"
    );

    std::fs::write(
        pretty.join("SOIC-8.kicad_mod"),
        r#"(footprint "SOIC-8" (layer "F.Cu"))"#,
    )
    .expect("write footprint");
    assert_eq!(
        run(&dir),
        vec!["Assigned footprint (soic-8) doesn't match footprint filters (R_*)"],
        "fp library present: filter finding fires"
    );

    let _ = std::fs::remove_dir_all(&dir);
}

// Upstream: CONNECTION_GRAPH::ercCheckHierSheets() — dangling
// sheet pins use the ERCE_PIN_NOT_CONNECTED default message
// ("Pin not connected"), unmatched sheet pins/labels use the
// hier-label-mismatch messages, all marked at the pin/label.
// Native-verified with kicad-cli 10.0.0.
#[test]
fn upstream_hier_sheet_mismatch_and_dangling_pin_messages() {
    use std::env;
    use std::time::{SystemTime, UNIX_EPOCH};
    let dir = env::temp_dir().join(format!(
        "ki2_hier_mismatch_{}",
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("clock")
            .as_nanos()
    ));
    std::fs::create_dir_all(&dir).expect("mkdir");
    std::fs::write(
        dir.join("child.kicad_sch"),
        r#"(kicad_sch (version 20260306) (generator "eeschema") (uuid "74000000-0000-0000-0000-0000000000e1") (paper "A4")
  (wire (pts (xy 10 15) (xy 15 15)) (stroke (width 0) (type default)) (uuid "74000000-0000-0000-0000-0000000000b1"))
  (hierarchical_label "IN2" (shape input) (at 15 15 0) (effects (font (size 1 1)) (justify left bottom)) (uuid "74000000-0000-0000-0000-0000000000c2"))
  (hierarchical_label "IN3" (shape input) (at 30 15 0) (effects (font (size 1 1)) (justify left bottom)) (uuid "74000000-0000-0000-0000-0000000000c3"))
)"#,
    )
    .expect("write child");
    std::fs::write(
        dir.join("root.kicad_sch"),
        r#"(kicad_sch (version 20260306) (generator "eeschema") (uuid "74000000-0000-0000-0000-000000000001") (paper "A4")
  (sheet (at 40 10) (size 20 20)
(uuid "74000000-0000-0000-0000-0000000000e1")
(property "Sheetname" "Child" (id 0) (at 40 10 0) (effects (font (size 1 1))))
(property "Sheetfile" "child.kicad_sch" (id 1) (at 40 10 0) (effects (font (size 1 1))))
(pin "IN1" input (at 40 15 0) (effects (font (size 1 1))))
(pin "IN3" input (at 40 25 0) (effects (font (size 1 1)))))
)"#,
    )
    .expect("write root");
    let loaded =
        crate::loader::load_schematic_tree(&dir.join("root.kicad_sch")).expect("load tree");
    let project = crate::core::SchematicProject::from_load_result(loaded);
    let diagnostics = crate::erc::run(&project);
    let _ = std::fs::remove_dir_all(&dir);
    let mut messages: Vec<&str> = diagnostics
        .iter()
        .filter(|d| {
            d.code == "erc-hier-label-mismatch"
                || (d.code == "erc-pin-not-connected" && d.message == "Pin not connected")
        })
        .map(|d| d.message.as_str())
        .collect();
    messages.sort_unstable();
    assert_eq!(
        messages,
        vec![
            "Hierarchical label IN2 has no matching sheet pin in the parent sheet",
            "Pin not connected",
            "Pin not connected",
            "Sheet pin IN1 has no matching hierarchical label inside the sheet",
        ]
    );
}

// Upstream: TestSimilarLabels' marker side is the item processed later
// across m_nets; the unordered_map iteration order is upstream platform
// non-determinism (determinism.md #1, retired). ki2 visits nets in
// deterministic sorted name order (label net "/GnD" before power net
// "GND"), so the power pin is the current item and takes the marker
// (30mm). The warning multiset is order-invariant.
#[test]
fn upstream_similar_label_after_pin_takes_marker_within_net() {
    use std::env;
    use std::time::{SystemTime, UNIX_EPOCH};
    let path = env::temp_dir().join(format!(
        "ki2_similar_within_net_{}.kicad_sch",
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("clock")
            .as_nanos()
    ));
    std::fs::write(
        &path,
        r##"(kicad_sch (version 20260306) (generator "eeschema") (uuid "74000000-0000-0000-0000-000000000001") (paper "A4")
  (lib_symbols
(symbol "TEST:pwrA"
  (power)
  (property "Reference" "#PWR" (id 0) (at 0 0 0) (effects (font (size 1 1)) hide))
  (property "Value" "GND" (id 1) (at 0 0 0) (effects (font (size 1 1))))
  (symbol "pwrA_1_1"
    (pin power_in line (at 0 0 0) (length 0) (name "GND" (effects (font (size 1 1)) hide)) (number "1" (effects (font (size 1 1))))))))
  (wire (pts (xy 10 20) (xy 40 20)) (stroke (width 0) (type default)) (uuid "74000000-0000-0000-0000-0000000000b1"))
  (symbol (lib_id "TEST:pwrA") (at 30 20 0) (unit 1) (uuid "74000000-0000-0000-0000-0000000000a1")
(property "Reference" "#PWR01" (id 0) (at 30 20 0) (effects (font (size 1 1)) hide))
(property "Value" "GND" (id 1) (at 30 20 0) (effects (font (size 1 1))))
(instances (project "probe" (path "/74000000-0000-0000-0000-0000000000a1" (reference "#PWR01") (unit 1)))))
  (label "GnD" (at 35 20 0) (effects (font (size 1 1)) (justify left bottom)) (uuid "74000000-0000-0000-0000-0000000000c1"))
)"##,
    )
    .expect("write schematic");
    let loaded = crate::loader::load_schematic_tree(&path).expect("load tree");
    let project = crate::core::SchematicProject::from_load_result(loaded);
    let diagnostics = crate::erc::run(&project);
    let _ = std::fs::remove_file(&path);
    let positions: Vec<(i32, i32)> = diagnostics
        .iter()
        .filter(|d| d.code == "erc-similar-label-and-power")
        .filter_map(|d| d.marker_position_iu)
        .collect();
    assert_eq!(positions, vec![(300000, 200000)]);
}

// Upstream: SCH_IO_KICAD_SEXPR::loadHierarchy catches the child
// IO_ERROR but keeps items appended before the exception (and
// recurses over parsed sheet items). A malformed section after
// valid child items retains those items' findings. Native-
// verified with kicad-cli 10.0.0.
#[test]
fn upstream_partial_child_sheet_items_survive_parse_error() {
    use std::env;
    use std::time::{SystemTime, UNIX_EPOCH};
    let dir = env::temp_dir().join(format!(
        "ki2_partial_child_{}",
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("clock")
            .as_nanos()
    ));
    std::fs::create_dir_all(&dir).expect("mkdir");
    std::fs::write(
        dir.join("child.kicad_sch"),
        r#"(kicad_sch (version 20260306) (generator "eeschema") (uuid "74000000-0000-0000-0000-0000000000e1") (paper "A4")
  (wire (pts (xy 10 15) (xy 15 15)) (stroke (width 0) (type default)) (uuid "74000000-0000-0000-0000-0000000000b1"))
  (label "CHILDNET" (at 15 15 0) (effects (font (size 1 1)) (justify left bottom)) (uuid "74000000-0000-0000-0000-0000000000c1"))
  (bogus_section (at 1 2))
  (hierarchical_label "IN1" (shape input) (at 30 15 0) (effects (font (size 1 1)) (justify left bottom)) (uuid "74000000-0000-0000-0000-0000000000c2"))
)"#,
    )
    .expect("write child");
    std::fs::write(
        dir.join("root.kicad_sch"),
        r#"(kicad_sch (version 20260306) (generator "eeschema") (uuid "74000000-0000-0000-0000-000000000001") (paper "A4")
  (sheet (at 40 10) (size 20 20)
(uuid "74000000-0000-0000-0000-0000000000e1")
(property "Sheetname" "Child" (id 0) (at 40 10 0) (effects (font (size 1 1))))
(property "Sheetfile" "child.kicad_sch" (id 1) (at 40 10 0) (effects (font (size 1 1))))
(pin "IN1" input (at 40 15 0) (effects (font (size 1 1)))))
)"#,
    )
    .expect("write root");
    let loaded =
        crate::loader::load_schematic_tree(&dir.join("root.kicad_sch")).expect("load tree");
    let project = crate::core::SchematicProject::from_load_result(loaded);
    let diagnostics = crate::erc::run(&project);
    let _ = std::fs::remove_dir_all(&dir);
    let child_codes: Vec<&str> = diagnostics
        .iter()
        .filter(|d| {
            d.path
                .as_ref()
                .is_some_and(|path| path.ends_with("child.kicad_sch"))
        })
        .map(|d| d.code)
        .collect();
    assert!(
        child_codes.contains(&"erc-label-dangling"),
        "items parsed before the error must be retained: {diagnostics:#?}"
    );
    assert!(
        diagnostics
            .iter()
            .any(|d| d.code == "erc-hier-label-mismatch"),
        "hier label after the error must not be retained: {diagnostics:#?}"
    );
}

// Upstream: ERC_TESTER::TestTextVars() unresolved branches use
// the ERCE_UNRESOLVED_VARIABLE default message ("Unresolved text
// variable") with markers at the field/text position.
// Native-verified with kicad-cli 10.0.0.
#[test]
fn upstream_unresolved_variable_uses_default_message() {
    use std::env;
    use std::time::{SystemTime, UNIX_EPOCH};
    let path = env::temp_dir().join(format!(
        "ki2_unresolved_var_{}.kicad_sch",
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("clock")
            .as_nanos()
    ));
    std::fs::write(
        &path,
        r#"(kicad_sch (version 20260306) (generator "eeschema") (uuid "74000000-0000-0000-0000-000000000001") (paper "A4")
  (lib_symbols
(symbol "TEST:one"
  (property "Reference" "U" (id 0) (at 0 0 0) (effects (font (size 1 1))))
  (property "Value" "one" (id 1) (at 0 0 0) (effects (font (size 1 1))))
  (symbol "one_1_1"
    (pin passive line (at 5.08 0 0) (length 2.54) (name "1" (effects (font (size 1 1)))) (number "1" (effects (font (size 1 1))))))))
  (symbol (lib_id "TEST:one") (at 20 20 0) (unit 1) (uuid "74000000-0000-0000-0000-0000000000a1")
(property "Reference" "U1" (id 0) (at 20 20 0) (effects (font (size 1 1))))
(property "Value" "${BOGUS_TOKEN}" (id 1) (at 20 20 0) (effects (font (size 1 1))))
(instances (project "probe" (path "/74000000-0000-0000-0000-0000000000a1" (reference "U1") (unit 1)))))
  (text "${ALSO_BOGUS}" (at 30 30 0) (effects (font (size 1 1))))
)"#,
    )
    .expect("write schematic");
    let loaded = crate::loader::load_schematic_tree(&path).expect("load tree");
    let project = crate::core::SchematicProject::from_load_result(loaded);
    let diagnostics = crate::erc::run(&project);
    let _ = std::fs::remove_file(&path);
    let unresolved: Vec<_> = diagnostics
        .iter()
        .filter(|d| d.code == "erc-unresolved-variable")
        .collect();
    assert_eq!(unresolved.len(), 2);
    assert!(
        unresolved
            .iter()
            .all(|d| d.message == "Unresolved text variable")
    );
    assert!(
        unresolved
            .iter()
            .any(|d| d.marker_position_iu == Some((200000, 200000)))
    );
    assert!(
        unresolved
            .iter()
            .any(|d| d.marker_position_iu == Some((300000, 300000)))
    );
}

// Upstream: CONNECTION_GRAPH::ercCheckBusToBusEntryConflicts()
// message has no coordinate suffix and runs in the phase-0
// per-subgraph sequence (before floating-wire/dangling checks),
// so its marker wins len2 collisions against later checks.
// Native-verified with kicad-cli 10.0.0.
#[test]
fn upstream_bus_entry_conflict_message_and_phase_order() {
    use std::env;
    use std::time::{SystemTime, UNIX_EPOCH};
    let dir = env::temp_dir().join(format!(
        "ki2_bus_entry_order_{}",
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("clock")
            .as_nanos()
    ));
    std::fs::create_dir_all(&dir).expect("mkdir");
    let root = dir.join("root.kicad_sch");
    std::fs::write(
        &root,
        r#"(kicad_sch (version 20260306) (generator "eeschema") (uuid "74000000-0000-0000-0000-000000000001") (paper "A4")
  (wire (pts (xy 25 15) (xy 30 10)) (stroke (width 0) (type default)) (uuid "74000000-0000-0000-0000-0000000000b2"))
  (bus (pts (xy 10 10) (xy 50 10)) (stroke (width 0) (type default)) (uuid "74000000-0000-0000-0000-0000000000b1"))
  (bus_entry (at 30 10) (size -5 5) (uuid "74000000-0000-0000-0000-0000000000e1"))
  (label "B" (at 25 15 0) (effects (font (size 1 1)) (justify left bottom)) (uuid "74000000-0000-0000-0000-0000000000c1"))
  (global_label "DATA[0..7]" (shape input) (at 50 10 0) (effects (font (size 1 1)) (justify left bottom)) (uuid "74000000-0000-0000-0000-0000000000c2") (property "Intersheet References" "${INTERSHEET_REFS}" (id 0) (at 50 10 0) (effects (font (size 1 1)) hide)))
  (wire (pts (xy 10 30) (xy 10 35)) (stroke (width 0) (type default)) (uuid "74000000-0000-0000-0000-0000000000b3"))
)"#,
    )
    .expect("write schematic");
    let loaded = crate::loader::load_schematic_tree(&root).expect("load tree");
    let project = crate::core::SchematicProject::from_load_result(loaded);
    let diagnostics = crate::erc::run(&project);
    let _ = std::fs::remove_dir_all(&dir);
    let messages: Vec<&str> = diagnostics
        .iter()
        .filter(|d| d.code == "erc-bus-entry-conflict")
        .map(|d| d.message.as_str())
        .collect();
    assert_eq!(
        messages,
        vec!["Net /B is graphically connected to bus DATA[0..7] but is not a member of that bus"]
    );
}

// Upstream: RunTests order starts with TestDuplicateSheetNames
// before the connection-graph checks; the equivalence filter's
// phase order follows that sequence (conn-graph subranks per
// RunERC's per-subgraph check order). The duplicate-sheet marker
// is created first and wins its squared-length class in ki2's
// simulated scan (native keeps both markers on this fixture —
// inconsistent-comparator tree-shape class).
// Native-verified with kicad-cli 10.0.0.
#[test]
fn upstream_duplicate_sheet_marker_survives_len2_collision() {
    use std::env;
    use std::time::{SystemTime, UNIX_EPOCH};
    let dir = env::temp_dir().join(format!(
        "ki2_dup_sheet_phase_{}",
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("clock")
            .as_nanos()
    ));
    std::fs::create_dir_all(&dir).expect("mkdir");
    std::fs::write(
        dir.join("child.kicad_sch"),
        r#"(kicad_sch (version 20260306) (generator "eeschema") (uuid "74000000-0000-0000-0000-0000000000e1") (paper "A4"))"#,
    )
    .expect("write child");
    let sheet = |name: &str, at: &str, uuid: &str| {
        format!(
            r#"  (sheet (at {at}) (size 20 20)
(uuid "{uuid}")
(property "Sheetname" "{name}" (id 0) (at {at} 0) (effects (font (size 1 1))))
(property "Sheetfile" "child.kicad_sch" (id 1) (at {at} 0) (effects (font (size 1 1)))))"#
        )
    };
    std::fs::write(
        dir.join("root.kicad_sch"),
        format!(
            "(kicad_sch (version 20260306) (generator \"eeschema\") (uuid \"74000000-0000-0000-0000-000000000001\") (paper \"A4\")\n{}\n{}\n  (wire (pts (xy 10 30) (xy 10 35)) (stroke (width 0) (type default)) (uuid \"74000000-0000-0000-0000-0000000000b3\"))\n)",
            sheet("Child", "30 10", "74000000-0000-0000-0000-0000000000e1"),
            sheet("child", "60 10", "74000000-0000-0000-0000-0000000000e2"),
        ),
    )
    .expect("write root");
    let loaded =
        crate::loader::load_schematic_tree(&dir.join("root.kicad_sch")).expect("load tree");
    let project = crate::core::SchematicProject::from_load_result(loaded);
    let diagnostics = crate::erc::run(&project);
    let _ = std::fs::remove_dir_all(&dir);
    assert!(
        diagnostics
            .iter()
            .any(|d| d.code == "erc-duplicate-sheet-name"
                && d.marker_position_iu == Some((300000, 100000))),
        "{diagnostics:#?}"
    );
    // the (10mm,30mm) endpoint shares dup-sheet marker's squared
    // length: ki2's simulated equivalence scan drops it (native
    // keeps both on this fixture — inconsistent-comparator
    // tree-shape class); the far endpoint survives in both
    assert!(
        diagnostics
            .iter()
            .any(|d| d.code == "erc-unconnected-wire-endpoint"
                && d.marker_position_iu == Some((100000, 350000))),
        "{diagnostics:#?}"
    );
}

// Upstream: ERC_TESTER::TestTextVars() testAssertion markers sit
// at the field/text position (library text assertions mark the
// symbol position). Native-verified with kicad-cli 10.0.0.
#[test]
fn upstream_text_assertion_markers_at_field_positions() {
    use std::env;
    use std::time::{SystemTime, UNIX_EPOCH};
    let path = env::temp_dir().join(format!(
        "ki2_text_assert_{}.kicad_sch",
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("clock")
            .as_nanos()
    ));
    std::fs::write(
        &path,
        r#"(kicad_sch (version 20260306) (generator "eeschema") (uuid "74000000-0000-0000-0000-000000000001") (paper "A4")
  (lib_symbols
(symbol "TEST:one"
  (property "Reference" "U" (id 0) (at 0 0 0) (effects (font (size 1 1))))
  (property "Value" "one" (id 1) (at 0 0 0) (effects (font (size 1 1))))
  (symbol "one_1_1"
    (text "${ERC_WARNING lib text warn}" (at 2 3 0) (effects (font (size 1 1))))
    (pin passive line (at 5.08 0 0) (length 2.54) (name "1" (effects (font (size 1 1)))) (number "1" (effects (font (size 1 1))))))))
  (symbol (lib_id "TEST:one") (at 20 20 0) (unit 1) (uuid "74000000-0000-0000-0000-0000000000a1")
(property "Reference" "U1" (id 0) (at 20 20 0) (effects (font (size 1 1))))
(property "Value" "one" (id 1) (at 20 20 0) (effects (font (size 1 1))))
(property "Custom" "${ERC_ERROR field boom}" (id 2) (at 22 24 0) (effects (font (size 1 1))))
(instances (project "probe" (path "/74000000-0000-0000-0000-0000000000a1" (reference "U1") (unit 1)))))
  (text "${ERC_WARNING loose text}" (at 40 40 0) (effects (font (size 1 1))))
)"#,
    )
    .expect("write schematic");
    let loaded = crate::loader::load_schematic_tree(&path).expect("load tree");
    let project = crate::core::SchematicProject::from_load_result(loaded);
    let diagnostics = crate::erc::run(&project);
    let _ = std::fs::remove_file(&path);
    let position_of = |message: &str| {
        diagnostics
            .iter()
            .find(|d| d.message == message)
            .and_then(|d| d.marker_position_iu)
    };
    assert_eq!(position_of("field boom"), Some((220000, 240000)));
    assert_eq!(position_of("lib text warn"), Some((200000, 200000)));
    assert_eq!(position_of("loose text"), Some((400000, 400000)));
}

// Upstream: RunERC per-subgraph order runs
// ercCheckMultipleDrivers (subrank 0) before ercCheckLabels
// (subrank 7); a third label whose marker squared-length
// collides with the conflict marker's loses the
// visitMarkers equivalence race. Native-verified with
// kicad-cli 10.0.0 (conflict + 2 dangling labels kept, the
// colliding NET_A label at (10,18) dropped in both).
#[test]
fn upstream_multiple_drivers_precedes_labels_in_collision() {
    use std::env;
    use std::time::{SystemTime, UNIX_EPOCH};
    let path = env::temp_dir().join(format!(
        "ki2_driver_label_order_{}.kicad_sch",
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("clock")
            .as_nanos()
    ));
    std::fs::write(
        &path,
        r#"(kicad_sch (version 20260306) (generator "eeschema") (uuid "74000000-0000-0000-0000-000000000001") (paper "A4")
  (wire (pts (xy 10 10) (xy 30 10)) (stroke (width 0) (type default)) (uuid "74000000-0000-0000-0000-0000000000b1"))
  (wire (pts (xy 10 18) (xy 10 10)) (stroke (width 0) (type default)) (uuid "74000000-0000-0000-0000-0000000000b2"))
  (label "NET_A" (at 12 10 0) (effects (font (size 1 1)) (justify left bottom)) (uuid "74000000-0000-0000-0000-0000000000c1"))
  (label "NET_B" (at 18 10 0) (effects (font (size 1 1)) (justify left bottom)) (uuid "74000000-0000-0000-0000-0000000000c2"))
  (label "NET_A" (at 10 18 0) (effects (font (size 1 1)) (justify left bottom)) (uuid "74000000-0000-0000-0000-0000000000c3"))
)"#,
    )
    .expect("write schematic");
    let loaded = crate::loader::load_schematic_tree(&path).expect("load tree");
    let project = crate::core::SchematicProject::from_load_result(loaded);
    let diagnostics = crate::erc::run(&project);
    let _ = std::fs::remove_file(&path);
    let conflicts: Vec<_> = diagnostics
        .iter()
        .filter(|d| d.code == "erc-multiple-net-names")
        .collect();
    assert_eq!(conflicts.len(), 1);
    assert_eq!(
        conflicts[0].message,
        "Both NET_A and NET_B are attached to the same items; NET_A will be used in the netlist"
    );
    assert_eq!(conflicts[0].marker_position_iu, Some((180000, 100000)));
    let dangling_positions: Vec<(i32, i32)> = diagnostics
        .iter()
        .filter(|d| d.code == "erc-label-dangling")
        .filter_map(|d| d.marker_position_iu)
        .collect();
    assert_eq!(dangling_positions, vec![(120000, 100000), (180000, 100000)]);
}

// Upstream: the streaming lexer retains items before a
// lex-phase error (unterminated string) in a child sheet;
// items after the error are lost. Native-verified with
// kicad-cli 10.0.0.
#[test]
fn upstream_lex_error_child_items_before_error_survive() {
    use std::env;
    use std::time::{SystemTime, UNIX_EPOCH};
    let dir = env::temp_dir().join(format!(
        "ki2_lex_partial_child_{}",
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("clock")
            .as_nanos()
    ));
    std::fs::create_dir_all(&dir).expect("mkdir");
    std::fs::write(
        dir.join("child.kicad_sch"),
        "(kicad_sch (version 20260306) (generator \"eeschema\") (uuid \"74000000-0000-0000-0000-0000000000e1\") (paper \"A4\")\n  (wire (pts (xy 10 15) (xy 15 15)) (stroke (width 0) (type default)) (uuid \"74000000-0000-0000-0000-0000000000b1\"))\n  (label \"CHILDNET\" (at 15 15 0) (effects (font (size 1 1)) (justify left bottom)) (uuid \"74000000-0000-0000-0000-0000000000c1\"))\n  (label \"BROKEN (at 30 15 0) (effects (font (size 1 1)))\n  (hierarchical_label \"IN1\" (shape input) (at 30 15 0) (effects (font (size 1 1)) (justify left bottom)) (uuid \"74000000-0000-0000-0000-0000000000c2\"))\n)",
    )
    .expect("write child");
    std::fs::write(
        dir.join("root.kicad_sch"),
        r#"(kicad_sch (version 20260306) (generator "eeschema") (uuid "74000000-0000-0000-0000-000000000001") (paper "A4")
  (sheet (at 40 10) (size 20 20)
(uuid "74000000-0000-0000-0000-0000000000e1")
(property "Sheetname" "Child" (id 0) (at 40 10 0) (effects (font (size 1 1))))
(property "Sheetfile" "child.kicad_sch" (id 1) (at 40 10 0) (effects (font (size 1 1))))
(pin "IN1" input (at 40 15 0) (effects (font (size 1 1)))))
)"#,
    )
    .expect("write root");
    let loaded =
        crate::loader::load_schematic_tree(&dir.join("root.kicad_sch")).expect("load tree");
    let project = crate::core::SchematicProject::from_load_result(loaded);
    let diagnostics = crate::erc::run(&project);
    let _ = std::fs::remove_dir_all(&dir);
    assert!(
        diagnostics.iter().any(|d| d.code == "erc-label-dangling"
            && d.path
                .as_ref()
                .is_some_and(|path| path.ends_with("child.kicad_sch"))),
        "pre-error child items must survive: {diagnostics:#?}"
    );
    assert!(
        diagnostics
            .iter()
            .any(|d| d.code == "erc-hier-label-mismatch"),
        "post-error hier label must not survive: {diagnostics:#?}"
    );
}

// Upstream: CONNECTION_GRAPH::ercCheckBusToNetConflicts() uses
// the ERCE_BUS_TO_NET_CONFLICT default message with the marker
// at the first net item; ercCheckBusToBusConflicts() likewise
// uses its default message at the bus label. Native-verified
// with kicad-cli 10.0.0 (junction-joined net wire on a bus).
#[test]
fn upstream_bus_to_net_conflict_marker_at_net_item() {
    use std::env;
    use std::time::{SystemTime, UNIX_EPOCH};
    let path = env::temp_dir().join(format!(
        "ki2_bus_to_net_{}.kicad_sch",
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("clock")
            .as_nanos()
    ));
    std::fs::write(
        &path,
        r#"(kicad_sch (version 20260306) (generator "eeschema") (uuid "74000000-0000-0000-0000-000000000001") (paper "A4")
  (bus (pts (xy 10 10) (xy 50 10)) (stroke (width 0) (type default)) (uuid "74000000-0000-0000-0000-0000000000b1"))
  (wire (pts (xy 30 10) (xy 30 20)) (stroke (width 0) (type default)) (uuid "74000000-0000-0000-0000-0000000000b2"))
  (junction (at 30 10) (diameter 0) (color 0 0 0 0) (uuid "74000000-0000-0000-0000-0000000000d1"))
)"#,
    )
    .expect("write schematic");
    let loaded = crate::loader::load_schematic_tree(&path).expect("load tree");
    let project = crate::core::SchematicProject::from_load_result(loaded);
    let diagnostics = crate::erc::run(&project);
    let _ = std::fs::remove_file(&path);
    let conflicts: Vec<_> = diagnostics
        .iter()
        .filter(|d| d.code == "erc-bus-to-net-conflict")
        .collect();
    assert_eq!(conflicts.len(), 1, "{diagnostics:#?}");
    assert_eq!(
        conflicts[0].message,
        "Invalid connection between bus and net items"
    );
    assert_eq!(conflicts[0].marker_position_iu, Some((300000, 100000)));
    assert!(
        diagnostics
            .iter()
            .all(|d| d.code != "erc-bus-to-bus-conflict"),
        "{diagnostics:#?}"
    );
}

// Upstream: per-symbol instance (value)/(footprint) tokens apply
// directly via SetValueFieldText/SetFootprintFieldText during
// ParseSymbol; modern files (>= 20250318) keep "~" literal.
// Native-verified with kicad-cli 10.0.0 netlist export.
#[test]
fn upstream_per_symbol_instance_value_applies_at_parse() {
    use std::env;
    use std::time::{SystemTime, UNIX_EPOCH};
    let run = |instance_value: &str| -> String {
        let path = env::temp_dir().join(format!(
            "ki2_inst_value_{}.kicad_sch",
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .expect("clock")
                .as_nanos()
        ));
        let sch = format!(
            r##"(kicad_sch (version 20260306) (generator "eeschema") (uuid "74000000-0000-0000-0000-000000000001") (paper "A4")
  (lib_symbols
(symbol "TEST:R"
  (property "Reference" "R" (id 0) (at 0 0 0) (effects (font (size 1 1))))
  (property "Value" "R" (id 1) (at 0 0 0) (effects (font (size 1 1))))
  (symbol "R_1_1"
    (pin passive line (at 5.08 0 0) (length 2.54) (name "1" (effects (font (size 1 1)))) (number "1" (effects (font (size 1 1))))))))
  (symbol (lib_id "TEST:R") (at 20 20 0) (unit 1) (uuid "74000000-0000-0000-0000-0000000000a1")
(property "Reference" "R1" (id 0) (at 20 20 0) (effects (font (size 1 1))))
(property "Value" "seed" (id 1) (at 20 20 0) (effects (font (size 1 1))))
(instances (project "probe" (path "/74000000-0000-0000-0000-000000000001/74000000-0000-0000-0000-0000000000a1" (reference "R1") (unit 1) (value "{instance_value}")))))
)"##
        );
        std::fs::write(&path, sch).expect("write schematic");
        let loaded = crate::loader::load_schematic_tree(&path).expect("load tree");
        let project = crate::core::SchematicProject::from_load_result(loaded);
        let value = project.schematics[0]
            .screen
            .items
            .iter()
            .find_map(|item| match item {
                crate::model::SchItem::Symbol(symbol) => symbol
                    .properties
                    .iter()
                    .find(|property| property.kind == crate::model::PropertyKind::SymbolValue)
                    .map(|property| property.value.clone()),
                _ => None,
            })
            .expect("symbol value");
        let _ = std::fs::remove_file(&path);
        value
    };
    assert_eq!(run("instance-value"), "instance-value");
    assert_eq!(run("~"), "~");
}

// Upstream: qa/tests/eeschema/test_issue18119_bus_hierarchy.cpp
// (BUS1 through OUT_1 to GND via stale bus-member replay).
#[test]
fn upstream_issue18119_bus_hierarchy() {
    let graph = load_graph("tests/upstream/kicad/qa/data/eeschema/issue18119/issue18119.kicad_sch");
    let mut codes: BTreeMap<String, usize> = BTreeMap::new();
    for sg in &graph.subgraphs {
        for bp in &sg.base_pins {
            if let Some(reference) = &bp.reference {
                let key = if reference == "R1" {
                    format!("R1.{}", bp.number.clone().unwrap_or_default())
                } else {
                    reference.clone()
                };
                codes.insert(key, sg.code);
            }
        }
    }
    for expected in ["J1", "J2", "J3", "J4", "R1.1", "#PWR01", "#PWR02"] {
        assert!(
            codes.contains_key(expected),
            "missing {expected}: {codes:?}"
        );
    }
    assert_eq!(codes["J1"], codes["#PWR01"], "J1 should be on VCC");
    assert_eq!(codes["J2"], codes["#PWR02"], "J2 should be on GND");
    assert_eq!(
        codes["J3"], codes["R1.1"],
        "J3 (BUS0) should be on R1.1 via OUT_0"
    );
    assert_eq!(
        codes["J4"], codes["#PWR02"],
        "J4 (BUS1) should be on GND via OUT_1 stale bus-member replay"
    );
}

// Upstream: qa/tests/eeschema/test_issue18299_bus_member_rename.cpp
// (label "b" in test1/test2 sub-sheets share one net through the
// bus {a} member rename stale replay).
#[test]
fn upstream_issue18299_bus_member_rename() {
    let path = std::path::Path::new(
        "tests/upstream/kicad/qa/data/eeschema/issue18299/issue18299.kicad_sch",
    );
    let loaded = crate::loader::load_schematic_tree(path).expect("load fixture");
    let sheet_names: BTreeMap<String, String> = loaded
        .sheet_paths
        .iter()
        .filter_map(|sp| {
            sp.sheet_name
                .as_ref()
                .map(|name| (sp.instance_path.clone(), name.clone()))
        })
        .collect();
    let project = crate::core::SchematicProject::from_load_result(loaded);
    let graph = project.reduced_project_net_graph(false);
    let mut label_codes: BTreeMap<String, usize> = BTreeMap::new();
    for sg in &graph.subgraphs {
        let Some(sheet_name) = sheet_names.get(&sg.sheet_instance_path) else {
            continue;
        };
        if sg
            .label_links
            .iter()
            .any(|link| link.connection.local_name == "b")
        {
            label_codes.insert(format!("{sheet_name}:b"), sg.code);
        }
    }
    assert_eq!(
        label_codes.get("test1:b"),
        label_codes.get("test2:b"),
        "test1:b and test2:b should share a net code: {label_codes:?}"
    );
    assert!(
        label_codes.contains_key("test1:b"),
        "missing test1:b: {label_codes:?}"
    );
}

// Upstream: CONNECTION_GRAPH::processSubGraphs() weak-driver rename
// loop, ported into merge_inputs_from_cache: duplicate weak pin
// default names within one sheet occurrence get numeric suffixes
// (first duplicate renamed, later one keeps the plain name).
#[test]
fn upstream_adapter_weak_rename_suffixes_duplicate_pin_names() {
    let path = std::path::Path::new(
        "tests/upstream/kicad/qa/data/eeschema/netlists/test_multiunit_reannotate_5/test_multiunit_reannotate_5.kicad_sch",
    );
    let loaded = crate::loader::load_schematic_tree(path).expect("load fixture");
    let project = crate::core::SchematicProject::from_load_result(loaded);
    let sch = &project.schematics[0];
    let sheet_path = project
        .sheet_paths
        .iter()
        .find(|p| p.schematic_path == sch.path)
        .expect("root sheet path");
    let inputs = super::ReducedProjectGraphInputs {
        schematics: &project.schematics,
        sheet_paths: &project.sheet_paths,
        project: project.project.as_ref(),
        current_variant: None,
    };
    let screen_index = crate::screen_rtree::ScreenItemIndex::new(&sch.screen);
    let occurrence = super::update_item_connectivity(&inputs, sch, sheet_path, &screen_index, None);
    let built = super::build_item_subgraphs(&occurrence, &|_| true, &|_| false);
    let merged =
        super::merge_inputs_from_cache(&occurrence, &built, sch, sheet_path, &inputs);
    let shorts: std::collections::BTreeSet<String> = merged
        .iter()
        .filter(|sg| !sg.absorbed && !sg.strong_driver)
        .map(|sg| sg.driver_connection.short_name.clone())
        .collect();
    assert!(
        shorts.contains("Net-(U2A-+)") && shorts.contains("Net-(U2A-+)_1"),
        "duplicate weak pin names should be suffixed in adapter output: {shorts:?}"
    );
}

#[test]
fn upstream_connectivity_algo_issue17771_bus_implicit_hierarchy() {
    let graph = load_graph("tests/upstream/kicad/qa/data/eeschema/issue17771/issue1771.kicad_sch");
    // Upstream asserts TP101==TP401 and TP102==TP402 net codes
    // (implicit bus member expansion across hierarchy, issue #17771).
    let mut tp_codes: BTreeMap<String, usize> = BTreeMap::new();
    for (i, sg) in graph.subgraphs.iter().enumerate() {
        if sg.name.contains("BUS") || sg.name.contains("GND") || sg.name.contains("OUT") {
            eprintln!(
                "SG{} name={:?} code={} hier_pins={:?} hier_ports={:?} parent={:?} children={:?}",
                i,
                sg.name,
                sg.code,
                sg.hier_sheet_pins
                    .iter()
                    .map(|p| (
                        p.at,
                        p.connection.local_name.clone(),
                        p.connection.name.clone()
                    ))
                    .collect::<Vec<_>>(),
                sg.hier_ports
                    .iter()
                    .map(|p| (
                        p.at,
                        p.connection.local_name.clone(),
                        p.connection.name.clone()
                    ))
                    .collect::<Vec<_>>(),
                sg.hier_parent_index,
                sg.hier_child_indexes
            );
        }
        for bp in &sg.base_pins {
            if let Some(reference) = &bp.reference {
                if ["TP101", "TP102", "TP401", "TP402"].contains(&reference.as_str()) {
                    tp_codes.insert(reference.clone(), sg.code);
                }
            }
        }
    }
    assert_eq!(tp_codes.len(), 4, "missing test points: {tp_codes:?}");
    assert_eq!(
        tp_codes["TP101"], tp_codes["TP401"],
        "TP101 and TP401 should be on the same net (m.X.Y.Z1)"
    );
    assert_eq!(
        tp_codes["TP102"], tp_codes["TP402"],
        "TP102 and TP402 should be on the same net (m.X.Y.Z2)"
    );
}

// Upstream: qa/tests/eeschema/test_label_bus_connectivity.cpp
// (BOOST_FIXTURE_TEST_CASE LabelNetToBusConnectivity / BusLabelFullRecalculation,
// issue #18605): a label naming a vector bus attached to a bus wire gives the
// wire's connection the full member expansion after Recalculate; while the label
// still names a plain net the bus wire has no members. ki2's batch CLI path always
// runs a full Recalculate, so the post-rename steady state equals the fresh-recalc
// shape asserted here; the incremental SetText-then-Recalculate(false) sequence is
// editor-only. The bus-wire connection state is observed through the subgraph the
// label and wire share (upstream checks SCH_CONNECTION on the wire at the same path).
#[test]
fn upstream_bus_label_gives_connected_bus_wire_its_members() {
    fn build_with_label(
        label_text: &str,
    ) -> (
        std::path::PathBuf,
        std::rc::Rc<crate::connectivity::ReducedProjectNetGraph>,
    ) {
        use std::env;
        use std::time::{SystemTime, UNIX_EPOCH};
        let path = env::temp_dir().join(format!(
            "ki2_label_bus_{}_{}.kicad_sch",
            label_text.replace(['[', ']', '.'], "_"),
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .expect("clock")
                .as_nanos()
        ));
        std::fs::write(
            &path,
            format!(
                r#"(kicad_sch
  (version 20260306)
  (generator "ki2")
  (uuid "73060000-0000-0000-0000-000000000001")
  (paper "A4")
  (bus (pts (xy 0 0) (xy 50 0)))
  (label "{label_text}" (at 25 0 0) (effects (font (size 1 1)))))
"#
            ),
        )
        .expect("write schematic");
        let loaded = crate::loader::load_schematic_tree(&path).expect("load tree");
        let project = crate::core::SchematicProject::from_load_result(loaded);
        let graph = project.reduced_project_net_graph(false);
        (path, graph)
    }

    // Initial state of ::LabelNetToBusConnectivity: plain net name on the bus
    // wire — the shared connection is not a bus and has no members.
    let (path, graph) = build_with_label("test");
    assert!(
        graph
            .subgraphs
            .iter()
            .filter(|sg| sg.name == "/test")
            .all(|sg| sg.resolved_connection.members.is_empty()
                && !crate::connectivity::reduced_connection_is_bus(
                    sg.resolved_connection.connection_type
                )),
        "plain label on bus wire must not produce bus members"
    );
    let _ = std::fs::remove_file(&path);

    // ::LabelNetToBusConnectivity final state: label renamed to "test[0..7]"
    // gives the wire's connection 8 members (test0..test7) after Recalculate.
    let (path, graph) = build_with_label("test[0..7]");
    let subgraph = graph
        .subgraphs
        .iter()
        .find(|sg| sg.name == "/test[0..7]")
        .expect("bus subgraph for test[0..7]");
    assert!(crate::connectivity::reduced_connection_is_bus(
        subgraph.resolved_connection.connection_type
    ));
    let member_names: Vec<&str> = subgraph
        .resolved_connection
        .members
        .iter()
        .map(|member| member.full_local_name.as_str())
        .collect();
    assert_eq!(
        member_names,
        vec![
            "/test0", "/test1", "/test2", "/test3", "/test4", "/test5", "/test6", "/test7"
        ],
        "bus wire should have the 8 members of test[0..7] after the label rename"
    );
    let _ = std::fs::remove_file(&path);

    // ::BusLabelFullRecalculation: label "DATA[0..3]" gives 4 members (DATA0..DATA3).
    let (path, graph) = build_with_label("DATA[0..3]");
    let subgraph = graph
        .subgraphs
        .iter()
        .find(|sg| sg.name == "/DATA[0..3]")
        .expect("bus subgraph for DATA[0..3]");
    let member_names: Vec<&str> = subgraph
        .resolved_connection
        .members
        .iter()
        .map(|member| member.full_local_name.as_str())
        .collect();
    assert_eq!(
        member_names,
        vec!["/DATA0", "/DATA1", "/DATA2", "/DATA3"],
        "bus wire should have the 4 members of DATA[0..3]"
    );
    let _ = std::fs::remove_file(&path);
}
