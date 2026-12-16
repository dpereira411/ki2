#[allow(unused_imports)]
use super::*;
#[allow(unused_imports)]
use crate::connectivity::*;

#[test]
fn live_pin_not_connected_candidates_read_live_pin_owner() {
    let connection = test_net_connection("unconnected-(R1-Pad1)", "Pad1", "Pad1", "");
    let mut subgraph = test_net_subgraph(1, connection.clone(), Vec::new(), "");
    subgraph.base_pins.push(test_base_pin(
        "",
        "sym",
        PointKey(10, 20),
        "1",
        "input",
        connection,
    ));
    let graph = test_graph_with_live_subgraphs(vec![subgraph]);
    let label_name_caches = ReducedProjectLabelNameCaches {
        global_names: BTreeSet::new(),
        local_names_by_sheet: BTreeMap::new(),
    };

    let candidates = reduced_project_pin_not_connected_candidates(&graph, &label_name_caches);

    assert_eq!(candidates.len(), 1);
    assert_eq!(
        candidates[0].pin_schematic_path,
        std::path::PathBuf::from("root.kicad_sch")
    );
}

#[test]
fn live_pin_not_connected_candidates_honor_same_name_no_connect_sibling() {
    let connection = test_net_connection("unconnected-(R1-Pad1)", "Pad1", "Pad1", "");
    let mut pin_subgraph = test_net_subgraph(1, connection.clone(), Vec::new(), "");
    pin_subgraph.base_pins.push(test_base_pin(
        "",
        "sym",
        PointKey(10, 20),
        "1",
        "input",
        connection.clone(),
    ));

    let mut nc_subgraph = test_net_subgraph(2, connection, Vec::new(), "");
    nc_subgraph.has_no_connect = true;
    nc_subgraph.no_connect_points.push(ReducedNoConnectPoint {
        schematic_path: std::path::PathBuf::from("root.kicad_sch"),
        at: PointKey(30, 40),
    });
    let graph = test_graph_with_live_subgraphs(vec![pin_subgraph, nc_subgraph]);
    let label_name_caches = ReducedProjectLabelNameCaches {
        global_names: BTreeSet::new(),
        local_names_by_sheet: BTreeMap::new(),
    };

    let candidates = reduced_project_pin_not_connected_candidates(&graph, &label_name_caches);

    assert!(candidates.is_empty());
}

#[test]
fn reduced_pin_not_connected_candidates_honor_ranked_same_name_no_connect_sibling() {
    let connection = test_net_connection("unconnected-(R1-Pad1)", "Pad1", "Pad1", "");
    let mut pin_subgraph = test_net_subgraph(1, connection.clone(), Vec::new(), "");
    pin_subgraph.base_pins.push(test_base_pin(
        "",
        "sym",
        PointKey(10, 20),
        "1",
        "input",
        connection.clone(),
    ));

    let mut nc_subgraph = test_net_subgraph(
        2,
        test_net_connection("/STALE", "STALE", "/STALE", ""),
        vec![ReducedProjectStrongDriver {
            kind: ReducedProjectDriverKind::Label,
            priority: crate::connectivity::reduced_local_label_driver_priority(),
            connection: connection,
            identity: None,
        }],
        "",
    );
    nc_subgraph.has_no_connect = true;
    nc_subgraph.no_connect_points.push(ReducedNoConnectPoint {
        schematic_path: std::path::PathBuf::from("root.kicad_sch"),
        at: PointKey(30, 40),
    });
    nc_subgraph.chosen_driver_index = None;

    let graph = ReducedProjectNetGraph {
        subgraphs: vec![pin_subgraph, nc_subgraph],
        live_subgraphs: Vec::new(),
        dangling_directive_label_links: Vec::new(),
        four_way_junction_points: Vec::new(),
        junction_endpoints: BTreeMap::new(),
        nc_pin_connected_points: BTreeMap::new(),
        named_label_entries: Vec::new(),
        live_wire_items_by_path: BTreeMap::new(),
        live_bus_items_by_path: BTreeMap::new(),
        label_name_caches: ReducedProjectLabelNameCaches::default(),
        live_point_subgraph_identities: BTreeMap::new(),
        live_sheet_pin_subgraph_identities: BTreeMap::new(),
        live_item_subgraph_identities: BTreeMap::new(),
        live_handle_positions: BTreeMap::new(),
        live_label_subgraph_identities: BTreeMap::new(),
        live_no_connect_subgraph_identities: BTreeMap::new(),
        live_symbol_pin_identities: crate::connectivity::LiveSymbolPinIdentities::default(),
        live_bus_entry_identities: crate::connectivity::LiveBusEntryIdentities::default(),
        live_bus_connection_owners_by_ptr: BTreeMap::new(),
        live_base_pin_points: std::collections::BTreeMap::new(),
        live_hierarchy_parents: crate::connectivity::LiveHierarchyParentMap::default(),
        reduced_hier_child_index_map: std::collections::BTreeMap::new(),
        reduced_base_pin_points: std::collections::BTreeMap::new(),
        live_subgraphs_by_name: std::collections::BTreeMap::new(),
        live_subgraphs_by_sheet_and_name: std::collections::BTreeMap::new(),
        live_run_erc_handles: Vec::new(),
        live_creation_ranks: std::collections::BTreeMap::new(),
        live_handles_by_instance: std::collections::BTreeMap::new(),
        subgraphs_by_name: BTreeMap::from([("unconnected-(R1-Pad1)".to_string(), vec![0, 1])]),
        subgraphs_by_sheet_and_name: BTreeMap::from([
            (
                String::new(),
                BTreeMap::from([
                    ("unconnected-(R1-Pad1)".to_string(), vec![0, 1]),
                ]),
            ),
        ]),
        symbol_pins_by_symbol: BTreeMap::new(),
        projected_symbol_pin_inventories: Vec::new(),
        pin_subgraph_identities: BTreeMap::new(),
        pin_subgraph_identities_by_location: BTreeMap::new(),
        point_subgraph_identities: BTreeMap::new(),
        label_subgraph_identities: BTreeMap::new(),
        no_connect_subgraph_identities: BTreeMap::new(),
        sheet_pin_subgraph_identities: BTreeMap::new(),
        connected_items: ConnectedItemsCache::default(),
    };
    let label_name_caches = ReducedProjectLabelNameCaches {
        global_names: BTreeSet::new(),
        local_names_by_sheet: BTreeMap::new(),
    };

    let candidates = reduced_project_pin_not_connected_candidates(&graph, &label_name_caches);

    assert!(candidates.is_empty());
}

#[test]
fn reduced_pin_not_connected_candidates_honor_cross_sheet_no_connect_sibling() {
    let connection_a = test_net_connection("unconnected-(R1-Pad1)", "Pad1", "Pad1", "/a");
    let connection_b = test_net_connection("unconnected-(R1-Pad1)", "Pad1", "Pad1", "/b");
    let mut pin_subgraph = test_net_subgraph(1, connection_a.clone(), Vec::new(), "/a");
    pin_subgraph.base_pins.push(test_base_pin(
        "/a",
        "sym",
        PointKey(10, 20),
        "1",
        "input",
        connection_a,
    ));

    let mut nc_subgraph = test_net_subgraph(2, connection_b, Vec::new(), "/b");
    nc_subgraph.has_no_connect = true;
    nc_subgraph.no_connect_points.push(ReducedNoConnectPoint {
        schematic_path: std::path::PathBuf::from("other.kicad_sch"),
        at: PointKey(30, 40),
    });
    let graph = ReducedProjectNetGraph {
        subgraphs: vec![pin_subgraph, nc_subgraph],
        live_subgraphs: Vec::new(),
        dangling_directive_label_links: Vec::new(),
        four_way_junction_points: Vec::new(),
        junction_endpoints: BTreeMap::new(),
        nc_pin_connected_points: BTreeMap::new(),
        named_label_entries: Vec::new(),
        live_wire_items_by_path: BTreeMap::new(),
        live_bus_items_by_path: BTreeMap::new(),
        label_name_caches: ReducedProjectLabelNameCaches::default(),
        live_point_subgraph_identities: BTreeMap::new(),
        live_sheet_pin_subgraph_identities: BTreeMap::new(),
        live_item_subgraph_identities: BTreeMap::new(),
        live_handle_positions: BTreeMap::new(),
        live_label_subgraph_identities: BTreeMap::new(),
        live_no_connect_subgraph_identities: BTreeMap::new(),
        live_symbol_pin_identities: crate::connectivity::LiveSymbolPinIdentities::default(),
        live_bus_entry_identities: crate::connectivity::LiveBusEntryIdentities::default(),
        live_bus_connection_owners_by_ptr: BTreeMap::new(),
        live_base_pin_points: std::collections::BTreeMap::new(),
        live_hierarchy_parents: crate::connectivity::LiveHierarchyParentMap::default(),
        reduced_hier_child_index_map: std::collections::BTreeMap::new(),
        reduced_base_pin_points: std::collections::BTreeMap::new(),
        live_subgraphs_by_name: std::collections::BTreeMap::new(),
        live_subgraphs_by_sheet_and_name: std::collections::BTreeMap::new(),
        live_run_erc_handles: Vec::new(),
        live_creation_ranks: std::collections::BTreeMap::new(),
        live_handles_by_instance: std::collections::BTreeMap::new(),
        subgraphs_by_name: BTreeMap::from([("unconnected-(R1-Pad1)".to_string(), vec![0, 1])]),
        subgraphs_by_sheet_and_name: BTreeMap::from([
            (
                "/a".to_string(),
                BTreeMap::from([
                    ("unconnected-(R1-Pad1)".to_string(), vec![0]),
                ]),
            ),
            (
                "/b".to_string(),
                BTreeMap::from([
                    ("unconnected-(R1-Pad1)".to_string(), vec![1]),
                ]),
            ),
        ]),
        symbol_pins_by_symbol: BTreeMap::new(),
        projected_symbol_pin_inventories: Vec::new(),
        pin_subgraph_identities: BTreeMap::new(),
        pin_subgraph_identities_by_location: BTreeMap::new(),
        point_subgraph_identities: BTreeMap::new(),
        label_subgraph_identities: BTreeMap::new(),
        no_connect_subgraph_identities: BTreeMap::new(),
        sheet_pin_subgraph_identities: BTreeMap::new(),
        connected_items: ConnectedItemsCache::default(),
    };
    let label_name_caches = ReducedProjectLabelNameCaches {
        global_names: BTreeSet::new(),
        local_names_by_sheet: BTreeMap::new(),
    };

    let candidates = reduced_project_pin_not_connected_candidates(&graph, &label_name_caches);

    assert!(candidates.is_empty());
}

#[test]
fn live_pin_not_connected_candidates_honor_cross_sheet_no_connect_sibling() {
    let connection_a = test_net_connection("unconnected-(R1-Pad1)", "Pad1", "Pad1", "/a");
    let connection_b = test_net_connection("unconnected-(R1-Pad1)", "Pad1", "Pad1", "/b");
    let mut pin_subgraph = test_net_subgraph(1, connection_a.clone(), Vec::new(), "/a");
    pin_subgraph.base_pins.push(test_base_pin(
        "/a",
        "sym",
        PointKey(10, 20),
        "1",
        "input",
        connection_a,
    ));

    let mut nc_subgraph = test_net_subgraph(2, connection_b, Vec::new(), "/b");
    nc_subgraph.has_no_connect = true;
    nc_subgraph.no_connect_points.push(ReducedNoConnectPoint {
        schematic_path: std::path::PathBuf::from("other.kicad_sch"),
        at: PointKey(30, 40),
    });
    let graph = test_graph_with_live_subgraphs(vec![pin_subgraph, nc_subgraph]);
    let label_name_caches = ReducedProjectLabelNameCaches {
        global_names: BTreeSet::new(),
        local_names_by_sheet: BTreeMap::new(),
    };

    let candidates = reduced_project_pin_not_connected_candidates(&graph, &label_name_caches);

    assert!(candidates.is_empty());
}

#[test]
fn reduced_pin_not_connected_candidates_keep_both_isolated_power_symbol_pins() {
    let mut subgraph = test_net_subgraph(
        1,
        test_net_connection("VCC", "VCC", "/VCC", ""),
        Vec::new(),
        "",
    );
    subgraph.base_pins.push(ReducedProjectBasePin {
        schematic_path: std::path::PathBuf::from("root.kicad_sch"),
        key: ReducedNetBasePinKey {
            sheet_instance_path: String::new(),
            symbol_uuid: Some("pwr".to_string()),
            at: PointKey(0, 0),
            name: Some("1".to_string()),
            number: Some("1".to_string()),
        },
        reference: Some("#PWR1".to_string()),
        number: Some("1".to_string()),
        electrical_type: Some("power_in".to_string()),
        visible: true,
        is_power_symbol: true,
        connection: test_net_connection("VCC", "VCC", "/VCC", ""),
        driver_connection: test_net_connection("VCC", "VCC", "/VCC", ""),
        preserve_local_name_on_refresh: false,
    });
    subgraph.base_pins.push(ReducedProjectBasePin {
        schematic_path: std::path::PathBuf::from("root.kicad_sch"),
        key: ReducedNetBasePinKey {
            sheet_instance_path: String::new(),
            symbol_uuid: Some("pwr".to_string()),
            at: PointKey(10, 0),
            name: Some("2".to_string()),
            number: Some("2".to_string()),
        },
        reference: Some("#PWR1".to_string()),
        number: Some("2".to_string()),
        electrical_type: Some("power_in".to_string()),
        visible: true,
        is_power_symbol: true,
        connection: test_net_connection("VCC", "VCC", "/VCC", ""),
        driver_connection: test_net_connection("VCC", "VCC", "/VCC", ""),
        preserve_local_name_on_refresh: false,
    });
    let graph = ReducedProjectNetGraph {
        subgraphs: vec![subgraph],
        live_subgraphs: Vec::new(),
        dangling_directive_label_links: Vec::new(),
        four_way_junction_points: Vec::new(),
        junction_endpoints: BTreeMap::new(),
        nc_pin_connected_points: BTreeMap::new(),
        named_label_entries: Vec::new(),
        live_wire_items_by_path: BTreeMap::new(),
        live_bus_items_by_path: BTreeMap::new(),
        label_name_caches: ReducedProjectLabelNameCaches::default(),
        live_point_subgraph_identities: BTreeMap::new(),
        live_sheet_pin_subgraph_identities: BTreeMap::new(),
        live_item_subgraph_identities: BTreeMap::new(),
        live_handle_positions: BTreeMap::new(),
        live_label_subgraph_identities: BTreeMap::new(),
        live_no_connect_subgraph_identities: BTreeMap::new(),
        live_symbol_pin_identities: crate::connectivity::LiveSymbolPinIdentities::default(),
        live_bus_entry_identities: crate::connectivity::LiveBusEntryIdentities::default(),
        live_bus_connection_owners_by_ptr: BTreeMap::new(),
        live_base_pin_points: std::collections::BTreeMap::new(),
        live_hierarchy_parents: crate::connectivity::LiveHierarchyParentMap::default(),
        reduced_hier_child_index_map: std::collections::BTreeMap::new(),
        reduced_base_pin_points: std::collections::BTreeMap::new(),
        live_subgraphs_by_name: std::collections::BTreeMap::new(),
        live_subgraphs_by_sheet_and_name: std::collections::BTreeMap::new(),
        live_run_erc_handles: Vec::new(),
        live_creation_ranks: std::collections::BTreeMap::new(),
        live_handles_by_instance: std::collections::BTreeMap::new(),
        subgraphs_by_name: BTreeMap::new(),
        subgraphs_by_sheet_and_name: BTreeMap::new(),
        symbol_pins_by_symbol: BTreeMap::new(),
        projected_symbol_pin_inventories: Vec::new(),
        pin_subgraph_identities: BTreeMap::new(),
        pin_subgraph_identities_by_location: BTreeMap::new(),
        point_subgraph_identities: BTreeMap::new(),
        label_subgraph_identities: BTreeMap::new(),
        no_connect_subgraph_identities: BTreeMap::new(),
        sheet_pin_subgraph_identities: BTreeMap::new(),
        connected_items: ConnectedItemsCache::default(),
    };
    let label_name_caches = ReducedProjectLabelNameCaches {
        global_names: BTreeSet::new(),
        local_names_by_sheet: BTreeMap::new(),
    };

    let candidates = reduced_project_pin_not_connected_candidates(&graph, &label_name_caches);

    assert_eq!(candidates.len(), 2);
}

#[test]
fn live_pin_not_connected_candidates_keep_both_isolated_power_symbol_pins() {
    let mut subgraph = test_net_subgraph(
        1,
        test_net_connection("VCC", "VCC", "/VCC", ""),
        Vec::new(),
        "",
    );
    subgraph.base_pins.push(ReducedProjectBasePin {
        schematic_path: std::path::PathBuf::from("root.kicad_sch"),
        key: ReducedNetBasePinKey {
            sheet_instance_path: String::new(),
            symbol_uuid: Some("pwr".to_string()),
            at: PointKey(0, 0),
            name: Some("1".to_string()),
            number: Some("1".to_string()),
        },
        reference: Some("#PWR1".to_string()),
        number: Some("1".to_string()),
        electrical_type: Some("power_in".to_string()),
        visible: true,
        is_power_symbol: true,
        connection: test_net_connection("VCC", "VCC", "/VCC", ""),
        driver_connection: test_net_connection("VCC", "VCC", "/VCC", ""),
        preserve_local_name_on_refresh: false,
    });
    subgraph.base_pins.push(ReducedProjectBasePin {
        schematic_path: std::path::PathBuf::from("root.kicad_sch"),
        key: ReducedNetBasePinKey {
            sheet_instance_path: String::new(),
            symbol_uuid: Some("pwr".to_string()),
            at: PointKey(10, 0),
            name: Some("2".to_string()),
            number: Some("2".to_string()),
        },
        reference: Some("#PWR1".to_string()),
        number: Some("2".to_string()),
        electrical_type: Some("power_in".to_string()),
        visible: true,
        is_power_symbol: true,
        connection: test_net_connection("VCC", "VCC", "/VCC", ""),
        driver_connection: test_net_connection("VCC", "VCC", "/VCC", ""),
        preserve_local_name_on_refresh: false,
    });
    let graph = test_graph_with_live_subgraphs(vec![subgraph]);
    let label_name_caches = ReducedProjectLabelNameCaches {
        global_names: BTreeSet::new(),
        local_names_by_sheet: BTreeMap::new(),
    };

    let candidates = reduced_project_pin_not_connected_candidates(&graph, &label_name_caches);

    assert_eq!(candidates.len(), 2);
}

#[test]
fn live_label_connectivity_subgraphs_aggregate_same_name_pin_counts() {
    let connection = test_net_connection("/SIG", "SIG", "/SIG", "");
    let mut label_subgraph = test_net_subgraph(1, connection.clone(), Vec::new(), "");
    label_subgraph.label_links.push(ReducedLabelLink {
        schematic_path: std::path::PathBuf::from("root.kicad_sch"),
        source_item_index: 0,
        label_uuid: None,
        at: PointKey(1, 2),
        kind: LabelKind::Local,
        dangling: false,
        non_endpoint_wire_segment_count: 0,
        connection: connection.clone(),
    });
    label_subgraph.base_pins.push(test_base_pin(
        "",
        "sym-a",
        PointKey(10, 20),
        "1",
        "input",
        connection.clone(),
    ));

    let mut same_name_subgraph = test_net_subgraph(2, connection.clone(), Vec::new(), "");
    same_name_subgraph.base_pins.push(test_base_pin(
        "",
        "sym-b",
        PointKey(30, 40),
        "1",
        "input",
        connection,
    ));

    let graph = test_graph_with_live_subgraphs(vec![label_subgraph, same_name_subgraph]);
    let label_subgraphs = reduced_project_label_connectivity_subgraphs(&graph);

    assert_eq!(label_subgraphs.len(), 1);
    assert_eq!(label_subgraphs[0].all_pins, 2);
    assert_eq!(label_subgraphs[0].local_pins, 2);
    assert_eq!(label_subgraphs[0].label_links.len(), 1);
    assert_eq!(label_subgraphs[0].label_links[0].connection.name, "/SIG");
}

#[test]
fn label_connectivity_diagnostics_are_decided_by_live_graph_owner() {
    let single_connection = test_net_connection("/SINGLE", "SINGLE", "/SINGLE", "");
    let mut single = test_net_subgraph(1, single_connection.clone(), Vec::new(), "");
    single.label_links.push(ReducedLabelLink {
        schematic_path: std::path::PathBuf::from("single.kicad_sch"),
        source_item_index: 0,
        label_uuid: None,
        at: PointKey(1, 1),
        kind: LabelKind::Global,
        dangling: false,
        non_endpoint_wire_segment_count: 0,
        connection: single_connection.clone(),
    });
    single.base_pins.push(test_base_pin(
        "",
        "single-symbol",
        PointKey(2, 2),
        "1",
        "input",
        single_connection,
    ));

    let dangling_connection = test_net_connection("", "DANGLING", "DANGLING", "");
    let mut dangling = test_net_subgraph(2, dangling_connection.clone(), Vec::new(), "");
    dangling.label_links.push(ReducedLabelLink {
        schematic_path: std::path::PathBuf::from("dangling.kicad_sch"),
        source_item_index: 0,
        label_uuid: None,
        at: PointKey(3, 3),
        kind: LabelKind::Local,
        dangling: true,
        non_endpoint_wire_segment_count: 0,
        connection: dangling_connection,
    });

    let graph = test_graph_with_live_subgraphs(vec![single, dangling]);
    let diagnostics = reduced_project_label_connectivity_diagnostics(&graph);

    assert_eq!(diagnostics.len(), 2);
    assert_eq!(
        diagnostics[0].kind,
        ReducedProjectLabelConnectivityDiagnosticKind::SinglePin
    );
    assert_eq!(
        diagnostics[0].diagnostic_path,
        std::path::PathBuf::from("single.kicad_sch")
    );
    assert_eq!(
        diagnostics[1].kind,
        ReducedProjectLabelConnectivityDiagnosticKind::NotConnected
    );
    assert_eq!(
        diagnostics[1].diagnostic_path,
        std::path::PathBuf::from("dangling.kicad_sch")
    );
}

#[test]
fn live_label_connectivity_subgraphs_aggregate_ranked_primary_name_when_chosen_missing() {
    let connection = test_net_connection("/SIG", "SIG", "/SIG", "");
    let mut label_subgraph = test_net_subgraph(1, connection.clone(), Vec::new(), "");
    label_subgraph.label_links.push(ReducedLabelLink {
        schematic_path: std::path::PathBuf::from("root.kicad_sch"),
        source_item_index: 0,
        label_uuid: None,
        at: PointKey(1, 2),
        kind: LabelKind::Local,
        dangling: false,
        non_endpoint_wire_segment_count: 0,
        connection: connection.clone(),
    });
    label_subgraph.base_pins.push(test_base_pin(
        "",
        "sym-a",
        PointKey(10, 20),
        "1",
        "input",
        connection,
    ));

    let mut same_name_subgraph = test_net_subgraph(
        2,
        test_net_connection("/STALE", "STALE", "/STALE", ""),
        vec![ReducedProjectStrongDriver {
            kind: ReducedProjectDriverKind::Label,
            priority: crate::connectivity::reduced_hierarchical_label_driver_priority(),
            connection: test_net_connection("/SIG", "SIG", "/SIG", ""),
            identity: None,
        }],
        "",
    );
    same_name_subgraph.base_pins.push(test_base_pin(
        "",
        "sym-b",
        PointKey(30, 40),
        "1",
        "input",
        test_net_connection("/STALE", "STALE", "/STALE", ""),
    ));

    let graph = test_graph_with_live_subgraphs(vec![label_subgraph, same_name_subgraph]);
    graph.live_subgraphs[1].borrow_mut().chosen_driver = None;
    let label_subgraphs = reduced_project_label_connectivity_subgraphs(&graph);

    assert_eq!(label_subgraphs.len(), 1);
    assert_eq!(label_subgraphs[0].all_pins, 2);
    assert_eq!(label_subgraphs[0].local_pins, 2);
}

#[test]
fn reduced_label_connectivity_subgraphs_aggregate_ranked_primary_name_when_chosen_missing() {
    let connection = test_net_connection("/SIG", "SIG", "/SIG", "");
    let mut label_subgraph = test_net_subgraph(1, connection.clone(), Vec::new(), "");
    label_subgraph.label_links.push(ReducedLabelLink {
        schematic_path: std::path::PathBuf::from("root.kicad_sch"),
        source_item_index: 0,
        label_uuid: None,
        at: PointKey(1, 2),
        kind: LabelKind::Local,
        dangling: false,
        non_endpoint_wire_segment_count: 0,
        connection: connection.clone(),
    });
    label_subgraph.base_pins.push(test_base_pin(
        "",
        "sym-a",
        PointKey(10, 20),
        "1",
        "input",
        connection,
    ));

    let mut same_name_subgraph = test_net_subgraph(
        2,
        test_net_connection("/STALE", "STALE", "/STALE", ""),
        vec![ReducedProjectStrongDriver {
            kind: ReducedProjectDriverKind::Label,
            priority: crate::connectivity::reduced_hierarchical_label_driver_priority(),
            connection: test_net_connection("/SIG", "SIG", "/SIG", ""),
            identity: None,
        }],
        "",
    );
    same_name_subgraph.base_pins.push(test_base_pin(
        "",
        "sym-b",
        PointKey(30, 40),
        "1",
        "input",
        test_net_connection("/STALE", "STALE", "/STALE", ""),
    ));
    same_name_subgraph.chosen_driver_index = None;

    let graph = ReducedProjectNetGraph {
        subgraphs: vec![label_subgraph, same_name_subgraph],
        live_subgraphs: Vec::new(),
        dangling_directive_label_links: Vec::new(),
        four_way_junction_points: Vec::new(),
        junction_endpoints: BTreeMap::new(),
        nc_pin_connected_points: BTreeMap::new(),
        named_label_entries: Vec::new(),
        live_wire_items_by_path: BTreeMap::new(),
        live_bus_items_by_path: BTreeMap::new(),
        label_name_caches: ReducedProjectLabelNameCaches::default(),
        live_point_subgraph_identities: BTreeMap::new(),
        live_sheet_pin_subgraph_identities: BTreeMap::new(),
        live_item_subgraph_identities: BTreeMap::new(),
        live_handle_positions: BTreeMap::new(),
        live_label_subgraph_identities: BTreeMap::new(),
        live_no_connect_subgraph_identities: BTreeMap::new(),
        live_symbol_pin_identities: crate::connectivity::LiveSymbolPinIdentities::default(),
        live_bus_entry_identities: crate::connectivity::LiveBusEntryIdentities::default(),
        live_bus_connection_owners_by_ptr: BTreeMap::new(),
        live_base_pin_points: std::collections::BTreeMap::new(),
        live_hierarchy_parents: crate::connectivity::LiveHierarchyParentMap::default(),
        reduced_hier_child_index_map: std::collections::BTreeMap::new(),
        reduced_base_pin_points: std::collections::BTreeMap::new(),
        live_subgraphs_by_name: std::collections::BTreeMap::new(),
        live_subgraphs_by_sheet_and_name: std::collections::BTreeMap::new(),
        live_run_erc_handles: Vec::new(),
        live_creation_ranks: std::collections::BTreeMap::new(),
        live_handles_by_instance: std::collections::BTreeMap::new(),
        subgraphs_by_name: BTreeMap::from([("/SIG".to_string(), vec![0, 1])]),
        subgraphs_by_sheet_and_name: BTreeMap::from([
            (
                String::new(),
                BTreeMap::from([
                    ("/SIG".to_string(), vec![0, 1]),
                ]),
            ),
        ]),
        symbol_pins_by_symbol: BTreeMap::new(),
        projected_symbol_pin_inventories: Vec::new(),
        pin_subgraph_identities: BTreeMap::new(),
        pin_subgraph_identities_by_location: BTreeMap::new(),
        point_subgraph_identities: BTreeMap::new(),
        label_subgraph_identities: BTreeMap::new(),
        no_connect_subgraph_identities: BTreeMap::new(),
        sheet_pin_subgraph_identities: BTreeMap::new(),
        connected_items: ConnectedItemsCache::default(),
    };
    let label_subgraphs = reduced_project_label_connectivity_subgraphs(&graph);

    assert_eq!(label_subgraphs.len(), 1);
    assert_eq!(label_subgraphs[0].all_pins, 2);
    assert_eq!(label_subgraphs[0].local_pins, 2);
}

#[test]
fn live_label_connectivity_subgraphs_inherit_no_connect_from_bus_parent() {
    let child_connection = test_net_connection("/child/SIG", "SIG", "/child/SIG", "/child");
    let mut label_subgraph =
        test_net_subgraph(1, child_connection.clone(), Vec::new(), "/child");
    label_subgraph.label_links.push(ReducedLabelLink {
        schematic_path: std::path::PathBuf::from("child.kicad_sch"),
        source_item_index: 0,
        label_uuid: None,
        at: PointKey(1, 2),
        kind: LabelKind::Local,
        dangling: false,
        non_endpoint_wire_segment_count: 0,
        connection: child_connection,
    });
    label_subgraph.bus_parent_indexes.push(1);
    label_subgraph
        .bus_parent_links
        .push(ReducedProjectBusNeighborLink {
            member: test_bus_member("BUS", "BUS", "/BUS"),
            subgraph_index: 1,
        });
    label_subgraph.hier_ports.push(ReducedHierPortLink {
        schematic_path: std::path::PathBuf::from("child.kicad_sch"),
        at: PointKey(5, 6),
        connection: test_net_connection("/SIG", "SIG", "/SIG", ""),
    });
    label_subgraph.hier_ports.push(ReducedHierPortLink {
        schematic_path: std::path::PathBuf::from("child.kicad_sch"),
        at: PointKey(5, 6),
        connection: test_net_connection("/SIG", "SIG", "/SIG", ""),
    });

    let mut parent_subgraph = test_net_subgraph(
        2,
        test_net_connection("/BUS", "BUS", "/BUS", ""),
        Vec::new(),
        "",
    );
    parent_subgraph.has_no_connect = true;

    let graph = test_graph_with_live_subgraphs(vec![label_subgraph, parent_subgraph]);
    let label_subgraphs = reduced_project_label_connectivity_subgraphs(&graph);

    assert_eq!(label_subgraphs.len(), 1);
    assert!(label_subgraphs[0].has_no_connect);
}

#[test]
fn live_label_connectivity_subgraphs_inherit_no_connect_from_additional_hierarchy_parent() {
    let child_connection = test_net_connection("/child/SIG", "SIG", "/child/SIG", "/child");
    let mut label_subgraph =
        test_net_subgraph(1, child_connection.clone(), Vec::new(), "/child");
    label_subgraph.label_links.push(ReducedLabelLink {
        schematic_path: std::path::PathBuf::from("child.kicad_sch"),
        source_item_index: 0,
        label_uuid: None,
        at: PointKey(1, 2),
        kind: LabelKind::Local,
        dangling: false,
        non_endpoint_wire_segment_count: 0,
        connection: child_connection,
    });
    label_subgraph.bus_parent_indexes.push(1);
    label_subgraph
        .bus_parent_links
        .push(ReducedProjectBusNeighborLink {
            member: test_bus_member("BUS", "BUS", "/BUS"),
            subgraph_index: 1,
        });

    let mut bus_parent = test_net_subgraph(
        2,
        test_net_connection("/BUS", "BUS", "/BUS", ""),
        Vec::new(),
        "",
    );
    bus_parent.hier_parent_index = Some(2);
    bus_parent.hier_ports.push(ReducedHierPortLink {
        schematic_path: std::path::PathBuf::from("root.kicad_sch"),
        at: PointKey(5, 6),
        connection: test_net_connection("/BUS", "BUS", "/BUS", ""),
    });

    let mut alternate_parent = test_net_subgraph(
        3,
        test_net_connection("/ALT", "BUS", "/ALT", ""),
        Vec::new(),
        "",
    );
    alternate_parent.has_no_connect = true;
    alternate_parent.hier_child_indexes = vec![1];
    alternate_parent
        .hier_sheet_pins
        .push(ReducedHierSheetPinLink {
            schematic_path: std::path::PathBuf::from("root.kicad_sch"),
            at: PointKey(9, 9),
            child_sheet_uuid: Some("child-sheet".to_string()),
            connection: test_net_connection("/ALT", "BUS", "/ALT", ""),
        });

    let graph =
        test_graph_with_live_subgraphs(vec![label_subgraph, bus_parent, alternate_parent]);
    let label_subgraphs = reduced_project_label_connectivity_subgraphs(&graph);

    assert_eq!(label_subgraphs.len(), 1);
    assert!(label_subgraphs[0].has_no_connect);
}

#[test]
fn reduced_no_connect_parent_chain_includes_additional_hierarchy_parent() {
    let mut label_subgraph = test_net_subgraph(
        1,
        test_net_connection("/child/SIG", "SIG", "/child/SIG", "/child"),
        Vec::new(),
        "/child",
    );
    label_subgraph
        .bus_parent_links
        .push(ReducedProjectBusNeighborLink {
            member: test_bus_member("BUS", "BUS", "/BUS"),
            subgraph_index: 1,
        });
    label_subgraph.bus_parent_indexes.push(1);

    let mut bus_parent = test_net_subgraph(
        2,
        test_net_connection("/BUS", "BUS", "/BUS", ""),
        Vec::new(),
        "",
    );
    bus_parent.hier_parent_index = Some(2);

    let mut additional_parent = test_net_subgraph(
        3,
        test_net_connection("/ALT", "BUS", "/ALT", ""),
        Vec::new(),
        "",
    );
    additional_parent.has_no_connect = true;
    additional_parent.hier_child_indexes = vec![1];

    let graph = ReducedProjectNetGraph {
        subgraphs: vec![label_subgraph, bus_parent, additional_parent],
        live_subgraphs: Vec::new(),
        dangling_directive_label_links: Vec::new(),
        four_way_junction_points: Vec::new(),
        junction_endpoints: BTreeMap::new(),
        nc_pin_connected_points: BTreeMap::new(),
        named_label_entries: Vec::new(),
        live_wire_items_by_path: BTreeMap::new(),
        live_bus_items_by_path: BTreeMap::new(),
        label_name_caches: ReducedProjectLabelNameCaches::default(),
        live_point_subgraph_identities: BTreeMap::new(),
        live_sheet_pin_subgraph_identities: BTreeMap::new(),
        live_item_subgraph_identities: BTreeMap::new(),
        live_handle_positions: BTreeMap::new(),
        live_label_subgraph_identities: BTreeMap::new(),
        live_no_connect_subgraph_identities: BTreeMap::new(),
        live_symbol_pin_identities: crate::connectivity::LiveSymbolPinIdentities::default(),
        live_bus_entry_identities: crate::connectivity::LiveBusEntryIdentities::default(),
        live_bus_connection_owners_by_ptr: BTreeMap::new(),
        live_base_pin_points: std::collections::BTreeMap::new(),
        live_hierarchy_parents: crate::connectivity::LiveHierarchyParentMap::default(),
        reduced_hier_child_index_map: std::collections::BTreeMap::new(),
        reduced_base_pin_points: std::collections::BTreeMap::new(),
        live_subgraphs_by_name: std::collections::BTreeMap::new(),
        live_subgraphs_by_sheet_and_name: std::collections::BTreeMap::new(),
        live_run_erc_handles: Vec::new(),
        live_creation_ranks: std::collections::BTreeMap::new(),
        live_handles_by_instance: std::collections::BTreeMap::new(),
        subgraphs_by_name: BTreeMap::new(),
        subgraphs_by_sheet_and_name: BTreeMap::new(),
        symbol_pins_by_symbol: BTreeMap::new(),
        projected_symbol_pin_inventories: Vec::new(),
        pin_subgraph_identities: BTreeMap::new(),
        pin_subgraph_identities_by_location: BTreeMap::new(),
        point_subgraph_identities: BTreeMap::new(),
        label_subgraph_identities: BTreeMap::new(),
        no_connect_subgraph_identities: BTreeMap::new(),
        sheet_pin_subgraph_identities: BTreeMap::new(),
        connected_items: ConnectedItemsCache::default(),
    };

    assert!(crate::connectivity::reduced_project_subgraph_has_no_connect_via_parent_chain(&graph, 0));
}

