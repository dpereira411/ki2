mod support;

use ki2::core::SchematicProject;
use ki2::diagnostic::Severity;
use ki2::erc::{check_bus_to_net_conflicts, check_driver_conflicts, check_pin_to_pin, run};
use ki2::loader::load_schematic_tree;
use ki2::netlist::{collect_xml_components, collect_xml_nets};

fn qa_project(relative_path: &str) -> SchematicProject {
    let path = support::upstream_fixture(relative_path);
    let loaded = load_schematic_tree(&path).expect("load the upstream QA project");
    SchematicProject::from_load_result(loaded)
}

fn qa_project_with_numeric_subpart_suffix(
    relative_path: &str,
) -> (SchematicProject, std::path::PathBuf) {
    let source = support::upstream_fixture(relative_path);
    let temporary_dir =
        std::env::temp_dir().join(format!("ki2-subpart-settings-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&temporary_dir).expect("create temporary project directory");
    let schematic_path =
        temporary_dir.join(source.file_name().expect("fixture schematic filename"));
    let project_path = source.with_extension("kicad_pro");
    let project_copy =
        temporary_dir.join(project_path.file_name().expect("fixture project filename"));
    std::fs::copy(&source, &schematic_path).expect("copy upstream schematic fixture");
    std::fs::copy(&project_path, &project_copy).expect("copy upstream project fixture");

    let mut settings: serde_json::Value = serde_json::from_slice(
        &std::fs::read(&project_copy).expect("read copied project settings"),
    )
    .expect("parse copied project settings");
    let schematic_settings = settings
        .get_mut("schematic")
        .and_then(serde_json::Value::as_object_mut)
        .expect("project schematic settings");
    schematic_settings.insert("subpart_first_id".to_string(), serde_json::json!(49));
    schematic_settings.insert("subpart_id_separator".to_string(), serde_json::json!(45));
    std::fs::write(
        &project_copy,
        serde_json::to_vec_pretty(&settings).expect("serialize modified project settings"),
    )
    .expect("write modified project settings");

    let loaded = load_schematic_tree(&schematic_path).expect("load modified upstream QA project");
    (SchematicProject::from_load_result(loaded), temporary_dir)
}

fn net_pins(project: &SchematicProject) -> Vec<(String, Vec<(String, String)>)> {
    collect_xml_nets(project, false)
        .into_iter()
        .map(|net| {
            let mut pins = net
                .nodes
                .into_iter()
                .map(|node| (node.reference, node.pin))
                .collect::<Vec<_>>();
            pins.sort();
            (net.name, pins)
        })
        .collect()
}

#[test]
fn bus_connection_matches_upstream_net_names_and_pin_membership() {
    let project = qa_project("netlists/bus_connection/bus_connection.kicad_sch");
    let actual = net_pins(&project);

    // KiCad 10 XML export of the upstream QA fixture.
    let expected = [("/top.x", "1"), ("/top.y", "2"), ("/top.z", "3")].map(|(name, pin)| {
        (
            name.to_owned(),
            vec![
                ("J1".to_owned(), pin.to_owned()),
                ("J2".to_owned(), pin.to_owned()),
            ],
        )
    });
    assert_eq!(actual, expected);
    let conflicts = check_driver_conflicts(&project);
    assert!(conflicts.is_empty(), "{conflicts:#?}");
}

#[test]
fn reordered_group_bus_preserves_pin_membership() {
    let project = qa_project("netlists/group_bus_matching/group_bus_matching.kicad_sch");
    let expected = [
        ("/SCL", vec![("R1", "1"), ("R3", "1")]),
        ("/SDA", vec![("R2", "1"), ("R4", "1")]),
        (
            "GND",
            vec![("R1", "2"), ("R2", "2"), ("R3", "2"), ("R4", "2")],
        ),
    ]
    .map(|(name, pins)| {
        (
            name.to_owned(),
            pins.into_iter()
                .map(|(reference, pin)| (reference.to_owned(), pin.to_owned()))
                .collect::<Vec<_>>(),
        )
    });
    assert_eq!(net_pins(&project), expected);
}

#[test]
fn bus_entries_keep_overlapping_wire_nets_separate() {
    let project = qa_project("netlists/bus_entries/bus_entries.kicad_sch");
    let expected = [
        ("/D0", "R1", "R3", "1"),
        ("/D1", "R2", "R4", "1"),
        ("Net-(R1-Pad2)", "R1", "R2", "2"),
        ("Net-(R3-Pad2)", "R3", "R4", "2"),
    ]
    .map(|(name, first, second, pin)| {
        (
            name.to_owned(),
            vec![
                (first.to_owned(), pin.to_owned()),
                (second.to_owned(), pin.to_owned()),
            ],
        )
    });
    assert_eq!(net_pins(&project), expected);
    assert!(check_driver_conflicts(&project).is_empty());
    assert!(check_bus_to_net_conflicts(&project).is_empty());
}

#[test]
#[ignore = "requires the installed KiCad symbol and footprint libraries"]
fn unequal_descending_vectors_preserve_pin_membership() {
    let project = qa_project(
        "netlists/weak_vector_bus_disambiguation/weak_vector_bus_disambiguation.kicad_sch",
    );
    let expected = [
        ("/Merge/A1", "R1", "R3", "1"),
        ("/Merge/A2", "R1", "R3", "2"),
        ("/Merge/D1", "R2", "R4", "1"),
        ("/Merge/D2", "R2", "R4", "2"),
    ]
    .map(|(name, first, second, pin)| {
        (
            name.to_owned(),
            vec![
                (first.to_owned(), pin.to_owned()),
                (second.to_owned(), pin.to_owned()),
            ],
        )
    });
    assert_eq!(net_pins(&project), expected);
    assert!(run(&project).is_empty());
}

#[test]
fn legacy_hidden_power_inputs_require_power_drivers() {
    let project = qa_project("netlists/legacy_power/legacy_power.kicad_sch");
    let findings = check_pin_to_pin(&project);
    assert_eq!(findings.len(), 3);
    assert!(
        findings
            .iter()
            .all(|finding| finding.code == "erc-power-pin-not-driven"),
        "{findings:#?}"
    );
}

#[test]
fn hierarchical_no_connect_keeps_root_reference_and_stacked_annotations() {
    let project = qa_project("netlists/test_hier_no_connect/test_hier_no_connect.kicad_sch");
    let nets = collect_xml_nets(&project, false);
    assert_eq!(nets.len(), 9);
    for (name, reference, pintype) in [
        ("/sub1/PIN", "U3", "passive+no_connect"),
        ("unconnected-(U2-PIN-Pad1)", "U2", "passive+no_connect"),
        ("unconnected-(U5-PIN1-Pad1)", "U5", "input"),
        ("unconnected-(U6-PIN-Pad1)", "U6", "passive+no_connect"),
    ] {
        let net = nets
            .iter()
            .find(|net| net.name == name)
            .unwrap_or_else(|| panic!("missing net {name}"));
        let actual: Vec<_> = net
            .nodes
            .iter()
            .map(|node| {
                (
                    node.reference.as_str(),
                    node.pin.as_str(),
                    node.pintype.as_str(),
                )
            })
            .collect();
        assert_eq!(
            actual,
            [(reference, "1", pintype), (reference, "2", pintype)]
        );
    }
}

#[test]
fn unannotated_nodes_on_named_nets_survive_xml_export() {
    let project = qa_project("netlists/issue16915/issue16915.kicad_sch");
    let nets = collect_xml_nets(&project, false);
    assert_eq!(nets.len(), 16);
    for (name, pin) in [("/IN7", "1"), ("/OUT0", "1")] {
        let net = nets
            .iter()
            .find(|net| net.name == name)
            .unwrap_or_else(|| panic!("missing net {name}"));
        assert!(
            net.nodes
                .iter()
                .any(|node| node.reference == "J?" && node.pin == pin)
        );
    }
    assert!(check_pin_to_pin(&project).is_empty());
}

#[test]
#[ignore = "requires the installed KiCad symbol and footprint libraries"]
fn prefixed_alias_members_do_not_trigger_bus_entry_erc() {
    let project = qa_project("netlists/prefix_bus_alias/prefix_bus_alias.kicad_sch");
    let findings = run(&project);
    assert!(findings.is_empty(), "{findings:#?}");
}

#[test]
fn duplicate_placed_unit_references_keep_distinct_pin_nets() {
    let project =
        qa_project("netlists/test_multiunit_reannotate_5/test_multiunit_reannotate_5.kicad_sch");
    let nets = collect_xml_nets(&project, false);
    for name in ["unconnected-(U2A-+-Pad3)", "unconnected-(U2A-+-Pad3)_1"] {
        let net = nets
            .iter()
            .find(|net| net.name == name)
            .unwrap_or_else(|| panic!("missing net {name}"));
        assert_eq!(net.nodes.len(), 1);
        assert_eq!(net.nodes[0].reference, "U2");
        assert_eq!(net.nodes[0].pin, "3");
    }
}

#[test]
fn dynamic_power_names_resolve_per_sheet_instance() {
    let project = qa_project("ERC_dynamic_power_symbol_test.kicad_sch");
    let expected = [
        ("GND", vec![("R201", "1"), ("R301", "1"), ("R401", "1")]),
        ("REF2", vec![("R201", "2")]),
        ("REF3", vec![("R301", "2")]),
        ("REF4", vec![("R401", "2")]),
    ]
    .map(|(name, pins)| {
        (
            name.to_owned(),
            pins.into_iter()
                .map(|(reference, pin)| (reference.to_owned(), pin.to_owned()))
                .collect::<Vec<_>>(),
        )
    });
    assert_eq!(net_pins(&project), expected);
}

#[test]
#[ignore = "requires the installed KiCad power symbol library"]
fn dynamic_power_erc_matches_kicad_findings() {
    let project = qa_project("ERC_dynamic_power_symbol_test.kicad_sch");
    let diagnostics = run(&project);
    let mut actual = diagnostics
        .iter()
        .map(|item| (item.code, item.severity, item.message.as_str()))
        .collect::<Vec<_>>();
    actual.sort_unstable_by_key(|&(code, _, message)| (code, message));
    assert_eq!(
        actual,
        [
            (
                "erc-hier-label-mismatch",
                Severity::Error,
                "Hierarchical label param_subsheet has no matching sheet pin in the parent sheet",
            ),
            (
                "erc-lib-symbol-issues",
                Severity::Warning,
                "The current configuration does not include the symbol library '.Project_Library'",
            ),
            (
                "erc-lib-symbol-issues",
                Severity::Warning,
                "The current configuration does not include the symbol library 'PCM_4ms_Power-symbol'",
            ),
            (
                "erc-lib-symbol-issues",
                Severity::Warning,
                "The current configuration does not include the symbol library 'PCM_4ms_Power-symbol'",
            ),
            (
                "erc-multiple-net-names",
                Severity::Warning,
                "Both REF_NODE and param_subsheet_2 are attached to the same items; REF_NODE will be used in the netlist",
            ),
        ]
    );
}

#[test]
fn unnamed_pin_nets_match_kicad_unit_and_pad_suffixes() {
    let project = qa_project("netlists/component_classes/component_classes.kicad_sch");
    // KiCad 10 XML export. Number-only pin names omit the unit suffix.
    let expected = [
        ("unconnected-(U1-Pad1)", "1"),
        ("unconnected-(U1-Pad7)", "7"),
        ("unconnected-(U1A-+-Pad3)", "3"),
        ("unconnected-(U1A---Pad2)", "2"),
        ("unconnected-(U1B-+-Pad5)", "5"),
        ("unconnected-(U1B---Pad6)", "6"),
        ("unconnected-(U1C-V+-Pad8)", "8"),
        ("unconnected-(U1C-V--Pad4)", "4"),
    ]
    .map(|(name, pin)| (name.to_owned(), vec![("U1".to_owned(), pin.to_owned())]));
    let mut actual = net_pins(&project);
    actual.sort_unstable();
    assert_eq!(actual, expected);
}

// upstream: qa/tests/eeschema/test_netlist_exporter_kicad.cpp cases
//   ComponentClasses / HierarchicalComponentClasses (fixtures
//   component_classes / hierarchical_component_classes under
//   qa/data/eeschema/netlists/, golden .net comparison upstream);
//   expected classes verified against kicad-cli 10.0.0 kicadxml export.
// parity_status: partial
// local_kind: upstream-native
#[test]
fn component_classes_match_kicad_export() {
    let project = qa_project("netlists/component_classes/component_classes.kicad_sch");
    let components = collect_xml_components(&project, false);
    let u1 = components
        .iter()
        .find(|component| component.reference == "U1")
        .expect("U1 component");
    assert_eq!(u1.component_classes, ["Class1", "Class2"]);
}

#[test]
fn hierarchical_component_classes_match_kicad_export() {
    let project = qa_project(
        "netlists/hierarchical_component_classes/hierarchical_component_classes.kicad_sch",
    );
    let components = collect_xml_components(&project, false);
    let classes_of = |reference: &str| {
        components
            .iter()
            .find(|component| component.reference == reference)
            .unwrap_or_else(|| panic!("{reference} component"))
            .component_classes
            .clone()
    };
    assert_eq!(classes_of("R7"), ["CLASS_1"]);
    assert_eq!(classes_of("R8"), ["CLASS_2"]);
    assert_eq!(classes_of("R1"), ["CLASS_1"]);
    assert_eq!(classes_of("R2"), ["CLASS_2"]);
    assert_eq!(classes_of("R3"), ["CLASS_1", "CLASS_3"]);
    assert_eq!(classes_of("R5"), ["CLASS_2", "CLASS_3"]);
    assert_eq!(classes_of("R6"), ["CLASS_1", "CLASS_3"]);
    assert_eq!(classes_of("R4"), ["CLASS_2", "CLASS_3"]);
}

// upstream: qa/tests/eeschema/test_sch_netclass.cpp TestMultiNetclasses
//   (fixture netlists/multinetclasses); assertions ported from the upstream
//   GetEffectiveNetClass expectations to ki2's exported net classes.
// parity_status: partial
// local_kind: upstream-native
#[test]
fn multi_netclasses_match_upstream_effective_classes() {
    let project = qa_project("netlists/multinetclasses/multinetclasses.kicad_sch");
    let classes: std::collections::BTreeMap<String, String> = collect_xml_nets(&project, false)
        .into_iter()
        .map(|net| (net.name, net.class))
        .collect();
    let expected = [
        ("/BUS.SIGNAL", "CLASS2,CLASS1,Default"),
        ("/BUS.A0", "CLASS1,CLASS3,Default"),
        ("/BUS.A1", "CLASS1,Default"),
        ("/BUS.A2", "CLASS1,CLASS4,Default"),
        ("/NET_1", "CLASS2,CLASS3,Default"),
        ("/NET_2", "CLASS_COMPLETE"),
        ("/NET_3", "CLASS_COMPLETE,CLASS3,CLASS4"),
        ("/NET_4", "CLASS_COMPLETE,CLASS3,CLASS4"),
    ];
    for (name, class) in expected {
        assert_eq!(classes.get(name).map(String::as_str), Some(class), "{name}");
    }
}

#[test]
fn multiunit_tstamps_match_kicad_order() {
    let project =
        qa_project("netlists/test_multiunit_reannotate/test_multiunit_reannotate.kicad_sch");
    let components = collect_xml_components(&project, false);
    let stamps = |reference| {
        components
            .iter()
            .find(|component| component.reference == reference)
            .unwrap_or_else(|| panic!("{reference} component"))
            .tstamps
            .clone()
    };
    assert_eq!(
        stamps("U1"),
        [
            "e09508cd-85e8-48bb-9bcb-9bab32279ab6",
            "e0a3a04a-2f9e-4cce-bac0-1a7c08ef4522",
            "4beb5b03-60d3-49da-ad35-51f275a031d5",
        ]
    );
    assert_eq!(
        stamps("U99"),
        [
            "e6c8127f-e282-4128-8744-05f7893bc3ec",
            "db066797-b21c-4c1c-9591-8c7c549f8087",
            "cf058f25-2bad-4c49-a0c4-f059825c427f",
        ]
    );
}

#[test]
fn project_subpart_settings_match_kicad_multiunit_pin_net_names() {
    let (project, temporary_dir) = qa_project_with_numeric_subpart_suffix(
        "netlists/test_multiunit_reannotate_5/test_multiunit_reannotate_5.kicad_sch",
    );
    let nets = net_pins(&project)
        .into_iter()
        .collect::<std::collections::BTreeMap<_, _>>();
    let expected = [
        ("unconnected-(U1-1-+-Pad3)", "U1", "3"),
        ("unconnected-(U1-1---Pad2)", "U1", "2"),
        ("unconnected-(U1-2-+-Pad5)", "U1", "5"),
        ("unconnected-(U1-2-_-Pad6)", "U1", "6"),
        ("unconnected-(U1-3-V+-Pad8)", "U1", "8"),
        ("unconnected-(U1-3-V--Pad4)", "U1", "4"),
        ("unconnected-(U2-1-+-Pad3)", "U2", "3"),
        ("unconnected-(U2-1---Pad2)", "U2", "2"),
        ("unconnected-(U2-2-+-Pad5)", "U2", "5"),
        ("unconnected-(U2-2-_-Pad6)", "U2", "6"),
        ("unconnected-(U2-3-V+-Pad8)", "U2", "8"),
        ("unconnected-(U2-3-V--Pad4)", "U2", "4"),
    ];
    for (name, reference, pin) in expected {
        assert_eq!(
            nets.get(name),
            Some(&vec![(reference.to_string(), pin.to_string())]),
            "native KiCad CLI uses the configured numeric suffix in {name}"
        );
    }
    assert!(nets.keys().all(|name| {
        !name.contains("U1A-") && !name.contains("U1B-") && !name.contains("U1C-")
    }));
    std::fs::remove_dir_all(temporary_dir).expect("remove temporary project directory");
}

#[test]
fn video_tree_loads_all_screens_for_validation() {
    let path = support::upstream_fixture("netlists/video/video.kicad_sch");
    let loaded = load_schematic_tree(&path).expect("load the video hierarchy");
    assert_eq!(loaded.schematics.len(), 8);
}

#[test]
fn video_exports_legacy_power_and_mirrored_pin_nets() {
    // The test harness provides a smaller stack than the main CLI thread.
    let nets = std::thread::Builder::new()
        .stack_size(8 * 1024 * 1024)
        .spawn(|| {
            let project = qa_project("netlists/video/video.kicad_sch");
            net_pins(&project)
                .into_iter()
                .collect::<std::collections::BTreeMap<_, _>>()
        })
        .expect("start video graph worker")
        .join()
        .expect("project video netlist");
    // KiCad 10 XML netlist of the upstream QA fixture.
    assert_eq!(nets.len(), 486);
    assert_eq!(nets["+5V"].len(), 140);
    assert!(nets["+5V"].contains(&("U11".to_owned(), "11".to_owned())));
    assert!(nets["+5F"].contains(&("L3".to_owned(), "2".to_owned())));
    assert!(nets["Net-(U20-VCC)"].contains(&("L2".to_owned(), "2".to_owned())));
    // collect_xml_nets retains KiCad's escaped internal name; the XML exporter
    // unescapes this to `//PCRD`, matching the native KiCad XML output.
    let pcrd = nets.get("/{slash}PCRD").unwrap_or_else(|| {
        panic!(
            "missing escaped PCRD net; similar names: {:?}",
            nets.keys()
                .filter(|name| name.contains("PCRD"))
                .collect::<Vec<_>>()
        )
    });
    assert_eq!(
        pcrd.as_slice(),
        [("RR3", "7"), ("U11", "72"), ("U23", "46"), ("U24", "133")]
            .map(|(reference, pin)| (reference.to_owned(), pin.to_owned()))
            .as_slice()
    );
}

// upstream: qa/tests/eeschema/test_netlist_exporter_kicad.cpp ::Issue14818
// (fixture netlists/issue14818). The fixture has no .kicad_pro, so it sits
// outside the tests/compare_netlists.py corpus glob; the expected net is the
// bundled golden issue14818.net (Eeschema 7.0.7). ki2's full kicadsexpr
// export is byte-identical to kicad-cli 10.0.0 on this fixture modulo
// date/tool/source (native probe, see TEST_PARITY.md).
#[test]
fn issue14818_golden_net_membership_matches_export() {
    let project = qa_project("netlists/issue14818/issue14818.kicad_sch");
    let nets = net_pins(&project)
        .into_iter()
        .collect::<std::collections::BTreeMap<_, _>>();

    assert_eq!(
        nets.get("GND"),
        Some(&vec![("TP1".to_owned(), "1".to_owned())])
    );
}

// upstream: qa/tests/eeschema/test_netlist_exporter_kicad.cpp ::Issue16003
// (fixture netlists/issue16003, no .kicad_pro so outside the corpus glob);
// expected nets are the bundled golden issue16003.net (Eeschema 7.0.7):
// local labels aaa/bbb in three same-name subsheets join R1/R2 pins.
// ki2's full kicadsexpr export is byte-identical to kicad-cli 10.0.0 on
// this fixture modulo date/tool/source (native probe, see TEST_PARITY.md).
#[test]
fn issue16003_golden_net_membership_matches_export() {
    let project = qa_project("netlists/issue16003/issue16003.kicad_sch");
    let nets = net_pins(&project)
        .into_iter()
        .collect::<std::collections::BTreeMap<_, _>>();

    assert_eq!(
        nets.get("aaa"),
        Some(&vec![
            ("R1".to_owned(), "1".to_owned()),
            ("R2".to_owned(), "1".to_owned())
        ])
    );
    assert_eq!(
        nets.get("bbb"),
        Some(&vec![
            ("R1".to_owned(), "2".to_owned()),
            ("R2".to_owned(), "2".to_owned())
        ])
    );
}