#[test]
fn reduced_label_connectivity_subgraphs_inherit_bus_parent_local_hierarchy() {
    let connection = test_net_connection("/SIG", "SIG", "/SIG", "");
    let mut label_subgraph = test_net_subgraph(1, connection.clone(), Vec::new(), "");
    label_subgraph.label_links.push(ReducedLabelLink {
        schematic_path: std::path::PathBuf::from("root.kicad_sch"),
        source_item_index: 0,
        label_uuid: None,
        at: PointKey(1, 2),
        kind: LabelKind::Local,
        dangling: false,
        non_endpoint_wire_segment_count: 0,
        connection,
    });
    label_subgraph.bus_parent_indexes.push(1);
    label_subgraph
        .bus_parent_links
        .push(ReducedProjectBusNeighborLink {
            member: test_bus_member("BUS", "BUS", "/BUS"),
            subgraph_index: 1,
        });
    label_subgraph.hier_ports.push(ReducedHierPortLink {
        schematic_path: std::path::PathBuf::from("child.kicad_sch"),
        at: PointKey(5, 6),
        connection: test_net_connection("/SIG", "SIG", "/SIG", ""),
    });

    let mut parent_subgraph = test_net_subgraph(
        2,
        test_net_connection("/BUS", "BUS", "/BUS", ""),
        Vec::new(),
        "",
    );
    parent_subgraph
        .hier_sheet_pins
        .push(ReducedHierSheetPinLink {
            schematic_path: std::path::PathBuf::from("root.kicad_sch"),
            at: PointKey(3, 4),
            child_sheet_uuid: Some("child".to_string()),
            connection: test_net_connection("/BUS", "BUS", "/BUS", ""),
        });

    let graph = ReducedProjectNetGraph {
        subgraphs: vec![label_subgraph, parent_subgraph],
        live_subgraphs: Vec::new(),
        dangling_directive_label_links: Vec::new(),
        four_way_junction_points: Vec::new(),
        junction_endpoints: BTreeMap::new(),
        nc_pin_connected_points: BTreeMap::new(),
        named_label_entries: Vec::new(),
        live_wire_items_by_path: BTreeMap::new(),
        live_bus_items_by_path: BTreeMap::new(),
        label_name_caches: ReducedProjectLabelNameCaches::default(),
        live_point_subgraph_identities: BTreeMap::new(),
        live_sheet_pin_subgraph_identities: BTreeMap::new(),
        live_item_subgraph_identities: BTreeMap::new(),
        live_handle_positions: BTreeMap::new(),
        live_label_subgraph_identities: BTreeMap::new(),
        live_no_connect_subgraph_identities: BTreeMap::new(),
        live_symbol_pin_identities: crate::connectivity::LiveSymbolPinIdentities::default(),
        live_bus_entry_identities: crate::connectivity::LiveBusEntryIdentities::default(),
        live_bus_connection_owners_by_ptr: BTreeMap::new(),
        live_base_pin_points: std::collections::BTreeMap::new(),
        live_hierarchy_parents: crate::connectivity::LiveHierarchyParentMap::default(),
        reduced_hier_child_index_map: std::collections::BTreeMap::new(),
        reduced_base_pin_points: std::collections::BTreeMap::new(),
        live_subgraphs_by_name: std::collections::BTreeMap::new(),
        live_subgraphs_by_sheet_and_name: std::collections::BTreeMap::new(),
        live_run_erc_handles: Vec::new(),
        live_creation_ranks: std::collections::BTreeMap::new(),
        live_handles_by_instance: std::collections::BTreeMap::new(),
        subgraphs_by_name: BTreeMap::new(),
        subgraphs_by_sheet_and_name: BTreeMap::new(),
        symbol_pins_by_symbol: BTreeMap::new(),
        projected_symbol_pin_inventories: Vec::new(),
        pin_subgraph_identities: BTreeMap::new(),
        pin_subgraph_identities_by_location: BTreeMap::new(),
        point_subgraph_identities: BTreeMap::new(),
        label_subgraph_identities: BTreeMap::new(),
        no_connect_subgraph_identities: BTreeMap::new(),
        sheet_pin_subgraph_identities: BTreeMap::new(),
        connected_items: ConnectedItemsCache::default(),
    };

    let label_subgraphs = reduced_project_label_connectivity_subgraphs(&graph);

    assert_eq!(label_subgraphs.len(), 1);
    assert!(label_subgraphs[0].has_local_hierarchy);
}

#[test]
fn reduced_label_connectivity_subgraphs_do_not_inherit_bus_parent_local_hierarchy_without_local_hier_links()
 {
    let connection = test_net_connection("/SIG", "SIG", "/SIG", "");
    let mut label_subgraph = test_net_subgraph(1, connection.clone(), Vec::new(), "");
    label_subgraph.label_links.push(ReducedLabelLink {
        schematic_path: std::path::PathBuf::from("root.kicad_sch"),
        source_item_index: 0,
        label_uuid: None,
        at: PointKey(1, 2),
        kind: LabelKind::Local,
        dangling: false,
        non_endpoint_wire_segment_count: 0,
        connection,
    });
    label_subgraph.bus_parent_indexes.push(1);
    label_subgraph
        .bus_parent_links
        .push(ReducedProjectBusNeighborLink {
            member: test_bus_member("BUS", "BUS", "/BUS"),
            subgraph_index: 1,
        });

    let mut parent_subgraph = test_net_subgraph(
        2,
        test_net_connection("/BUS", "BUS", "/BUS", ""),
        Vec::new(),
        "",
    );
    parent_subgraph
        .hier_sheet_pins
        .push(ReducedHierSheetPinLink {
            schematic_path: std::path::PathBuf::from("root.kicad_sch"),
            at: PointKey(3, 4),
            child_sheet_uuid: Some("child".to_string()),
            connection: test_net_connection("/BUS", "BUS", "/BUS", ""),
        });

    let graph = ReducedProjectNetGraph {
        subgraphs: vec![label_subgraph, parent_subgraph],
        live_subgraphs: Vec::new(),
        dangling_directive_label_links: Vec::new(),
        four_way_junction_points: Vec::new(),
        junction_endpoints: BTreeMap::new(),
        nc_pin_connected_points: BTreeMap::new(),
        named_label_entries: Vec::new(),
        live_wire_items_by_path: BTreeMap::new(),
        live_bus_items_by_path: BTreeMap::new(),
        label_name_caches: ReducedProjectLabelNameCaches::default(),
        live_point_subgraph_identities: BTreeMap::new(),
        live_sheet_pin_subgraph_identities: BTreeMap::new(),
        live_item_subgraph_identities: BTreeMap::new(),
        live_handle_positions: BTreeMap::new(),
        live_label_subgraph_identities: BTreeMap::new(),
        live_no_connect_subgraph_identities: BTreeMap::new(),
        live_symbol_pin_identities: crate::connectivity::LiveSymbolPinIdentities::default(),
        live_bus_entry_identities: crate::connectivity::LiveBusEntryIdentities::default(),
        live_bus_connection_owners_by_ptr: BTreeMap::new(),
        live_base_pin_points: std::collections::BTreeMap::new(),
        live_hierarchy_parents: crate::connectivity::LiveHierarchyParentMap::default(),
        reduced_hier_child_index_map: std::collections::BTreeMap::new(),
        reduced_base_pin_points: std::collections::BTreeMap::new(),
        live_subgraphs_by_name: std::collections::BTreeMap::new(),
        live_subgraphs_by_sheet_and_name: std::collections::BTreeMap::new(),
        live_run_erc_handles: Vec::new(),
        live_creation_ranks: std::collections::BTreeMap::new(),
        live_handles_by_instance: std::collections::BTreeMap::new(),
        subgraphs_by_name: BTreeMap::new(),
        subgraphs_by_sheet_and_name: BTreeMap::new(),
        symbol_pins_by_symbol: BTreeMap::new(),
        projected_symbol_pin_inventories: Vec::new(),
        pin_subgraph_identities: BTreeMap::new(),
        pin_subgraph_identities_by_location: BTreeMap::new(),
        point_subgraph_identities: BTreeMap::new(),
        label_subgraph_identities: BTreeMap::new(),
        no_connect_subgraph_identities: BTreeMap::new(),
        sheet_pin_subgraph_identities: BTreeMap::new(),
        connected_items: ConnectedItemsCache::default(),
    };

    let label_subgraphs = reduced_project_label_connectivity_subgraphs(&graph);

    assert_eq!(label_subgraphs.len(), 1);
    assert!(!label_subgraphs[0].has_local_hierarchy);
}

#[test]
fn reduced_label_connectivity_subgraphs_do_not_treat_direct_local_hierarchy_as_sufficient() {
    let connection = test_net_connection("/SIG", "SIG", "/SIG", "");
    let mut label_subgraph = test_net_subgraph(1, connection.clone(), Vec::new(), "");
    label_subgraph.label_links.push(ReducedLabelLink {
        schematic_path: std::path::PathBuf::from("root.kicad_sch"),
        source_item_index: 0,
        label_uuid: None,
        at: PointKey(1, 2),
        kind: LabelKind::Local,
        dangling: false,
        non_endpoint_wire_segment_count: 0,
        connection,
    });
    label_subgraph.hier_ports.push(ReducedHierPortLink {
        schematic_path: std::path::PathBuf::from("child.kicad_sch"),
        at: PointKey(5, 6),
        connection: test_net_connection("/SIG", "SIG", "/SIG", ""),
    });

    let graph = ReducedProjectNetGraph {
        subgraphs: vec![label_subgraph],
        live_subgraphs: Vec::new(),
        dangling_directive_label_links: Vec::new(),
        four_way_junction_points: Vec::new(),
        junction_endpoints: BTreeMap::new(),
        nc_pin_connected_points: BTreeMap::new(),
        named_label_entries: Vec::new(),
        live_wire_items_by_path: BTreeMap::new(),
        live_bus_items_by_path: BTreeMap::new(),
        label_name_caches: ReducedProjectLabelNameCaches::default(),
        live_point_subgraph_identities: BTreeMap::new(),
        live_sheet_pin_subgraph_identities: BTreeMap::new(),
        live_item_subgraph_identities: BTreeMap::new(),
        live_handle_positions: BTreeMap::new(),
        live_label_subgraph_identities: BTreeMap::new(),
        live_no_connect_subgraph_identities: BTreeMap::new(),
        live_symbol_pin_identities: crate::connectivity::LiveSymbolPinIdentities::default(),
        live_bus_entry_identities: crate::connectivity::LiveBusEntryIdentities::default(),
        live_bus_connection_owners_by_ptr: BTreeMap::new(),
        live_base_pin_points: std::collections::BTreeMap::new(),
        live_hierarchy_parents: crate::connectivity::LiveHierarchyParentMap::default(),
        reduced_hier_child_index_map: std::collections::BTreeMap::new(),
        reduced_base_pin_points: std::collections::BTreeMap::new(),
        live_subgraphs_by_name: std::collections::BTreeMap::new(),
        live_subgraphs_by_sheet_and_name: std::collections::BTreeMap::new(),
        live_run_erc_handles: Vec::new(),
        live_creation_ranks: std::collections::BTreeMap::new(),
        live_handles_by_instance: std::collections::BTreeMap::new(),
        subgraphs_by_name: BTreeMap::new(),
        subgraphs_by_sheet_and_name: BTreeMap::new(),
        symbol_pins_by_symbol: BTreeMap::new(),
        projected_symbol_pin_inventories: Vec::new(),
        pin_subgraph_identities: BTreeMap::new(),
        pin_subgraph_identities_by_location: BTreeMap::new(),
        point_subgraph_identities: BTreeMap::new(),
        label_subgraph_identities: BTreeMap::new(),
        no_connect_subgraph_identities: BTreeMap::new(),
        sheet_pin_subgraph_identities: BTreeMap::new(),
        connected_items: ConnectedItemsCache::default(),
    };

    let label_subgraphs = reduced_project_label_connectivity_subgraphs(&graph);

    assert_eq!(label_subgraphs.len(), 1);
    assert!(!label_subgraphs[0].has_local_hierarchy);
}

#[test]
fn live_label_connectivity_subgraphs_inherit_bus_parent_local_hierarchy() {
    let connection = test_net_connection("/SIG", "SIG", "/SIG", "");
    let mut label_subgraph = test_net_subgraph(1, connection.clone(), Vec::new(), "");
    label_subgraph.label_links.push(ReducedLabelLink {
        schematic_path: std::path::PathBuf::from("root.kicad_sch"),
        source_item_index: 0,
        label_uuid: None,
        at: PointKey(1, 2),
        kind: LabelKind::Local,
        dangling: false,
        non_endpoint_wire_segment_count: 0,
        connection,
    });
    label_subgraph.bus_parent_indexes.push(1);
    label_subgraph.hier_ports.push(ReducedHierPortLink {
        schematic_path: std::path::PathBuf::from("child.kicad_sch"),
        at: PointKey(5, 6),
        connection: test_net_connection("/SIG", "SIG", "/SIG", ""),
    });

    let mut parent_subgraph = test_net_subgraph(
        2,
        test_net_connection("/BUS", "BUS", "/BUS", ""),
        Vec::new(),
        "",
    );
    parent_subgraph
        .hier_sheet_pins
        .push(ReducedHierSheetPinLink {
            schematic_path: std::path::PathBuf::from("root.kicad_sch"),
            at: PointKey(3, 4),
            child_sheet_uuid: Some("child".to_string()),
            connection: test_net_connection("/BUS", "BUS", "/BUS", ""),
        });

    let graph = test_graph_with_live_subgraphs(vec![label_subgraph, parent_subgraph]);
    let label_subgraphs = reduced_project_label_connectivity_subgraphs(&graph);

    assert_eq!(label_subgraphs.len(), 1);
    assert!(label_subgraphs[0].has_local_hierarchy);
}

#[test]
fn live_label_connectivity_subgraphs_do_not_inherit_bus_parent_local_hierarchy_without_local_hier_links()
 {
    let connection = test_net_connection("/SIG", "SIG", "/SIG", "");
    let mut label_subgraph = test_net_subgraph(1, connection.clone(), Vec::new(), "");
    label_subgraph.label_links.push(ReducedLabelLink {
        schematic_path: std::path::PathBuf::from("root.kicad_sch"),
        source_item_index: 0,
        label_uuid: None,
        at: PointKey(1, 2),
        kind: LabelKind::Local,
        dangling: false,
        non_endpoint_wire_segment_count: 0,
        connection,
    });
    label_subgraph.bus_parent_indexes.push(1);

    let mut parent_subgraph = test_net_subgraph(
        2,
        test_net_connection("/BUS", "BUS", "/BUS", ""),
        Vec::new(),
        "",
    );
    parent_subgraph
        .hier_sheet_pins
        .push(ReducedHierSheetPinLink {
            schematic_path: std::path::PathBuf::from("root.kicad_sch"),
            at: PointKey(3, 4),
            child_sheet_uuid: Some("child".to_string()),
            connection: test_net_connection("/BUS", "BUS", "/BUS", ""),
        });

    let graph = test_graph_with_live_subgraphs(vec![label_subgraph, parent_subgraph]);
    let label_subgraphs = reduced_project_label_connectivity_subgraphs(&graph);

    assert_eq!(label_subgraphs.len(), 1);
    assert!(!label_subgraphs[0].has_local_hierarchy);
}

#[test]
fn live_label_connectivity_subgraphs_do_not_treat_direct_local_hierarchy_as_sufficient() {
    let connection = test_net_connection("/SIG", "SIG", "/SIG", "");
    let mut label_subgraph = test_net_subgraph(1, connection.clone(), Vec::new(), "");
    label_subgraph.label_links.push(ReducedLabelLink {
        schematic_path: std::path::PathBuf::from("root.kicad_sch"),
        source_item_index: 0,
        label_uuid: None,
        at: PointKey(1, 2),
        kind: LabelKind::Local,
        dangling: false,
        non_endpoint_wire_segment_count: 0,
        connection,
    });
    label_subgraph.hier_ports.push(ReducedHierPortLink {
        schematic_path: std::path::PathBuf::from("child.kicad_sch"),
        at: PointKey(5, 6),
        connection: test_net_connection("/SIG", "SIG", "/SIG", ""),
    });

    let graph = test_graph_with_live_subgraphs(vec![label_subgraph]);
    let label_subgraphs = reduced_project_label_connectivity_subgraphs(&graph);

    assert_eq!(label_subgraphs.len(), 1);
    assert!(!label_subgraphs[0].has_local_hierarchy);
}

#[test]
fn reduced_project_sheet_pin_dangling_allows_stacked_same_point_pins() {
    let point = PointKey(0.0f64.to_bits(), 5.0f64.to_bits());
    let sheet_path = crate::loader::LoadedSheetPath {
        schematic_path: std::path::PathBuf::from("root.kicad_sch"),
        instance_path: String::new(),
        symbol_path: String::new(),
        sheet_uuid: Some("sheet".to_string()),
        sheet_name: None,
        page: None,
        sheet_number: 1,
        sheet_count: 1,
    };
    let graph = ReducedProjectNetGraph {
        subgraphs: vec![ReducedProjectSubgraphEntry {
            subgraph_code: 1,
            code: 1,
            name: "/SIG".to_string(),
            resolved_connection: test_net_connection("/SIG", "SIG", "/SIG", ""),
            driver_connection: test_net_connection("/SIG", "SIG", "/SIG", ""),
            chosen_driver_index: None,
            drivers: Vec::new(),
            class: String::new(),
            netclasses: Default::default(),
            source_items: BTreeMap::new(),
            has_no_connect: false,
            sheet_instance_path: String::new(),
            anchor: point,
            points: Vec::new(),
            nodes: Vec::new(),
            base_pins: Vec::new(),
            label_links: Vec::new(),
            no_connect_points: Vec::new(),
            hier_sheet_pins: vec![
                ReducedHierSheetPinLink {
                    schematic_path: std::path::PathBuf::from("root.kicad_sch"),
                    at: point,
                    child_sheet_uuid: Some("sheet".to_string()),
                    connection: test_net_connection("/SIG", "SIG", "/SIG", ""),
                },
                ReducedHierSheetPinLink {
                    schematic_path: std::path::PathBuf::from("root.kicad_sch"),
                    at: point,
                    child_sheet_uuid: Some("sheet".to_string()),
                    connection: test_net_connection("/SIG", "SIG", "/SIG", ""),
                },
            ],
            hier_ports: Vec::new(),
            bus_members: Vec::new(),
            bus_items: Vec::new(),
            wire_items: Vec::new(),
            bus_neighbor_links: Vec::new(),
            bus_parent_links: Vec::new(),
            bus_parent_indexes: Vec::new(),
            hier_parent_index: None,
            hier_child_indexes: Vec::new(),
        }],
        live_subgraphs: Vec::new(),
        dangling_directive_label_links: Vec::new(),
        four_way_junction_points: Vec::new(),
        junction_endpoints: BTreeMap::new(),
        nc_pin_connected_points: BTreeMap::new(),
        named_label_entries: Vec::new(),
        live_wire_items_by_path: BTreeMap::new(),
        live_bus_items_by_path: BTreeMap::new(),
        label_name_caches: ReducedProjectLabelNameCaches::default(),
        live_point_subgraph_identities: BTreeMap::new(),
        live_sheet_pin_subgraph_identities: BTreeMap::new(),
        live_item_subgraph_identities: BTreeMap::new(),
        live_handle_positions: BTreeMap::new(),
        live_label_subgraph_identities: BTreeMap::new(),
        live_no_connect_subgraph_identities: BTreeMap::new(),
        live_symbol_pin_identities: crate::connectivity::LiveSymbolPinIdentities::default(),
        live_bus_entry_identities: crate::connectivity::LiveBusEntryIdentities::default(),
        live_bus_connection_owners_by_ptr: BTreeMap::new(),
        live_base_pin_points: std::collections::BTreeMap::new(),
        live_hierarchy_parents: crate::connectivity::LiveHierarchyParentMap::default(),
        reduced_hier_child_index_map: std::collections::BTreeMap::new(),
        reduced_base_pin_points: std::collections::BTreeMap::new(),
        live_subgraphs_by_name: std::collections::BTreeMap::new(),
        live_subgraphs_by_sheet_and_name: std::collections::BTreeMap::new(),
        live_run_erc_handles: Vec::new(),
        live_creation_ranks: std::collections::BTreeMap::new(),
        live_handles_by_instance: std::collections::BTreeMap::new(),
        subgraphs_by_name: BTreeMap::new(),
        subgraphs_by_sheet_and_name: BTreeMap::new(),
        symbol_pins_by_symbol: BTreeMap::new(),
        projected_symbol_pin_inventories: Vec::new(),
        pin_subgraph_identities: BTreeMap::new(),
        pin_subgraph_identities_by_location: BTreeMap::new(),
        point_subgraph_identities: BTreeMap::new(),
        label_subgraph_identities: BTreeMap::new(),
        no_connect_subgraph_identities: BTreeMap::new(),
        sheet_pin_subgraph_identities: BTreeMap::from([
            (
                String::new(),
                BTreeMap::from([(
                    point,
                    BTreeMap::from([
                        (Some("sheet".to_string()), 0),
                    ]),
                )]),
            ),
        ]),
        connected_items: ConnectedItemsCache::default(),
    };

    assert!(!crate::connectivity::reduced_project_sheet_pin_is_dangling(
        &graph,
        &sheet_path,
        [0.0, 5.0],
        Some("sheet"),
    ));
}

#[test]
fn live_sheet_pin_dangling_reads_live_graph_owners() {
    let point = PointKey(0.0f64.to_bits(), 5.0f64.to_bits());
    let sheet_path = crate::loader::LoadedSheetPath {
        schematic_path: std::path::PathBuf::from("root.kicad_sch"),
        instance_path: String::new(),
        symbol_path: String::new(),
        sheet_uuid: Some("sheet".to_string()),
        sheet_name: None,
        page: None,
        sheet_number: 1,
        sheet_count: 1,
    };
    let mut subgraph = ReducedProjectSubgraphEntry {
        subgraph_code: 1,
        code: 1,
        name: "/SIG".to_string(),
        resolved_connection: test_net_connection("/SIG", "SIG", "/SIG", ""),
        driver_connection: test_net_connection("/SIG", "SIG", "/SIG", ""),
        chosen_driver_index: None,
        drivers: Vec::new(),
        class: String::new(),
        netclasses: Default::default(),
        source_items: BTreeMap::new(),
        has_no_connect: false,
        sheet_instance_path: String::new(),
        anchor: point,
        points: Vec::new(),
        nodes: Vec::new(),
        base_pins: Vec::new(),
        label_links: Vec::new(),
        no_connect_points: Vec::new(),
        hier_sheet_pins: vec![ReducedHierSheetPinLink {
            schematic_path: std::path::PathBuf::from("root.kicad_sch"),
            at: point,
            child_sheet_uuid: Some("sheet".to_string()),
            connection: test_net_connection("/SIG", "SIG", "/SIG", ""),
        }],
        hier_ports: Vec::new(),
        bus_members: Vec::new(),
        bus_items: Vec::new(),
        wire_items: Vec::new(),
        bus_neighbor_links: Vec::new(),
        bus_parent_links: Vec::new(),
        bus_parent_indexes: Vec::new(),
        hier_parent_index: None,
        hier_child_indexes: Vec::new(),
    };
    let mut graph = test_graph_with_live_subgraphs(vec![subgraph.clone()]);
    graph
        .sheet_pin_subgraph_identities
        .entry(String::new())
        .or_default()
        .entry(point)
        .or_default()
        .insert(Some("sheet".to_string()), 0);
    subgraph.label_links.push(ReducedLabelLink {
        schematic_path: std::path::PathBuf::from("root.kicad_sch"),
        source_item_index: 0,
        label_uuid: None,
        at: point,
        kind: LabelKind::Local,
        dangling: false,
        non_endpoint_wire_segment_count: 0,
        connection: test_net_connection("/SIG", "SIG", "/SIG", ""),
    });
    graph.subgraphs[0] = subgraph;
    graph.live_subgraphs[0]
        .borrow_mut()
        .label_links
        .push(std::rc::Rc::new(std::cell::RefCell::new(
            crate::connectivity::LiveReducedLabelLink {
                schematic_path: std::path::PathBuf::from("root.kicad_sch"),
                source_item_index: 0,
                label_uuid: None,
                at: point,
                kind: LabelKind::Local,
                dangling: false,
                non_endpoint_wire_segment_count: 0,
                connection: std::rc::Rc::new(std::cell::RefCell::new(
                    LiveProjectConnection::from(test_net_connection("/SIG", "SIG", "/SIG", "")),
                )),
                driver_connection: std::rc::Rc::new(std::cell::RefCell::new(
                    LiveProjectConnection::from(test_net_connection("/SIG", "SIG", "/SIG", "")),
                )),
                driver: None,
                shown_text_local_name: "SIG".to_string(),
            },
        )));

    assert!(!crate::connectivity::reduced_project_sheet_pin_is_dangling(
        &graph,
        &sheet_path,
        [0.0, 5.0],
        Some("sheet"),
    ));
}

#[test]
fn live_sheet_pin_dangling_ignores_stale_reduced_projection() {
    let point = PointKey(0.0f64.to_bits(), 5.0f64.to_bits());
    let sheet_path = crate::loader::LoadedSheetPath {
        schematic_path: std::path::PathBuf::from("root.kicad_sch"),
        instance_path: String::new(),
        symbol_path: String::new(),
        sheet_uuid: Some("sheet".to_string()),
        sheet_name: None,
        page: None,
        sheet_number: 1,
        sheet_count: 1,
    };
    let reduced_subgraph = ReducedProjectSubgraphEntry {
        subgraph_code: 1,
        code: 1,
        name: "/SIG".to_string(),
        resolved_connection: test_net_connection("/SIG", "SIG", "/SIG", ""),
        driver_connection: test_net_connection("/SIG", "SIG", "/SIG", ""),
        chosen_driver_index: None,
        drivers: Vec::new(),
        class: String::new(),
        netclasses: Default::default(),
        source_items: BTreeMap::new(),
        has_no_connect: false,
        sheet_instance_path: String::new(),
        anchor: point,
        points: Vec::new(),
        nodes: Vec::new(),
        base_pins: Vec::new(),
        label_links: Vec::new(),
        no_connect_points: Vec::new(),
        hier_sheet_pins: vec![ReducedHierSheetPinLink {
            schematic_path: std::path::PathBuf::from("root.kicad_sch"),
            at: point,
            child_sheet_uuid: Some("sheet".to_string()),
            connection: test_net_connection("/SIG", "SIG", "/SIG", ""),
        }],
        hier_ports: Vec::new(),
        bus_members: Vec::new(),
        bus_items: Vec::new(),
        wire_items: Vec::new(),
        bus_neighbor_links: Vec::new(),
        bus_parent_links: Vec::new(),
        bus_parent_indexes: Vec::new(),
        hier_parent_index: None,
        hier_child_indexes: Vec::new(),
    };
    let mut graph = test_graph_with_live_subgraphs(vec![reduced_subgraph.clone()]);
    graph
        .sheet_pin_subgraph_identities
        .entry(String::new())
        .or_default()
        .entry(point)
        .or_default()
        .insert(Some("sheet".to_string()), 0);
    graph.live_subgraphs[0]
        .borrow_mut()
        .label_links
        .push(std::rc::Rc::new(std::cell::RefCell::new(
            crate::connectivity::LiveReducedLabelLink {
                schematic_path: std::path::PathBuf::from("root.kicad_sch"),
                source_item_index: 0,
                label_uuid: None,
                at: point,
                kind: LabelKind::Local,
                dangling: false,
                non_endpoint_wire_segment_count: 0,
                connection: std::rc::Rc::new(std::cell::RefCell::new(
                    LiveProjectConnection::from(test_net_connection("/SIG", "SIG", "/SIG", "")),
                )),
                driver_connection: std::rc::Rc::new(std::cell::RefCell::new(
                    LiveProjectConnection::from(test_net_connection("/SIG", "SIG", "/SIG", "")),
                )),
                driver: None,
                shown_text_local_name: "SIG".to_string(),
            },
        )));

    assert!(!crate::connectivity::reduced_project_sheet_pin_is_dangling(
        &graph,
        &sheet_path,
        [0.0, 5.0],
        Some("sheet"),
    ));
}

#[test]
fn reduced_sheet_pin_dangling_counts_hier_port_owner() {
    let point = PointKey(0.0f64.to_bits(), 5.0f64.to_bits());
    let other_point = PointKey(10.0f64.to_bits(), 5.0f64.to_bits());
    let sheet_path = crate::loader::LoadedSheetPath {
        schematic_path: std::path::PathBuf::from("root.kicad_sch"),
        instance_path: String::new(),
        symbol_path: String::new(),
        sheet_uuid: Some("sheet".to_string()),
        sheet_name: None,
        page: None,
        sheet_number: 1,
        sheet_count: 1,
    };
    let graph = ReducedProjectNetGraph {
        subgraphs: vec![ReducedProjectSubgraphEntry {
            subgraph_code: 1,
            code: 1,
            name: "/SIG".to_string(),
            resolved_connection: test_net_connection("/SIG", "SIG", "/SIG", ""),
            driver_connection: test_net_connection("/SIG", "SIG", "/SIG", ""),
            chosen_driver_index: None,
            drivers: Vec::new(),
            class: String::new(),
            netclasses: Default::default(),
            source_items: BTreeMap::new(),
            has_no_connect: false,
            sheet_instance_path: String::new(),
            anchor: point,
            points: Vec::new(),
            nodes: Vec::new(),
            base_pins: Vec::new(),
            label_links: Vec::new(),
            no_connect_points: Vec::new(),
            hier_sheet_pins: vec![ReducedHierSheetPinLink {
                schematic_path: std::path::PathBuf::from("root.kicad_sch"),
                at: point,
                child_sheet_uuid: Some("sheet".to_string()),
                connection: test_net_connection("/SIG", "SIG", "/SIG", ""),
            }],
            hier_ports: vec![ReducedHierPortLink {
                schematic_path: std::path::PathBuf::from("child.kicad_sch"),
                at: other_point,
                connection: test_net_connection("/SIG", "SIG", "/SIG", ""),
            }],
            bus_members: Vec::new(),
            bus_items: Vec::new(),
            wire_items: Vec::new(),
            bus_neighbor_links: Vec::new(),
            bus_parent_links: Vec::new(),
            bus_parent_indexes: Vec::new(),
            hier_parent_index: None,
            hier_child_indexes: Vec::new(),
        }],
        live_subgraphs: Vec::new(),
        dangling_directive_label_links: Vec::new(),
        four_way_junction_points: Vec::new(),
        junction_endpoints: BTreeMap::new(),
        nc_pin_connected_points: BTreeMap::new(),
        named_label_entries: Vec::new(),
        live_wire_items_by_path: BTreeMap::new(),
        live_bus_items_by_path: BTreeMap::new(),
        label_name_caches: ReducedProjectLabelNameCaches::default(),
        live_point_subgraph_identities: BTreeMap::new(),
        live_sheet_pin_subgraph_identities: BTreeMap::new(),
        live_item_subgraph_identities: BTreeMap::new(),
        live_handle_positions: BTreeMap::new(),
        live_label_subgraph_identities: BTreeMap::new(),
        live_no_connect_subgraph_identities: BTreeMap::new(),
        live_symbol_pin_identities: crate::connectivity::LiveSymbolPinIdentities::default(),
        live_bus_entry_identities: crate::connectivity::LiveBusEntryIdentities::default(),
        live_bus_connection_owners_by_ptr: BTreeMap::new(),
        live_base_pin_points: std::collections::BTreeMap::new(),
        live_hierarchy_parents: crate::connectivity::LiveHierarchyParentMap::default(),
        reduced_hier_child_index_map: std::collections::BTreeMap::new(),
        reduced_base_pin_points: std::collections::BTreeMap::new(),
        live_subgraphs_by_name: std::collections::BTreeMap::new(),
        live_subgraphs_by_sheet_and_name: std::collections::BTreeMap::new(),
        live_run_erc_handles: Vec::new(),
        live_creation_ranks: std::collections::BTreeMap::new(),
        live_handles_by_instance: std::collections::BTreeMap::new(),
        subgraphs_by_name: BTreeMap::new(),
        subgraphs_by_sheet_and_name: BTreeMap::new(),
        symbol_pins_by_symbol: BTreeMap::new(),
        projected_symbol_pin_inventories: Vec::new(),
        pin_subgraph_identities: BTreeMap::new(),
        pin_subgraph_identities_by_location: BTreeMap::new(),
        point_subgraph_identities: BTreeMap::new(),
        label_subgraph_identities: BTreeMap::new(),
        no_connect_subgraph_identities: BTreeMap::new(),
        sheet_pin_subgraph_identities: BTreeMap::from([
            (
                String::new(),
                BTreeMap::from([(
                    point,
                    BTreeMap::from([
                        (Some("sheet".to_string()), 0),
                    ]),
                )]),
            ),
        ]),
        connected_items: ConnectedItemsCache::default(),
    };

    assert!(!crate::connectivity::reduced_project_sheet_pin_is_dangling(
        &graph,
        &sheet_path,
        [0.0, 5.0],
        Some("sheet"),
    ));
}

#[test]
fn live_sheet_pin_dangling_counts_live_hier_port_owner() {
    let point = PointKey(0.0f64.to_bits(), 5.0f64.to_bits());
    let other_point = PointKey(10.0f64.to_bits(), 5.0f64.to_bits());
    let sheet_path = crate::loader::LoadedSheetPath {
        schematic_path: std::path::PathBuf::from("root.kicad_sch"),
        instance_path: String::new(),
        symbol_path: String::new(),
        sheet_uuid: Some("sheet".to_string()),
        sheet_name: None,
        page: None,
        sheet_number: 1,
        sheet_count: 1,
    };
    let reduced_subgraph = ReducedProjectSubgraphEntry {
        subgraph_code: 1,
        code: 1,
        name: "/SIG".to_string(),
        resolved_connection: test_net_connection("/SIG", "SIG", "/SIG", ""),
        driver_connection: test_net_connection("/SIG", "SIG", "/SIG", ""),
        chosen_driver_index: None,
        drivers: Vec::new(),
        class: String::new(),
        netclasses: Default::default(),
        source_items: BTreeMap::new(),
        has_no_connect: false,
        sheet_instance_path: String::new(),
        anchor: point,
        points: Vec::new(),
        nodes: Vec::new(),
        base_pins: Vec::new(),
        label_links: Vec::new(),
        no_connect_points: Vec::new(),
        hier_sheet_pins: vec![ReducedHierSheetPinLink {
            schematic_path: std::path::PathBuf::from("root.kicad_sch"),
            at: point,
            child_sheet_uuid: Some("sheet".to_string()),
            connection: test_net_connection("/SIG", "SIG", "/SIG", ""),
        }],
        hier_ports: Vec::new(),
        bus_members: Vec::new(),
        bus_items: Vec::new(),
        wire_items: Vec::new(),
        bus_neighbor_links: Vec::new(),
        bus_parent_links: Vec::new(),
        bus_parent_indexes: Vec::new(),
        hier_parent_index: None,
        hier_child_indexes: Vec::new(),
    };
    let mut graph = test_graph_with_live_subgraphs(vec![reduced_subgraph]);
    graph
        .sheet_pin_subgraph_identities
        .entry(String::new())
        .or_default()
        .entry(point)
        .or_default()
        .insert(Some("sheet".to_string()), 0);
    graph.live_subgraphs[0]
        .borrow_mut()
        .hier_ports
        .push(std::rc::Rc::new(std::cell::RefCell::new(
            crate::connectivity::LiveReducedHierPortLink {
                schematic_path: std::path::PathBuf::from("child.kicad_sch"),
                at: other_point,
                connection: std::rc::Rc::new(std::cell::RefCell::new(
                    LiveProjectConnection::from(test_net_connection("/SIG", "SIG", "/SIG", "")),
                )),
                driver_connection: std::rc::Rc::new(std::cell::RefCell::new(
                    LiveProjectConnection::from(test_net_connection("/SIG", "SIG", "/SIG", "")),
                )),
                driver: None,
                shown_text_local_name: "SIG".to_string(),
            },
        )));

    assert!(!crate::connectivity::reduced_project_sheet_pin_is_dangling(
        &graph,
        &sheet_path,
        [0.0, 5.0],
        Some("sheet"),
    ));
}

#[test]
fn reduced_label_connectivity_subgraphs_aggregate_cross_sheet_no_connect() {
    let connection_a = test_net_connection("/SIG", "SIG", "/SIG", "/a");
    let connection_b = test_net_connection("/SIG", "SIG", "/SIG", "/b");
    let mut label_subgraph = test_net_subgraph(1, connection_a.clone(), Vec::new(), "/a");
    label_subgraph.label_links.push(ReducedLabelLink {
        schematic_path: std::path::PathBuf::from("a.kicad_sch"),
        source_item_index: 0,
        label_uuid: None,
        at: PointKey(1, 2),
        kind: LabelKind::Global,
        dangling: false,
        non_endpoint_wire_segment_count: 0,
        connection: connection_a,
    });

    let mut same_name_subgraph = test_net_subgraph(2, connection_b, Vec::new(), "/b");
    same_name_subgraph.has_no_connect = true;

    let graph = ReducedProjectNetGraph {
        subgraphs: vec![label_subgraph, same_name_subgraph],
        live_subgraphs: Vec::new(),
        dangling_directive_label_links: Vec::new(),
        four_way_junction_points: Vec::new(),
        junction_endpoints: BTreeMap::new(),
        nc_pin_connected_points: BTreeMap::new(),
        named_label_entries: Vec::new(),
        live_wire_items_by_path: BTreeMap::new(),
        live_bus_items_by_path: BTreeMap::new(),
        label_name_caches: ReducedProjectLabelNameCaches::default(),
        live_point_subgraph_identities: BTreeMap::new(),
        live_sheet_pin_subgraph_identities: BTreeMap::new(),
        live_item_subgraph_identities: BTreeMap::new(),
        live_handle_positions: BTreeMap::new(),
        live_label_subgraph_identities: BTreeMap::new(),
        live_no_connect_subgraph_identities: BTreeMap::new(),
        live_symbol_pin_identities: crate::connectivity::LiveSymbolPinIdentities::default(),
        live_bus_entry_identities: crate::connectivity::LiveBusEntryIdentities::default(),
        live_bus_connection_owners_by_ptr: BTreeMap::new(),
        live_base_pin_points: std::collections::BTreeMap::new(),
        live_hierarchy_parents: crate::connectivity::LiveHierarchyParentMap::default(),
        reduced_hier_child_index_map: std::collections::BTreeMap::new(),
        reduced_base_pin_points: std::collections::BTreeMap::new(),
        live_subgraphs_by_name: std::collections::BTreeMap::new(),
        live_subgraphs_by_sheet_and_name: std::collections::BTreeMap::new(),
        live_run_erc_handles: Vec::new(),
        live_creation_ranks: std::collections::BTreeMap::new(),
        live_handles_by_instance: std::collections::BTreeMap::new(),
        subgraphs_by_name: BTreeMap::from([("/SIG".to_string(), vec![0, 1])]),
        subgraphs_by_sheet_and_name: BTreeMap::from([
            (
                "/a".to_string(),
                BTreeMap::from([
                    ("/SIG".to_string(), vec![0]),
                ]),
            ),
            (
                "/b".to_string(),
                BTreeMap::from([
                    ("/SIG".to_string(), vec![1]),
                ]),
            ),
        ]),
        symbol_pins_by_symbol: BTreeMap::new(),
        projected_symbol_pin_inventories: Vec::new(),
        pin_subgraph_identities: BTreeMap::new(),
        pin_subgraph_identities_by_location: BTreeMap::new(),
        point_subgraph_identities: BTreeMap::new(),
        label_subgraph_identities: BTreeMap::new(),
        no_connect_subgraph_identities: BTreeMap::new(),
        sheet_pin_subgraph_identities: BTreeMap::new(),
        connected_items: ConnectedItemsCache::default(),
    };

    let label_subgraphs = reduced_project_label_connectivity_subgraphs(&graph);

    assert_eq!(label_subgraphs.len(), 1);
    assert!(label_subgraphs[0].has_no_connect);
}

#[test]
fn live_label_connectivity_subgraphs_aggregate_cross_sheet_no_connect() {
    let connection_a = test_net_connection("/SIG", "SIG", "/SIG", "/a");
    let connection_b = test_net_connection("/SIG", "SIG", "/SIG", "/b");
    let mut label_subgraph = test_net_subgraph(1, connection_a.clone(), Vec::new(), "/a");
    label_subgraph.label_links.push(ReducedLabelLink {
        schematic_path: std::path::PathBuf::from("a.kicad_sch"),
        source_item_index: 0,
        label_uuid: None,
        at: PointKey(1, 2),
        kind: LabelKind::Global,
        dangling: false,
        non_endpoint_wire_segment_count: 0,
        connection: connection_a,
    });

    let mut same_name_subgraph = test_net_subgraph(2, connection_b, Vec::new(), "/b");
    same_name_subgraph.has_no_connect = true;

    let graph = test_graph_with_live_subgraphs(vec![label_subgraph, same_name_subgraph]);
    let label_subgraphs = reduced_project_label_connectivity_subgraphs(&graph);

    assert_eq!(label_subgraphs.len(), 1);
    assert!(label_subgraphs[0].has_no_connect);
}

#[test]
fn reduced_label_connectivity_subgraphs_do_not_aggregate_neighbor_parent_chain_no_connect() {
    let connection = test_net_connection("/SIG", "SIG", "/SIG", "");
    let mut label_subgraph = test_net_subgraph(1, connection.clone(), Vec::new(), "");
    label_subgraph.label_links.push(ReducedLabelLink {
        schematic_path: std::path::PathBuf::from("root.kicad_sch"),
        source_item_index: 0,
        label_uuid: None,
        at: PointKey(1, 2),
        kind: LabelKind::Local,
        dangling: false,
        non_endpoint_wire_segment_count: 0,
        connection: connection.clone(),
    });

    let neighbor_connection = test_net_connection("/SIG", "SIG", "/SIG", "");
    let mut same_name_subgraph = test_net_subgraph(2, neighbor_connection, Vec::new(), "");
    same_name_subgraph
        .bus_parent_links
        .push(ReducedProjectBusNeighborLink {
            member: test_bus_member("BUS", "BUS", "/BUS"),
            subgraph_index: 2,
        });
    same_name_subgraph.bus_parent_indexes.push(2);

    let mut parent_subgraph = test_net_subgraph(
        3,
        test_net_connection("/BUS", "BUS", "/BUS", ""),
        Vec::new(),
        "",
    );
    parent_subgraph.has_no_connect = true;

    let graph = ReducedProjectNetGraph {
        subgraphs: vec![label_subgraph, same_name_subgraph, parent_subgraph],
        live_subgraphs: Vec::new(),
        dangling_directive_label_links: Vec::new(),
        four_way_junction_points: Vec::new(),
        junction_endpoints: BTreeMap::new(),
        nc_pin_connected_points: BTreeMap::new(),
        named_label_entries: Vec::new(),
        live_wire_items_by_path: BTreeMap::new(),
        live_bus_items_by_path: BTreeMap::new(),
        label_name_caches: ReducedProjectLabelNameCaches::default(),
        live_point_subgraph_identities: BTreeMap::new(),
        live_sheet_pin_subgraph_identities: BTreeMap::new(),
        live_item_subgraph_identities: BTreeMap::new(),
        live_handle_positions: BTreeMap::new(),
        live_label_subgraph_identities: BTreeMap::new(),
        live_no_connect_subgraph_identities: BTreeMap::new(),
        live_symbol_pin_identities: crate::connectivity::LiveSymbolPinIdentities::default(),
        live_bus_entry_identities: crate::connectivity::LiveBusEntryIdentities::default(),
        live_bus_connection_owners_by_ptr: BTreeMap::new(),
        live_base_pin_points: std::collections::BTreeMap::new(),
        live_hierarchy_parents: crate::connectivity::LiveHierarchyParentMap::default(),
        reduced_hier_child_index_map: std::collections::BTreeMap::new(),
        reduced_base_pin_points: std::collections::BTreeMap::new(),
        live_subgraphs_by_name: std::collections::BTreeMap::new(),
        live_subgraphs_by_sheet_and_name: std::collections::BTreeMap::new(),
        live_run_erc_handles: Vec::new(),
        live_creation_ranks: std::collections::BTreeMap::new(),
        live_handles_by_instance: std::collections::BTreeMap::new(),
        subgraphs_by_name: BTreeMap::from([("/SIG".to_string(), vec![0, 1])]),
        subgraphs_by_sheet_and_name: BTreeMap::from([
            (
                String::new(),
                BTreeMap::from([
                    ("/SIG".to_string(), vec![0, 1]),
                ]),
            ),
        ]),
        symbol_pins_by_symbol: BTreeMap::new(),
        projected_symbol_pin_inventories: Vec::new(),
        pin_subgraph_identities: BTreeMap::new(),
        pin_subgraph_identities_by_location: BTreeMap::new(),
        point_subgraph_identities: BTreeMap::new(),
        label_subgraph_identities: BTreeMap::new(),
        no_connect_subgraph_identities: BTreeMap::new(),
        sheet_pin_subgraph_identities: BTreeMap::new(),
        connected_items: ConnectedItemsCache::default(),
    };

    let label_subgraphs = reduced_project_label_connectivity_subgraphs(&graph);

    assert_eq!(label_subgraphs.len(), 1);
    assert!(!label_subgraphs[0].has_no_connect);
}

#[test]
fn live_label_connectivity_subgraphs_do_not_aggregate_neighbor_parent_chain_no_connect() {
    let connection = test_net_connection("/SIG", "SIG", "/SIG", "");
    let mut label_subgraph = test_net_subgraph(1, connection.clone(), Vec::new(), "");
    label_subgraph.label_links.push(ReducedLabelLink {
        schematic_path: std::path::PathBuf::from("root.kicad_sch"),
        source_item_index: 0,
        label_uuid: None,
        at: PointKey(1, 2),
        kind: LabelKind::Local,
        dangling: false,
        non_endpoint_wire_segment_count: 0,
        connection: connection.clone(),
    });

    let neighbor_connection = test_net_connection("/SIG", "SIG", "/SIG", "");
    let mut same_name_subgraph = test_net_subgraph(2, neighbor_connection, Vec::new(), "");
    same_name_subgraph.bus_parent_indexes.push(2);

    let mut parent_subgraph = test_net_subgraph(
        3,
        test_net_connection("/BUS", "BUS", "/BUS", ""),
        Vec::new(),
        "",
    );
    parent_subgraph.has_no_connect = true;

    let graph = test_graph_with_live_subgraphs(vec![
        label_subgraph,
        same_name_subgraph,
        parent_subgraph,
    ]);
    let label_subgraphs = reduced_project_label_connectivity_subgraphs(&graph);

    assert_eq!(label_subgraphs.len(), 1);
    assert!(!label_subgraphs[0].has_no_connect);
}

#[test]
fn live_label_connectivity_subgraphs_aggregate_neighbor_parent_local_hierarchy() {
    let connection = test_net_connection("/SIG", "SIG", "/SIG", "");
    let mut label_subgraph = test_net_subgraph(1, connection.clone(), Vec::new(), "");
    label_subgraph.label_links.push(ReducedLabelLink {
        schematic_path: std::path::PathBuf::from("root.kicad_sch"),
        source_item_index: 0,
        label_uuid: None,
        at: PointKey(1, 2),
        kind: LabelKind::Local,
        dangling: false,
        non_endpoint_wire_segment_count: 0,
        connection: connection.clone(),
    });

    let neighbor_connection = test_net_connection("/SIG", "SIG", "/SIG", "");
    let mut same_name_subgraph = test_net_subgraph(2, neighbor_connection, Vec::new(), "");
    same_name_subgraph
        .hier_sheet_pins
        .push(ReducedHierSheetPinLink {
            schematic_path: std::path::PathBuf::from("root.kicad_sch"),
            at: PointKey(5, 6),
            child_sheet_uuid: Some("child".to_string()),
            connection: test_net_connection("/SIG", "SIG", "/SIG", ""),
        });
    same_name_subgraph.bus_parent_indexes.push(2);

    let mut parent_subgraph = test_net_subgraph(
        3,
        test_net_connection("/BUS", "BUS", "/BUS", ""),
        Vec::new(),
        "",
    );
    parent_subgraph
        .hier_sheet_pins
        .push(ReducedHierSheetPinLink {
            schematic_path: std::path::PathBuf::from("root.kicad_sch"),
            at: PointKey(7, 8),
            child_sheet_uuid: Some("child-parent".to_string()),
            connection: test_net_connection("/BUS", "BUS", "/BUS", ""),
        });

    let graph = test_graph_with_live_subgraphs(vec![
        label_subgraph,
        same_name_subgraph,
        parent_subgraph,
    ]);
    let label_subgraphs = reduced_project_label_connectivity_subgraphs(&graph);

    assert_eq!(label_subgraphs.len(), 1);
    assert!(label_subgraphs[0].has_local_hierarchy);
}

#[test]
fn reduced_label_connectivity_subgraphs_aggregate_neighbor_direct_local_hierarchy_same_sheet() {
    let connection = test_net_connection("/SIG", "SIG", "/SIG", "");
    let mut label_subgraph = test_net_subgraph(1, connection.clone(), Vec::new(), "");
    label_subgraph.label_links.push(ReducedLabelLink {
        schematic_path: std::path::PathBuf::from("root.kicad_sch"),
        source_item_index: 0,
        label_uuid: None,
        at: PointKey(1, 2),
        kind: LabelKind::Local,
        dangling: false,
        non_endpoint_wire_segment_count: 0,
        connection: connection.clone(),
    });

    let neighbor_connection = test_net_connection("/SIG", "SIG", "/SIG", "");
    let mut same_name_subgraph = test_net_subgraph(2, neighbor_connection, Vec::new(), "");
    same_name_subgraph
        .hier_sheet_pins
        .push(ReducedHierSheetPinLink {
            schematic_path: std::path::PathBuf::from("root.kicad_sch"),
            at: PointKey(5, 6),
            child_sheet_uuid: Some("child".to_string()),
            connection: test_net_connection("/SIG", "SIG", "/SIG", ""),
        });

    let graph = ReducedProjectNetGraph {
        subgraphs: vec![label_subgraph, same_name_subgraph],
        live_subgraphs: Vec::new(),
        dangling_directive_label_links: Vec::new(),
        four_way_junction_points: Vec::new(),
        junction_endpoints: BTreeMap::new(),
        nc_pin_connected_points: BTreeMap::new(),
        named_label_entries: Vec::new(),
        live_wire_items_by_path: BTreeMap::new(),
        live_bus_items_by_path: BTreeMap::new(),
        label_name_caches: ReducedProjectLabelNameCaches::default(),
        live_point_subgraph_identities: BTreeMap::new(),
        live_sheet_pin_subgraph_identities: BTreeMap::new(),
        live_item_subgraph_identities: BTreeMap::new(),
        live_handle_positions: BTreeMap::new(),
        live_label_subgraph_identities: BTreeMap::new(),
        live_no_connect_subgraph_identities: BTreeMap::new(),
        live_symbol_pin_identities: crate::connectivity::LiveSymbolPinIdentities::default(),
        live_bus_entry_identities: crate::connectivity::LiveBusEntryIdentities::default(),
        live_bus_connection_owners_by_ptr: BTreeMap::new(),
        live_base_pin_points: std::collections::BTreeMap::new(),
        live_hierarchy_parents: crate::connectivity::LiveHierarchyParentMap::default(),
        reduced_hier_child_index_map: std::collections::BTreeMap::new(),
        reduced_base_pin_points: std::collections::BTreeMap::new(),
        live_subgraphs_by_name: std::collections::BTreeMap::new(),
        live_subgraphs_by_sheet_and_name: std::collections::BTreeMap::new(),
        live_run_erc_handles: Vec::new(),
        live_creation_ranks: std::collections::BTreeMap::new(),
        live_handles_by_instance: std::collections::BTreeMap::new(),
        subgraphs_by_name: BTreeMap::from([("/SIG".to_string(), vec![0, 1])]),
        subgraphs_by_sheet_and_name: BTreeMap::from([
            (
                String::new(),
                BTreeMap::from([
                    ("/SIG".to_string(), vec![0, 1]),
                ]),
            ),
        ]),
        symbol_pins_by_symbol: BTreeMap::new(),
        projected_symbol_pin_inventories: Vec::new(),
        pin_subgraph_identities: BTreeMap::new(),
        pin_subgraph_identities_by_location: BTreeMap::new(),
        point_subgraph_identities: BTreeMap::new(),
        label_subgraph_identities: BTreeMap::new(),
        no_connect_subgraph_identities: BTreeMap::new(),
        sheet_pin_subgraph_identities: BTreeMap::new(),
        connected_items: ConnectedItemsCache::default(),
    };

    let label_subgraphs = reduced_project_label_connectivity_subgraphs(&graph);

    assert_eq!(label_subgraphs.len(), 1);
    assert!(label_subgraphs[0].has_local_hierarchy);
}

#[test]
fn live_label_connectivity_subgraphs_aggregate_neighbor_direct_local_hierarchy_same_sheet() {
    let connection = test_net_connection("/SIG", "SIG", "/SIG", "");
    let mut label_subgraph = test_net_subgraph(1, connection.clone(), Vec::new(), "");
    label_subgraph.label_links.push(ReducedLabelLink {
        schematic_path: std::path::PathBuf::from("root.kicad_sch"),
        source_item_index: 0,
        label_uuid: None,
        at: PointKey(1, 2),
        kind: LabelKind::Local,
        dangling: false,
        non_endpoint_wire_segment_count: 0,
        connection: connection.clone(),
    });

    let neighbor_connection = test_net_connection("/SIG", "SIG", "/SIG", "");
    let mut same_name_subgraph = test_net_subgraph(2, neighbor_connection, Vec::new(), "");
    same_name_subgraph
        .hier_sheet_pins
        .push(ReducedHierSheetPinLink {
            schematic_path: std::path::PathBuf::from("root.kicad_sch"),
            at: PointKey(5, 6),
            child_sheet_uuid: Some("child".to_string()),
            connection: test_net_connection("/SIG", "SIG", "/SIG", ""),
        });

    let graph = test_graph_with_live_subgraphs(vec![label_subgraph, same_name_subgraph]);
    let label_subgraphs = reduced_project_label_connectivity_subgraphs(&graph);

    assert_eq!(label_subgraphs.len(), 1);
    assert!(label_subgraphs[0].has_local_hierarchy);
}

#[test]
fn reduced_label_connectivity_subgraphs_flag_bus_member_hierarchy_route() {
    let connection = test_net_connection("/SIG1", "SIG1", "/SIG1", "");
    let mut label_subgraph = test_net_subgraph(1, connection.clone(), Vec::new(), "");
    label_subgraph.label_links.push(ReducedLabelLink {
        schematic_path: std::path::PathBuf::from("root.kicad_sch"),
        source_item_index: 0,
        label_uuid: None,
        at: PointKey(1, 2),
        kind: LabelKind::Local,
        dangling: false,
        non_endpoint_wire_segment_count: 0,
        connection,
    });
    label_subgraph.bus_parent_indexes.push(1);
    label_subgraph
        .bus_parent_links
        .push(ReducedProjectBusNeighborLink {
            member: test_bus_member("SIG1", "SIG1", "/SIG1"),
            subgraph_index: 1,
        });

    let mut root_bus = test_net_subgraph(
        2,
        test_bus_connection(
            "/BUS",
            "BUS",
            "/BUS",
            "",
            vec![test_bus_member("SIG1", "SIG1", "/SIG1")],
        ),
        Vec::new(),
        "",
    );
    root_bus.hier_child_indexes.push(2);
    root_bus
        .bus_neighbor_links
        .push(ReducedProjectBusNeighborLink {
            member: test_bus_member("SIG1", "SIG1", "/SIG1"),
            subgraph_index: 0,
        });

    let mut child_bus = test_net_subgraph(
        3,
        test_bus_connection(
            "/child/BUS",
            "BUS",
            "/child/BUS",
            "/child",
            vec![test_bus_member("SIG1", "SIG1", "/SIG1")],
        ),
        Vec::new(),
        "/child",
    );
    child_bus.hier_parent_index = Some(1);
    child_bus
        .bus_neighbor_links
        .push(ReducedProjectBusNeighborLink {
            member: test_bus_member("SIG1", "SIG1", "/SIG1"),
            subgraph_index: 3,
        });

    let mut child_member = test_net_subgraph(
        4,
        test_net_connection("/child/SIG1", "SIG1", "/child/SIG1", "/child"),
        Vec::new(),
        "/child",
    );
    child_member.hier_ports.push(ReducedHierPortLink {
        schematic_path: std::path::PathBuf::from("child.kicad_sch"),
        at: PointKey(5, 6),
        connection: test_net_connection("/child/SIG1", "SIG1", "/child/SIG1", "/child"),
    });

    let graph = ReducedProjectNetGraph {
        subgraphs: vec![label_subgraph, root_bus, child_bus, child_member],
        live_subgraphs: Vec::new(),
        dangling_directive_label_links: Vec::new(),
        four_way_junction_points: Vec::new(),
        junction_endpoints: BTreeMap::new(),
        nc_pin_connected_points: BTreeMap::new(),
        named_label_entries: Vec::new(),
        live_wire_items_by_path: BTreeMap::new(),
        live_bus_items_by_path: BTreeMap::new(),
        label_name_caches: ReducedProjectLabelNameCaches::default(),
        live_point_subgraph_identities: BTreeMap::new(),
        live_sheet_pin_subgraph_identities: BTreeMap::new(),
        live_item_subgraph_identities: BTreeMap::new(),
        live_handle_positions: BTreeMap::new(),
        live_label_subgraph_identities: BTreeMap::new(),
        live_no_connect_subgraph_identities: BTreeMap::new(),
        live_symbol_pin_identities: crate::connectivity::LiveSymbolPinIdentities::default(),
        live_bus_entry_identities: crate::connectivity::LiveBusEntryIdentities::default(),
        live_bus_connection_owners_by_ptr: BTreeMap::new(),
        live_base_pin_points: std::collections::BTreeMap::new(),
        live_hierarchy_parents: crate::connectivity::LiveHierarchyParentMap::default(),
        reduced_hier_child_index_map: std::collections::BTreeMap::new(),
        reduced_base_pin_points: std::collections::BTreeMap::new(),
        live_subgraphs_by_name: std::collections::BTreeMap::new(),
        live_subgraphs_by_sheet_and_name: std::collections::BTreeMap::new(),
        live_run_erc_handles: Vec::new(),
        live_creation_ranks: std::collections::BTreeMap::new(),
        live_handles_by_instance: std::collections::BTreeMap::new(),
        subgraphs_by_name: BTreeMap::from([("/SIG1".to_string(), vec![0])]),
        subgraphs_by_sheet_and_name: BTreeMap::from([
            (
                String::new(),
                BTreeMap::from([
                    ("/SIG1".to_string(), vec![0]),
                ]),
            ),
        ]),
        symbol_pins_by_symbol: BTreeMap::new(),
        projected_symbol_pin_inventories: Vec::new(),
        pin_subgraph_identities: BTreeMap::new(),
        pin_subgraph_identities_by_location: BTreeMap::new(),
        point_subgraph_identities: BTreeMap::new(),
        label_subgraph_identities: BTreeMap::new(),
        no_connect_subgraph_identities: BTreeMap::new(),
        sheet_pin_subgraph_identities: BTreeMap::new(),
        connected_items: ConnectedItemsCache::default(),
    };

    let label_subgraphs = reduced_project_label_connectivity_subgraphs(&graph);

    assert_eq!(label_subgraphs.len(), 1);
    assert!(label_subgraphs[0].has_bus_member_hierarchy_route);
}

#[test]
fn live_label_connectivity_subgraphs_flag_bus_member_hierarchy_route() {
    let connection = test_net_connection("/SIG1", "SIG1", "/SIG1", "");
    let mut label_subgraph = test_net_subgraph(1, connection.clone(), Vec::new(), "");
    label_subgraph.label_links.push(ReducedLabelLink {
        schematic_path: std::path::PathBuf::from("root.kicad_sch"),
        source_item_index: 0,
        label_uuid: None,
        at: PointKey(1, 2),
        kind: LabelKind::Local,
        dangling: false,
        non_endpoint_wire_segment_count: 0,
        connection,
    });
    label_subgraph.bus_parent_indexes.push(1);

    let mut root_bus = test_net_subgraph(
        2,
        test_bus_connection(
            "/BUS",
            "BUS",
            "/BUS",
            "",
            vec![test_bus_member("SIG1", "SIG1", "/SIG1")],
        ),
        Vec::new(),
        "",
    );
    root_bus.hier_child_indexes.push(2);

    let mut child_bus = test_net_subgraph(
        3,
        test_bus_connection(
            "/child/BUS",
            "BUS",
            "/child/BUS",
            "/child",
            vec![test_bus_member("SIG1", "SIG1", "/SIG1")],
        ),
        Vec::new(),
        "/child",
    );
    child_bus.hier_parent_index = Some(1);

    let mut child_member = test_net_subgraph(
        4,
        test_net_connection("/child/SIG1", "SIG1", "/child/SIG1", "/child"),
        Vec::new(),
        "/child",
    );
    child_member.hier_ports.push(ReducedHierPortLink {
        schematic_path: std::path::PathBuf::from("child.kicad_sch"),
        at: PointKey(5, 6),
        connection: test_net_connection("/child/SIG1", "SIG1", "/child/SIG1", "/child"),
    });

    let graph =
        test_graph_with_live_subgraphs(vec![label_subgraph, root_bus, child_bus, child_member]);
    {
        let live = &graph.live_subgraphs;
        live[0]
            .borrow_mut()
            .bus_parent_links
            .push(Rc::new(RefCell::new(crate::connectivity::LiveReducedSubgraphLink {
                member: Rc::new(RefCell::new(
                    test_bus_member("SIG1", "SIG1", "/SIG1").into(),
                )),
                #[cfg(test)]
                subgraph_index: 1,
                subgraph_handle: Rc::downgrade(&live[1]),
            })));
        live[1]
            .borrow_mut()
            .bus_neighbor_links
            .push(Rc::new(RefCell::new(crate::connectivity::LiveReducedSubgraphLink {
                member: Rc::new(RefCell::new(
                    test_bus_member("SIG1", "SIG1", "/SIG1").into(),
                )),
                #[cfg(test)]
                subgraph_index: 0,
                subgraph_handle: Rc::downgrade(&live[0]),
            })));
        live[2]
            .borrow_mut()
            .bus_neighbor_links
            .push(Rc::new(RefCell::new(crate::connectivity::LiveReducedSubgraphLink {
                member: Rc::new(RefCell::new(
                    test_bus_member("SIG1", "SIG1", "/SIG1").into(),
                )),
                #[cfg(test)]
                subgraph_index: 3,
                subgraph_handle: Rc::downgrade(&live[3]),
            })));
    }

    let label_subgraphs = reduced_project_label_connectivity_subgraphs(&graph);

    assert_eq!(label_subgraphs.len(), 1);
    assert!(label_subgraphs[0].has_bus_member_hierarchy_route);
}

#[test]
fn reduced_no_connect_outcome_skips_hier_pin_overlap_even_with_other_pins() {
    let graph = ReducedProjectNetGraph {
        subgraphs: vec![ReducedProjectSubgraphEntry {
            subgraph_code: 1,
            code: 1,
            name: "/SIG".to_string(),
            resolved_connection: test_net_connection("/SIG", "SIG", "/SIG", ""),
            driver_connection: test_net_connection("/SIG", "SIG", "/SIG", ""),
            chosen_driver_index: None,
            drivers: Vec::new(),
            class: String::new(),
            netclasses: Default::default(),
            source_items: BTreeMap::new(),
            has_no_connect: false,
            sheet_instance_path: String::new(),
            anchor: PointKey(0, 0),
            points: Vec::new(),
            nodes: Vec::new(),
            base_pins: vec![
                test_base_pin(
                    "",
                    "sym-a",
                    PointKey(0, 0),
                    "1",
                    "input",
                    test_net_connection("/SIG", "SIG", "/SIG", ""),
                ),
                test_base_pin(
                    "",
                    "sym-b",
                    PointKey(20, 0),
                    "1",
                    "input",
                    test_net_connection("/SIG", "SIG", "/SIG", ""),
                ),
            ],
            label_links: Vec::new(),
            no_connect_points: vec![ReducedNoConnectPoint {
                schematic_path: std::path::PathBuf::from("root.kicad_sch"),
                at: PointKey(0, 0),
            }],
            hier_sheet_pins: vec![ReducedHierSheetPinLink {
                schematic_path: std::path::PathBuf::from("root.kicad_sch"),
                at: PointKey(0, 0),
                child_sheet_uuid: Some("child".to_string()),
                connection: test_net_connection("/SIG", "SIG", "/SIG", ""),
            }],
            hier_ports: Vec::new(),
            bus_members: Vec::new(),
            bus_items: Vec::new(),
            wire_items: Vec::new(),
            bus_neighbor_links: Vec::new(),
            bus_parent_links: Vec::new(),
            bus_parent_indexes: Vec::new(),
            hier_parent_index: None,
            hier_child_indexes: Vec::new(),
        }],
        live_subgraphs: Vec::new(),
        dangling_directive_label_links: Vec::new(),
        four_way_junction_points: Vec::new(),
        junction_endpoints: BTreeMap::new(),
        nc_pin_connected_points: BTreeMap::new(),
        named_label_entries: Vec::new(),
        live_wire_items_by_path: BTreeMap::new(),
        live_bus_items_by_path: BTreeMap::new(),
        label_name_caches: ReducedProjectLabelNameCaches::default(),
        live_point_subgraph_identities: BTreeMap::new(),
        live_sheet_pin_subgraph_identities: BTreeMap::new(),
        live_item_subgraph_identities: BTreeMap::new(),
        live_handle_positions: BTreeMap::new(),
        live_label_subgraph_identities: BTreeMap::new(),
        live_no_connect_subgraph_identities: BTreeMap::new(),
        live_symbol_pin_identities: crate::connectivity::LiveSymbolPinIdentities::default(),
        live_bus_entry_identities: crate::connectivity::LiveBusEntryIdentities::default(),
        live_bus_connection_owners_by_ptr: BTreeMap::new(),
        live_base_pin_points: std::collections::BTreeMap::new(),
        live_hierarchy_parents: crate::connectivity::LiveHierarchyParentMap::default(),
        reduced_hier_child_index_map: std::collections::BTreeMap::new(),
        reduced_base_pin_points: std::collections::BTreeMap::new(),
        live_subgraphs_by_name: std::collections::BTreeMap::new(),
        live_subgraphs_by_sheet_and_name: std::collections::BTreeMap::new(),
        live_run_erc_handles: Vec::new(),
        live_creation_ranks: std::collections::BTreeMap::new(),
        live_handles_by_instance: std::collections::BTreeMap::new(),
        subgraphs_by_name: BTreeMap::from([("/SIG".to_string(), vec![0])]),
        subgraphs_by_sheet_and_name: BTreeMap::from([
            (
                String::new(),
                BTreeMap::from([
                    ("/SIG".to_string(), vec![0]),
                ]),
            ),
        ]),
        symbol_pins_by_symbol: BTreeMap::new(),
        projected_symbol_pin_inventories: Vec::new(),
        pin_subgraph_identities: BTreeMap::new(),
        pin_subgraph_identities_by_location: BTreeMap::new(),
        point_subgraph_identities: BTreeMap::new(),
        label_subgraph_identities: BTreeMap::new(),
        no_connect_subgraph_identities: BTreeMap::new(),
        sheet_pin_subgraph_identities: BTreeMap::new(),
        connected_items: ConnectedItemsCache::default(),
    };

    let outcomes = crate::connectivity::reduced_project_no_connect_marker_outcomes(&graph);

    assert!(outcomes.is_empty());
}

#[test]
fn live_no_connect_outcome_skips_hier_pin_overlap_even_with_other_pins() {
    let reduced = vec![ReducedProjectSubgraphEntry {
        subgraph_code: 1,
        code: 1,
        name: "/SIG".to_string(),
        resolved_connection: test_net_connection("/SIG", "SIG", "/SIG", ""),
        driver_connection: test_net_connection("/SIG", "SIG", "/SIG", ""),
        chosen_driver_index: None,
        drivers: Vec::new(),
        class: String::new(),
        netclasses: Default::default(),
        source_items: BTreeMap::new(),
        has_no_connect: false,
        sheet_instance_path: String::new(),
        anchor: PointKey(0, 0),
        points: Vec::new(),
        nodes: Vec::new(),
        base_pins: vec![
            test_base_pin(
                "",
                "sym-a",
                PointKey(0, 0),
                "1",
                "input",
                test_net_connection("/SIG", "SIG", "/SIG", ""),
            ),
            test_base_pin(
                "",
                "sym-b",
                PointKey(20, 0),
                "1",
                "input",
                test_net_connection("/SIG", "SIG", "/SIG", ""),
            ),
        ],
        label_links: Vec::new(),
        no_connect_points: vec![ReducedNoConnectPoint {
            schematic_path: std::path::PathBuf::from("root.kicad_sch"),
            at: PointKey(0, 0),
        }],
        hier_sheet_pins: vec![ReducedHierSheetPinLink {
            schematic_path: std::path::PathBuf::from("root.kicad_sch"),
            at: PointKey(0, 0),
            child_sheet_uuid: Some("child".to_string()),
            connection: test_net_connection("/SIG", "SIG", "/SIG", ""),
        }],
        hier_ports: Vec::new(),
        bus_members: Vec::new(),
        bus_items: Vec::new(),
        wire_items: Vec::new(),
        bus_neighbor_links: Vec::new(),
        bus_parent_links: Vec::new(),
        bus_parent_indexes: Vec::new(),
        hier_parent_index: None,
        hier_child_indexes: Vec::new(),
    }];
    let graph = test_graph_with_live_subgraphs(reduced);

    let outcomes = crate::connectivity::reduced_project_no_connect_marker_outcomes(&graph);

    assert!(outcomes.is_empty());
}

#[test]
fn live_bus_entry_conflict_candidate_uses_connected_bus_owner() {
    let bus_connection = test_bus_connection(
        "/BUS",
        "BUS",
        "/BUS",
        "",
        vec![test_bus_member("BUS0", "BUS0", "/BUS0")],
    );
    let mut bus_subgraph = test_net_subgraph(1, bus_connection.clone(), Vec::new(), "");
    bus_subgraph.bus_items.push(ReducedSubgraphWireItem {
        schematic_path: std::path::PathBuf::from("root.kicad_sch"),
        start: PointKey(0f64.to_bits(), 0f64.to_bits()),
        end: PointKey(10f64.to_bits(), 0f64.to_bits()),
        is_bus_entry: false,
        start_is_wire_side: false,
        connected_bus_subgraph_index: None,
    });

    let net_connection = test_net_connection("/NET", "NET", "/NET", "");
    let mut entry_subgraph = test_net_subgraph(2, net_connection.clone(), Vec::new(), "");
    entry_subgraph.wire_items.push(ReducedSubgraphWireItem {
        schematic_path: std::path::PathBuf::from("root.kicad_sch"),
        start: PointKey(20f64.to_bits(), 10f64.to_bits()),
        end: PointKey(5f64.to_bits(), 0f64.to_bits()),
        is_bus_entry: true,
        start_is_wire_side: true,
        connected_bus_subgraph_index: None,
    });
    entry_subgraph.base_pins.push(test_base_pin(
        "",
        "sym-net",
        PointKey(20f64.to_bits(), 10f64.to_bits()),
        "1",
        "input",
        net_connection,
    ));

    let graph = test_graph_with_live_subgraphs(vec![bus_subgraph, entry_subgraph]);
    let candidate =
        crate::connectivity::live_reduced_subgraph_bus_entry_conflict_candidate(&graph.live_subgraphs[1])
            .expect("bus-entry conflict candidate");

    assert_eq!(candidate.bus_name, "BUS");
    assert_eq!(candidate.bus_members, vec!["/BUS0".to_string()]);
    assert_eq!(candidate.test_names, vec!["/NET".to_string()]);
    assert_eq!(
        candidate.bus_entry_path,
        std::path::PathBuf::from("root.kicad_sch")
    );
    assert_eq!(candidate.entry_at, [5.0, 0.0]);
}

#[test]
fn reduced_no_connect_parent_chain_uses_source_index_when_handles_reorder() {
    let child_connection = test_net_connection("/SIG", "SIG", "/SIG", "");
    let mut child = test_net_subgraph(1, child_connection, Vec::new(), "");
    child.bus_parent_indexes.push(1);

    let mut parent = test_net_subgraph(
        2,
        test_net_connection("/BUS", "BUS", "/BUS", ""),
        Vec::new(),
        "",
    );
    parent.has_no_connect = true;

    let mut graph = test_graph_with_live_subgraphs(vec![child, parent]);
    graph.live_subgraphs.swap(0, 1);

    assert!(crate::connectivity::reduced_project_subgraph_has_no_connect_via_parent_chain(&graph, 0));
}

#[test]
fn live_dangling_bus_entry_uses_effective_connected_bus_driver_when_chosen_missing() {
    let right_bus = test_bus_connection("/RIGHT", "RIGHT", "/RIGHT", "", Vec::new());
    let graph = test_graph_with_live_subgraphs(vec![
        ReducedProjectSubgraphEntry {
            subgraph_code: 1,
            code: 1,
            name: "/WRONG".to_string(),
            resolved_connection: test_bus_connection(
                "/WRONG",
                "WRONG",
                "/WRONG",
                "",
                Vec::new(),
            ),
            driver_connection: test_bus_connection("/WRONG", "WRONG", "/WRONG", "", Vec::new()),
            chosen_driver_index: None,
            drivers: vec![ReducedProjectStrongDriver {
                kind: ReducedProjectDriverKind::Label,
                priority: crate::connectivity::reduced_local_label_driver_priority(),
                connection: right_bus,
                identity: None,
            }],
            class: String::new(),
            netclasses: Default::default(),
            source_items: BTreeMap::new(),
            has_no_connect: false,
            sheet_instance_path: String::new(),
            anchor: PointKey(0, 0),
            points: vec![PointKey(0, 0)],
            nodes: Vec::new(),
            base_pins: Vec::new(),
            label_links: Vec::new(),
            no_connect_points: Vec::new(),
            hier_sheet_pins: Vec::new(),
            hier_ports: Vec::new(),
            bus_members: Vec::new(),
            bus_items: vec![ReducedSubgraphWireItem {
                schematic_path: std::path::PathBuf::from("root.kicad_sch"),
                start: crate::connectivity::point_key([0.0, 0.0]),
                end: crate::connectivity::point_key([10.0, 0.0]),
                is_bus_entry: false,
                start_is_wire_side: false,
                connected_bus_subgraph_index: None,
            }],
            wire_items: Vec::new(),
            bus_neighbor_links: Vec::new(),
            bus_parent_links: Vec::new(),
            bus_parent_indexes: Vec::new(),
            hier_parent_index: None,
            hier_child_indexes: Vec::new(),
        },
        ReducedProjectSubgraphEntry {
            subgraph_code: 2,
            code: 2,
            name: "/NET".to_string(),
            resolved_connection: test_net_connection("/NET", "NET", "/NET", ""),
            driver_connection: test_net_connection("/NET", "NET", "/NET", ""),
            chosen_driver_index: None,
            drivers: Vec::new(),
            class: String::new(),
            netclasses: Default::default(),
            source_items: BTreeMap::new(),
            has_no_connect: false,
            sheet_instance_path: String::new(),
            anchor: PointKey(5, 0),
            points: vec![PointKey(5, 0)],
            nodes: Vec::new(),
            base_pins: vec![test_base_pin(
                "",
                "sym-net",
                crate::connectivity::point_key([6.0, 1.0]),
                "1",
                "input",
                test_net_connection("/NET", "NET", "/NET", ""),
            )],
            label_links: Vec::new(),
            no_connect_points: Vec::new(),
            hier_sheet_pins: Vec::new(),
            hier_ports: Vec::new(),
            bus_members: Vec::new(),
            bus_items: Vec::new(),
            wire_items: vec![ReducedSubgraphWireItem {
                schematic_path: std::path::PathBuf::from("root.kicad_sch"),
                start: crate::connectivity::point_key([6.0, 1.0]),
                end: crate::connectivity::point_key([5.0, 0.0]),
                is_bus_entry: true,
                start_is_wire_side: true,
                connected_bus_subgraph_index: Some(0),
            }],
            bus_neighbor_links: Vec::new(),
            bus_parent_links: Vec::new(),
            bus_parent_indexes: Vec::new(),
            hier_parent_index: None,
            hier_child_indexes: Vec::new(),
        },
    ]);

    let endpoints = crate::connectivity::reduced_project_dangling_wire_endpoint_events(&graph);

    // Upstream SCH_BUS_WIRE_ENTRY::UpdateDanglingState: the wire side
    // (start) is dangling when no wire/bus end matches there — a pin
    // at the start does not count (only WIRE_END/BUS_END items do) —
    // while the bus side (end on the bus segment) is connected.
    assert_eq!(endpoints.len(), 1);
    assert!(endpoints[0].is_bus_entry);
    assert_eq!(endpoints[0].at, crate::connectivity::point_key([6.0, 1.0]));
}

#[test]
fn reduced_project_item_identity_covers_labels_and_no_connects() {
    let path = env::temp_dir().join(format!(
        "ki2_connectivity_project_items_{}.kicad_sch",
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("clock")
            .as_nanos()
    ));

    fs::write(
        &path,
        r#"(kicad_sch
  (version 20260306)
  (generator "ki2")
  (uuid "73050000-0000-0000-0000-000000000103")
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
(uuid "73050000-0000-0000-0000-000000000104")
(at 0 0 0)
(property "Reference" "R1" (at 0 0 0) (effects (font (size 1 1))))
(property "Value" "10k" (at 0 0 0) (effects (font (size 1 1)))))
  (wire (pts (xy 0 0) (xy 10 0)))
  (global_label "NET_A" (shape input) (at 10 0 0) (effects (font (size 1 1))))
  (no_connect (at 10 0)))"#,
    )
    .expect("write schematic");

    let loaded = load_schematic_tree(&path).expect("load tree");
    let sheet_path = loaded
        .sheet_paths
        .iter()
        .find(|sheet_path| sheet_path.instance_path.is_empty())
        .cloned()
        .expect("root sheet path");
    let project = SchematicProject::from_load_result(loaded);
    let graph = project.reduced_project_net_graph(false);
    for (index, subgraph) in graph.subgraphs.iter().enumerate() {
        println!(
            "sg[{index}] name={} driver={} local={} pins={}",
            subgraph.name,
            subgraph.driver_connection.name,
            subgraph.driver_connection.local_name,
            subgraph.base_pins.len()
        );
        for base_pin in &subgraph.base_pins {
            println!(
                "  pin name={:?} num={:?} at=({}, {}) conn={} drv={} keep_local={}",
                base_pin.key.name,
                base_pin.key.number,
                base_pin.key.at.0,
                base_pin.key.at.1,
                base_pin.connection.name,
                base_pin.driver_connection.name,
                base_pin.preserve_local_name_on_refresh
            );
        }
    }
    let schematic = project
        .schematic(&sheet_path.schematic_path)
        .expect("root schematic");

    let label = schematic
        .screen
        .items
        .iter()
        .find_map(|item| match item {
            SchItem::Label(label) => Some(label),
            _ => None,
        })
        .expect("label");
    let no_connect = schematic
        .screen
        .items
        .iter()
        .find_map(|item| match item {
            SchItem::NoConnect(no_connect) => Some(no_connect),
            _ => None,
        })
        .expect("no-connect");

    let by_label =
        test_projected_subgraph_for_label(&graph, &sheet_path, label).expect("label subgraph");
    let by_no_connect =
        test_projected_subgraph_for_no_connect(&graph, &sheet_path, no_connect.at)
            .expect("no-connect subgraph");
    let by_point =
        test_projected_subgraph_at(&graph, &sheet_path, [10.0, 0.0]).expect("point subgraph");

    assert_eq!(by_label.subgraph_code, by_point.subgraph_code);
    assert_eq!(by_no_connect.subgraph_code, by_point.subgraph_code);

    let _ = fs::remove_file(path);
}

#[test]
fn reduced_driver_conflict_uses_chosen_driver_index() {
    let mut subgraph = test_net_subgraph(
        1,
        test_net_connection("/PWR_ALT", "PWR_ALT", "/PWR_ALT", ""),
        vec![
            ReducedProjectStrongDriver {
                kind: ReducedProjectDriverKind::PowerPin,
                priority: crate::connectivity::reduced_global_power_pin_driver_priority(),
                connection: test_net_connection("/PWR", "PWR", "/PWR", ""),
                identity: None,
            },
            ReducedProjectStrongDriver {
                kind: ReducedProjectDriverKind::Label,
                priority: crate::connectivity::reduced_global_label_driver_priority(),
                connection: test_net_connection("/PWR_ALT", "PWR_ALT", "/PWR_ALT", ""),
                identity: None,
            },
        ],
        "",
    );
    subgraph.chosen_driver_index = Some(1);

    let conflict =
        crate::connectivity::reduced_project_subgraph_driver_conflict(&subgraph).expect("driver conflict");

    assert_eq!(conflict.primary_name, "PWR_ALT");
    assert_eq!(conflict.secondary_name, "PWR");
}

#[test]
fn live_driver_conflict_uses_chosen_driver_handle() {
    let mut reduced = vec![test_net_subgraph(
        1,
        test_net_connection("/PWR_ALT", "PWR_ALT", "/PWR_ALT", ""),
        vec![
            ReducedProjectStrongDriver {
                kind: ReducedProjectDriverKind::PowerPin,
                priority: crate::connectivity::reduced_global_power_pin_driver_priority(),
                connection: test_net_connection("/PWR", "PWR", "/PWR", ""),
                identity: None,
            },
            ReducedProjectStrongDriver {
                kind: ReducedProjectDriverKind::Label,
                priority: crate::connectivity::reduced_global_label_driver_priority(),
                connection: test_net_connection("/PWR_ALT", "PWR_ALT", "/PWR_ALT", ""),
                identity: None,
            },
        ],
        "",
    )];
    reduced[0].chosen_driver_index = Some(1);

    let handles = build_live_reduced_subgraph_handles(&reduced);
    let conflict =
        crate::connectivity::live_reduced_subgraph_driver_conflict(&handles[0]).expect("driver conflict");

    assert_eq!(conflict.primary_name, "PWR_ALT");
    assert_eq!(conflict.secondary_name, "PWR");
}

#[test]
fn reduced_driver_conflict_requires_multiple_strong_drivers() {
    let mut subgraph = test_net_subgraph(
        1,
        test_net_connection("/PWR", "PWR", "/PWR", ""),
        vec![
            ReducedProjectStrongDriver {
                kind: ReducedProjectDriverKind::PowerPin,
                priority: crate::connectivity::reduced_global_power_pin_driver_priority(),
                connection: test_net_connection("/PWR", "PWR", "/PWR", ""),
                identity: None,
            },
            ReducedProjectStrongDriver {
                kind: ReducedProjectDriverKind::Pin,
                priority: crate::connectivity::reduced_pin_driver_priority(),
                connection: test_net_connection("/ALT", "ALT", "/ALT", ""),
                identity: None,
            },
        ],
        "",
    );
    subgraph.chosen_driver_index = Some(0);

    assert!(crate::connectivity::reduced_project_subgraph_driver_conflict(&subgraph).is_none());
}

#[test]
fn reduced_driver_conflict_falls_back_to_highest_ranked_driver_when_chosen_missing() {
    let subgraph = test_net_subgraph(
        1,
        test_net_connection("/LOCAL", "LOCAL", "/LOCAL", ""),
        vec![
            ReducedProjectStrongDriver {
                kind: ReducedProjectDriverKind::Label,
                priority: crate::connectivity::reduced_local_label_driver_priority(),
                connection: test_net_connection("/LOCAL", "LOCAL", "/LOCAL", ""),
                identity: None,
            },
            ReducedProjectStrongDriver {
                kind: ReducedProjectDriverKind::PowerPin,
                priority: crate::connectivity::reduced_global_power_pin_driver_priority(),
                connection: test_net_connection("GND", "GND", "GND", ""),
                identity: None,
            },
        ],
        "",
    );

    let conflict =
        crate::connectivity::reduced_project_subgraph_driver_conflict(&subgraph).expect("driver conflict");

    assert_eq!(conflict.primary_name, "GND");
    assert_eq!(conflict.secondary_name, "LOCAL");
}

#[test]
fn reduced_driver_conflict_uses_first_eligible_secondary_driver() {
    let mut subgraph = test_net_subgraph(
        1,
        test_net_connection("GND", "GND", "GND", ""),
        vec![
            ReducedProjectStrongDriver {
                kind: ReducedProjectDriverKind::PowerPin,
                priority: crate::connectivity::reduced_global_power_pin_driver_priority(),
                connection: test_net_connection("GND", "GND", "GND", ""),
                identity: None,
            },
            ReducedProjectStrongDriver {
                kind: ReducedProjectDriverKind::Label,
                priority: crate::connectivity::reduced_local_label_driver_priority(),
                connection: test_net_connection("/ZZZ", "ZZZ", "/ZZZ", ""),
                identity: None,
            },
            ReducedProjectStrongDriver {
                kind: ReducedProjectDriverKind::Label,
                priority: crate::connectivity::reduced_global_label_driver_priority(),
                connection: test_net_connection("/AAA", "AAA", "/AAA", ""),
                identity: None,
            },
        ],
        "",
    );
    subgraph.chosen_driver_index = Some(0);

    let conflict =
        crate::connectivity::reduced_project_subgraph_driver_conflict(&subgraph).expect("driver conflict");

    assert_eq!(conflict.primary_name, "GND");
    assert_eq!(conflict.secondary_name, "ZZZ");
}

#[test]
fn live_driver_conflict_requires_multiple_strong_drivers() {
    let mut reduced = vec![test_net_subgraph(
        1,
        test_net_connection("/PWR", "PWR", "/PWR", ""),
        vec![
            ReducedProjectStrongDriver {
                kind: ReducedProjectDriverKind::PowerPin,
                priority: crate::connectivity::reduced_global_power_pin_driver_priority(),
                connection: test_net_connection("/PWR", "PWR", "/PWR", ""),
                identity: None,
            },
            ReducedProjectStrongDriver {
                kind: ReducedProjectDriverKind::Pin,
                priority: crate::connectivity::reduced_pin_driver_priority(),
                connection: test_net_connection("/ALT", "ALT", "/ALT", ""),
                identity: None,
            },
        ],
        "",
    )];
    reduced[0].chosen_driver_index = Some(0);

    let handles = build_live_reduced_subgraph_handles(&reduced);

    assert!(crate::connectivity::live_reduced_subgraph_driver_conflict(&handles[0]).is_none());
}

#[test]
fn live_driver_conflict_falls_back_to_highest_ranked_driver_when_chosen_missing() {
    let reduced = vec![test_net_subgraph(
        1,
        test_net_connection("/LOCAL", "LOCAL", "/LOCAL", ""),
        vec![
            ReducedProjectStrongDriver {
                kind: ReducedProjectDriverKind::Label,
                priority: crate::connectivity::reduced_local_label_driver_priority(),
                connection: test_net_connection("/LOCAL", "LOCAL", "/LOCAL", ""),
                identity: None,
            },
            ReducedProjectStrongDriver {
                kind: ReducedProjectDriverKind::PowerPin,
                priority: crate::connectivity::reduced_global_power_pin_driver_priority(),
                connection: test_net_connection("GND", "GND", "GND", ""),
                identity: None,
            },
        ],
        "",
    )];

    let handles = build_live_reduced_subgraph_handles(&reduced);
    handles[0].borrow_mut().chosen_driver = None;

    let conflict =
        crate::connectivity::live_reduced_subgraph_driver_conflict(&handles[0]).expect("driver conflict");

    assert_eq!(conflict.primary_name, "GND");
    assert_eq!(conflict.secondary_name, "LOCAL");
}

#[test]
fn live_driver_conflict_uses_first_eligible_secondary_driver() {
    let mut reduced = vec![test_net_subgraph(
        1,
        test_net_connection("GND", "GND", "GND", ""),
        vec![
            ReducedProjectStrongDriver {
                kind: ReducedProjectDriverKind::PowerPin,
                priority: crate::connectivity::reduced_global_power_pin_driver_priority(),
                connection: test_net_connection("GND", "GND", "GND", ""),
                identity: None,
            },
            ReducedProjectStrongDriver {
                kind: ReducedProjectDriverKind::Label,
                priority: crate::connectivity::reduced_local_label_driver_priority(),
                connection: test_net_connection("/ZZZ", "ZZZ", "/ZZZ", ""),
                identity: None,
            },
            ReducedProjectStrongDriver {
                kind: ReducedProjectDriverKind::Label,
                priority: crate::connectivity::reduced_global_label_driver_priority(),
                connection: test_net_connection("/AAA", "AAA", "/AAA", ""),
                identity: None,
            },
        ],
        "",
    )];
    reduced[0].chosen_driver_index = Some(0);

    let handles = build_live_reduced_subgraph_handles(&reduced);
    let conflict =
        crate::connectivity::live_reduced_subgraph_driver_conflict(&handles[0]).expect("driver conflict");

    assert_eq!(conflict.primary_name, "GND");
    assert_eq!(conflict.secondary_name, "ZZZ");
}

#[test]
fn run_erc_subgraphs_project_live_owner_over_stale_reduced_payload() {
    let graph = vec![test_net_subgraph(
        1,
        test_net_connection("/REDUCED", "REDUCED", "/REDUCED", ""),
        vec![ReducedProjectStrongDriver {
            kind: ReducedProjectDriverKind::Label,
            priority: crate::connectivity::reduced_global_label_driver_priority(),
            connection: test_net_connection("/REDUCED", "REDUCED", "/REDUCED", ""),
            identity: None,
        }],
        "",
    )];
    let graph = test_graph_with_live_subgraphs(graph);

    clone_reduced_connection_into_live_connection_owner(
        &mut graph.live_subgraphs[0]
            .borrow()
            .driver_connection
            .borrow_mut(),
        &test_net_connection("/LIVE", "LIVE", "/LIVE", ""),
    );
    graph.live_subgraphs[0].borrow_mut().chosen_driver = None;

    let subgraphs = crate::connectivity::reduced_project_run_erc_subgraph_indexes(&graph)
        .into_iter()
        .filter_map(|index| test_projected_subgraph_by_index(&graph, index))
        .collect::<Vec<_>>();

    assert_eq!(subgraphs.len(), 1);
    assert_eq!(subgraphs[0].name, "/LIVE");
    assert_eq!(subgraphs[0].driver_connection.name, "/LIVE");
}

#[test]
fn live_run_erc_subgraph_handles_dedup_ranked_driver_identity_when_chosen_missing() {
    let driver_identity = crate::connectivity::ReducedProjectDriverIdentity::Label {
        schematic_path: std::path::PathBuf::from("shared.kicad_sch"),
        at: PointKey(5, 5),
        kind: crate::connectivity::reduced_label_kind_sort_key(LabelKind::Global),
    };
    let graph = test_graph_with_live_subgraphs(vec![
        ReducedProjectSubgraphEntry {
            subgraph_code: 1,
            code: 1,
            name: "/SIG".to_string(),
            resolved_connection: test_net_connection("/SIG", "SIG", "/SIG", ""),
            driver_connection: test_net_connection("/SIG", "SIG", "/SIG", ""),
            chosen_driver_index: None,
            drivers: vec![ReducedProjectStrongDriver {
                kind: ReducedProjectDriverKind::Label,
                priority: crate::connectivity::reduced_global_label_driver_priority(),
                connection: test_net_connection("/SIG", "SIG", "/SIG", ""),
                identity: Some(driver_identity.clone()),
            }],
            class: String::new(),
            netclasses: Default::default(),
            source_items: BTreeMap::new(),
            has_no_connect: false,
            sheet_instance_path: "/a".to_string(),
            anchor: PointKey(0, 0),
            points: Vec::new(),
            nodes: Vec::new(),
            base_pins: Vec::new(),
            label_links: Vec::new(),
            no_connect_points: Vec::new(),
            hier_sheet_pins: Vec::new(),
            hier_ports: Vec::new(),
            bus_members: Vec::new(),
            bus_items: Vec::new(),
            wire_items: Vec::new(),
            bus_neighbor_links: Vec::new(),
            bus_parent_links: Vec::new(),
            bus_parent_indexes: Vec::new(),
            hier_parent_index: None,
            hier_child_indexes: Vec::new(),
        },
        ReducedProjectSubgraphEntry {
            subgraph_code: 2,
            code: 2,
            name: "/SIG".to_string(),
            resolved_connection: test_net_connection("/SIG", "SIG", "/SIG", ""),
            driver_connection: test_net_connection("/SIG", "SIG", "/SIG", ""),
            chosen_driver_index: Some(0),
            drivers: vec![ReducedProjectStrongDriver {
                kind: ReducedProjectDriverKind::Label,
                priority: crate::connectivity::reduced_global_label_driver_priority(),
                connection: test_net_connection("/SIG", "SIG", "/SIG", ""),
                identity: Some(driver_identity),
            }],
            class: String::new(),
            netclasses: Default::default(),
            source_items: BTreeMap::new(),
            has_no_connect: false,
            sheet_instance_path: "/b".to_string(),
            anchor: PointKey(10, 0),
            points: Vec::new(),
            nodes: Vec::new(),
            base_pins: Vec::new(),
            label_links: Vec::new(),
            no_connect_points: Vec::new(),
            hier_sheet_pins: Vec::new(),
            hier_ports: Vec::new(),
            bus_members: Vec::new(),
            bus_items: Vec::new(),
            wire_items: Vec::new(),
            bus_neighbor_links: Vec::new(),
            bus_parent_links: Vec::new(),
            bus_parent_indexes: Vec::new(),
            hier_parent_index: None,
            hier_child_indexes: Vec::new(),
        },
    ]);
    graph.live_subgraphs[0].borrow_mut().chosen_driver = None;
    graph.live_subgraphs[1].borrow_mut().chosen_driver = None;

    let handles = crate::connectivity::live_reduced_project_run_erc_subgraph_handles(&graph);

    assert_eq!(handles.len(), 1);
    assert_eq!(handles[0].borrow().sheet_instance_path, "/b");
}

#[test]
fn reduced_floating_wire_skips_subgraph_with_chosen_driver() {
    let mut subgraph = test_net_subgraph(
        1,
        test_net_connection("/SIG", "SIG", "/SIG", ""),
        vec![ReducedProjectStrongDriver {
            kind: ReducedProjectDriverKind::Label,
            priority: crate::connectivity::reduced_global_label_driver_priority(),
            connection: test_net_connection("/SIG", "SIG", "/SIG", ""),
            identity: None,
        }],
        "",
    );
    subgraph.chosen_driver_index = Some(0);
    subgraph.wire_items.push(ReducedSubgraphWireItem {
        schematic_path: std::path::PathBuf::from("root.kicad_sch"),
        start: PointKey(0, 0),
        end: PointKey(10, 0),
        is_bus_entry: false,
        start_is_wire_side: false,
        connected_bus_subgraph_index: None,
    });

    assert!(crate::connectivity::reduced_project_subgraph_floating_wire(&subgraph).is_none());
}

#[test]
fn live_floating_wire_skips_subgraph_with_chosen_driver() {
    let mut reduced = vec![test_net_subgraph(
        1,
        test_net_connection("/SIG", "SIG", "/SIG", ""),
        vec![ReducedProjectStrongDriver {
            kind: ReducedProjectDriverKind::Label,
            priority: crate::connectivity::reduced_global_label_driver_priority(),
            connection: test_net_connection("/SIG", "SIG", "/SIG", ""),
            identity: None,
        }],
        "",
    )];
    reduced[0].chosen_driver_index = Some(0);
    reduced[0].wire_items.push(ReducedSubgraphWireItem {
        schematic_path: std::path::PathBuf::from("root.kicad_sch"),
        start: PointKey(0, 0),
        end: PointKey(10, 0),
        is_bus_entry: false,
        start_is_wire_side: false,
        connected_bus_subgraph_index: None,
    });

    let handles = build_live_reduced_subgraph_handles(&reduced);

    assert!(crate::connectivity::live_reduced_subgraph_floating_wire(&handles[0]).is_none());
}

#[test]
fn live_floating_wire_skips_subgraph_with_ranked_driver_when_chosen_missing() {
    let mut reduced = vec![test_net_subgraph(
        1,
        test_net_connection("/SIG", "SIG", "/SIG", ""),
        vec![ReducedProjectStrongDriver {
            kind: ReducedProjectDriverKind::Label,
            priority: crate::connectivity::reduced_global_label_driver_priority(),
            connection: test_net_connection("/SIG", "SIG", "/SIG", ""),
            identity: None,
        }],
        "",
    )];
    reduced[0].chosen_driver_index = Some(0);
    reduced[0].wire_items.push(ReducedSubgraphWireItem {
        schematic_path: std::path::PathBuf::from("root.kicad_sch"),
        start: PointKey(0, 0),
        end: PointKey(10, 0),
        is_bus_entry: false,
        start_is_wire_side: false,
        connected_bus_subgraph_index: None,
    });

    let handles = build_live_reduced_subgraph_handles(&reduced);
    handles[0].borrow_mut().chosen_driver = None;

    assert!(crate::connectivity::live_reduced_subgraph_floating_wire(&handles[0]).is_none());
}

#[test]
fn live_floating_wire_flags_wire_stubbed_to_no_connect_pin_only() {
    // upstream: SCH_PIN::ConnectionPropagatesTo is false for PT_NC pins, so the
    // stub wire is its own driverless subgraph (QA `noconnects` pin 16) even
    // though the reduced grouping carries the NC pin and its pin driver
    let connection = test_net_connection("/SIG", "SIG", "/SIG", "");
    let mut reduced = vec![test_net_subgraph(
        1,
        connection.clone(),
        vec![ReducedProjectStrongDriver {
            kind: ReducedProjectDriverKind::Pin,
            priority: 1,
            connection: connection.clone(),
            identity: None,
        }],
        "",
    )];
    reduced[0].chosen_driver_index = Some(0);
    reduced[0].wire_items.push(ReducedSubgraphWireItem {
        schematic_path: std::path::PathBuf::from("root.kicad_sch"),
        start: PointKey(0, 0),
        end: PointKey(10, 0),
        is_bus_entry: false,
        start_is_wire_side: false,
        connected_bus_subgraph_index: None,
    });
    reduced[0].base_pins.push(test_base_pin(
        "",
        "sym",
        PointKey(0, 0),
        "16",
        "no_connect",
        connection.clone(),
    ));

    assert!(crate::connectivity::reduced_project_subgraph_floating_wire(&reduced[0]).is_some());

    let handles = build_live_reduced_subgraph_handles(&reduced);
    assert!(crate::connectivity::live_reduced_subgraph_floating_wire(&handles[0]).is_some());

    // a passive pin in the same shape propagates and drives: no floating wire
    reduced[0].base_pins[0].electrical_type = Some("passive".to_string());
    assert!(crate::connectivity::reduced_project_subgraph_floating_wire(&reduced[0]).is_none());
    let handles = build_live_reduced_subgraph_handles(&reduced);
    assert!(crate::connectivity::live_reduced_subgraph_floating_wire(&handles[0]).is_none());
}

// upstream: test_sch_netclass.cpp::TestSubsheetNetclass —
//   SCH_ITEM::GetEffectiveNetClass(&path) per hierarchical label on
//   the first child sheet (page-sorted index 1): labels B/D carry
//   Netclass fields resolving net_02, A/C resolve net_01 through the
//   project assignments. ki2 equivalent: resolve the label's net at
//   its sheet path and read the identity class (effective class by
//   driver-connection name, sweep assignments included).
// parity_status: partial
// local_kind: upstream-native
// divergence: upstream reads the live SCH_CONNECTION for the label
//   item; ki2 resolves by point through the reduced graph owner
#[test]
fn upstream_subsheet_netclass_hier_label_effective_classes() {
    let path = std::path::Path::new(
        "tests/upstream/kicad/qa/data/eeschema/netlists/issue14494/issue14494.kicad_sch",
    );
    let loaded =
        crate::loader::load_schematic_tree(path).expect("load issue14494 fixture");
    let project = crate::core::SchematicProject::from_load_result(loaded);
    let graph = project.reduced_project_net_graph(false);

    // upstream: BuildSheetListSortedByPageNumbers().at(1) — first
    // child sheet occurrence (subsheet_01).
    let child_path = project
        .sheet_paths
        .iter()
        .find(|sheet_path| {
            !sheet_path.instance_path.is_empty()
                && sheet_path
                    .schematic_path
                    .ends_with("issue14494_subsheet1.kicad_sch")
        })
        .expect("child sheet path")
        .clone();
    let child = project
        .schematics
        .iter()
        .find(|schematic| {
            schematic
                .path
                .ends_with("issue14494_subsheet1.kicad_sch")
        })
        .expect("child schematic");

    let mut checked = 0;
    for item in &child.screen.items {
        let SchItem::Label(label) = item else {
            continue;
        };
        if label.kind != crate::model::LabelKind::Hierarchical {
            continue;
        }
        let net = crate::connectivity::resolve_reduced_project_net_at(
            &graph,
            &child_path,
            label.at,
        )
        .unwrap_or_else(|| panic!("net at hier label {}", label.text));
        let expected = if label.text == "B" || label.text == "D" {
            "net_02"
        } else {
            "net_01"
        };
        assert_eq!(net.class, expected, "hier label {}", label.text);
        checked += 1;
    }
    assert_eq!(checked, 4, "expected A/B/C/D hier labels");
}

#[test]
fn reduced_dangling_wire_endpoints_treat_junction_endpoint_as_owner() {
    let path = env::temp_dir().join(format!(
        "ki2_connectivity_dangling_t_junction_reduced_{}.kicad_sch",
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("clock")
            .as_nanos()
    ));

    fs::write(
        &path,
        r#"(kicad_sch
  (version 20260306)
  (generator "ki2")
  (uuid "73050000-0000-0000-0000-0000000007ba")
  (paper "A4")
  (wire (pts (xy 0 0) (xy 10 0)))
  (wire (pts (xy 5 0) (xy 5 5)))
  (junction (at 5 0)))"#,
    )
    .expect("write schematic");

    let loaded = load_schematic_tree(&path).expect("load tree");
    let project = SchematicProject::from_load_result(loaded);
    let mut graph = (*project.reduced_project_net_graph(false)).clone();
    graph.live_subgraphs.clear();

    let endpoints = crate::connectivity::reduced_project_dangling_wire_endpoint_events(&graph);

    assert_eq!(
        endpoints
            .iter()
            .filter(|endpoint| !endpoint.is_bus_entry)
            .count(),
        3
    );

    let _ = fs::remove_file(path);
}

#[test]
fn live_dangling_wire_endpoints_treat_junction_endpoint_as_owner() {
    let path = env::temp_dir().join(format!(
        "ki2_connectivity_dangling_t_junction_live_{}.kicad_sch",
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("clock")
            .as_nanos()
    ));

    fs::write(
        &path,
        r#"(kicad_sch
  (version 20260306)
  (generator "ki2")
  (uuid "73050000-0000-0000-0000-0000000007bb")
  (paper "A4")
  (wire (pts (xy 0 0) (xy 10 0)))
  (wire (pts (xy 5 0) (xy 5 5)))
  (junction (at 5 0)))"#,
    )
    .expect("write schematic");

    let loaded = load_schematic_tree(&path).expect("load tree");
    let project = SchematicProject::from_load_result(loaded);
    let graph = project.reduced_project_net_graph(false);

    let endpoints = crate::connectivity::reduced_project_dangling_wire_endpoint_events(&graph);

    assert_eq!(
        endpoints
            .iter()
            .filter(|endpoint| !endpoint.is_bus_entry)
            .count(),
        3
    );

    let _ = fs::remove_file(path);
}

#[test]
fn reduced_no_connect_outcome_uses_cross_sheet_same_name_pin() {
    let graph = ReducedProjectNetGraph {
        subgraphs: vec![
            ReducedProjectSubgraphEntry {
                subgraph_code: 1,
                code: 1,
                name: "/SIG".to_string(),
                resolved_connection: test_net_connection("/SIG", "SIG", "/SIG", "/a"),
                driver_connection: test_net_connection("/SIG", "SIG", "/SIG", "/a"),
                chosen_driver_index: None,
                drivers: Vec::new(),
                class: String::new(),
                netclasses: Default::default(),
                source_items: BTreeMap::new(),
                has_no_connect: false,
                sheet_instance_path: "/a".to_string(),
                anchor: PointKey(0, 0),
                points: Vec::new(),
                nodes: Vec::new(),
                base_pins: Vec::new(),
                label_links: Vec::new(),
                no_connect_points: vec![ReducedNoConnectPoint {
                    schematic_path: std::path::PathBuf::from("a.kicad_sch"),
                    at: PointKey(0, 0),
                }],
                hier_sheet_pins: Vec::new(),
                hier_ports: Vec::new(),
                bus_members: Vec::new(),
                bus_items: Vec::new(),
                wire_items: Vec::new(),
                bus_neighbor_links: Vec::new(),
                bus_parent_links: Vec::new(),
                bus_parent_indexes: Vec::new(),
                hier_parent_index: None,
                hier_child_indexes: Vec::new(),
            },
            ReducedProjectSubgraphEntry {
                subgraph_code: 2,
                code: 2,
                name: "/SIG".to_string(),
                resolved_connection: test_net_connection("/SIG", "SIG", "/SIG", "/b"),
                driver_connection: test_net_connection("/SIG", "SIG", "/SIG", "/b"),
                chosen_driver_index: None,
                drivers: Vec::new(),
                class: String::new(),
                netclasses: Default::default(),
                source_items: BTreeMap::new(),
                has_no_connect: false,
                sheet_instance_path: "/b".to_string(),
                anchor: PointKey(10, 0),
                points: Vec::new(),
                nodes: Vec::new(),
                base_pins: vec![ReducedProjectBasePin {
                    schematic_path: std::path::PathBuf::from("b.kicad_sch"),
                    key: ReducedNetBasePinKey {
                        sheet_instance_path: "/b".to_string(),
                        symbol_uuid: Some("sym".to_string()),
                        at: PointKey(10, 0),
                        name: Some("1".to_string()),
                        number: Some("1".to_string()),
                    },
                    reference: Some("U1".to_string()),
                    number: Some("1".to_string()),
                    electrical_type: Some("input".to_string()),
                    visible: true,
                    is_power_symbol: false,
                    connection: test_net_connection("/SIG", "SIG", "/SIG", "/b"),
                    driver_connection: test_net_connection(
                        "Net-(U1-Pad1)",
                        "Net-(U1-Pad1)",
                        "Net-(U1-Pad1)",
                        "/b",
                    ),
                    preserve_local_name_on_refresh: false,
                }],
                label_links: Vec::new(),
                no_connect_points: Vec::new(),
                hier_sheet_pins: Vec::new(),
                hier_ports: Vec::new(),
                bus_members: Vec::new(),
                bus_items: Vec::new(),
                wire_items: Vec::new(),
                bus_neighbor_links: Vec::new(),
                bus_parent_links: Vec::new(),
                bus_parent_indexes: Vec::new(),
                hier_parent_index: None,
                hier_child_indexes: Vec::new(),
            },
        ],
        live_subgraphs: Vec::new(),
        dangling_directive_label_links: Vec::new(),
        four_way_junction_points: Vec::new(),
        junction_endpoints: BTreeMap::new(),
        nc_pin_connected_points: BTreeMap::new(),
        named_label_entries: Vec::new(),
        live_wire_items_by_path: BTreeMap::new(),
        live_bus_items_by_path: BTreeMap::new(),
        label_name_caches: ReducedProjectLabelNameCaches::default(),
        live_point_subgraph_identities: BTreeMap::new(),
        live_sheet_pin_subgraph_identities: BTreeMap::new(),
        live_item_subgraph_identities: BTreeMap::new(),
        live_handle_positions: BTreeMap::new(),
        live_label_subgraph_identities: BTreeMap::new(),
        live_no_connect_subgraph_identities: BTreeMap::new(),
        live_symbol_pin_identities: crate::connectivity::LiveSymbolPinIdentities::default(),
        live_bus_entry_identities: crate::connectivity::LiveBusEntryIdentities::default(),
        live_bus_connection_owners_by_ptr: BTreeMap::new(),
        live_base_pin_points: std::collections::BTreeMap::new(),
        live_hierarchy_parents: crate::connectivity::LiveHierarchyParentMap::default(),
        reduced_hier_child_index_map: std::collections::BTreeMap::new(),
        reduced_base_pin_points: std::collections::BTreeMap::new(),
        live_subgraphs_by_name: std::collections::BTreeMap::new(),
        live_subgraphs_by_sheet_and_name: std::collections::BTreeMap::new(),
        live_run_erc_handles: Vec::new(),
        live_creation_ranks: std::collections::BTreeMap::new(),
        live_handles_by_instance: std::collections::BTreeMap::new(),
        subgraphs_by_name: BTreeMap::from([("/SIG".to_string(), vec![0, 1])]),
        subgraphs_by_sheet_and_name: BTreeMap::from([
            (
                "/a".to_string(),
                BTreeMap::from([
                    ("/SIG".to_string(), vec![0]),
                ]),
            ),
            (
                "/b".to_string(),
                BTreeMap::from([
                    ("/SIG".to_string(), vec![1]),
                ]),
            ),
        ]),
        symbol_pins_by_symbol: BTreeMap::new(),
        projected_symbol_pin_inventories: Vec::new(),
        pin_subgraph_identities: BTreeMap::new(),
        pin_subgraph_identities_by_location: BTreeMap::new(),
        point_subgraph_identities: BTreeMap::new(),
        label_subgraph_identities: BTreeMap::new(),
        no_connect_subgraph_identities: BTreeMap::new(),
        sheet_pin_subgraph_identities: BTreeMap::new(),
        connected_items: ConnectedItemsCache::default(),
    };

    let outcomes = crate::connectivity::reduced_project_no_connect_marker_outcomes(&graph);

    assert!(outcomes.is_empty());
}

#[test]
fn live_no_connect_outcome_uses_cross_sheet_same_name_pin() {
    let mut reduced = vec![
        ReducedProjectSubgraphEntry {
            subgraph_code: 1,
            code: 1,
            name: "/SIG".to_string(),
            resolved_connection: test_net_connection("/SIG", "SIG", "/SIG", "/a"),
            driver_connection: test_net_connection("/SIG", "SIG", "/SIG", "/a"),
            chosen_driver_index: None,
            drivers: Vec::new(),
            class: String::new(),
            netclasses: Default::default(),
            source_items: BTreeMap::new(),
            has_no_connect: false,
            sheet_instance_path: "/a".to_string(),
            anchor: PointKey(0, 0),
            points: Vec::new(),
            nodes: Vec::new(),
            base_pins: Vec::new(),
            label_links: Vec::new(),
            no_connect_points: vec![ReducedNoConnectPoint {
                schematic_path: std::path::PathBuf::from("a.kicad_sch"),
                at: PointKey(0, 0),
            }],
            hier_sheet_pins: Vec::new(),
            hier_ports: Vec::new(),
            bus_members: Vec::new(),
            bus_items: Vec::new(),
            wire_items: Vec::new(),
            bus_neighbor_links: Vec::new(),
            bus_parent_links: Vec::new(),
            bus_parent_indexes: Vec::new(),
            hier_parent_index: None,
            hier_child_indexes: Vec::new(),
        },
        ReducedProjectSubgraphEntry {
            subgraph_code: 2,
            code: 2,
            name: "/SIG".to_string(),
            resolved_connection: test_net_connection("/SIG", "SIG", "/SIG", "/b"),
            driver_connection: test_net_connection("/SIG", "SIG", "/SIG", "/b"),
            chosen_driver_index: None,
            drivers: Vec::new(),
            class: String::new(),
            netclasses: Default::default(),
            source_items: BTreeMap::new(),
            has_no_connect: false,
            sheet_instance_path: "/b".to_string(),
            anchor: PointKey(10, 0),
            points: Vec::new(),
            nodes: Vec::new(),
            base_pins: vec![ReducedProjectBasePin {
                schematic_path: std::path::PathBuf::from("b.kicad_sch"),
                key: ReducedNetBasePinKey {
                    sheet_instance_path: "/b".to_string(),
                    symbol_uuid: Some("sym".to_string()),
                    at: PointKey(10, 0),
                    name: Some("1".to_string()),
                    number: Some("1".to_string()),
                },
                reference: Some("U1".to_string()),
                number: Some("1".to_string()),
                electrical_type: Some("input".to_string()),
                visible: true,
                is_power_symbol: false,
                connection: test_net_connection("/SIG", "SIG", "/SIG", "/b"),
                driver_connection: test_net_connection(
                    "Net-(U1-Pad1)",
                    "Net-(U1-Pad1)",
                    "Net-(U1-Pad1)",
                    "/b",
                ),
                preserve_local_name_on_refresh: false,
            }],
            label_links: Vec::new(),
            no_connect_points: Vec::new(),
            hier_sheet_pins: Vec::new(),
            hier_ports: Vec::new(),
            bus_members: Vec::new(),
            bus_items: Vec::new(),
            wire_items: Vec::new(),
            bus_neighbor_links: Vec::new(),
            bus_parent_links: Vec::new(),
            bus_parent_indexes: Vec::new(),
            hier_parent_index: None,
            hier_child_indexes: Vec::new(),
        },
    ];
    let live_subgraphs = build_live_reduced_subgraph_handles(&reduced);
    reduced.clear();
    let graph = ReducedProjectNetGraph {
        subgraphs: Vec::new(),
        live_subgraphs,
        dangling_directive_label_links: Vec::new(),
        four_way_junction_points: Vec::new(),
        junction_endpoints: BTreeMap::new(),
        nc_pin_connected_points: BTreeMap::new(),
        named_label_entries: Vec::new(),
        live_wire_items_by_path: BTreeMap::new(),
        live_bus_items_by_path: BTreeMap::new(),
        label_name_caches: ReducedProjectLabelNameCaches::default(),
        live_point_subgraph_identities: BTreeMap::new(),
        live_sheet_pin_subgraph_identities: BTreeMap::new(),
        live_item_subgraph_identities: BTreeMap::new(),
        live_handle_positions: BTreeMap::new(),
        live_label_subgraph_identities: BTreeMap::new(),
        live_no_connect_subgraph_identities: BTreeMap::new(),
        live_symbol_pin_identities: crate::connectivity::LiveSymbolPinIdentities::default(),
        live_bus_entry_identities: crate::connectivity::LiveBusEntryIdentities::default(),
        live_bus_connection_owners_by_ptr: BTreeMap::new(),
        live_base_pin_points: std::collections::BTreeMap::new(),
        live_hierarchy_parents: crate::connectivity::LiveHierarchyParentMap::default(),
        reduced_hier_child_index_map: std::collections::BTreeMap::new(),
        reduced_base_pin_points: std::collections::BTreeMap::new(),
        live_subgraphs_by_name: std::collections::BTreeMap::new(),
        live_subgraphs_by_sheet_and_name: std::collections::BTreeMap::new(),
        live_run_erc_handles: Vec::new(),
        live_creation_ranks: std::collections::BTreeMap::new(),
        live_handles_by_instance: std::collections::BTreeMap::new(),
        subgraphs_by_name: BTreeMap::new(),
        subgraphs_by_sheet_and_name: BTreeMap::new(),
        symbol_pins_by_symbol: BTreeMap::new(),
        projected_symbol_pin_inventories: Vec::new(),
        pin_subgraph_identities: BTreeMap::new(),
        pin_subgraph_identities_by_location: BTreeMap::new(),
        point_subgraph_identities: BTreeMap::new(),
        label_subgraph_identities: BTreeMap::new(),
        no_connect_subgraph_identities: BTreeMap::new(),
        sheet_pin_subgraph_identities: BTreeMap::new(),
        connected_items: ConnectedItemsCache::default(),
    };

    let outcomes = crate::connectivity::reduced_project_no_connect_marker_outcomes(&graph);

    assert!(outcomes.is_empty());
}

#[test]
fn reduced_no_connect_outcome_uses_cross_sheet_same_name_hier_port() {
    let graph = ReducedProjectNetGraph {
        subgraphs: vec![
            ReducedProjectSubgraphEntry {
                subgraph_code: 1,
                code: 1,
                name: "/SIG".to_string(),
                resolved_connection: test_net_connection("/SIG", "SIG", "/SIG", "/a"),
                driver_connection: test_net_connection("/SIG", "SIG", "/SIG", "/a"),
                chosen_driver_index: None,
                drivers: Vec::new(),
                class: String::new(),
                netclasses: Default::default(),
                source_items: BTreeMap::new(),
                has_no_connect: false,
                sheet_instance_path: "/a".to_string(),
                anchor: PointKey(0, 0),
                points: Vec::new(),
                nodes: Vec::new(),
                base_pins: Vec::new(),
                label_links: Vec::new(),
                no_connect_points: vec![ReducedNoConnectPoint {
                    schematic_path: std::path::PathBuf::from("a.kicad_sch"),
                    at: PointKey(0, 0),
                }],
                hier_sheet_pins: Vec::new(),
                hier_ports: Vec::new(),
                bus_members: Vec::new(),
                bus_items: Vec::new(),
                wire_items: Vec::new(),
                bus_neighbor_links: Vec::new(),
                bus_parent_links: Vec::new(),
                bus_parent_indexes: Vec::new(),
                hier_parent_index: None,
                hier_child_indexes: Vec::new(),
            },
            ReducedProjectSubgraphEntry {
                subgraph_code: 2,
                code: 2,
                name: "/SIG".to_string(),
                resolved_connection: test_net_connection("/SIG", "SIG", "/SIG", "/b"),
                driver_connection: test_net_connection("/SIG", "SIG", "/SIG", "/b"),
                chosen_driver_index: None,
                drivers: Vec::new(),
                class: String::new(),
                netclasses: Default::default(),
                source_items: BTreeMap::new(),
                has_no_connect: false,
                sheet_instance_path: "/b".to_string(),
                anchor: PointKey(10, 0),
                points: Vec::new(),
                nodes: Vec::new(),
                base_pins: Vec::new(),
                label_links: Vec::new(),
                no_connect_points: Vec::new(),
                hier_sheet_pins: Vec::new(),
                hier_ports: vec![ReducedHierPortLink {
                    schematic_path: std::path::PathBuf::from("b.kicad_sch"),
                    at: PointKey(10, 0),
                    connection: test_net_connection("/SIG", "SIG", "/SIG", "/b"),
                }],
                bus_members: Vec::new(),
                bus_items: Vec::new(),
                wire_items: Vec::new(),
                bus_neighbor_links: Vec::new(),
                bus_parent_links: Vec::new(),
                bus_parent_indexes: Vec::new(),
                hier_parent_index: None,
                hier_child_indexes: Vec::new(),
            },
        ],
        live_subgraphs: Vec::new(),
        dangling_directive_label_links: Vec::new(),
        four_way_junction_points: Vec::new(),
        junction_endpoints: BTreeMap::new(),
        nc_pin_connected_points: BTreeMap::new(),
        named_label_entries: Vec::new(),
        live_wire_items_by_path: BTreeMap::new(),
        live_bus_items_by_path: BTreeMap::new(),
        label_name_caches: ReducedProjectLabelNameCaches::default(),
        live_point_subgraph_identities: BTreeMap::new(),
        live_sheet_pin_subgraph_identities: BTreeMap::new(),
        live_item_subgraph_identities: BTreeMap::new(),
        live_handle_positions: BTreeMap::new(),
        live_label_subgraph_identities: BTreeMap::new(),
        live_no_connect_subgraph_identities: BTreeMap::new(),
        live_symbol_pin_identities: crate::connectivity::LiveSymbolPinIdentities::default(),
        live_bus_entry_identities: crate::connectivity::LiveBusEntryIdentities::default(),
        live_bus_connection_owners_by_ptr: BTreeMap::new(),
        live_base_pin_points: std::collections::BTreeMap::new(),
        live_hierarchy_parents: crate::connectivity::LiveHierarchyParentMap::default(),
        reduced_hier_child_index_map: std::collections::BTreeMap::new(),
        reduced_base_pin_points: std::collections::BTreeMap::new(),
        live_subgraphs_by_name: std::collections::BTreeMap::new(),
        live_subgraphs_by_sheet_and_name: std::collections::BTreeMap::new(),
        live_run_erc_handles: Vec::new(),
        live_creation_ranks: std::collections::BTreeMap::new(),
        live_handles_by_instance: std::collections::BTreeMap::new(),
        subgraphs_by_name: BTreeMap::from([("/SIG".to_string(), vec![0, 1])]),
        subgraphs_by_sheet_and_name: BTreeMap::from([
            (
                "/a".to_string(),
                BTreeMap::from([
                    ("/SIG".to_string(), vec![0]),
                ]),
            ),
            (
                "/b".to_string(),
                BTreeMap::from([
                    ("/SIG".to_string(), vec![1]),
                ]),
            ),
        ]),
        symbol_pins_by_symbol: BTreeMap::new(),
        projected_symbol_pin_inventories: Vec::new(),
        pin_subgraph_identities: BTreeMap::new(),
        pin_subgraph_identities_by_location: BTreeMap::new(),
        point_subgraph_identities: BTreeMap::new(),
        label_subgraph_identities: BTreeMap::new(),
        no_connect_subgraph_identities: BTreeMap::new(),
        sheet_pin_subgraph_identities: BTreeMap::new(),
        connected_items: ConnectedItemsCache::default(),
    };

    let outcomes = crate::connectivity::reduced_project_no_connect_marker_outcomes(&graph);

    assert!(outcomes.is_empty());
}

#[test]
fn live_no_connect_outcome_uses_cross_sheet_same_name_hier_port() {
    let mut reduced = vec![
        ReducedProjectSubgraphEntry {
            subgraph_code: 1,
            code: 1,
            name: "/SIG".to_string(),
            resolved_connection: test_net_connection("/SIG", "SIG", "/SIG", "/a"),
            driver_connection: test_net_connection("/SIG", "SIG", "/SIG", "/a"),
            chosen_driver_index: None,
            drivers: Vec::new(),
            class: String::new(),
            netclasses: Default::default(),
            source_items: BTreeMap::new(),
            has_no_connect: false,
            sheet_instance_path: "/a".to_string(),
            anchor: PointKey(0, 0),
            points: Vec::new(),
            nodes: Vec::new(),
            base_pins: Vec::new(),
            label_links: Vec::new(),
            no_connect_points: vec![ReducedNoConnectPoint {
                schematic_path: std::path::PathBuf::from("a.kicad_sch"),
                at: PointKey(0, 0),
            }],
            hier_sheet_pins: Vec::new(),
            hier_ports: Vec::new(),
            bus_members: Vec::new(),
            bus_items: Vec::new(),
            wire_items: Vec::new(),
            bus_neighbor_links: Vec::new(),
            bus_parent_links: Vec::new(),
            bus_parent_indexes: Vec::new(),
            hier_parent_index: None,
            hier_child_indexes: Vec::new(),
        },
        ReducedProjectSubgraphEntry {
            subgraph_code: 2,
            code: 2,
            name: "/SIG".to_string(),
            resolved_connection: test_net_connection("/SIG", "SIG", "/SIG", "/b"),
            driver_connection: test_net_connection("/SIG", "SIG", "/SIG", "/b"),
            chosen_driver_index: None,
            drivers: Vec::new(),
            class: String::new(),
            netclasses: Default::default(),
            source_items: BTreeMap::new(),
            has_no_connect: false,
            sheet_instance_path: "/b".to_string(),
            anchor: PointKey(10, 0),
            points: Vec::new(),
            nodes: Vec::new(),
            base_pins: Vec::new(),
            label_links: Vec::new(),
            no_connect_points: Vec::new(),
            hier_sheet_pins: Vec::new(),
            hier_ports: vec![ReducedHierPortLink {
                schematic_path: std::path::PathBuf::from("b.kicad_sch"),
                at: PointKey(10, 0),
                connection: test_net_connection("/SIG", "SIG", "/SIG", "/b"),
            }],
            bus_members: Vec::new(),
            bus_items: Vec::new(),
            wire_items: Vec::new(),
            bus_neighbor_links: Vec::new(),
            bus_parent_links: Vec::new(),
            bus_parent_indexes: Vec::new(),
            hier_parent_index: None,
            hier_child_indexes: Vec::new(),
        },
    ];
    let live_subgraphs = build_live_reduced_subgraph_handles(&reduced);
    reduced.clear();
    let graph = ReducedProjectNetGraph {
        subgraphs: Vec::new(),
        live_subgraphs,
        dangling_directive_label_links: Vec::new(),
        four_way_junction_points: Vec::new(),
        junction_endpoints: BTreeMap::new(),
        nc_pin_connected_points: BTreeMap::new(),
        named_label_entries: Vec::new(),
        live_wire_items_by_path: BTreeMap::new(),
        live_bus_items_by_path: BTreeMap::new(),
        label_name_caches: ReducedProjectLabelNameCaches::default(),
        live_point_subgraph_identities: BTreeMap::new(),
        live_sheet_pin_subgraph_identities: BTreeMap::new(),
        live_item_subgraph_identities: BTreeMap::new(),
        live_handle_positions: BTreeMap::new(),
        live_label_subgraph_identities: BTreeMap::new(),
        live_no_connect_subgraph_identities: BTreeMap::new(),
        live_symbol_pin_identities: crate::connectivity::LiveSymbolPinIdentities::default(),
        live_bus_entry_identities: crate::connectivity::LiveBusEntryIdentities::default(),
        live_bus_connection_owners_by_ptr: BTreeMap::new(),
        live_base_pin_points: std::collections::BTreeMap::new(),
        live_hierarchy_parents: crate::connectivity::LiveHierarchyParentMap::default(),
        reduced_hier_child_index_map: std::collections::BTreeMap::new(),
        reduced_base_pin_points: std::collections::BTreeMap::new(),
        live_subgraphs_by_name: std::collections::BTreeMap::new(),
        live_subgraphs_by_sheet_and_name: std::collections::BTreeMap::new(),
        live_run_erc_handles: Vec::new(),
        live_creation_ranks: std::collections::BTreeMap::new(),
        live_handles_by_instance: std::collections::BTreeMap::new(),
        subgraphs_by_name: BTreeMap::new(),
        subgraphs_by_sheet_and_name: BTreeMap::new(),
        symbol_pins_by_symbol: BTreeMap::new(),
        projected_symbol_pin_inventories: Vec::new(),
        pin_subgraph_identities: BTreeMap::new(),
        pin_subgraph_identities_by_location: BTreeMap::new(),
        point_subgraph_identities: BTreeMap::new(),
        label_subgraph_identities: BTreeMap::new(),
        no_connect_subgraph_identities: BTreeMap::new(),
        sheet_pin_subgraph_identities: BTreeMap::new(),
        connected_items: ConnectedItemsCache::default(),
    };

    let outcomes = crate::connectivity::reduced_project_no_connect_marker_outcomes(&graph);

    assert!(outcomes.is_empty());
}

#[test]
fn reduced_no_connect_outcome_ignores_stacked_pins_at_same_point() {
    let graph = ReducedProjectNetGraph {
        subgraphs: vec![ReducedProjectSubgraphEntry {
            subgraph_code: 1,
            code: 1,
            name: "/SIG".to_string(),
            resolved_connection: test_net_connection("/SIG", "SIG", "/SIG", ""),
            driver_connection: test_net_connection("/SIG", "SIG", "/SIG", ""),
            chosen_driver_index: None,
            drivers: Vec::new(),
            class: String::new(),
            netclasses: Default::default(),
            source_items: BTreeMap::new(),
            has_no_connect: false,
            sheet_instance_path: String::new(),
            anchor: PointKey(0, 0),
            points: Vec::new(),
            nodes: Vec::new(),
            base_pins: vec![
                ReducedProjectBasePin {
                    schematic_path: std::path::PathBuf::from("root.kicad_sch"),
                    key: ReducedNetBasePinKey {
                        sheet_instance_path: String::new(),
                        symbol_uuid: Some("sym".to_string()),
                        at: PointKey(0, 0),
                        name: Some("IO".to_string()),
                        number: Some("1".to_string()),
                    },
                    reference: Some("U1".to_string()),
                    number: Some("1".to_string()),
                    electrical_type: Some("input".to_string()),
                    visible: true,
                    is_power_symbol: false,
                    connection: test_net_connection("/SIG", "SIG", "/SIG", ""),
                    driver_connection: test_net_connection("/SIG", "SIG", "/SIG", ""),
                    preserve_local_name_on_refresh: false,
                },
                ReducedProjectBasePin {
                    schematic_path: std::path::PathBuf::from("root.kicad_sch"),
                    key: ReducedNetBasePinKey {
                        sheet_instance_path: String::new(),
                        symbol_uuid: Some("sym".to_string()),
                        at: PointKey(0, 0),
                        name: Some("IO".to_string()),
                        number: Some("2".to_string()),
                    },
                    reference: Some("U1".to_string()),
                    number: Some("2".to_string()),
                    electrical_type: Some("input".to_string()),
                    visible: true,
                    is_power_symbol: false,
                    connection: test_net_connection("/SIG", "SIG", "/SIG", ""),
                    driver_connection: test_net_connection("/SIG", "SIG", "/SIG", ""),
                    preserve_local_name_on_refresh: false,
                },
            ],
            label_links: Vec::new(),
            no_connect_points: vec![ReducedNoConnectPoint {
                schematic_path: std::path::PathBuf::from("root.kicad_sch"),
                at: PointKey(0, 0),
            }],
            hier_sheet_pins: Vec::new(),
            hier_ports: Vec::new(),
            bus_members: Vec::new(),
            bus_items: Vec::new(),
            wire_items: Vec::new(),
            bus_neighbor_links: Vec::new(),
            bus_parent_links: Vec::new(),
            bus_parent_indexes: Vec::new(),
            hier_parent_index: None,
            hier_child_indexes: Vec::new(),
        }],
        live_subgraphs: Vec::new(),
        dangling_directive_label_links: Vec::new(),
        four_way_junction_points: Vec::new(),
        junction_endpoints: BTreeMap::new(),
        nc_pin_connected_points: BTreeMap::new(),
        named_label_entries: Vec::new(),
        live_wire_items_by_path: BTreeMap::new(),
        live_bus_items_by_path: BTreeMap::new(),
        label_name_caches: ReducedProjectLabelNameCaches::default(),
        live_point_subgraph_identities: BTreeMap::new(),
        live_sheet_pin_subgraph_identities: BTreeMap::new(),
        live_item_subgraph_identities: BTreeMap::new(),
        live_handle_positions: BTreeMap::new(),
        live_label_subgraph_identities: BTreeMap::new(),
        live_no_connect_subgraph_identities: BTreeMap::new(),
        live_symbol_pin_identities: crate::connectivity::LiveSymbolPinIdentities::default(),
        live_bus_entry_identities: crate::connectivity::LiveBusEntryIdentities::default(),
        live_bus_connection_owners_by_ptr: BTreeMap::new(),
        live_base_pin_points: std::collections::BTreeMap::new(),
        live_hierarchy_parents: crate::connectivity::LiveHierarchyParentMap::default(),
        reduced_hier_child_index_map: std::collections::BTreeMap::new(),
        reduced_base_pin_points: std::collections::BTreeMap::new(),
        live_subgraphs_by_name: std::collections::BTreeMap::new(),
        live_subgraphs_by_sheet_and_name: std::collections::BTreeMap::new(),
        live_run_erc_handles: Vec::new(),
        live_creation_ranks: std::collections::BTreeMap::new(),
        live_handles_by_instance: std::collections::BTreeMap::new(),
        subgraphs_by_name: BTreeMap::from([("/SIG".to_string(), vec![0])]),
        subgraphs_by_sheet_and_name: BTreeMap::from([
            (
                String::new(),
                BTreeMap::from([
                    ("/SIG".to_string(), vec![0]),
                ]),
            ),
        ]),
        symbol_pins_by_symbol: BTreeMap::new(),
        projected_symbol_pin_inventories: Vec::new(),
        pin_subgraph_identities: BTreeMap::new(),
        pin_subgraph_identities_by_location: BTreeMap::new(),
        point_subgraph_identities: BTreeMap::new(),
        label_subgraph_identities: BTreeMap::new(),
        no_connect_subgraph_identities: BTreeMap::new(),
        sheet_pin_subgraph_identities: BTreeMap::new(),
        connected_items: ConnectedItemsCache::default(),
    };

    let outcomes = crate::connectivity::reduced_project_no_connect_marker_outcomes(&graph);

    assert!(outcomes.is_empty());
}

#[test]
fn live_no_connect_outcome_ignores_stacked_pins_at_same_point() {
    let reduced = vec![ReducedProjectSubgraphEntry {
        subgraph_code: 1,
        code: 1,
        name: "/SIG".to_string(),
        resolved_connection: test_net_connection("/SIG", "SIG", "/SIG", ""),
        driver_connection: test_net_connection("/SIG", "SIG", "/SIG", ""),
        chosen_driver_index: None,
        drivers: Vec::new(),
        class: String::new(),
        netclasses: Default::default(),
        source_items: BTreeMap::new(),
        has_no_connect: false,
        sheet_instance_path: String::new(),
        anchor: PointKey(0, 0),
        points: Vec::new(),
        nodes: Vec::new(),
        base_pins: vec![
            ReducedProjectBasePin {
                schematic_path: std::path::PathBuf::from("root.kicad_sch"),
                key: ReducedNetBasePinKey {
                    sheet_instance_path: String::new(),
                    symbol_uuid: Some("sym".to_string()),
                    at: PointKey(0, 0),
                    name: Some("IO".to_string()),
                    number: Some("1".to_string()),
                },
                reference: Some("U1".to_string()),
                number: Some("1".to_string()),
                electrical_type: Some("input".to_string()),
                visible: true,
                is_power_symbol: false,
                connection: test_net_connection("/SIG", "SIG", "/SIG", ""),
                driver_connection: test_net_connection("/SIG", "SIG", "/SIG", ""),
                preserve_local_name_on_refresh: false,
            },
            ReducedProjectBasePin {
                schematic_path: std::path::PathBuf::from("root.kicad_sch"),
                key: ReducedNetBasePinKey {
                    sheet_instance_path: String::new(),
                    symbol_uuid: Some("sym".to_string()),
                    at: PointKey(0, 0),
                    name: Some("IO".to_string()),
                    number: Some("2".to_string()),
                },
                reference: Some("U1".to_string()),
                number: Some("2".to_string()),
                electrical_type: Some("input".to_string()),
                visible: true,
                is_power_symbol: false,
                connection: test_net_connection("/SIG", "SIG", "/SIG", ""),
                driver_connection: test_net_connection("/SIG", "SIG", "/SIG", ""),
                preserve_local_name_on_refresh: false,
            },
        ],
        label_links: Vec::new(),
        no_connect_points: vec![ReducedNoConnectPoint {
            schematic_path: std::path::PathBuf::from("root.kicad_sch"),
            at: PointKey(0, 0),
        }],
        hier_sheet_pins: Vec::new(),
        hier_ports: Vec::new(),
        bus_members: Vec::new(),
        bus_items: Vec::new(),
        wire_items: Vec::new(),
        bus_neighbor_links: Vec::new(),
        bus_parent_links: Vec::new(),
        bus_parent_indexes: Vec::new(),
        hier_parent_index: None,
        hier_child_indexes: Vec::new(),
    }];
    let graph = test_graph_with_live_subgraphs(reduced);

    let outcomes = crate::connectivity::reduced_project_no_connect_marker_outcomes(&graph);

    assert!(outcomes.is_empty());
}

#[test]
fn reduced_no_connect_outcomes_do_not_deduplicate_distinct_markers_by_driver_identity() {
    let driver_identity = Some(crate::connectivity::ReducedProjectDriverIdentity::Label {
        schematic_path: std::path::PathBuf::from("shared.kicad_sch"),
        at: PointKey(5, 5),
        kind: crate::connectivity::reduced_label_kind_sort_key(LabelKind::Global),
    });
    let driver = ReducedProjectStrongDriver {
        kind: ReducedProjectDriverKind::Label,
        priority: crate::connectivity::reduced_global_label_driver_priority(),
        connection: test_net_connection("/SIG", "SIG", "/SIG", ""),
        identity: driver_identity.clone(),
    };
    let graph = ReducedProjectNetGraph {
        subgraphs: vec![
            ReducedProjectSubgraphEntry {
                subgraph_code: 1,
                code: 1,
                name: "/SIG".to_string(),
                resolved_connection: test_net_connection("/SIG", "SIG", "/SIG", ""),
                driver_connection: test_net_connection("/SIG", "SIG", "/SIG", ""),
                chosen_driver_index: Some(0),
                drivers: vec![driver.clone()],
                class: String::new(),
                netclasses: Default::default(),
                source_items: BTreeMap::new(),
                has_no_connect: false,
                sheet_instance_path: "/a".to_string(),
                anchor: PointKey(0, 0),
                points: Vec::new(),
                nodes: Vec::new(),
                base_pins: vec![
                    test_base_pin(
                        "/a",
                        "sym-a",
                        PointKey(0, 0),
                        "1",
                        "input",
                        test_net_connection("/SIG", "SIG", "/SIG", ""),
                    ),
                    test_base_pin(
                        "/a",
                        "sym-b",
                        PointKey(20, 0),
                        "1",
                        "input",
                        test_net_connection("/SIG", "SIG", "/SIG", ""),
                    ),
                ],
                label_links: Vec::new(),
                no_connect_points: vec![ReducedNoConnectPoint {
                    schematic_path: std::path::PathBuf::from("a.kicad_sch"),
                    at: PointKey(0, 0),
                }],
                hier_sheet_pins: Vec::new(),
                hier_ports: Vec::new(),
                bus_members: Vec::new(),
                bus_items: Vec::new(),
                wire_items: Vec::new(),
                bus_neighbor_links: Vec::new(),
                bus_parent_links: Vec::new(),
                bus_parent_indexes: Vec::new(),
                hier_parent_index: None,
                hier_child_indexes: Vec::new(),
            },
            ReducedProjectSubgraphEntry {
                subgraph_code: 2,
                code: 2,
                name: "/SIG".to_string(),
                resolved_connection: test_net_connection("/SIG", "SIG", "/SIG", ""),
                driver_connection: test_net_connection("/SIG", "SIG", "/SIG", ""),
                chosen_driver_index: Some(0),
                drivers: vec![driver],
                class: String::new(),
                netclasses: Default::default(),
                source_items: BTreeMap::new(),
                has_no_connect: false,
                sheet_instance_path: "/b".to_string(),
                anchor: PointKey(100, 0),
                points: Vec::new(),
                nodes: Vec::new(),
                base_pins: vec![
                    test_base_pin(
                        "/b",
                        "sym-c",
                        PointKey(100, 0),
                        "1",
                        "input",
                        test_net_connection("/SIG", "SIG", "/SIG", ""),
                    ),
                    test_base_pin(
                        "/b",
                        "sym-d",
                        PointKey(120, 0),
                        "1",
                        "input",
                        test_net_connection("/SIG", "SIG", "/SIG", ""),
                    ),
                ],
                label_links: Vec::new(),
                no_connect_points: vec![ReducedNoConnectPoint {
                    schematic_path: std::path::PathBuf::from("b.kicad_sch"),
                    at: PointKey(100, 0),
                }],
                hier_sheet_pins: Vec::new(),
                hier_ports: Vec::new(),
                bus_members: Vec::new(),
                bus_items: Vec::new(),
                wire_items: Vec::new(),
                bus_neighbor_links: Vec::new(),
                bus_parent_links: Vec::new(),
                bus_parent_indexes: Vec::new(),
                hier_parent_index: None,
                hier_child_indexes: Vec::new(),
            },
        ],
        live_subgraphs: Vec::new(),
        dangling_directive_label_links: Vec::new(),
        four_way_junction_points: Vec::new(),
        junction_endpoints: BTreeMap::new(),
        nc_pin_connected_points: BTreeMap::new(),
        named_label_entries: Vec::new(),
        live_wire_items_by_path: BTreeMap::new(),
        live_bus_items_by_path: BTreeMap::new(),
        label_name_caches: ReducedProjectLabelNameCaches::default(),
        live_point_subgraph_identities: BTreeMap::new(),
        live_sheet_pin_subgraph_identities: BTreeMap::new(),
        live_item_subgraph_identities: BTreeMap::new(),
        live_handle_positions: BTreeMap::new(),
        live_label_subgraph_identities: BTreeMap::new(),
        live_no_connect_subgraph_identities: BTreeMap::new(),
        live_symbol_pin_identities: crate::connectivity::LiveSymbolPinIdentities::default(),
        live_bus_entry_identities: crate::connectivity::LiveBusEntryIdentities::default(),
        live_bus_connection_owners_by_ptr: BTreeMap::new(),
        live_base_pin_points: std::collections::BTreeMap::new(),
        live_hierarchy_parents: crate::connectivity::LiveHierarchyParentMap::default(),
        reduced_hier_child_index_map: std::collections::BTreeMap::new(),
        reduced_base_pin_points: std::collections::BTreeMap::new(),
        live_subgraphs_by_name: std::collections::BTreeMap::new(),
        live_subgraphs_by_sheet_and_name: std::collections::BTreeMap::new(),
        live_run_erc_handles: Vec::new(),
        live_creation_ranks: std::collections::BTreeMap::new(),
        live_handles_by_instance: std::collections::BTreeMap::new(),
        subgraphs_by_name: BTreeMap::from([("/SIG".to_string(), vec![0, 1])]),
        subgraphs_by_sheet_and_name: BTreeMap::from([
            (
                "/a".to_string(),
                BTreeMap::from([
                    ("/SIG".to_string(), vec![0]),
                ]),
            ),
            (
                "/b".to_string(),
                BTreeMap::from([
                    ("/SIG".to_string(), vec![1]),
                ]),
            ),
        ]),
        symbol_pins_by_symbol: BTreeMap::new(),
        projected_symbol_pin_inventories: Vec::new(),
        pin_subgraph_identities: BTreeMap::new(),
        pin_subgraph_identities_by_location: BTreeMap::new(),
        point_subgraph_identities: BTreeMap::new(),
        label_subgraph_identities: BTreeMap::new(),
        no_connect_subgraph_identities: BTreeMap::new(),
        sheet_pin_subgraph_identities: BTreeMap::new(),
        connected_items: ConnectedItemsCache::default(),
    };

    let outcomes = crate::connectivity::reduced_project_no_connect_marker_outcomes(&graph);

    assert_eq!(outcomes.len(), 2);
}

#[test]
fn live_no_connect_outcomes_do_not_deduplicate_distinct_markers_by_driver_identity() {
    let driver_identity = Some(crate::connectivity::ReducedProjectDriverIdentity::Label {
        schematic_path: std::path::PathBuf::from("shared.kicad_sch"),
        at: PointKey(5, 5),
        kind: crate::connectivity::reduced_label_kind_sort_key(LabelKind::Global),
    });
    let driver = ReducedProjectStrongDriver {
        kind: ReducedProjectDriverKind::Label,
        priority: crate::connectivity::reduced_global_label_driver_priority(),
        connection: test_net_connection("/SIG", "SIG", "/SIG", ""),
        identity: driver_identity,
    };
    let graph = test_graph_with_live_subgraphs(vec![
        ReducedProjectSubgraphEntry {
            subgraph_code: 1,
            code: 1,
            name: "/SIG".to_string(),
            resolved_connection: test_net_connection("/SIG", "SIG", "/SIG", ""),
            driver_connection: test_net_connection("/SIG", "SIG", "/SIG", ""),
            chosen_driver_index: Some(0),
            drivers: vec![driver.clone()],
            class: String::new(),
            netclasses: Default::default(),
            source_items: BTreeMap::new(),
            has_no_connect: false,
            sheet_instance_path: "/a".to_string(),
            anchor: PointKey(0, 0),
            points: Vec::new(),
            nodes: Vec::new(),
            base_pins: vec![
                test_base_pin(
                    "/a",
                    "sym-a",
                    PointKey(0, 0),
                    "1",
                    "input",
                    test_net_connection("/SIG", "SIG", "/SIG", ""),
                ),
                test_base_pin(
                    "/a",
                    "sym-b",
                    PointKey(20, 0),
                    "1",
                    "input",
                    test_net_connection("/SIG", "SIG", "/SIG", ""),
                ),
            ],
            label_links: Vec::new(),
            no_connect_points: vec![ReducedNoConnectPoint {
                schematic_path: std::path::PathBuf::from("a.kicad_sch"),
                at: PointKey(0, 0),
            }],
            hier_sheet_pins: Vec::new(),
            hier_ports: Vec::new(),
            bus_members: Vec::new(),
            bus_items: Vec::new(),
            wire_items: Vec::new(),
            bus_neighbor_links: Vec::new(),
            bus_parent_links: Vec::new(),
            bus_parent_indexes: Vec::new(),
            hier_parent_index: None,
            hier_child_indexes: Vec::new(),
        },
        ReducedProjectSubgraphEntry {
            subgraph_code: 2,
            code: 2,
            name: "/SIG".to_string(),
            resolved_connection: test_net_connection("/SIG", "SIG", "/SIG", ""),
            driver_connection: test_net_connection("/SIG", "SIG", "/SIG", ""),
            chosen_driver_index: Some(0),
            drivers: vec![driver],
            class: String::new(),
            netclasses: Default::default(),
            source_items: BTreeMap::new(),
            has_no_connect: false,
            sheet_instance_path: "/b".to_string(),
            anchor: PointKey(100, 0),
            points: Vec::new(),
            nodes: Vec::new(),
            base_pins: vec![
                test_base_pin(
                    "/b",
                    "sym-c",
                    PointKey(100, 0),
                    "1",
                    "input",
                    test_net_connection("/SIG", "SIG", "/SIG", ""),
                ),
                test_base_pin(
                    "/b",
                    "sym-d",
                    PointKey(120, 0),
                    "1",
                    "input",
                    test_net_connection("/SIG", "SIG", "/SIG", ""),
                ),
            ],
            label_links: Vec::new(),
            no_connect_points: vec![ReducedNoConnectPoint {
                schematic_path: std::path::PathBuf::from("b.kicad_sch"),
                at: PointKey(100, 0),
            }],
            hier_sheet_pins: Vec::new(),
            hier_ports: Vec::new(),
            bus_members: Vec::new(),
            bus_items: Vec::new(),
            wire_items: Vec::new(),
            bus_neighbor_links: Vec::new(),
            bus_parent_links: Vec::new(),
            bus_parent_indexes: Vec::new(),
            hier_parent_index: None,
            hier_child_indexes: Vec::new(),
        },
    ]);

    let outcomes = crate::connectivity::reduced_project_no_connect_marker_outcomes(&graph);

    assert_eq!(outcomes.len(), 2);
}

#[test]
fn reduced_no_connect_outcomes_keep_multiple_markers_in_one_subgraph() {
    let graph = ReducedProjectNetGraph {
        subgraphs: vec![ReducedProjectSubgraphEntry {
            subgraph_code: 1,
            code: 1,
            name: "/SIG".to_string(),
            resolved_connection: test_net_connection("/SIG", "SIG", "/SIG", ""),
            driver_connection: test_net_connection("/SIG", "SIG", "/SIG", ""),
            chosen_driver_index: None,
            drivers: Vec::new(),
            class: String::new(),
            netclasses: Default::default(),
            source_items: BTreeMap::new(),
            has_no_connect: false,
            sheet_instance_path: String::new(),
            anchor: PointKey(0, 0),
            points: Vec::new(),
            nodes: Vec::new(),
            base_pins: Vec::new(),
            label_links: Vec::new(),
            no_connect_points: vec![
                ReducedNoConnectPoint {
                    schematic_path: std::path::PathBuf::from("root.kicad_sch"),
                    at: PointKey(0, 0),
                },
                ReducedNoConnectPoint {
                    schematic_path: std::path::PathBuf::from("root.kicad_sch"),
                    at: PointKey(10, 0),
                },
            ],
            hier_sheet_pins: Vec::new(),
            hier_ports: Vec::new(),
            bus_members: Vec::new(),
            bus_items: Vec::new(),
            wire_items: Vec::new(),
            bus_neighbor_links: Vec::new(),
            bus_parent_links: Vec::new(),
            bus_parent_indexes: Vec::new(),
            hier_parent_index: None,
            hier_child_indexes: Vec::new(),
        }],
        live_subgraphs: Vec::new(),
        dangling_directive_label_links: Vec::new(),
        four_way_junction_points: Vec::new(),
        junction_endpoints: BTreeMap::new(),
        nc_pin_connected_points: BTreeMap::new(),
        named_label_entries: Vec::new(),
        live_wire_items_by_path: BTreeMap::new(),
        live_bus_items_by_path: BTreeMap::new(),
        label_name_caches: ReducedProjectLabelNameCaches::default(),
        live_point_subgraph_identities: BTreeMap::new(),
        live_sheet_pin_subgraph_identities: BTreeMap::new(),
        live_item_subgraph_identities: BTreeMap::new(),
        live_handle_positions: BTreeMap::new(),
        live_label_subgraph_identities: BTreeMap::new(),
        live_no_connect_subgraph_identities: BTreeMap::new(),
        live_symbol_pin_identities: crate::connectivity::LiveSymbolPinIdentities::default(),
        live_bus_entry_identities: crate::connectivity::LiveBusEntryIdentities::default(),
        live_bus_connection_owners_by_ptr: BTreeMap::new(),
        live_base_pin_points: std::collections::BTreeMap::new(),
        live_hierarchy_parents: crate::connectivity::LiveHierarchyParentMap::default(),
        reduced_hier_child_index_map: std::collections::BTreeMap::new(),
        reduced_base_pin_points: std::collections::BTreeMap::new(),
        live_subgraphs_by_name: std::collections::BTreeMap::new(),
        live_subgraphs_by_sheet_and_name: std::collections::BTreeMap::new(),
        live_run_erc_handles: Vec::new(),
        live_creation_ranks: std::collections::BTreeMap::new(),
        live_handles_by_instance: std::collections::BTreeMap::new(),
        subgraphs_by_name: BTreeMap::from([("/SIG".to_string(), vec![0])]),
        subgraphs_by_sheet_and_name: BTreeMap::from([
            (
                String::new(),
                BTreeMap::from([
                    ("/SIG".to_string(), vec![0]),
                ]),
            ),
        ]),
        symbol_pins_by_symbol: BTreeMap::new(),
        projected_symbol_pin_inventories: Vec::new(),
        pin_subgraph_identities: BTreeMap::new(),
        pin_subgraph_identities_by_location: BTreeMap::new(),
        point_subgraph_identities: BTreeMap::new(),
        label_subgraph_identities: BTreeMap::new(),
        no_connect_subgraph_identities: BTreeMap::new(),
        sheet_pin_subgraph_identities: BTreeMap::new(),
        connected_items: ConnectedItemsCache::default(),
    };

    let outcomes = crate::connectivity::reduced_project_no_connect_marker_outcomes(&graph);

    assert_eq!(outcomes.len(), 2);
    assert!(outcomes.iter().all(|outcome| matches!(
        outcome,
        crate::connectivity::ReducedProjectNoConnectMarkerOutcome::Dangling { .. }
    )));
}

#[test]
fn live_no_connect_outcomes_keep_multiple_markers_in_one_subgraph() {
    let graph = test_graph_with_live_subgraphs(vec![ReducedProjectSubgraphEntry {
        subgraph_code: 1,
        code: 1,
        name: "/SIG".to_string(),
        resolved_connection: test_net_connection("/SIG", "SIG", "/SIG", ""),
        driver_connection: test_net_connection("/SIG", "SIG", "/SIG", ""),
        chosen_driver_index: None,
        drivers: Vec::new(),
        class: String::new(),
        netclasses: Default::default(),
        source_items: BTreeMap::new(),
        has_no_connect: false,
        sheet_instance_path: String::new(),
        anchor: PointKey(0, 0),
        points: Vec::new(),
        nodes: Vec::new(),
        base_pins: Vec::new(),
        label_links: Vec::new(),
        no_connect_points: vec![
            ReducedNoConnectPoint {
                schematic_path: std::path::PathBuf::from("root.kicad_sch"),
                at: PointKey(0, 0),
            },
            ReducedNoConnectPoint {
                schematic_path: std::path::PathBuf::from("root.kicad_sch"),
                at: PointKey(10, 0),
            },
        ],
        hier_sheet_pins: Vec::new(),
        hier_ports: Vec::new(),
        bus_members: Vec::new(),
        bus_items: Vec::new(),
        wire_items: Vec::new(),
        bus_neighbor_links: Vec::new(),
        bus_parent_links: Vec::new(),
        bus_parent_indexes: Vec::new(),
        hier_parent_index: None,
        hier_child_indexes: Vec::new(),
    }]);

    let outcomes = crate::connectivity::reduced_project_no_connect_marker_outcomes(&graph);

    assert_eq!(outcomes.len(), 2);
    assert!(outcomes.iter().all(|outcome| matches!(
        outcome,
        crate::connectivity::ReducedProjectNoConnectMarkerOutcome::Dangling { .. }
    )));
}

#[test]
fn reduced_project_no_connect_pin_owner_reads_graph_point_owners() {
    let path = env::temp_dir().join(format!(
        "ki2_connectivity_no_connect_pin_owner_{}.kicad_sch",
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("clock")
            .as_nanos()
    ));

    fs::write(
        &path,
        r#"(kicad_sch
  (version 20260306)
  (generator "ki2")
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
(uuid "73050000-0000-0000-0000-0000000008aa"))
  (wire (pts (xy 0 0) (xy 10 0))))"#,
    )
    .expect("write schematic");

    let loaded = load_schematic_tree(&path).expect("load tree");
    let project = SchematicProject::from_load_result(loaded);
    let root_sheet = project
        .sheet_paths
        .iter()
        .find(|sheet_path| sheet_path.instance_path.is_empty())
        .expect("root sheet");
    let graph = project.reduced_project_net_graph(false);
    let pin =
        crate::connectivity::collect_reduced_project_symbol_pin_inventories_in_sheet(&graph, root_sheet)
            .into_iter()
            .flat_map(|inventory| inventory.pins.into_iter())
            .find(|pin| pin.electrical_type.as_deref() == Some("no_connect"))
            .expect("no-connect pin");

    assert!(crate::connectivity::reduced_project_no_connect_pin_has_connected_owner(
        &graph, &pin,
    ));

    let _ = fs::remove_file(path);
}

#[test]
fn live_no_connect_pin_owner_reads_live_graph_point_owners() {
    let mut subgraph = test_net_subgraph(
        1,
        test_net_connection("/SIG", "SIG", "/SIG", ""),
        Vec::new(),
        "",
    );
    subgraph.base_pins.push(ReducedProjectBasePin {
        schematic_path: std::path::PathBuf::from("root.kicad_sch"),
        key: ReducedNetBasePinKey {
            sheet_instance_path: String::new(),
            symbol_uuid: Some("sym".to_string()),
            at: PointKey(0, 0),
            name: Some("NC".to_string()),
            number: Some("1".to_string()),
        },
        reference: Some("U1".to_string()),
        number: Some("1".to_string()),
        electrical_type: Some("no_connect".to_string()),
        visible: true,
        is_power_symbol: false,
        connection: test_net_connection("/SIG", "SIG", "/SIG", ""),
        driver_connection: test_net_connection("/SIG", "SIG", "/SIG", ""),
        preserve_local_name_on_refresh: false,
    });
    subgraph.wire_items.push(ReducedSubgraphWireItem {
        schematic_path: std::path::PathBuf::from("root.kicad_sch"),
        start: PointKey(0, 0),
        end: PointKey(10, 0),
        is_bus_entry: false,
        start_is_wire_side: false,
        connected_bus_subgraph_index: None,
    });

    let mut graph = test_graph_with_live_subgraphs(vec![subgraph]);
    graph.subgraphs[0].wire_items.clear();

    let pin = ReducedProjectSymbolPin {
        schematic_path: std::path::PathBuf::from("root.kicad_sch"),
        sheet_instance_path: String::new(),
        symbol_uuid: Some("sym".to_string()),
        at: PointKey(0, 0),
        name: Some("NC".to_string()),
        number: Some("1".to_string()),
        electrical_type: Some("no_connect".to_string()),
        visible: true,
        reference: Some("U1".to_string()),
        is_power_symbol: false,
        subgraph_index: Some(0),
    };

    assert!(crate::connectivity::reduced_project_no_connect_pin_has_connected_owner(
        &graph, &pin,
    ));
}

#[test]
fn live_no_connect_pin_owner_ignores_stale_subgraph_index() {
    let mut first = test_net_subgraph(
        1,
        test_net_connection("/SIG", "SIG", "/SIG", ""),
        Vec::new(),
        "",
    );
    first.base_pins.push(ReducedProjectBasePin {
        schematic_path: std::path::PathBuf::from("root.kicad_sch"),
        key: ReducedNetBasePinKey {
            sheet_instance_path: String::new(),
            symbol_uuid: Some("sym".to_string()),
            at: PointKey(0, 0),
            name: Some("NC".to_string()),
            number: Some("1".to_string()),
        },
        reference: Some("U1".to_string()),
        number: Some("1".to_string()),
        electrical_type: Some("no_connect".to_string()),
        visible: true,
        is_power_symbol: false,
        connection: test_net_connection("/SIG", "SIG", "/SIG", ""),
        driver_connection: test_net_connection("/SIG", "SIG", "/SIG", ""),
        preserve_local_name_on_refresh: false,
    });
    first.wire_items.push(ReducedSubgraphWireItem {
        schematic_path: std::path::PathBuf::from("root.kicad_sch"),
        start: PointKey(0, 0),
        end: PointKey(10, 0),
        is_bus_entry: false,
        start_is_wire_side: false,
        connected_bus_subgraph_index: None,
    });
    let second = test_net_subgraph(
        2,
        test_net_connection("/STALE", "STALE", "/STALE", ""),
        Vec::new(),
        "",
    );

    let graph = test_graph_with_live_subgraphs(vec![first, second]);

    let pin = ReducedProjectSymbolPin {
        schematic_path: std::path::PathBuf::from("root.kicad_sch"),
        sheet_instance_path: String::new(),
        symbol_uuid: Some("sym".to_string()),
        at: PointKey(0, 0),
        name: Some("NC".to_string()),
        number: Some("1".to_string()),
        electrical_type: Some("no_connect".to_string()),
        visible: true,
        reference: Some("U1".to_string()),
        is_power_symbol: false,
        subgraph_index: Some(1),
    };

    assert!(crate::connectivity::reduced_project_no_connect_pin_has_connected_owner(
        &graph, &pin,
    ));
}

#[test]
fn no_connect_query_prefers_live_subgraph_markers_over_stale_identity_map() {
    let graph = vec![
        test_net_subgraph(
            1,
            test_net_connection("/LIVE", "LIVE", "/LIVE", ""),
            Vec::new(),
            "",
        ),
        test_net_subgraph(
            2,
            test_net_connection("/STALE", "STALE", "/STALE", ""),
            Vec::new(),
            "",
        ),
    ];
    let mut graph = test_graph_with_live_subgraphs(graph);
    let sheet_path = crate::loader::LoadedSheetPath {
        instance_path: String::new(),
        schematic_path: std::path::PathBuf::from("root.kicad_sch"),
        symbol_path: String::new(),
        sheet_uuid: Some("root-sheet".to_string()),
        sheet_name: None,
        page: None,
        sheet_number: 1,
        sheet_count: 1,
    };
    graph
        .no_connect_subgraph_identities
        .entry(String::new())
        .or_default()
        .insert(PointKey(0, 0), 1);
    graph.live_subgraphs[0]
        .borrow_mut()
        .no_connect_points
        .push(ReducedNoConnectPoint {
            schematic_path: std::path::PathBuf::from("root.kicad_sch"),
            at: PointKey(0, 0),
        });

    let subgraph = test_projected_subgraph_for_no_connect(&graph, &sheet_path, [0.0, 0.0])
        .expect("live no-connect owner");

    assert_eq!(subgraph.subgraph_code, 1);
}

#[test]
fn no_connect_query_uses_source_index_when_handles_reorder() {
    let graph = vec![
        test_net_subgraph(
            1,
            test_net_connection("/LIVE", "LIVE", "/LIVE", ""),
            Vec::new(),
            "",
        ),
        test_net_subgraph(
            2,
            test_net_connection("/STALE", "STALE", "/STALE", ""),
            Vec::new(),
            "",
        ),
    ];
    let mut graph = test_graph_with_live_subgraphs(graph);
    let sheet_path = crate::loader::LoadedSheetPath {
        instance_path: String::new(),
        schematic_path: std::path::PathBuf::from("root.kicad_sch"),
        symbol_path: String::new(),
        sheet_uuid: Some("root-sheet".to_string()),
        sheet_name: None,
        page: None,
        sheet_number: 1,
        sheet_count: 1,
    };
    graph.live_subgraphs[0]
        .borrow_mut()
        .no_connect_points
        .push(ReducedNoConnectPoint {
            schematic_path: std::path::PathBuf::from("root.kicad_sch"),
            at: PointKey(0, 0),
        });
    graph.live_subgraphs.swap(0, 1);

    let subgraph = test_projected_subgraph_for_no_connect(&graph, &sheet_path, [0.0, 0.0])
        .expect("live no-connect owner");

    assert_eq!(subgraph.subgraph_code, 1);
}

#[test]
fn no_connect_query_skips_approximate_reduced_rescan_when_live_graph_exists() {
    let mut graph = test_graph_with_live_subgraphs(vec![test_net_subgraph(
        1,
        test_net_connection("/STALE", "STALE", "/STALE", ""),
        Vec::new(),
        "",
    )]);
    let sheet_path = crate::loader::LoadedSheetPath {
        instance_path: String::new(),
        schematic_path: std::path::PathBuf::from("root.kicad_sch"),
        symbol_path: String::new(),
        sheet_uuid: Some("root-sheet".to_string()),
        sheet_name: None,
        page: None,
        sheet_number: 1,
        sheet_count: 1,
    };
    graph
        .no_connect_subgraph_identities
        .entry(String::new())
        .or_default()
        .insert(PointKey((1e-10f64).to_bits(), 0), 0);

    assert!(test_projected_subgraph_for_no_connect(&graph, &sheet_path, [0.0, 0.0]).is_none());
}

#[test]
fn reduced_four_way_junction_points_count_only_connectable_items() {
    let path = env::temp_dir().join(format!(
        "ki2_connectivity_four_way_junction_points_{}.kicad_sch",
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("clock")
            .as_nanos()
    ));

    fs::write(
        &path,
        r#"(kicad_sch
  (version 20260306)
  (generator "ki2")
  (paper "A4")
  (wire (pts (xy -10 0) (xy 0 0)))
  (wire (pts (xy 0 0) (xy 10 0)))
  (wire (pts (xy 0 -10) (xy 0 0)))
  (wire (pts (xy 0 0) (xy 0 10)))
  (bus (pts (xy 0 0) (xy 10 10)))
  (junction (at 0 0)))"#,
    )
    .expect("write schematic");

    let schematic = parse_schematic_file(&path).expect("parse schematic");

    let loaded = load_schematic_tree(&path).expect("load tree");
    let project = SchematicProject::from_load_result(loaded);
    let graph = project.reduced_project_net_graph(false);
    let graph_points = crate::connectivity::reduced_project_four_way_junction_points(&graph);

    assert_eq!(graph_points.len(), 1);
    assert_eq!(
        graph_points[0].at,
        PointKey(0.0f64.to_bits(), 0.0f64.to_bits())
    );
    assert_eq!(
        graph_points[0].schematic_path.file_name(),
        schematic.path.file_name()
    );

    let _ = fs::remove_file(&path);
}

#[test]
fn reduced_project_label_links_carry_dangling_state() {
    let path = env::temp_dir().join(format!(
        "ki2_connectivity_label_link_dangling_{}.kicad_sch",
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("clock")
            .as_nanos()
    ));

    fs::write(
        &path,
        r#"(kicad_sch
  (version 20260306)
  (generator "ki2")
  (paper "A4")
  (label "L" (at 0 0 0) (effects (font (size 1 1)))))"#,
    )
    .expect("write schematic");

    let loaded = load_schematic_tree(&path).expect("load tree");
    let project = SchematicProject::from_load_result(loaded);
    let graph = project.reduced_project_net_graph(false);
    let link = graph
        .subgraphs
        .iter()
        .flat_map(|subgraph| subgraph.label_links.iter())
        .find(|label| label.kind == LabelKind::Local)
        .expect("local label link");

    assert!(link.dangling);

    let _ = fs::remove_file(path);
}

#[test]
fn reduced_dangling_directive_label_links_filter_directives() {
    let path = env::temp_dir().join(format!(
        "ki2_connectivity_dangling_directive_labels_{}.kicad_sch",
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("clock")
            .as_nanos()
    ));

    fs::write(
        &path,
        r#"(kicad_sch
  (version 20260306)
  (generator "ki2")
  (paper "A4")
  (directive_label "D" (at 0 0 0) (effects (font (size 1 1))))
  (label "L" (at 10 0 0) (effects (font (size 1 1)))))"#,
    )
    .expect("write schematic");

    let schematic = parse_schematic_file(&path).expect("parse schematic");

    let loaded = load_schematic_tree(&path).expect("load tree");
    let project = SchematicProject::from_load_result(loaded);
    let graph = project.reduced_project_net_graph(false);
    let links = crate::connectivity::reduced_project_dangling_directive_label_links(&graph);

    assert_eq!(links.len(), 1);
    assert_eq!(links[0].at, PointKey(0.0f64.to_bits(), 0.0f64.to_bits()));
    assert_eq!(
        links[0].schematic_path.file_name(),
        schematic.path.file_name()
    );

    let _ = fs::remove_file(&path);
}

#[test]
fn reduced_dangling_directive_label_links_treat_overlapping_directives_as_connected() {
    let path = env::temp_dir().join(format!(
        "ki2_connectivity_directive_overlap_{}.kicad_sch",
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("clock")
            .as_nanos()
    ));

    fs::write(
        &path,
        r#"(kicad_sch
  (version 20260306)
  (generator "ki2")
  (paper "A4")
  (directive_label "D" (at 0 0 0) (effects (font (size 1 1))))
  (directive_label "D2" (at 0 0 0) (effects (font (size 1 1)))))"#,
    )
    .expect("write schematic");

    let loaded = load_schematic_tree(&path).expect("load tree");
    let project = SchematicProject::from_load_result(loaded);
    let graph = project.reduced_project_net_graph(false);
    let links = crate::connectivity::reduced_project_dangling_directive_label_links(&graph);

    assert!(links.is_empty(), "{links:#?}");

    let _ = fs::remove_file(&path);
}

#[test]
fn reduced_dangling_directive_label_links_attach_only_on_rule_area_border() {
    // upstream: SCH_RULE_AREA::RefreshContainedItemsAndDirectives attaches
    //   directives only via CollideEdge(point, 5) on the border, and
    //   SCH_DIRECTIVE_LABEL::IsDangling() = m_isDangling &&
    //   m_connected_rule_areas.empty(). An interior directive is NOT
    //   attached and stays dangling; a border directive is attached.
    for (directive_at, expect_link) in [("[5.0, 5.0]", true), ("[5.0, 0.0]", false)] {
        let path = env::temp_dir().join(format!(
            "ki2_connectivity_directive_rule_area_{}_{}.kicad_sch",
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .expect("clock")
                .as_nanos(),
            directive_at.len()
        ));

        let (x, y) = if expect_link { (5, 5) } else { (5, 0) };
        fs::write(
            &path,
            format!(
                r#"(kicad_sch
  (version 20260306)
  (generator "ki2")
  (paper "A4")
  (rule_area (polyline (pts (xy 0 0) (xy 10 0) (xy 10 10) (xy 0 10))))
  (directive_label "D" (at {x} {y} 0) (effects (font (size 1 1)))))"#
            ),
        )
        .expect("write schematic");

        let loaded = load_schematic_tree(&path).expect("load tree");
        let project = SchematicProject::from_load_result(loaded);
        let graph = project.reduced_project_net_graph(false);
        let links = crate::connectivity::reduced_project_dangling_directive_label_links(&graph);

        assert_eq!(!links.is_empty(), expect_link, "at {x},{y}: {links:#?}");

        let _ = fs::remove_file(&path);
    }
}

#[test]
fn reduced_connection_components_keep_dangling_bus_entries_out_of_bus_component() {
    let path = env::temp_dir().join(format!(
        "ki2_connectivity_dangling_bus_entry_components_{}.kicad_sch",
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("clock")
            .as_nanos()
    ));

    fs::write(
        &path,
        r#"(kicad_sch
  (version 20260306)
  (generator "ki2")
  (paper "A4")
  (bus (pts (xy 0 0) (xy 10 0)))
  (global_label "DATA[0..7]" (shape input) (at 10 0 0) (effects (font (size 1 1))))
  (bus_entry (at 5 0) (size 5 5)))"#,
    )
    .expect("write schematic");

    let schematic = crate::parser::parse_schematic_file(&path).expect("parse schematic");
    let (components, _) = crate::connectivity::collect_connection_components_with_options(&schematic, false, None, None, None);

    assert_eq!(components.len(), 2, "{components:#?}");
    assert!(components.iter().any(|component| {
        component
            .members
            .iter()
            .any(|member| member.kind == crate::connectivity::ConnectionMemberKind::Bus)
            && component.members.iter().any(|member| {
                member.kind == crate::connectivity::ConnectionMemberKind::Label
                    && crate::loader::points_equal(member.at, [10.0, 0.0])
            })
    }));
    assert!(components.iter().any(|component| {
        component.members.len() == 1
            && component.members[0].kind == crate::connectivity::ConnectionMemberKind::BusEntry
            && crate::loader::points_equal(component.members[0].at, [10.0, 5.0])
    }));

    let _ = fs::remove_file(&path);
}

#[test]
fn reduced_bus_entry_conflict_suppression_uses_chosen_driver_priority() {
    let bus_connection = test_bus_connection(
        "/BUS",
        "BUS",
        "/BUS",
        "",
        vec![test_bus_member("BUS0", "BUS0", "/BUS0")],
    );
    let net_connection = test_net_connection("/NET", "NET", "/NET", "");
    let mut subgraph = test_net_subgraph(
        2,
        net_connection.clone(),
        vec![
            ReducedProjectStrongDriver {
                kind: ReducedProjectDriverKind::Label,
                priority: crate::connectivity::reduced_local_label_driver_priority(),
                connection: net_connection.clone(),
                identity: None,
            },
            test_power_driver(test_net_connection("PWR", "PWR", "PWR", "")),
        ],
        "",
    );
    subgraph.chosen_driver_index = Some(1);
    subgraph.wire_items.push(ReducedSubgraphWireItem {
        schematic_path: std::path::PathBuf::from("root.kicad_sch"),
        start: PointKey(20f64.to_bits(), 10f64.to_bits()),
        end: PointKey(5f64.to_bits(), 0f64.to_bits()),
        is_bus_entry: true,
        start_is_wire_side: true,
        connected_bus_subgraph_index: Some(0),
    });
    subgraph.base_pins.push(test_base_pin(
        "",
        "sym-net",
        PointKey(20f64.to_bits(), 10f64.to_bits()),
        "1",
        "input",
        net_connection,
    ));

    let mut bus_subgraph = test_net_subgraph(1, bus_connection.clone(), Vec::new(), "");
    bus_subgraph.bus_items.push(ReducedSubgraphWireItem {
        schematic_path: std::path::PathBuf::from("root.kicad_sch"),
        start: PointKey(0f64.to_bits(), 0f64.to_bits()),
        end: PointKey(10f64.to_bits(), 0f64.to_bits()),
        is_bus_entry: false,
        start_is_wire_side: false,
        connected_bus_subgraph_index: None,
    });

    let graph = ReducedProjectNetGraph {
        subgraphs: vec![bus_subgraph, subgraph],
        live_subgraphs: Vec::new(),
        dangling_directive_label_links: Vec::new(),
        four_way_junction_points: Vec::new(),
        junction_endpoints: BTreeMap::new(),
        nc_pin_connected_points: BTreeMap::new(),
        named_label_entries: Vec::new(),
        live_wire_items_by_path: BTreeMap::new(),
        live_bus_items_by_path: BTreeMap::new(),
        label_name_caches: ReducedProjectLabelNameCaches::default(),
        live_point_subgraph_identities: BTreeMap::new(),
        live_sheet_pin_subgraph_identities: BTreeMap::new(),
        live_item_subgraph_identities: BTreeMap::new(),
        live_handle_positions: BTreeMap::new(),
        live_label_subgraph_identities: BTreeMap::new(),
        live_no_connect_subgraph_identities: BTreeMap::new(),
        live_symbol_pin_identities: crate::connectivity::LiveSymbolPinIdentities::default(),
        live_bus_entry_identities: crate::connectivity::LiveBusEntryIdentities::default(),
        live_bus_connection_owners_by_ptr: BTreeMap::new(),
        live_base_pin_points: std::collections::BTreeMap::new(),
        live_hierarchy_parents: crate::connectivity::LiveHierarchyParentMap::default(),
        reduced_hier_child_index_map: std::collections::BTreeMap::new(),
        reduced_base_pin_points: std::collections::BTreeMap::new(),
        live_subgraphs_by_name: std::collections::BTreeMap::new(),
        live_subgraphs_by_sheet_and_name: std::collections::BTreeMap::new(),
        live_run_erc_handles: Vec::new(),
        live_creation_ranks: std::collections::BTreeMap::new(),
        live_handles_by_instance: std::collections::BTreeMap::new(),
        subgraphs_by_name: BTreeMap::new(),
        subgraphs_by_sheet_and_name: BTreeMap::new(),
        symbol_pins_by_symbol: BTreeMap::new(),
        projected_symbol_pin_inventories: Vec::new(),
        pin_subgraph_identities: BTreeMap::new(),
        pin_subgraph_identities_by_location: BTreeMap::new(),
        point_subgraph_identities: BTreeMap::new(),
        label_subgraph_identities: BTreeMap::new(),
        no_connect_subgraph_identities: BTreeMap::new(),
        sheet_pin_subgraph_identities: BTreeMap::new(),
        connected_items: ConnectedItemsCache::default(),
    };

    let candidate = crate::connectivity::reduced_project_subgraph_bus_entry_conflict_candidate(
        &graph,
        &graph.subgraphs[1],
    )
    .expect("bus-entry conflict candidate");

    assert!(candidate.suppress_conflict);
}

#[test]
fn reduced_bus_entry_conflict_candidate_uses_base_pin_default_name_when_pin_is_not_a_driver() {
    let bus_connection = test_bus_connection(
        "/BUS",
        "BUS",
        "/BUS",
        "",
        vec![test_bus_member("BUS0", "BUS0", "/BUS0")],
    );
    let net_connection = test_net_connection("/ENTRY", "ENTRY", "/ENTRY", "");

    let mut bus_subgraph = test_net_subgraph(1, bus_connection.clone(), Vec::new(), "");
    bus_subgraph.bus_items.push(ReducedSubgraphWireItem {
        schematic_path: std::path::PathBuf::from("root.kicad_sch"),
        start: PointKey(0f64.to_bits(), 0f64.to_bits()),
        end: PointKey(10f64.to_bits(), 0f64.to_bits()),
        is_bus_entry: false,
        start_is_wire_side: false,
        connected_bus_subgraph_index: None,
    });

    let mut subgraph = test_net_subgraph(
        2,
        net_connection.clone(),
        vec![ReducedProjectStrongDriver {
            kind: ReducedProjectDriverKind::Label,
            priority: crate::connectivity::reduced_local_label_driver_priority(),
            connection: net_connection.clone(),
            identity: None,
        }],
        "",
    );
    subgraph.chosen_driver_index = Some(0);
    subgraph.wire_items.push(ReducedSubgraphWireItem {
        schematic_path: std::path::PathBuf::from("root.kicad_sch"),
        start: PointKey(20f64.to_bits(), 10f64.to_bits()),
        end: PointKey(5f64.to_bits(), 0f64.to_bits()),
        is_bus_entry: true,
        start_is_wire_side: true,
        connected_bus_subgraph_index: Some(0),
    });
    let mut base_pin = test_base_pin(
        "",
        "sym-net",
        PointKey(20f64.to_bits(), 10f64.to_bits()),
        "1",
        "input",
        net_connection,
    );
    base_pin.driver_connection = test_net_connection("/PINNET", "PINNET", "/PINNET", "");
    subgraph.base_pins.push(base_pin);

    let graph = test_graph_with_live_subgraphs(vec![bus_subgraph, subgraph]);
    let candidate = crate::connectivity::reduced_project_subgraph_bus_entry_conflict_candidate(
        &graph,
        &graph.subgraphs[1],
    )
    .expect("bus-entry conflict candidate");

    assert!(candidate.test_names.iter().any(|name| name == "/PINNET"));
    assert_eq!(candidate.fallback_net_name, "/ENTRY");
}

#[test]
fn reduced_bus_entry_conflict_candidate_includes_all_driver_names() {
    let bus_connection = test_bus_connection(
        "/BUS",
        "BUS",
        "/BUS",
        "",
        vec![test_bus_member("BUS0", "BUS0", "/BUS0")],
    );
    let mut bus_subgraph = test_net_subgraph(1, bus_connection.clone(), Vec::new(), "");
    bus_subgraph.bus_items.push(ReducedSubgraphWireItem {
        schematic_path: std::path::PathBuf::from("root.kicad_sch"),
        start: PointKey(0f64.to_bits(), 0f64.to_bits()),
        end: PointKey(10f64.to_bits(), 0f64.to_bits()),
        is_bus_entry: false,
        start_is_wire_side: false,
        connected_bus_subgraph_index: None,
    });

    let entry_connection = test_net_connection("/ENTRY", "ENTRY", "/ENTRY", "");
    let mut subgraph = test_net_subgraph(
        2,
        entry_connection.clone(),
        vec![
            ReducedProjectStrongDriver {
                kind: ReducedProjectDriverKind::Label,
                priority: crate::connectivity::reduced_local_label_driver_priority(),
                connection: entry_connection.clone(),
                identity: None,
            },
            ReducedProjectStrongDriver {
                kind: ReducedProjectDriverKind::Label,
                priority: crate::connectivity::reduced_local_label_driver_priority(),
                connection: test_net_connection("/ALT_A", "ALT_A", "/ALT_A", ""),
                identity: None,
            },
            ReducedProjectStrongDriver {
                kind: ReducedProjectDriverKind::PowerPin,
                priority: crate::connectivity::reduced_global_power_pin_driver_priority(),
                connection: test_net_connection("PWR", "PWR", "PWR", ""),
                identity: None,
            },
        ],
        "",
    );
    subgraph.chosen_driver_index = Some(0);
    subgraph.wire_items.push(ReducedSubgraphWireItem {
        schematic_path: std::path::PathBuf::from("root.kicad_sch"),
        start: PointKey(20f64.to_bits(), 10f64.to_bits()),
        end: PointKey(5f64.to_bits(), 0f64.to_bits()),
        is_bus_entry: true,
        start_is_wire_side: true,
        connected_bus_subgraph_index: Some(0),
    });
    subgraph.base_pins.push(test_base_pin(
        "",
        "sym-net",
        PointKey(20f64.to_bits(), 10f64.to_bits()),
        "1",
        "input",
        entry_connection,
    ));

    let graph = ReducedProjectNetGraph {
        subgraphs: vec![bus_subgraph, subgraph],
        live_subgraphs: Vec::new(),
        dangling_directive_label_links: Vec::new(),
        four_way_junction_points: Vec::new(),
        junction_endpoints: BTreeMap::new(),
        nc_pin_connected_points: BTreeMap::new(),
        named_label_entries: Vec::new(),
        live_wire_items_by_path: BTreeMap::new(),
        live_bus_items_by_path: BTreeMap::new(),
        label_name_caches: ReducedProjectLabelNameCaches::default(),
        live_point_subgraph_identities: BTreeMap::new(),
        live_sheet_pin_subgraph_identities: BTreeMap::new(),
        live_item_subgraph_identities: BTreeMap::new(),
        live_handle_positions: BTreeMap::new(),
        live_label_subgraph_identities: BTreeMap::new(),
        live_no_connect_subgraph_identities: BTreeMap::new(),
        live_symbol_pin_identities: crate::connectivity::LiveSymbolPinIdentities::default(),
        live_bus_entry_identities: crate::connectivity::LiveBusEntryIdentities::default(),
        live_bus_connection_owners_by_ptr: BTreeMap::new(),
        live_base_pin_points: std::collections::BTreeMap::new(),
        live_hierarchy_parents: crate::connectivity::LiveHierarchyParentMap::default(),
        reduced_hier_child_index_map: std::collections::BTreeMap::new(),
        reduced_base_pin_points: std::collections::BTreeMap::new(),
        live_subgraphs_by_name: std::collections::BTreeMap::new(),
        live_subgraphs_by_sheet_and_name: std::collections::BTreeMap::new(),
        live_run_erc_handles: Vec::new(),
        live_creation_ranks: std::collections::BTreeMap::new(),
        live_handles_by_instance: std::collections::BTreeMap::new(),
        subgraphs_by_name: BTreeMap::new(),
        subgraphs_by_sheet_and_name: BTreeMap::new(),
        symbol_pins_by_symbol: BTreeMap::new(),
        projected_symbol_pin_inventories: Vec::new(),
        pin_subgraph_identities: BTreeMap::new(),
        pin_subgraph_identities_by_location: BTreeMap::new(),
        point_subgraph_identities: BTreeMap::new(),
        label_subgraph_identities: BTreeMap::new(),
        no_connect_subgraph_identities: BTreeMap::new(),
        sheet_pin_subgraph_identities: BTreeMap::new(),
        connected_items: ConnectedItemsCache::default(),
    };

    let candidate = crate::connectivity::reduced_project_subgraph_bus_entry_conflict_candidate(
        &graph,
        &graph.subgraphs[1],
    )
    .expect("bus-entry conflict candidate");

    assert!(candidate.test_names.iter().any(|name| name == "/ENTRY"));
    assert!(candidate.test_names.iter().any(|name| name == "/ALT_A"));
    assert!(candidate.test_names.iter().any(|name| name == "PWR"));
}

#[test]
fn reduced_bus_entry_conflict_suppression_ignores_non_chosen_power_driver() {
    let bus_connection = test_bus_connection(
        "/BUS",
        "BUS",
        "/BUS",
        "",
        vec![test_bus_member("BUS0", "BUS0", "/BUS0")],
    );
    let mut bus_subgraph = test_net_subgraph(1, bus_connection.clone(), Vec::new(), "");
    bus_subgraph.bus_items.push(ReducedSubgraphWireItem {
        schematic_path: std::path::PathBuf::from("root.kicad_sch"),
        start: PointKey(0f64.to_bits(), 0f64.to_bits()),
        end: PointKey(10f64.to_bits(), 0f64.to_bits()),
        is_bus_entry: false,
        start_is_wire_side: false,
        connected_bus_subgraph_index: None,
    });

    let mut subgraph = test_net_subgraph(
        2,
        test_net_connection("/BUS", "BUS", "/BUS", ""),
        vec![
            ReducedProjectStrongDriver {
                kind: ReducedProjectDriverKind::Label,
                priority: crate::connectivity::reduced_local_label_driver_priority(),
                connection: test_bus_connection(
                    "/BUS",
                    "BUS",
                    "/BUS",
                    "",
                    vec![test_bus_member("BUS0", "BUS0", "/BUS0")],
                ),
                identity: None,
            },
            test_power_driver(test_net_connection("PWR", "PWR", "PWR", "")),
        ],
        "",
    );
    subgraph.chosen_driver_index = Some(0);
    subgraph.wire_items.push(ReducedSubgraphWireItem {
        schematic_path: std::path::PathBuf::from("root.kicad_sch"),
        start: PointKey(20f64.to_bits(), 10f64.to_bits()),
        end: PointKey(5f64.to_bits(), 0f64.to_bits()),
        is_bus_entry: true,
        start_is_wire_side: true,
        connected_bus_subgraph_index: Some(0),
    });
    subgraph.base_pins.push(test_base_pin(
        "",
        "sym-net",
        PointKey(20f64.to_bits(), 10f64.to_bits()),
        "1",
        "input",
        test_net_connection("/ENTRY", "ENTRY", "/ENTRY", ""),
    ));

    let graph = ReducedProjectNetGraph {
        subgraphs: vec![bus_subgraph, subgraph],
        live_subgraphs: Vec::new(),
        dangling_directive_label_links: Vec::new(),
        four_way_junction_points: Vec::new(),
        junction_endpoints: BTreeMap::new(),
        nc_pin_connected_points: BTreeMap::new(),
        named_label_entries: Vec::new(),
        live_wire_items_by_path: BTreeMap::new(),
        live_bus_items_by_path: BTreeMap::new(),
        label_name_caches: ReducedProjectLabelNameCaches::default(),
        live_point_subgraph_identities: BTreeMap::new(),
        live_sheet_pin_subgraph_identities: BTreeMap::new(),
        live_item_subgraph_identities: BTreeMap::new(),
        live_handle_positions: BTreeMap::new(),
        live_label_subgraph_identities: BTreeMap::new(),
        live_no_connect_subgraph_identities: BTreeMap::new(),
        live_symbol_pin_identities: crate::connectivity::LiveSymbolPinIdentities::default(),
        live_bus_entry_identities: crate::connectivity::LiveBusEntryIdentities::default(),
        live_bus_connection_owners_by_ptr: BTreeMap::new(),
        live_base_pin_points: std::collections::BTreeMap::new(),
        live_hierarchy_parents: crate::connectivity::LiveHierarchyParentMap::default(),
        reduced_hier_child_index_map: std::collections::BTreeMap::new(),
        reduced_base_pin_points: std::collections::BTreeMap::new(),
        live_subgraphs_by_name: std::collections::BTreeMap::new(),
        live_subgraphs_by_sheet_and_name: std::collections::BTreeMap::new(),
        live_run_erc_handles: Vec::new(),
        live_creation_ranks: std::collections::BTreeMap::new(),
        live_handles_by_instance: std::collections::BTreeMap::new(),
        subgraphs_by_name: BTreeMap::new(),
        subgraphs_by_sheet_and_name: BTreeMap::new(),
        symbol_pins_by_symbol: BTreeMap::new(),
        projected_symbol_pin_inventories: Vec::new(),
        pin_subgraph_identities: BTreeMap::new(),
        pin_subgraph_identities_by_location: BTreeMap::new(),
        point_subgraph_identities: BTreeMap::new(),
        label_subgraph_identities: BTreeMap::new(),
        no_connect_subgraph_identities: BTreeMap::new(),
        sheet_pin_subgraph_identities: BTreeMap::new(),
        connected_items: ConnectedItemsCache::default(),
    };

    let candidate = crate::connectivity::reduced_project_subgraph_bus_entry_conflict_candidate(
        &graph,
        &graph.subgraphs[1],
    )
    .expect("bus-entry conflict candidate");

    assert!(!candidate.suppress_conflict);
}

#[test]
fn reduced_bus_entry_conflict_candidate_uses_ranked_primary_fallback_name_when_chosen_missing()
{
    let bus_connection = test_bus_connection(
        "/BUS",
        "BUS",
        "/BUS",
        "",
        vec![test_bus_member("BUS0", "BUS0", "/BUS0")],
    );
    let mut bus_subgraph = test_net_subgraph(1, bus_connection.clone(), Vec::new(), "");
    bus_subgraph.bus_items.push(ReducedSubgraphWireItem {
        schematic_path: std::path::PathBuf::from("root.kicad_sch"),
        start: PointKey(0f64.to_bits(), 0f64.to_bits()),
        end: PointKey(10f64.to_bits(), 0f64.to_bits()),
        is_bus_entry: false,
        start_is_wire_side: false,
        connected_bus_subgraph_index: None,
    });

    let mut subgraph = test_net_subgraph(
        2,
        test_net_connection("/OLD", "OLD", "/OLD", ""),
        vec![
            ReducedProjectStrongDriver {
                kind: ReducedProjectDriverKind::Label,
                priority: crate::connectivity::reduced_local_label_driver_priority(),
                connection: test_net_connection("/ALT", "ALT", "/ALT", ""),
                identity: None,
            },
            ReducedProjectStrongDriver {
                kind: ReducedProjectDriverKind::PowerPin,
                priority: crate::connectivity::reduced_global_power_pin_driver_priority(),
                connection: test_net_connection("LIVE", "LIVE", "LIVE", ""),
                identity: None,
            },
        ],
        "",
    );
    subgraph.chosen_driver_index = None;
    subgraph.wire_items.push(ReducedSubgraphWireItem {
        schematic_path: std::path::PathBuf::from("root.kicad_sch"),
        start: PointKey(20f64.to_bits(), 10f64.to_bits()),
        end: PointKey(5f64.to_bits(), 0f64.to_bits()),
        is_bus_entry: true,
        start_is_wire_side: true,
        connected_bus_subgraph_index: Some(0),
    });
    subgraph.base_pins.push(test_base_pin(
        "",
        "sym-net",
        PointKey(20f64.to_bits(), 10f64.to_bits()),
        "1",
        "input",
        test_net_connection("/OLD", "OLD", "/OLD", ""),
    ));

    let graph = ReducedProjectNetGraph {
        subgraphs: vec![bus_subgraph, subgraph],
        live_subgraphs: Vec::new(),
        dangling_directive_label_links: Vec::new(),
        four_way_junction_points: Vec::new(),
        junction_endpoints: BTreeMap::new(),
        nc_pin_connected_points: BTreeMap::new(),
        named_label_entries: Vec::new(),
        live_wire_items_by_path: BTreeMap::new(),
        live_bus_items_by_path: BTreeMap::new(),
        label_name_caches: ReducedProjectLabelNameCaches::default(),
        live_point_subgraph_identities: BTreeMap::new(),
        live_sheet_pin_subgraph_identities: BTreeMap::new(),
        live_item_subgraph_identities: BTreeMap::new(),
        live_handle_positions: BTreeMap::new(),
        live_label_subgraph_identities: BTreeMap::new(),
        live_no_connect_subgraph_identities: BTreeMap::new(),
        live_symbol_pin_identities: crate::connectivity::LiveSymbolPinIdentities::default(),
        live_bus_entry_identities: crate::connectivity::LiveBusEntryIdentities::default(),
        live_bus_connection_owners_by_ptr: BTreeMap::new(),
        live_base_pin_points: std::collections::BTreeMap::new(),
        live_hierarchy_parents: crate::connectivity::LiveHierarchyParentMap::default(),
        reduced_hier_child_index_map: std::collections::BTreeMap::new(),
        reduced_base_pin_points: std::collections::BTreeMap::new(),
        live_subgraphs_by_name: std::collections::BTreeMap::new(),
        live_subgraphs_by_sheet_and_name: std::collections::BTreeMap::new(),
        live_run_erc_handles: Vec::new(),
        live_creation_ranks: std::collections::BTreeMap::new(),
        live_handles_by_instance: std::collections::BTreeMap::new(),
        subgraphs_by_name: BTreeMap::new(),
        subgraphs_by_sheet_and_name: BTreeMap::new(),
        symbol_pins_by_symbol: BTreeMap::new(),
        projected_symbol_pin_inventories: Vec::new(),
        pin_subgraph_identities: BTreeMap::new(),
        pin_subgraph_identities_by_location: BTreeMap::new(),
        point_subgraph_identities: BTreeMap::new(),
        label_subgraph_identities: BTreeMap::new(),
        no_connect_subgraph_identities: BTreeMap::new(),
        sheet_pin_subgraph_identities: BTreeMap::new(),
        connected_items: ConnectedItemsCache::default(),
    };

    let candidate = crate::connectivity::reduced_project_subgraph_bus_entry_conflict_candidate(
        &graph,
        &graph.subgraphs[1],
    )
    .expect("bus-entry conflict candidate");

    assert_eq!(candidate.fallback_net_name, "LIVE");
}

#[test]
fn live_bus_entry_conflict_suppression_uses_chosen_driver_priority() {
    let bus_connection = test_bus_connection(
        "/BUS",
        "BUS",
        "/BUS",
        "",
        vec![test_bus_member("BUS0", "BUS0", "/BUS0")],
    );
    let net_connection = test_net_connection("/NET", "NET", "/NET", "");
    let mut bus_subgraph = test_net_subgraph(1, bus_connection.clone(), Vec::new(), "");
    bus_subgraph.bus_items.push(ReducedSubgraphWireItem {
        schematic_path: std::path::PathBuf::from("root.kicad_sch"),
        start: PointKey(0f64.to_bits(), 0f64.to_bits()),
        end: PointKey(10f64.to_bits(), 0f64.to_bits()),
        is_bus_entry: false,
        start_is_wire_side: false,
        connected_bus_subgraph_index: None,
    });

    let mut subgraph = test_net_subgraph(
        2,
        net_connection.clone(),
        vec![
            ReducedProjectStrongDriver {
                kind: ReducedProjectDriverKind::Label,
                priority: crate::connectivity::reduced_local_label_driver_priority(),
                connection: net_connection.clone(),
                identity: None,
            },
            test_power_driver(test_net_connection("PWR", "PWR", "PWR", "")),
        ],
        "",
    );
    subgraph.chosen_driver_index = Some(1);
    subgraph.wire_items.push(ReducedSubgraphWireItem {
        schematic_path: std::path::PathBuf::from("root.kicad_sch"),
        start: PointKey(20f64.to_bits(), 10f64.to_bits()),
        end: PointKey(5f64.to_bits(), 0f64.to_bits()),
        is_bus_entry: true,
        start_is_wire_side: true,
        connected_bus_subgraph_index: Some(0),
    });
    subgraph.base_pins.push(test_base_pin(
        "",
        "sym-net",
        PointKey(20f64.to_bits(), 10f64.to_bits()),
        "1",
        "input",
        net_connection,
    ));

    let graph = test_graph_with_live_subgraphs(vec![bus_subgraph, subgraph]);
    let candidate =
        crate::connectivity::live_reduced_subgraph_bus_entry_conflict_candidate(&graph.live_subgraphs[1])
            .expect("bus-entry conflict candidate");

    assert!(candidate.suppress_conflict);
}

#[test]
fn live_bus_entry_conflict_suppression_uses_ranked_driver_when_chosen_missing() {
    let bus_connection = test_bus_connection(
        "/BUS",
        "BUS",
        "/BUS",
        "",
        vec![test_bus_member("BUS0", "BUS0", "/BUS0")],
    );
    let net_connection = test_net_connection("/NET", "NET", "/NET", "");
    let mut bus_subgraph = test_net_subgraph(1, bus_connection.clone(), Vec::new(), "");
    bus_subgraph.bus_items.push(ReducedSubgraphWireItem {
        schematic_path: std::path::PathBuf::from("root.kicad_sch"),
        start: PointKey(0f64.to_bits(), 0f64.to_bits()),
        end: PointKey(10f64.to_bits(), 0f64.to_bits()),
        is_bus_entry: false,
        start_is_wire_side: false,
        connected_bus_subgraph_index: None,
    });

    let mut subgraph = test_net_subgraph(
        2,
        net_connection.clone(),
        vec![
            ReducedProjectStrongDriver {
                kind: ReducedProjectDriverKind::Label,
                priority: crate::connectivity::reduced_local_label_driver_priority(),
                connection: net_connection.clone(),
                identity: None,
            },
            test_power_driver(test_net_connection("PWR", "PWR", "PWR", "")),
        ],
        "",
    );
    subgraph.chosen_driver_index = Some(1);
    subgraph.wire_items.push(ReducedSubgraphWireItem {
        schematic_path: std::path::PathBuf::from("root.kicad_sch"),
        start: PointKey(20f64.to_bits(), 10f64.to_bits()),
        end: PointKey(5f64.to_bits(), 0f64.to_bits()),
        is_bus_entry: true,
        start_is_wire_side: true,
        connected_bus_subgraph_index: Some(0),
    });
    subgraph.base_pins.push(test_base_pin(
        "",
        "sym-net",
        PointKey(20f64.to_bits(), 10f64.to_bits()),
        "1",
        "input",
        net_connection,
    ));

    let graph = test_graph_with_live_subgraphs(vec![bus_subgraph, subgraph]);
    graph.live_subgraphs[1].borrow_mut().chosen_driver = None;
    let candidate =
        crate::connectivity::live_reduced_subgraph_bus_entry_conflict_candidate(&graph.live_subgraphs[1])
            .expect("bus-entry conflict candidate");

    assert!(candidate.suppress_conflict);
}

#[test]
fn live_bus_entry_conflict_candidate_uses_item_connection_when_driver_promotes_to_bus() {
    let bus_connection = test_bus_connection(
        "/BUS",
        "BUS",
        "/BUS",
        "",
        vec![test_bus_member("BUS0", "BUS0", "/BUS0")],
    );
    let net_connection = test_net_connection("/NET", "NET", "/NET", "");

    let mut bus_subgraph = test_net_subgraph(1, bus_connection.clone(), Vec::new(), "");
    bus_subgraph.bus_items.push(ReducedSubgraphWireItem {
        schematic_path: std::path::PathBuf::from("root.kicad_sch"),
        start: PointKey(0f64.to_bits(), 0f64.to_bits()),
        end: PointKey(10f64.to_bits(), 0f64.to_bits()),
        is_bus_entry: false,
        start_is_wire_side: false,
        connected_bus_subgraph_index: None,
    });

    let mut entry_subgraph = test_net_subgraph(2, net_connection.clone(), Vec::new(), "");
    entry_subgraph.wire_items.push(ReducedSubgraphWireItem {
        schematic_path: std::path::PathBuf::from("root.kicad_sch"),
        start: PointKey(20f64.to_bits(), 10f64.to_bits()),
        end: PointKey(5f64.to_bits(), 0f64.to_bits()),
        is_bus_entry: true,
        start_is_wire_side: true,
        connected_bus_subgraph_index: Some(0),
    });
    entry_subgraph.base_pins.push(test_base_pin(
        "",
        "sym-net",
        PointKey(20f64.to_bits(), 10f64.to_bits()),
        "1",
        "input",
        net_connection,
    ));

    let graph = test_graph_with_live_subgraphs(vec![bus_subgraph, entry_subgraph]);
    {
        let entry_handle = &graph.live_subgraphs[1];
        let subgraph = entry_handle.borrow_mut();
        clone_reduced_connection_into_live_connection_owner(
            &mut subgraph.driver_connection.borrow_mut(),
            &bus_connection,
        );
        let bus_entry_connection = subgraph.wire_items[0].borrow().connection.clone();
        assert_eq!(bus_entry_connection.borrow().full_local_name, "/NET");
        assert_eq!(
            subgraph.driver_connection.borrow().connection_type,
            ReducedProjectConnectionType::Bus
        );
        subgraph.wire_items[0]
            .borrow_mut()
            .connected_bus_connection_handle =
            Some(graph.live_subgraphs[0].borrow().driver_connection.clone());
    }

    let candidate =
        crate::connectivity::live_reduced_subgraph_bus_entry_conflict_candidate(&graph.live_subgraphs[1])
            .expect("bus-entry conflict candidate");

    assert_eq!(candidate.test_names, vec!["/NET".to_string()]);
    assert_eq!(candidate.fallback_net_name, "/NET");
}

#[test]
fn live_bus_entry_conflict_candidate_uses_ranked_primary_fallback_name_when_chosen_missing() {
    let bus_connection = test_bus_connection(
        "/BUS",
        "BUS",
        "/BUS",
        "",
        vec![test_bus_member("BUS0", "BUS0", "/BUS0")],
    );

    let mut bus_subgraph = test_net_subgraph(1, bus_connection.clone(), Vec::new(), "");
    bus_subgraph.bus_items.push(ReducedSubgraphWireItem {
        schematic_path: std::path::PathBuf::from("root.kicad_sch"),
        start: PointKey(0f64.to_bits(), 0f64.to_bits()),
        end: PointKey(10f64.to_bits(), 0f64.to_bits()),
        is_bus_entry: false,
        start_is_wire_side: false,
        connected_bus_subgraph_index: None,
    });

    let mut entry_subgraph = test_net_subgraph(
        2,
        test_net_connection("/OLD", "OLD", "/OLD", ""),
        vec![
            ReducedProjectStrongDriver {
                kind: ReducedProjectDriverKind::Label,
                priority: crate::connectivity::reduced_local_label_driver_priority(),
                connection: test_net_connection("/ALT", "ALT", "/ALT", ""),
                identity: None,
            },
            ReducedProjectStrongDriver {
                kind: ReducedProjectDriverKind::PowerPin,
                priority: crate::connectivity::reduced_global_power_pin_driver_priority(),
                connection: test_net_connection("LIVE", "LIVE", "LIVE", ""),
                identity: None,
            },
        ],
        "",
    );
    entry_subgraph.chosen_driver_index = Some(1);
    entry_subgraph.wire_items.push(ReducedSubgraphWireItem {
        schematic_path: std::path::PathBuf::from("root.kicad_sch"),
        start: PointKey(20f64.to_bits(), 10f64.to_bits()),
        end: PointKey(5f64.to_bits(), 0f64.to_bits()),
        is_bus_entry: true,
        start_is_wire_side: true,
        connected_bus_subgraph_index: Some(0),
    });
    entry_subgraph.base_pins.push(test_base_pin(
        "",
        "sym-net",
        PointKey(20f64.to_bits(), 10f64.to_bits()),
        "1",
        "input",
        test_net_connection("/OLD", "OLD", "/OLD", ""),
    ));

    let graph = test_graph_with_live_subgraphs(vec![bus_subgraph, entry_subgraph]);
    {
        let entry_handle = &graph.live_subgraphs[1];
        let mut subgraph = entry_handle.borrow_mut();
        subgraph.chosen_driver = None;
        let bus_entry = subgraph.wire_items[0].borrow().connection.clone();
        let mut bus_entry_connection = bus_entry.borrow_mut();
        bus_entry_connection.connection_type = ReducedProjectConnectionType::None;
        bus_entry_connection.name.clear();
        bus_entry_connection.local_name.clear();
        bus_entry_connection.full_local_name.clear();
    }

    let candidate =
        crate::connectivity::live_reduced_subgraph_bus_entry_conflict_candidate(&graph.live_subgraphs[1])
            .expect("bus-entry conflict candidate");

    assert_eq!(candidate.fallback_net_name, "LIVE");
}

#[test]
fn live_bus_entry_conflict_candidate_uses_ranked_primary_bus_when_chosen_missing() {
    let mut entry_subgraph = test_net_subgraph(
        1,
        test_net_connection("/OLD", "OLD", "/OLD", ""),
        vec![ReducedProjectStrongDriver {
            kind: ReducedProjectDriverKind::Label,
            priority: crate::connectivity::reduced_local_label_driver_priority(),
            connection: test_bus_connection(
                "/BUS",
                "BUS",
                "/BUS",
                "",
                vec![test_bus_member("BUS0", "BUS0", "/BUS0")],
            ),
            identity: None,
        }],
        "",
    );
    entry_subgraph.chosen_driver_index = Some(0);
    entry_subgraph.wire_items.push(ReducedSubgraphWireItem {
        schematic_path: std::path::PathBuf::from("root.kicad_sch"),
        start: PointKey(20f64.to_bits(), 10f64.to_bits()),
        end: PointKey(5f64.to_bits(), 0f64.to_bits()),
        is_bus_entry: true,
        start_is_wire_side: true,
        connected_bus_subgraph_index: None,
    });
    entry_subgraph.base_pins.push(test_base_pin(
        "",
        "sym-net",
        PointKey(20f64.to_bits(), 10f64.to_bits()),
        "1",
        "input",
        test_net_connection("/NET", "NET", "/NET", ""),
    ));

    let graph = test_graph_with_live_subgraphs(vec![entry_subgraph]);
    {
        let subgraph = graph.live_subgraphs[0].borrow_mut();
        let bus_entry = subgraph.wire_items[0].borrow().connection.clone();
        let mut bus_entry_connection = bus_entry.borrow_mut();
        bus_entry_connection.connection_type = ReducedProjectConnectionType::None;
        bus_entry_connection.name.clear();
        bus_entry_connection.local_name.clear();
        bus_entry_connection.full_local_name.clear();
    }

    let candidate =
        crate::connectivity::live_reduced_subgraph_bus_entry_conflict_candidate(&graph.live_subgraphs[0])
            .expect("bus-entry conflict candidate");

    assert_eq!(candidate.bus_name, "BUS");
    assert_eq!(candidate.bus_members, vec!["/BUS0".to_string()]);
    assert_eq!(candidate.fallback_net_name, "/BUS");
}

#[test]
fn live_bus_entry_conflict_candidate_uses_effective_bus_when_raw_subgraph_connection_is_stale()
{
    let mut entry_subgraph = test_net_subgraph(
        1,
        test_net_connection("/OLD", "OLD", "/OLD", ""),
        vec![ReducedProjectStrongDriver {
            kind: ReducedProjectDriverKind::Label,
            priority: crate::connectivity::reduced_local_label_driver_priority(),
            connection: test_bus_connection(
                "/BUS",
                "BUS",
                "/BUS",
                "",
                vec![test_bus_member("BUS0", "BUS0", "/BUS0")],
            ),
            identity: None,
        }],
        "",
    );
    entry_subgraph.chosen_driver_index = Some(0);
    entry_subgraph.wire_items.push(ReducedSubgraphWireItem {
        schematic_path: std::path::PathBuf::from("root.kicad_sch"),
        start: PointKey(20f64.to_bits(), 10f64.to_bits()),
        end: PointKey(5f64.to_bits(), 0f64.to_bits()),
        is_bus_entry: true,
        start_is_wire_side: true,
        connected_bus_subgraph_index: None,
    });
    entry_subgraph.base_pins.push(test_base_pin(
        "",
        "sym-net",
        PointKey(20f64.to_bits(), 10f64.to_bits()),
        "1",
        "input",
        test_net_connection("/NET", "NET", "/NET", ""),
    ));

    let graph = test_graph_with_live_subgraphs(vec![entry_subgraph]);
    {
        let mut subgraph = graph.live_subgraphs[0].borrow_mut();
        subgraph.chosen_driver = None;
        subgraph.driver_connection = Rc::new(RefCell::new(
            test_net_connection("/OLD", "OLD", "/OLD", "").into(),
        ));
        let bus_entry = subgraph.wire_items[0].borrow().connection.clone();
        let mut bus_entry_connection = bus_entry.borrow_mut();
        bus_entry_connection.connection_type = ReducedProjectConnectionType::None;
        bus_entry_connection.name.clear();
        bus_entry_connection.local_name.clear();
        bus_entry_connection.full_local_name.clear();
    }

    let candidate =
        crate::connectivity::live_reduced_subgraph_bus_entry_conflict_candidate(&graph.live_subgraphs[0])
            .expect("bus-entry conflict candidate");

    assert_eq!(candidate.bus_name, "BUS");
    assert_eq!(candidate.bus_members, vec!["/BUS0".to_string()]);
    assert_eq!(candidate.fallback_net_name, "/BUS");
}

#[test]
fn live_bus_entry_conflict_candidate_prefers_full_local_driver_names() {
    let bus_connection = test_bus_connection(
        "/BUS",
        "BUS",
        "/BUS",
        "",
        vec![test_bus_member("BUS0", "BUS0", "/BUS0")],
    );
    let net_connection = test_net_connection("/NET", "NET", "/NET", "");
    let alt_driver = test_net_connection("/child/ALT", "ALT", "/child/ALT", "/child");

    let mut bus_subgraph = test_net_subgraph(1, bus_connection.clone(), Vec::new(), "/child");
    bus_subgraph.bus_items.push(ReducedSubgraphWireItem {
        schematic_path: std::path::PathBuf::from("child.kicad_sch"),
        start: PointKey(0f64.to_bits(), 0f64.to_bits()),
        end: PointKey(10f64.to_bits(), 0f64.to_bits()),
        is_bus_entry: false,
        start_is_wire_side: false,
        connected_bus_subgraph_index: None,
    });

    let mut entry_subgraph = test_net_subgraph(
        2,
        net_connection.clone(),
        vec![ReducedProjectStrongDriver {
            kind: ReducedProjectDriverKind::Label,
            priority: crate::connectivity::reduced_local_label_driver_priority(),
            connection: alt_driver.clone(),
            identity: None,
        }],
        "/child",
    );
    entry_subgraph.wire_items.push(ReducedSubgraphWireItem {
        schematic_path: std::path::PathBuf::from("child.kicad_sch"),
        start: PointKey(20f64.to_bits(), 10f64.to_bits()),
        end: PointKey(5f64.to_bits(), 0f64.to_bits()),
        is_bus_entry: true,
        start_is_wire_side: true,
        connected_bus_subgraph_index: Some(0),
    });
    entry_subgraph.base_pins.push(test_base_pin(
        "/child",
        "sym-net",
        PointKey(20f64.to_bits(), 10f64.to_bits()),
        "1",
        "input",
        net_connection,
    ));

    let graph = test_graph_with_live_subgraphs(vec![bus_subgraph, entry_subgraph]);
    let candidate =
        crate::connectivity::live_reduced_subgraph_bus_entry_conflict_candidate(&graph.live_subgraphs[1])
            .expect("bus-entry conflict candidate");

    assert!(
        candidate.test_names.iter().any(|name| name == "/child/ALT"),
        "full local driver name should be preserved: {:?}",
        candidate.test_names
    );
    assert!(
        !candidate.test_names.iter().any(|name| name == "ALT"),
        "live candidate should not collapse to bare local driver name: {:?}",
        candidate.test_names
    );
}

#[test]
fn live_bus_entry_conflict_candidate_uses_base_pin_default_name_when_pin_is_not_a_driver() {
    let bus_connection = test_bus_connection(
        "/BUS",
        "BUS",
        "/BUS",
        "",
        vec![test_bus_member("BUS0", "BUS0", "/BUS0")],
    );
    let net_connection = test_net_connection("/ENTRY", "ENTRY", "/ENTRY", "");

    let mut bus_subgraph = test_net_subgraph(1, bus_connection.clone(), Vec::new(), "");
    bus_subgraph.bus_items.push(ReducedSubgraphWireItem {
        schematic_path: std::path::PathBuf::from("root.kicad_sch"),
        start: PointKey(0f64.to_bits(), 0f64.to_bits()),
        end: PointKey(10f64.to_bits(), 0f64.to_bits()),
        is_bus_entry: false,
        start_is_wire_side: false,
        connected_bus_subgraph_index: None,
    });

    let mut subgraph = test_net_subgraph(
        2,
        net_connection.clone(),
        vec![ReducedProjectStrongDriver {
            kind: ReducedProjectDriverKind::Label,
            priority: crate::connectivity::reduced_local_label_driver_priority(),
            connection: net_connection.clone(),
            identity: None,
        }],
        "",
    );
    subgraph.chosen_driver_index = Some(0);
    subgraph.wire_items.push(ReducedSubgraphWireItem {
        schematic_path: std::path::PathBuf::from("root.kicad_sch"),
        start: PointKey(20f64.to_bits(), 10f64.to_bits()),
        end: PointKey(5f64.to_bits(), 0f64.to_bits()),
        is_bus_entry: true,
        start_is_wire_side: true,
        connected_bus_subgraph_index: Some(0),
    });
    let mut base_pin = test_base_pin(
        "",
        "sym-net",
        PointKey(20f64.to_bits(), 10f64.to_bits()),
        "1",
        "input",
        net_connection,
    );
    base_pin.driver_connection = test_net_connection("/PINNET", "PINNET", "/PINNET", "");
    subgraph.base_pins.push(base_pin);

    let graph = test_graph_with_live_subgraphs(vec![bus_subgraph, subgraph]);
    let candidate =
        crate::connectivity::live_reduced_subgraph_bus_entry_conflict_candidate(&graph.live_subgraphs[1])
            .expect("bus-entry conflict candidate");

    assert!(candidate.test_names.iter().any(|name| name == "/PINNET"));
    assert_eq!(candidate.fallback_net_name, "/ENTRY");
}

#[test]
fn live_bus_entry_conflict_candidate_includes_all_driver_names() {
    let bus_connection = test_bus_connection(
        "/BUS",
        "BUS",
        "/BUS",
        "",
        vec![test_bus_member("BUS0", "BUS0", "/BUS0")],
    );
    let mut bus_subgraph = test_net_subgraph(1, bus_connection.clone(), Vec::new(), "");
    bus_subgraph.bus_items.push(ReducedSubgraphWireItem {
        schematic_path: std::path::PathBuf::from("root.kicad_sch"),
        start: PointKey(0f64.to_bits(), 0f64.to_bits()),
        end: PointKey(10f64.to_bits(), 0f64.to_bits()),
        is_bus_entry: false,
        start_is_wire_side: false,
        connected_bus_subgraph_index: None,
    });

    let entry_connection = test_net_connection("/ENTRY", "ENTRY", "/ENTRY", "");
    let mut subgraph = test_net_subgraph(
        2,
        entry_connection.clone(),
        vec![
            ReducedProjectStrongDriver {
                kind: ReducedProjectDriverKind::Label,
                priority: crate::connectivity::reduced_local_label_driver_priority(),
                connection: entry_connection.clone(),
                identity: None,
            },
            ReducedProjectStrongDriver {
                kind: ReducedProjectDriverKind::Label,
                priority: crate::connectivity::reduced_local_label_driver_priority(),
                connection: test_net_connection("/ALT_A", "ALT_A", "/ALT_A", ""),
                identity: None,
            },
            ReducedProjectStrongDriver {
                kind: ReducedProjectDriverKind::PowerPin,
                priority: crate::connectivity::reduced_global_power_pin_driver_priority(),
                connection: test_net_connection("PWR", "PWR", "PWR", ""),
                identity: None,
            },
        ],
        "",
    );
    subgraph.chosen_driver_index = Some(0);
    subgraph.wire_items.push(ReducedSubgraphWireItem {
        schematic_path: std::path::PathBuf::from("root.kicad_sch"),
        start: PointKey(20f64.to_bits(), 10f64.to_bits()),
        end: PointKey(5f64.to_bits(), 0f64.to_bits()),
        is_bus_entry: true,
        start_is_wire_side: true,
        connected_bus_subgraph_index: Some(0),
    });
    subgraph.base_pins.push(test_base_pin(
        "",
        "sym-net",
        PointKey(20f64.to_bits(), 10f64.to_bits()),
        "1",
        "input",
        entry_connection,
    ));

    let graph = test_graph_with_live_subgraphs(vec![bus_subgraph, subgraph]);
    let candidate =
        crate::connectivity::live_reduced_subgraph_bus_entry_conflict_candidate(&graph.live_subgraphs[1])
            .expect("bus-entry conflict candidate");

    assert!(candidate.test_names.iter().any(|name| name == "/ENTRY"));
    assert!(candidate.test_names.iter().any(|name| name == "/ALT_A"));
    assert!(candidate.test_names.iter().any(|name| name == "PWR"));
}

#[test]
fn live_bus_entry_conflict_suppression_ignores_non_chosen_power_driver() {
    let bus_connection = test_bus_connection(
        "/BUS",
        "BUS",
        "/BUS",
        "",
        vec![test_bus_member("BUS0", "BUS0", "/BUS0")],
    );
    let mut bus_subgraph = test_net_subgraph(1, bus_connection.clone(), Vec::new(), "");
    bus_subgraph.bus_items.push(ReducedSubgraphWireItem {
        schematic_path: std::path::PathBuf::from("root.kicad_sch"),
        start: PointKey(0f64.to_bits(), 0f64.to_bits()),
        end: PointKey(10f64.to_bits(), 0f64.to_bits()),
        is_bus_entry: false,
        start_is_wire_side: false,
        connected_bus_subgraph_index: None,
    });

    let mut subgraph = test_net_subgraph(
        2,
        test_net_connection("/BUS", "BUS", "/BUS", ""),
        vec![
            ReducedProjectStrongDriver {
                kind: ReducedProjectDriverKind::Label,
                priority: crate::connectivity::reduced_local_label_driver_priority(),
                connection: test_bus_connection(
                    "/BUS",
                    "BUS",
                    "/BUS",
                    "",
                    vec![test_bus_member("BUS0", "BUS0", "/BUS0")],
                ),
                identity: None,
            },
            test_power_driver(test_net_connection("PWR", "PWR", "PWR", "")),
        ],
        "",
    );
    subgraph.chosen_driver_index = Some(0);
    subgraph.wire_items.push(ReducedSubgraphWireItem {
        schematic_path: std::path::PathBuf::from("root.kicad_sch"),
        start: PointKey(20f64.to_bits(), 10f64.to_bits()),
        end: PointKey(5f64.to_bits(), 0f64.to_bits()),
        is_bus_entry: true,
        start_is_wire_side: true,
        connected_bus_subgraph_index: Some(0),
    });
    subgraph.base_pins.push(test_base_pin(
        "",
        "sym-net",
        PointKey(20f64.to_bits(), 10f64.to_bits()),
        "1",
        "input",
        test_net_connection("/ENTRY", "ENTRY", "/ENTRY", ""),
    ));

    let graph = test_graph_with_live_subgraphs(vec![bus_subgraph, subgraph]);
    let candidate =
        crate::connectivity::live_reduced_subgraph_bus_entry_conflict_candidate(&graph.live_subgraphs[1])
            .expect("bus-entry conflict candidate");

    assert!(!candidate.suppress_conflict);
}

#[test]
fn reduced_bus_to_bus_conflict_ignores_hierarchical_label_as_label_side() {
    let bus_connection = test_bus_connection(
        "/BUS",
        "BUS",
        "/BUS",
        "",
        vec![test_bus_member("BUS0", "BUS0", "/BUS0")],
    );
    let subgraph = crate::connectivity::ReducedProjectSubgraphEntry {
        subgraph_code: 1,
        code: 1,
        name: "/BUS".to_string(),
        resolved_connection: bus_connection.clone(),
        driver_connection: bus_connection.clone(),
        chosen_driver_index: None,
        drivers: Vec::new(),
        class: String::new(),
        netclasses: Default::default(),
        source_items: BTreeMap::new(),
        has_no_connect: false,
        sheet_instance_path: String::new(),
        anchor: PointKey(0, 0),
        points: Vec::new(),
        nodes: Vec::new(),
        base_pins: Vec::new(),
        label_links: vec![ReducedLabelLink {
            schematic_path: std::path::PathBuf::from("child.kicad_sch"),
            source_item_index: 0,
            label_uuid: None,
            at: PointKey(10, 20),
            kind: LabelKind::Hierarchical,
            dangling: false,
            non_endpoint_wire_segment_count: 0,
            connection: bus_connection.clone(),
        }],
        no_connect_points: Vec::new(),
        hier_sheet_pins: vec![ReducedHierSheetPinLink {
            schematic_path: std::path::PathBuf::from("root.kicad_sch"),
            at: PointKey(10, 20),
            child_sheet_uuid: Some("child".to_string()),
            connection: bus_connection.clone(),
        }],
        hier_ports: Vec::new(),
        bus_members: Vec::new(),
        bus_items: Vec::new(),
        wire_items: Vec::new(),
        bus_neighbor_links: Vec::new(),
        bus_parent_links: Vec::new(),
        bus_parent_indexes: Vec::new(),
        hier_parent_index: None,
        hier_child_indexes: Vec::new(),
    };

    assert!(crate::connectivity::reduced_project_subgraph_bus_to_bus_conflict(&subgraph).is_none());
}

#[test]
fn live_bus_to_bus_conflict_ignores_hierarchical_label_as_label_side() {
    let bus_connection = test_bus_connection(
        "/BUS",
        "BUS",
        "/BUS",
        "",
        vec![test_bus_member("BUS0", "BUS0", "/BUS0")],
    );
    let mut subgraph = test_net_subgraph(1, bus_connection.clone(), Vec::new(), "");
    subgraph.label_links.push(ReducedLabelLink {
        schematic_path: std::path::PathBuf::from("child.kicad_sch"),
        source_item_index: 0,
        label_uuid: None,
        at: PointKey(10, 20),
        kind: LabelKind::Hierarchical,
        dangling: false,
        non_endpoint_wire_segment_count: 0,
        connection: bus_connection.clone(),
    });
    subgraph.hier_sheet_pins.push(ReducedHierSheetPinLink {
        schematic_path: std::path::PathBuf::from("root.kicad_sch"),
        at: PointKey(10, 20),
        child_sheet_uuid: Some("child".to_string()),
        connection: bus_connection,
    });

    let graph = test_graph_with_live_subgraphs(vec![subgraph]);

    assert!(
        crate::connectivity::live_reduced_subgraph_bus_to_bus_conflict(&graph.live_subgraphs[0]).is_none()
    );
}

#[test]
fn reduced_process_subgraphs_sheet_pin_promotion_blocks_same_sheet_global_name_conflict() {
    let sheet_pin_driver = ReducedProjectStrongDriver {
        kind: ReducedProjectDriverKind::SheetPin,
        priority: crate::connectivity::reduced_sheet_pin_driver_priority(),
        connection: test_net_connection("/child/SIG", "SIG", "/child/SIG", "/child"),
        identity: None,
    };
    let label_driver = ReducedProjectStrongDriver {
        kind: ReducedProjectDriverKind::Label,
        priority: crate::connectivity::reduced_global_label_driver_priority(),
        connection: test_net_connection("SIG", "SIG", "SIG", "/child"),
        identity: None,
    };
    let mut subgraphs = vec![
        test_net_subgraph(
            1,
            test_net_connection("/child/SIG", "SIG", "/child/SIG", "/child"),
            vec![sheet_pin_driver],
            "/child",
        ),
        test_net_subgraph(
            2,
            test_net_connection("SIG", "SIG", "SIG", "/child"),
            vec![label_driver],
            "/child",
        ),
    ];
    subgraphs[0].chosen_driver_index = Some(0);
    subgraphs[1].chosen_driver_index = Some(0);

    let by_sheet_and_name = BTreeMap::from([(
        "/child".to_string(),
        BTreeMap::from([
            ("/child/SIG".to_string(), vec![0]),
            ("SIG".to_string(), vec![1]),
        ]),
    )]);

    assert!(!crate::connectivity::reduced_project_subgraph_has_process_strong_driver(
        &subgraphs,
        &by_sheet_and_name,
        0
    ));
}

#[test]
fn reduced_project_netclass_assignments_union_driver_netclasses_per_net() {
    let mut subgraphs = vec![
        test_net_subgraph(
            1,
            test_net_connection("/SIG", "SIG", "/SIG", ""),
            vec![ReducedProjectStrongDriver {
                kind: ReducedProjectDriverKind::Label,
                priority: reduced_global_label_driver_priority(),
                connection: test_net_connection("/SIG", "SIG", "/SIG", ""),
                identity: Some(ReducedProjectDriverIdentity::Label {
                    schematic_path: std::path::PathBuf::from("root.kicad_sch"),
                    at: PointKey(0, 0),
                    kind: 2,
                }),
            }],
            "",
        ),
        test_net_subgraph(
            2,
            test_net_connection("/SIG", "SIG", "/SIG", ""),
            vec![ReducedProjectStrongDriver {
                kind: ReducedProjectDriverKind::SheetPin,
                priority: reduced_sheet_pin_driver_priority(),
                connection: test_net_connection("/SIG", "SIG", "/SIG", ""),
                identity: Some(ReducedProjectDriverIdentity::SheetPin {
                    schematic_path: std::path::PathBuf::from("child.kicad_sch"),
                    at: PointKey(1, 0),
                    child_sheet_uuid: Some("child".to_string()),
                    sheet_pin_rank: 0,
                }),
            }],
            "",
        ),
    ];
    let (subgraphs_by_name, subgraphs_by_sheet_and_name) =
        rebuild_reduced_project_graph_name_caches(&mut subgraphs);
    let graph = ReducedProjectNetGraph {
        subgraphs,
        live_subgraphs: Vec::new(),
        dangling_directive_label_links: Vec::new(),
        four_way_junction_points: Vec::new(),
        junction_endpoints: BTreeMap::new(),
        nc_pin_connected_points: BTreeMap::new(),
        named_label_entries: Vec::new(),
        live_wire_items_by_path: BTreeMap::new(),
        live_bus_items_by_path: BTreeMap::new(),
        label_name_caches: ReducedProjectLabelNameCaches::default(),
        live_point_subgraph_identities: BTreeMap::new(),
        live_sheet_pin_subgraph_identities: BTreeMap::new(),
        live_item_subgraph_identities: BTreeMap::new(),
        live_handle_positions: BTreeMap::new(),
        live_label_subgraph_identities: BTreeMap::new(),
        live_no_connect_subgraph_identities: BTreeMap::new(),
        live_symbol_pin_identities: crate::connectivity::LiveSymbolPinIdentities::default(),
        live_bus_entry_identities: crate::connectivity::LiveBusEntryIdentities::default(),
        live_bus_connection_owners_by_ptr: BTreeMap::new(),
        live_base_pin_points: std::collections::BTreeMap::new(),
        live_hierarchy_parents: crate::connectivity::LiveHierarchyParentMap::default(),
        reduced_hier_child_index_map: std::collections::BTreeMap::new(),
        reduced_base_pin_points: std::collections::BTreeMap::new(),
        live_subgraphs_by_name: std::collections::BTreeMap::new(),
        live_subgraphs_by_sheet_and_name: std::collections::BTreeMap::new(),
        live_run_erc_handles: Vec::new(),
        live_creation_ranks: std::collections::BTreeMap::new(),
        live_handles_by_instance: std::collections::BTreeMap::new(),
        subgraphs_by_name,
        subgraphs_by_sheet_and_name,
        symbol_pins_by_symbol: BTreeMap::new(),
        projected_symbol_pin_inventories: Vec::new(),
        pin_subgraph_identities: BTreeMap::new(),
        pin_subgraph_identities_by_location: BTreeMap::new(),
        point_subgraph_identities: BTreeMap::new(),
        label_subgraph_identities: BTreeMap::new(),
        no_connect_subgraph_identities: BTreeMap::new(),
        sheet_pin_subgraph_identities: BTreeMap::new(),
        connected_items: ConnectedItemsCache::default(),
    };

    let assignments =
        reduced_project_netclass_assignments(&graph, |driver| match driver.identity.as_ref() {
            Some(ReducedProjectDriverIdentity::Label { .. }) => {
                vec!["HighSpeed".to_string()]
            }
            Some(ReducedProjectDriverIdentity::SheetPin { .. }) => {
                vec!["Default".to_string(), "Power".to_string()]
            }
            _ => Vec::new(),
        });

    assert_eq!(
        assignments.get("/SIG"),
        Some(&BTreeSet::from([
            "Default".to_string(),
            "HighSpeed".to_string(),
            "Power".to_string(),
        ]))
    );
}

#[test]
fn reduced_project_netclass_assignments_propagate_to_bus_member_leaves() {
    let mut subgraphs = vec![test_net_subgraph(
        1,
        test_bus_connection(
            "/BUS",
            "BUS",
            "/BUS",
            "",
            vec![ReducedBusMember {
                net_code: 0,
                name: "PAIR".to_string(),
                local_name: "PAIR".to_string(),
                full_local_name: "/PAIR".to_string(),
                vector_index: None,
                kind: ReducedBusMemberKind::Bus,
                members: vec![
                    test_bus_member("DP", "DP", "/DP"),
                    test_bus_member("DM", "DM", "/DM"),
                ],
            }],
        ),
        vec![ReducedProjectStrongDriver {
            kind: ReducedProjectDriverKind::Label,
            priority: reduced_global_label_driver_priority(),
            connection: test_bus_connection(
                "/BUS",
                "BUS",
                "/BUS",
                "",
                vec![ReducedBusMember {
                    net_code: 0,
                    name: "PAIR".to_string(),
                    local_name: "PAIR".to_string(),
                    full_local_name: "/PAIR".to_string(),
                    vector_index: None,
                    kind: ReducedBusMemberKind::Bus,
                    members: vec![
                        test_bus_member("DP", "DP", "/DP"),
                        test_bus_member("DM", "DM", "/DM"),
                    ],
                }],
            ),
            identity: Some(ReducedProjectDriverIdentity::Label {
                schematic_path: std::path::PathBuf::from("root.kicad_sch"),
                at: PointKey(0, 0),
                kind: 2,
            }),
        }],
        "",
    )];
    let (subgraphs_by_name, subgraphs_by_sheet_and_name) =
        rebuild_reduced_project_graph_name_caches(&mut subgraphs);
    let graph = ReducedProjectNetGraph {
        subgraphs,
        live_subgraphs: Vec::new(),
        dangling_directive_label_links: Vec::new(),
        four_way_junction_points: Vec::new(),
        junction_endpoints: BTreeMap::new(),
        nc_pin_connected_points: BTreeMap::new(),
        named_label_entries: Vec::new(),
        live_wire_items_by_path: BTreeMap::new(),
        live_bus_items_by_path: BTreeMap::new(),
        label_name_caches: ReducedProjectLabelNameCaches::default(),
        live_point_subgraph_identities: BTreeMap::new(),
        live_sheet_pin_subgraph_identities: BTreeMap::new(),
        live_item_subgraph_identities: BTreeMap::new(),
        live_handle_positions: BTreeMap::new(),
        live_label_subgraph_identities: BTreeMap::new(),
        live_no_connect_subgraph_identities: BTreeMap::new(),
        live_symbol_pin_identities: crate::connectivity::LiveSymbolPinIdentities::default(),
        live_bus_entry_identities: crate::connectivity::LiveBusEntryIdentities::default(),
        live_bus_connection_owners_by_ptr: BTreeMap::new(),
        live_base_pin_points: std::collections::BTreeMap::new(),
        live_hierarchy_parents: crate::connectivity::LiveHierarchyParentMap::default(),
        reduced_hier_child_index_map: std::collections::BTreeMap::new(),
        reduced_base_pin_points: std::collections::BTreeMap::new(),
        live_subgraphs_by_name: std::collections::BTreeMap::new(),
        live_subgraphs_by_sheet_and_name: std::collections::BTreeMap::new(),
        live_run_erc_handles: Vec::new(),
        live_creation_ranks: std::collections::BTreeMap::new(),
        live_handles_by_instance: std::collections::BTreeMap::new(),
        subgraphs_by_name,
        subgraphs_by_sheet_and_name,
        symbol_pins_by_symbol: BTreeMap::new(),
        projected_symbol_pin_inventories: Vec::new(),
        pin_subgraph_identities: BTreeMap::new(),
        pin_subgraph_identities_by_location: BTreeMap::new(),
        point_subgraph_identities: BTreeMap::new(),
        label_subgraph_identities: BTreeMap::new(),
        no_connect_subgraph_identities: BTreeMap::new(),
        sheet_pin_subgraph_identities: BTreeMap::new(),
        connected_items: ConnectedItemsCache::default(),
    };

    let assignments =
        reduced_project_netclass_assignments(&graph, |_driver| vec!["USB".to_string()]);

    let expected = BTreeSet::from(["USB".to_string()]);
    assert_eq!(assignments.get("/BUS"), Some(&expected));
    assert_eq!(assignments.get("/DP"), Some(&expected));
    assert_eq!(assignments.get("/DM"), Some(&expected));
}

#[test]
fn reduced_project_netclass_assignments_use_ranked_primary_bus_members_when_chosen_missing() {
    let mut subgraphs = vec![test_net_subgraph(
        1,
        test_bus_connection(
            "/STALE",
            "STALE",
            "/STALE",
            "",
            vec![ReducedBusMember {
                net_code: 0,
                name: "OLD".to_string(),
                local_name: "OLD".to_string(),
                full_local_name: "/OLD".to_string(),
                vector_index: None,
                kind: ReducedBusMemberKind::Net,
                members: Vec::new(),
            }],
        ),
        vec![ReducedProjectStrongDriver {
            kind: ReducedProjectDriverKind::Label,
            priority: reduced_global_label_driver_priority(),
            connection: test_bus_connection(
                "/BUS",
                "BUS",
                "/BUS",
                "",
                vec![ReducedBusMember {
                    net_code: 0,
                    name: "PAIR".to_string(),
                    local_name: "PAIR".to_string(),
                    full_local_name: "/PAIR".to_string(),
                    vector_index: None,
                    kind: ReducedBusMemberKind::Bus,
                    members: vec![
                        test_bus_member("DP", "DP", "/DP"),
                        test_bus_member("DM", "DM", "/DM"),
                    ],
                }],
            ),
            identity: Some(ReducedProjectDriverIdentity::Label {
                schematic_path: std::path::PathBuf::from("root.kicad_sch"),
                at: PointKey(0, 0),
                kind: 2,
            }),
        }],
        "",
    )];
    subgraphs[0].chosen_driver_index = None;
    let (subgraphs_by_name, subgraphs_by_sheet_and_name) =
        rebuild_reduced_project_graph_name_caches(&mut subgraphs);
    let graph = ReducedProjectNetGraph {
        subgraphs,
        live_subgraphs: Vec::new(),
        dangling_directive_label_links: Vec::new(),
        four_way_junction_points: Vec::new(),
        junction_endpoints: BTreeMap::new(),
        nc_pin_connected_points: BTreeMap::new(),
        named_label_entries: Vec::new(),
        live_wire_items_by_path: BTreeMap::new(),
        live_bus_items_by_path: BTreeMap::new(),
        label_name_caches: ReducedProjectLabelNameCaches::default(),
        live_point_subgraph_identities: BTreeMap::new(),
        live_sheet_pin_subgraph_identities: BTreeMap::new(),
        live_item_subgraph_identities: BTreeMap::new(),
        live_handle_positions: BTreeMap::new(),
        live_label_subgraph_identities: BTreeMap::new(),
        live_no_connect_subgraph_identities: BTreeMap::new(),
        live_symbol_pin_identities: crate::connectivity::LiveSymbolPinIdentities::default(),
        live_bus_entry_identities: crate::connectivity::LiveBusEntryIdentities::default(),
        live_bus_connection_owners_by_ptr: BTreeMap::new(),
        live_base_pin_points: std::collections::BTreeMap::new(),
        live_hierarchy_parents: crate::connectivity::LiveHierarchyParentMap::default(),
        reduced_hier_child_index_map: std::collections::BTreeMap::new(),
        reduced_base_pin_points: std::collections::BTreeMap::new(),
        live_subgraphs_by_name: std::collections::BTreeMap::new(),
        live_subgraphs_by_sheet_and_name: std::collections::BTreeMap::new(),
        live_run_erc_handles: Vec::new(),
        live_creation_ranks: std::collections::BTreeMap::new(),
        live_handles_by_instance: std::collections::BTreeMap::new(),
        subgraphs_by_name,
        subgraphs_by_sheet_and_name,
        symbol_pins_by_symbol: BTreeMap::new(),
        projected_symbol_pin_inventories: Vec::new(),
        pin_subgraph_identities: BTreeMap::new(),
        pin_subgraph_identities_by_location: BTreeMap::new(),
        point_subgraph_identities: BTreeMap::new(),
        label_subgraph_identities: BTreeMap::new(),
        no_connect_subgraph_identities: BTreeMap::new(),
        sheet_pin_subgraph_identities: BTreeMap::new(),
        connected_items: ConnectedItemsCache::default(),
    };

    let assignments =
        reduced_project_netclass_assignments(&graph, |_driver| vec!["USB".to_string()]);

    let expected = BTreeSet::from(["USB".to_string()]);
    assert_eq!(assignments.get("/BUS"), Some(&expected));
    assert_eq!(assignments.get("/DP"), Some(&expected));
    assert_eq!(assignments.get("/DM"), Some(&expected));
    assert!(!assignments.contains_key("/OLD"));
}

#[test]
fn live_reduced_project_netclass_assignments_union_driver_netclasses_per_net() {
    let mut subgraphs = vec![
        test_net_subgraph(
            1,
            test_net_connection("/SIG", "SIG", "/SIG", ""),
            vec![ReducedProjectStrongDriver {
                kind: ReducedProjectDriverKind::Label,
                priority: reduced_global_label_driver_priority(),
                connection: test_net_connection("/SIG", "SIG", "/SIG", ""),
                identity: Some(ReducedProjectDriverIdentity::Label {
                    schematic_path: std::path::PathBuf::from("root.kicad_sch"),
                    at: PointKey(0, 0),
                    kind: 2,
                }),
            }],
            "",
        ),
        test_net_subgraph(
            2,
            test_net_connection("/SIG", "SIG", "/SIG", ""),
            vec![ReducedProjectStrongDriver {
                kind: ReducedProjectDriverKind::SheetPin,
                priority: reduced_sheet_pin_driver_priority(),
                connection: test_net_connection("/SIG", "SIG", "/SIG", ""),
                identity: Some(ReducedProjectDriverIdentity::SheetPin {
                    schematic_path: std::path::PathBuf::from("child.kicad_sch"),
                    at: PointKey(1, 0),
                    child_sheet_uuid: Some("child".to_string()),
                    sheet_pin_rank: 0,
                }),
            }],
            "",
        ),
    ];
    let (subgraphs_by_name, subgraphs_by_sheet_and_name) =
        rebuild_reduced_project_graph_name_caches(&mut subgraphs);
    let live_subgraphs = build_live_reduced_subgraph_handles(&subgraphs);
    let graph = ReducedProjectNetGraph {
        subgraphs,
        live_subgraphs,
        dangling_directive_label_links: Vec::new(),
        four_way_junction_points: Vec::new(),
        junction_endpoints: BTreeMap::new(),
        nc_pin_connected_points: BTreeMap::new(),
        named_label_entries: Vec::new(),
        live_wire_items_by_path: BTreeMap::new(),
        live_bus_items_by_path: BTreeMap::new(),
        label_name_caches: ReducedProjectLabelNameCaches::default(),
        live_point_subgraph_identities: BTreeMap::new(),
        live_sheet_pin_subgraph_identities: BTreeMap::new(),
        live_item_subgraph_identities: BTreeMap::new(),
        live_handle_positions: BTreeMap::new(),
        live_label_subgraph_identities: BTreeMap::new(),
        live_no_connect_subgraph_identities: BTreeMap::new(),
        live_symbol_pin_identities: crate::connectivity::LiveSymbolPinIdentities::default(),
        live_bus_entry_identities: crate::connectivity::LiveBusEntryIdentities::default(),
        live_bus_connection_owners_by_ptr: BTreeMap::new(),
        live_base_pin_points: std::collections::BTreeMap::new(),
        live_hierarchy_parents: crate::connectivity::LiveHierarchyParentMap::default(),
        reduced_hier_child_index_map: std::collections::BTreeMap::new(),
        reduced_base_pin_points: std::collections::BTreeMap::new(),
        live_subgraphs_by_name: std::collections::BTreeMap::new(),
        live_subgraphs_by_sheet_and_name: std::collections::BTreeMap::new(),
        live_run_erc_handles: Vec::new(),
        live_creation_ranks: std::collections::BTreeMap::new(),
        live_handles_by_instance: std::collections::BTreeMap::new(),
        subgraphs_by_name,
        subgraphs_by_sheet_and_name,
        symbol_pins_by_symbol: BTreeMap::new(),
        projected_symbol_pin_inventories: Vec::new(),
        pin_subgraph_identities: BTreeMap::new(),
        pin_subgraph_identities_by_location: BTreeMap::new(),
        point_subgraph_identities: BTreeMap::new(),
        label_subgraph_identities: BTreeMap::new(),
        no_connect_subgraph_identities: BTreeMap::new(),
        sheet_pin_subgraph_identities: BTreeMap::new(),
        connected_items: ConnectedItemsCache::default(),
    };

    let assignments =
        reduced_project_netclass_assignments(&graph, |driver| match driver.identity.as_ref() {
            Some(ReducedProjectDriverIdentity::Label { .. }) => {
                vec!["HighSpeed".to_string()]
            }
            Some(ReducedProjectDriverIdentity::SheetPin { .. }) => {
                vec!["Default".to_string(), "Power".to_string()]
            }
            _ => Vec::new(),
        });

    assert_eq!(
        assignments.get("/SIG"),
        Some(&BTreeSet::from([
            "Default".to_string(),
            "HighSpeed".to_string(),
            "Power".to_string(),
        ]))
    );
}

#[test]
fn live_reduced_project_netclass_assignments_use_ranked_primary_bus_members_when_chosen_missing()
 {
    let mut subgraphs = vec![test_net_subgraph(
        1,
        test_bus_connection(
            "/STALE",
            "STALE",
            "/STALE",
            "",
            vec![ReducedBusMember {
                net_code: 0,
                name: "OLD".to_string(),
                local_name: "OLD".to_string(),
                full_local_name: "/OLD".to_string(),
                vector_index: None,
                kind: ReducedBusMemberKind::Net,
                members: Vec::new(),
            }],
        ),
        vec![ReducedProjectStrongDriver {
            kind: ReducedProjectDriverKind::Label,
            priority: reduced_global_label_driver_priority(),
            connection: test_bus_connection(
                "/BUS",
                "BUS",
                "/BUS",
                "",
                vec![ReducedBusMember {
                    net_code: 0,
                    name: "PAIR".to_string(),
                    local_name: "PAIR".to_string(),
                    full_local_name: "/PAIR".to_string(),
                    vector_index: None,
                    kind: ReducedBusMemberKind::Bus,
                    members: vec![
                        test_bus_member("DP", "DP", "/DP"),
                        test_bus_member("DM", "DM", "/DM"),
                    ],
                }],
            ),
            identity: Some(ReducedProjectDriverIdentity::Label {
                schematic_path: std::path::PathBuf::from("root.kicad_sch"),
                at: PointKey(0, 0),
                kind: 2,
            }),
        }],
        "",
    )];
    subgraphs[0].chosen_driver_index = None;
    let (subgraphs_by_name, subgraphs_by_sheet_and_name) =
        rebuild_reduced_project_graph_name_caches(&mut subgraphs);
    let live_subgraphs = build_live_reduced_subgraph_handles(&subgraphs);
    let graph = ReducedProjectNetGraph {
        subgraphs,
        live_subgraphs,
        dangling_directive_label_links: Vec::new(),
        four_way_junction_points: Vec::new(),
        junction_endpoints: BTreeMap::new(),
        nc_pin_connected_points: BTreeMap::new(),
        named_label_entries: Vec::new(),
        live_wire_items_by_path: BTreeMap::new(),
        live_bus_items_by_path: BTreeMap::new(),
        label_name_caches: ReducedProjectLabelNameCaches::default(),
        live_point_subgraph_identities: BTreeMap::new(),
        live_sheet_pin_subgraph_identities: BTreeMap::new(),
        live_item_subgraph_identities: BTreeMap::new(),
        live_handle_positions: BTreeMap::new(),
        live_label_subgraph_identities: BTreeMap::new(),
        live_no_connect_subgraph_identities: BTreeMap::new(),
        live_symbol_pin_identities: crate::connectivity::LiveSymbolPinIdentities::default(),
        live_bus_entry_identities: crate::connectivity::LiveBusEntryIdentities::default(),
        live_bus_connection_owners_by_ptr: BTreeMap::new(),
        live_base_pin_points: std::collections::BTreeMap::new(),
        live_hierarchy_parents: crate::connectivity::LiveHierarchyParentMap::default(),
        reduced_hier_child_index_map: std::collections::BTreeMap::new(),
        reduced_base_pin_points: std::collections::BTreeMap::new(),
        live_subgraphs_by_name: std::collections::BTreeMap::new(),
        live_subgraphs_by_sheet_and_name: std::collections::BTreeMap::new(),
        live_run_erc_handles: Vec::new(),
        live_creation_ranks: std::collections::BTreeMap::new(),
        live_handles_by_instance: std::collections::BTreeMap::new(),
        subgraphs_by_name,
        subgraphs_by_sheet_and_name,
        symbol_pins_by_symbol: BTreeMap::new(),
        projected_symbol_pin_inventories: Vec::new(),
        pin_subgraph_identities: BTreeMap::new(),
        pin_subgraph_identities_by_location: BTreeMap::new(),
        point_subgraph_identities: BTreeMap::new(),
        label_subgraph_identities: BTreeMap::new(),
        no_connect_subgraph_identities: BTreeMap::new(),
        sheet_pin_subgraph_identities: BTreeMap::new(),
        connected_items: ConnectedItemsCache::default(),
    };

    let assignments =
        reduced_project_netclass_assignments(&graph, |_driver| vec!["USB".to_string()]);

    let expected = BTreeSet::from(["USB".to_string()]);
    assert_eq!(assignments.get("/BUS"), Some(&expected));
    assert_eq!(assignments.get("/DP"), Some(&expected));
    assert_eq!(assignments.get("/DM"), Some(&expected));
    assert!(!assignments.contains_key("/OLD"));
}

#[test]
fn issue12814_usage_fixture_has_no_plain_pin_not_connected_candidates() {
    let path = crate::test_support::upstream_fixture("issue12814_2.kicad_sch");
    let loaded = load_schematic_tree(&path).expect("load tree");
    let project = SchematicProject::from_load_result(loaded);
    let graph = project.reduced_project_net_graph(false);
    let caches = crate::connectivity::reduced_project_label_name_caches(&graph);

    assert!(
        reduced_project_pin_not_connected_candidates(&graph, &caches).is_empty(),
        "issue12814 usage fixture should only keep the root-sheet hierarchical label warning",
    );
}

#[test]
fn issue12814_drive_fixture_has_no_plain_pin_not_connected_candidates() {
    let path = crate::test_support::upstream_fixture("issue12814_1.kicad_sch");
    let loaded = load_schematic_tree(&path).expect("load tree");
    let project = SchematicProject::from_load_result(loaded);
    let graph = project.reduced_project_net_graph(false);
    let caches = crate::connectivity::reduced_project_label_name_caches(&graph);

    assert!(
        reduced_project_pin_not_connected_candidates(&graph, &caches).is_empty(),
        "issue12814 drive fixture should only keep the root-sheet hierarchical label warning",
    );
}

#[test]
fn issue12814_drive_fixture_has_no_bus_to_bus_conflicts() {
    let path = crate::test_support::upstream_fixture("issue12814_1.kicad_sch");
    let loaded = load_schematic_tree(&path).expect("load tree");
    let project = SchematicProject::from_load_result(loaded);
    let graph = project.reduced_project_net_graph(false);
    let conflicts = crate::connectivity::reduced_project_bus_to_bus_conflicts(&graph);

    assert!(
        conflicts.is_empty(),
        "issue12814 drive fixture should not emit bus-to-bus conflicts: {conflicts:#?}"
    );
}

#[test]
fn live_same_local_global_label_conflicts_use_shown_text_names() {
    let mut global_subgraph =
        test_net_subgraph(1, test_net_connection("/G", "G", "/G", ""), Vec::new(), "");
    global_subgraph.label_links.push(ReducedLabelLink {
        schematic_path: std::path::PathBuf::from("root.kicad_sch"),
        source_item_index: 0,
        label_uuid: None,
        at: PointKey(1, 2),
        kind: LabelKind::Global,
        dangling: false,
        non_endpoint_wire_segment_count: 0,
        connection: test_net_connection("/G", "G", "/G", ""),
    });

    let mut local_subgraph = test_net_subgraph(
        2,
        test_net_connection("/L", "L", "/L", "/child"),
        Vec::new(),
        "/child",
    );
    local_subgraph.label_links.push(ReducedLabelLink {
        schematic_path: std::path::PathBuf::from("child.kicad_sch"),
        source_item_index: 0,
        label_uuid: None,
        at: PointKey(3, 4),
        kind: LabelKind::Local,
        dangling: false,
        non_endpoint_wire_segment_count: 0,
        connection: test_net_connection("/L", "L", "/L", "/child"),
    });

    let graph = test_graph_with_live_subgraphs(vec![global_subgraph, local_subgraph]);
    graph.live_subgraphs[0].borrow_mut().label_links[0]
        .borrow_mut()
        .shown_text_local_name = "MATCH".to_string();
    graph.live_subgraphs[1].borrow_mut().label_links[0]
        .borrow_mut()
        .shown_text_local_name = "MATCH".to_string();

    let conflicts = crate::connectivity::reduced_project_same_local_global_label_conflicts(&graph);

    assert_eq!(conflicts.len(), 1);
    assert_eq!(
        conflicts[0].diagnostic_path,
        std::path::PathBuf::from("root.kicad_sch")
    );
}
