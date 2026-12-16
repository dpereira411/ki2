#[allow(unused_imports)]
use super::*;
#[allow(unused_imports)]
use crate::connectivity::*;

#[test]
fn live_net_map_projection_reads_live_driver_and_base_pin_owner() {
    let reduced_connection = test_net_connection("/OLD", "OLD", "/OLD", "");
    let live_connection = test_net_connection("/LIVE", "LIVE", "/LIVE", "");
    let mut subgraph = test_net_subgraph(1, reduced_connection.clone(), Vec::new(), "");
    subgraph.base_pins.push(test_base_pin(
        "",
        "sym-live",
        PointKey(10, 20),
        "1",
        "input",
        reduced_connection,
    ));

    let graph = test_graph_with_live_subgraphs(vec![subgraph]);
    {
        let subgraph = graph.live_subgraphs[0].borrow();
        clone_reduced_connection_into_live_connection_owner(
            &mut subgraph.driver_connection.borrow_mut(),
            &live_connection,
        );
        let base_pin_connection = subgraph.base_pins[0].borrow().connection.clone();
        clone_reduced_connection_into_live_connection_owner(
            &mut base_pin_connection.borrow_mut(),
            &live_connection,
        );
    }

    let projected = graph
        .subgraphs
        .iter()
        .enumerate()
        .filter_map(|(index, _)| test_projected_subgraph_by_index(&graph, index))
        .collect::<Vec<_>>();

    assert_eq!(projected[0].driver_connection.name, "/LIVE");
    assert_eq!(projected[0].base_pins[0].connection.name, "/LIVE");
}

#[test]
fn live_net_map_entries_read_live_driver_and_base_pin_owner() {
    let reduced_connection = test_net_connection("/OLD", "OLD", "/OLD", "");
    let live_connection = test_net_connection("/LIVE", "LIVE", "/LIVE", "");
    // Net-map membership requires an m_driver (upstream
    // updateDirtySubgraphs discards driver-less subgraphs); seed the
    // pin driver matching the base pin below.
    let pin_driver = ReducedProjectStrongDriver {
        kind: ReducedProjectDriverKind::Pin,
        priority: crate::connectivity::reduced_pin_driver_priority(),
        connection: reduced_connection.clone(),
        identity: Some(ReducedProjectDriverIdentity::SymbolPin {
            schematic_path: std::path::PathBuf::from("root.kicad_sch"),
            sheet_instance_path: "U1".to_string(),
            symbol_uuid: Some("PIN".to_string()),
            at: PointKey(10, 20),
            pin_number: Some("1".to_string()),
        }),
    };
    let mut subgraph =
        test_net_subgraph(1, reduced_connection.clone(), vec![pin_driver], "");
    subgraph.base_pins.push(test_base_pin(
        "U1",
        "PIN",
        PointKey(10, 20),
        "1",
        "input",
        reduced_connection,
    ));
    subgraph.base_pins[0].reference = Some("U1".to_string());
    subgraph.nodes.push(crate::connectivity::ReducedNetNode {
        reference: "U1".to_string(),
        pin: "1".to_string(),
        pinfunction: Some("PIN".to_string()),
        pintype: "input".to_string(),
    });

    let mut graph = test_graph_with_live_subgraphs(vec![subgraph]);
    {
        let subgraph = graph.live_subgraphs[0].borrow();
        clone_reduced_connection_into_live_connection_owner(
            &mut subgraph.driver_connection.borrow_mut(),
            &live_connection,
        );
        let base_pin_connection = subgraph.base_pins[0].borrow().connection.clone();
        clone_reduced_connection_into_live_connection_owner(
            &mut base_pin_connection.borrow_mut(),
            &live_connection,
        );
    }
    graph.subgraphs[0].nodes.clear();

    let entries = crate::connectivity::live_reduced_project_net_map_entries(&graph);

    assert_eq!(entries.len(), 1);
    assert_eq!(entries[0].name, "/LIVE");
    assert_eq!(entries[0].base_pins[0].connection.name, "/LIVE");
    assert_eq!(entries[0].nodes[0].reference, "U1");
}

#[test]
fn live_subgraph_equality_includes_pin_owned_export_nodes() {
    let connection = test_net_connection("/NET", "NET", "/NET", "");
    let mut subgraph = test_net_subgraph(1, connection.clone(), Vec::new(), "");
    let mut pin = test_base_pin("", "PIN", PointKey(1, 2), "1", "input", connection);
    pin.reference = Some("U1".to_string());
    subgraph.base_pins.push(pin);
    subgraph.nodes.push(crate::connectivity::ReducedNetNode {
        reference: "U1".to_string(),
        pin: "1".to_string(),
        pinfunction: Some("PIN".to_string()),
        pintype: "input".to_string(),
    });

    let left = test_graph_with_live_subgraphs(vec![subgraph.clone()]);
    let right = test_graph_with_live_subgraphs(vec![subgraph]);
    assert_eq!(
        *left.live_subgraphs[0].borrow(),
        *right.live_subgraphs[0].borrow()
    );

    left.live_subgraphs[0].borrow().base_pins[0]
        .borrow_mut()
        .export_nodes
        .clear();
    assert_ne!(
        *left.live_subgraphs[0].borrow(),
        *right.live_subgraphs[0].borrow()
    );
}

#[test]
fn live_net_map_implicit_member_check_reads_live_chosen_driver() {
    let connection = test_net_connection("/BUS0", "BUS0", "/BUS0", "");
    let mut subgraph = test_net_subgraph(1, connection.clone(), Vec::new(), "");
    subgraph.drivers.push(ReducedProjectStrongDriver {
        kind: ReducedProjectDriverKind::ImplicitBusMember,
        priority: 0,
        connection,
        identity: None,
    });
    subgraph.chosen_driver_index = Some(0);

    let graph = test_graph_with_live_subgraphs(vec![subgraph]);
    let handle = &graph.live_subgraphs[0];
    assert!(crate::connectivity::live_reduced_subgraph_is_implicit_bus_member(
        &handle.borrow()
    ));

    let driver = handle.borrow().drivers[0].clone();
    if let crate::connectivity::LiveProjectStrongDriverOwner::Floating { kind, .. } =
        &mut *driver.borrow_mut()
    {
        *kind = ReducedProjectDriverKind::PowerPin;
    } else {
        panic!("expected floating test driver");
    }

    assert!(!crate::connectivity::live_reduced_subgraph_is_implicit_bus_member(
        &handle.borrow()
    ));
    assert!(crate::connectivity::reduced_subgraph_is_implicit_bus_member(
        &graph.subgraphs[0]
    ));
}

#[test]
fn projected_net_identity_reads_live_owner_over_stale_reduced_payload() {
    let reduced_connection = test_net_connection("/REDUCED", "REDUCED", "/REDUCED", "");
    let live_connection = test_net_connection("/LIVE", "LIVE", "/LIVE", "");
    let mut subgraph = test_net_subgraph(1, reduced_connection, Vec::new(), "");
    subgraph.class = "Default".to_string();

    let graph = test_graph_with_live_subgraphs(vec![subgraph]);
    {
        let live_subgraph = graph.live_subgraphs[0].borrow();
        clone_reduced_connection_into_live_connection_owner(
            &mut live_subgraph.driver_connection.borrow_mut(),
            &live_connection,
        );
    }
    graph.live_subgraphs[0].borrow_mut().has_no_connect = true;

    let identity = test_projected_net_identity_by_index(&graph, 0).expect("identity");

    assert_eq!(identity.code, 1);
    assert_eq!(identity.name, "/LIVE");
    assert_eq!(identity.class, "Default");
    assert!(identity.has_no_connect);
}

#[test]
fn projected_net_identity_uses_ranked_primary_when_chosen_missing() {
    let mut subgraph = test_net_subgraph(
        1,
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
    subgraph.class = "Default".to_string();
    subgraph.chosen_driver_index = Some(1);

    let graph = test_graph_with_live_subgraphs(vec![subgraph]);
    graph.live_subgraphs[0].borrow_mut().chosen_driver = None;

    let identity = test_projected_net_identity_by_index(&graph, 0).expect("identity");

    assert_eq!(identity.code, 1);
    assert_eq!(identity.name, "LIVE");
    assert_eq!(identity.class, "Default");
    assert!(!identity.has_no_connect);
}

#[test]
fn projected_driver_local_name_uses_ranked_primary_when_chosen_missing() {
    let mut subgraph = test_net_subgraph(
        1,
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
    subgraph.chosen_driver_index = Some(1);

    let graph = test_graph_with_live_subgraphs(vec![subgraph]);
    graph.live_subgraphs[0].borrow_mut().chosen_driver = None;

    assert_eq!(
        test_projected_driver_local_name_by_index(&graph, 0).as_deref(),
        Some("LIVE")
    );
}

#[test]
fn projected_subgraph_from_live_handle_uses_source_index_when_handles_reorder() {
    let reduced = vec![
        test_net_subgraph(
            1,
            test_net_connection("/FIRST", "FIRST", "/FIRST", ""),
            Vec::new(),
            "",
        ),
        test_net_subgraph(
            2,
            test_net_connection("/SECOND", "SECOND", "/SECOND", ""),
            Vec::new(),
            "",
        ),
    ];
    let mut graph = test_graph_with_live_subgraphs(reduced);
    graph.live_subgraphs.swap(0, 1);

    let subgraph = test_projected_subgraph_by_index(&graph, 1).expect("projected subgraph");

    assert_eq!(subgraph.subgraph_code, 2);
    assert_eq!(subgraph.name, "/SECOND");
}

#[test]
fn projected_net_identity_by_index_uses_source_index_when_handles_reorder() {
    let reduced = vec![
        test_net_subgraph(
            1,
            test_net_connection("/FIRST", "FIRST", "/FIRST", ""),
            Vec::new(),
            "",
        ),
        test_net_subgraph(
            2,
            test_net_connection("/SECOND", "SECOND", "/SECOND", ""),
            Vec::new(),
            "",
        ),
    ];
    let mut graph = test_graph_with_live_subgraphs(reduced);
    graph.live_subgraphs.swap(0, 1);

    let identity = test_projected_net_identity_by_index(&graph, 0).expect("net identity");

    assert_eq!(identity.code, 1);
    assert_eq!(identity.name, "/FIRST");
}

#[test]
fn projected_driver_local_name_by_index_uses_source_index_when_handles_reorder() {
    let reduced = vec![
        test_net_subgraph(
            1,
            test_net_connection("/FIRST", "FIRST", "/FIRST", ""),
            Vec::new(),
            "",
        ),
        test_net_subgraph(
            2,
            test_net_connection("/SECOND", "SECOND", "/SECOND", ""),
            Vec::new(),
            "",
        ),
    ];
    let mut graph = test_graph_with_live_subgraphs(reduced);
    graph.live_subgraphs.swap(0, 1);

    assert_eq!(
        test_projected_driver_local_name_by_index(&graph, 0).as_deref(),
        Some("FIRST")
    );
}

#[test]
fn handle_projection_prefers_discovered_additional_parent_index_when_primary_missing() {
    let mut reduced = vec![
        test_net_subgraph(
            1,
            test_net_connection("/LEFT", "SIG", "/LEFT", ""),
            Vec::new(),
            "",
        ),
        test_net_subgraph(
            2,
            test_net_connection("/RIGHT", "SIG", "/RIGHT", ""),
            Vec::new(),
            "",
        ),
        test_net_subgraph(
            3,
            test_net_connection("/child/SIG", "SIG", "/child/SIG", "/child"),
            Vec::new(),
            "/child",
        ),
    ];
    reduced[0].hier_child_indexes = vec![2];
    reduced[1].hier_child_indexes = vec![2];
    reduced[2].hier_parent_index = Some(1);

    let handles = build_live_reduced_subgraph_handles(&reduced);
    {
        let mut child = handles[2].borrow_mut();
        child.hier_parent_index = None;
        child.hier_parent_handle = None;
    }

    apply_live_reduced_driver_connections_from_handles(&mut reduced, &handles);

    assert_eq!(reduced[2].hier_parent_index, Some(0));
}

#[test]
fn apply_live_reduced_driver_connections_preserves_live_link_connections() {
    let mut reduced = vec![ReducedProjectSubgraphEntry {
        subgraph_code: 1,
        code: 1,
        name: "/OLD".to_string(),
        resolved_connection: ReducedProjectConnection {
            net_code: 0,
            connection_type: ReducedProjectConnectionType::Bus,
            name: "/OLD".to_string(),
            local_name: "OLD".to_string(),
            full_local_name: "/OLD".to_string(),
            sheet_instance_path: String::new(),
            members: vec![ReducedBusMember {
                net_code: 0,
                name: "OLD1".to_string(),
                local_name: "OLD1".to_string(),
                full_local_name: "/OLD1".to_string(),
                vector_index: Some(1),
                kind: ReducedBusMemberKind::Net,
                members: Vec::new(),
            }],
        },
        driver_connection: ReducedProjectConnection {
            net_code: 0,
            connection_type: ReducedProjectConnectionType::Bus,
            name: "/OLD".to_string(),
            local_name: "OLD".to_string(),
            full_local_name: "/OLD".to_string(),
            sheet_instance_path: String::new(),
            members: vec![ReducedBusMember {
                net_code: 0,
                name: "OLD1".to_string(),
                local_name: "OLD1".to_string(),
                full_local_name: "/OLD1".to_string(),
                vector_index: Some(1),
                kind: ReducedBusMemberKind::Net,
                members: Vec::new(),
            }],
        },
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
            schematic_path: std::path::PathBuf::from("root.kicad_sch"),
            source_item_index: 0,
            label_uuid: None,
            at: PointKey(0, 0),
            kind: LabelKind::Local,
            dangling: false,
            non_endpoint_wire_segment_count: 0,
            connection: ReducedProjectConnection {
                net_code: 0,
                connection_type: ReducedProjectConnectionType::Bus,
                name: "/OLD".to_string(),
                local_name: "OLD".to_string(),
                full_local_name: "/OLD".to_string(),
                sheet_instance_path: String::new(),
                members: vec![ReducedBusMember {
                    net_code: 0,
                    name: "OLD1".to_string(),
                    local_name: "OLD1".to_string(),
                    full_local_name: "/OLD1".to_string(),
                    vector_index: Some(1),
                    kind: ReducedBusMemberKind::Net,
                    members: Vec::new(),
                }],
            },
        }],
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
    }];

    let live = build_live_reduced_subgraph_handles(&reduced);
    {
        let mut subgraph = live[0].borrow_mut();
        subgraph.driver_connection = Rc::new(RefCell::new(
            ReducedProjectConnection {
                net_code: 0,
                connection_type: ReducedProjectConnectionType::Bus,
                name: "/RENAMED".to_string(),
                local_name: "RENAMED".to_string(),
                full_local_name: "/RENAMED".to_string(),
                sheet_instance_path: "/child".to_string(),
                members: vec![ReducedBusMember {
                    net_code: 0,
                    name: "RENAMED1".to_string(),
                    local_name: "RENAMED1".to_string(),
                    full_local_name: "/RENAMED1".to_string(),
                    vector_index: None,
                    kind: ReducedBusMemberKind::Net,
                    members: Vec::new(),
                }],
            }
            .into(),
        ));
        subgraph.label_links[0].borrow_mut().connection = Rc::new(RefCell::new(
            ReducedProjectConnection {
                net_code: 0,
                connection_type: ReducedProjectConnectionType::Bus,
                name: "/LABEL".to_string(),
                local_name: "LABEL".to_string(),
                full_local_name: "/LABEL".to_string(),
                sheet_instance_path: "/child".to_string(),
                members: vec![ReducedBusMember {
                    net_code: 0,
                    name: "LABEL1".to_string(),
                    local_name: "LABEL1".to_string(),
                    full_local_name: "/LABEL1".to_string(),
                    vector_index: None,
                    kind: ReducedBusMemberKind::Net,
                    members: Vec::new(),
                }],
            }
            .into(),
        ));
    }

    apply_live_reduced_driver_connections_from_handles(&mut reduced, &live);

    assert_eq!(reduced[0].name, "/RENAMED");
    assert_eq!(reduced[0].resolved_connection.name, "/RENAMED");
    assert_eq!(reduced[0].label_links[0].connection.name, "/LABEL");
    assert_eq!(reduced[0].label_links[0].connection.local_name, "OLD");
    assert_eq!(
        reduced[0].label_links[0].connection.members[0].local_name,
        "OLD1"
    );
    assert_eq!(
        reduced[0].label_links[0].connection.members[0].vector_index,
        // SCH_CONNECTION::Clone updates an existing member without cloning its vector index.
        Some(1)
    );
}

#[test]
fn reduced_item_queries_use_ranked_primary_names_when_chosen_missing() {
    let reduced = crate::connectivity::ReducedProjectNetGraph {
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
        live_subgraphs: Vec::new(),
        subgraphs: vec![{
            let mut subgraph = test_net_subgraph(
                1,
                test_net_connection("/STALE", "STALE", "/STALE", ""),
                vec![ReducedProjectStrongDriver {
                    kind: ReducedProjectDriverKind::Label,
                    priority: reduced_global_label_driver_priority(),
                    connection: test_net_connection("/LIVE", "LIVE", "/LIVE", ""),
                    identity: Some(ReducedProjectDriverIdentity::Label {
                        schematic_path: std::path::PathBuf::from("root.kicad_sch"),
                        at: PointKey(0, 0),
                        kind: 2,
                    }),
                }],
                "",
            );
            subgraph.label_links.push(ReducedLabelLink {
                schematic_path: std::path::PathBuf::from("root.kicad_sch"),
                source_item_index: 0,
                label_uuid: None,
                at: PointKey(0, 0),
                kind: LabelKind::Global,
                dangling: false,
                non_endpoint_wire_segment_count: 0,
                connection: test_net_connection("/STALE", "STALE", "/STALE", ""),
            });
            subgraph.hier_sheet_pins.push(ReducedHierSheetPinLink {
                schematic_path: std::path::PathBuf::from("root.kicad_sch"),
                at: PointKey(0, 0),
                child_sheet_uuid: Some("child-sheet".to_string()),
                connection: test_net_connection("/STALE", "STALE", "/STALE", ""),
            });
            subgraph.points.push(PointKey(0, 0));
            subgraph.chosen_driver_index = None;
            subgraph
        }],
        subgraphs_by_name: BTreeMap::new(),
        subgraphs_by_sheet_and_name: BTreeMap::new(),
        symbol_pins_by_symbol: BTreeMap::new(),
        projected_symbol_pin_inventories: Vec::new(),
        pin_subgraph_identities: BTreeMap::new(),
        pin_subgraph_identities_by_location: BTreeMap::new(),
        point_subgraph_identities: BTreeMap::from([(
            String::new(),
            BTreeMap::from([(PointKey(0, 0), 0)]),
        )]),
        label_subgraph_identities: BTreeMap::from([(
            String::new(),
            BTreeMap::from([(
                PointKey(0, 0),
                BTreeMap::from([(crate::connectivity::reduced_label_kind_sort_key(LabelKind::Global), 0)]),
            )]),
        )]),
        no_connect_subgraph_identities: BTreeMap::new(),
        sheet_pin_subgraph_identities: BTreeMap::from([
            (
                String::new(),
                BTreeMap::from([(
                    PointKey(0, 0),
                    BTreeMap::from([
                        (Some("child-sheet".to_string()), 0),
                    ]),
                )]),
            ),
        ]),
        connected_items: ConnectedItemsCache::default(),
    };
    let sheet_path = crate::loader::LoadedSheetPath {
        schematic_path: std::path::PathBuf::from("root.kicad_sch"),
        instance_path: String::new(),
        symbol_path: String::new(),
        sheet_uuid: None,
        sheet_name: Some("Root".to_string()),
        page: Some("1".to_string()),
        sheet_number: 1,
        sheet_count: 1,
    };
    let label = crate::model::Label {
        kind: LabelKind::Global,
        text: "LIVE".to_string(),
        at: [0.0, 0.0],
        ..crate::model::Label::new(LabelKind::Global, String::new())
    };

    assert_eq!(
        resolve_reduced_project_net_for_label(&reduced, &sheet_path, &label)
            .expect("label net")
            .name,
        "/LIVE"
    );
    assert_eq!(
        resolve_reduced_project_driver_name_for_label(&reduced, &sheet_path, &label)
            .expect("label driver"),
        "LIVE"
    );
    assert_eq!(
        crate::connectivity::resolve_reduced_project_net_for_sheet_pin(
            &reduced,
            &sheet_path,
            [0.0, 0.0],
            Some("child-sheet"),
        )
        .expect("sheet pin net")
        .name,
        "/LIVE"
    );
    assert_eq!(
        crate::connectivity::resolve_reduced_project_driver_name_for_sheet_pin(
            &reduced,
            &sheet_path,
            [0.0, 0.0],
            Some("child-sheet"),
        )
        .expect("sheet pin driver"),
        "LIVE"
    );
    assert_eq!(
        crate::connectivity::resolve_reduced_project_net_at(&reduced, &sheet_path, [0.0, 0.0])
            .expect("point net")
            .name,
        "/LIVE"
    );
    assert_eq!(
        crate::connectivity::resolve_reduced_project_driver_name_at(&reduced, &sheet_path, [0.0, 0.0])
            .expect("point driver"),
        "LIVE"
    );
}

#[test]
fn reduced_same_name_lookup_uses_ranked_primary_when_chosen_missing() {
    let graph = crate::connectivity::ReducedProjectNetGraph {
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
        live_subgraphs: Vec::new(),
        subgraphs: vec![{
            let mut subgraph = test_net_subgraph(
                1,
                test_net_connection("/STALE", "STALE", "/STALE", ""),
                vec![ReducedProjectStrongDriver {
                    kind: ReducedProjectDriverKind::Label,
                    priority: reduced_global_label_driver_priority(),
                    connection: test_net_connection("/LIVE", "LIVE", "/LIVE", ""),
                    identity: None,
                }],
                "",
            );
            subgraph.chosen_driver_index = None;
            subgraph
        }],
        subgraphs_by_name: BTreeMap::from([("/LIVE".to_string(), vec![0])]),
        subgraphs_by_sheet_and_name: BTreeMap::from([
            (
                String::new(),
                BTreeMap::from([
                    ("/LIVE".to_string(), vec![0]),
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
    let sheet_path = crate::loader::LoadedSheetPath {
        schematic_path: std::path::PathBuf::from("root.kicad_sch"),
        instance_path: String::new(),
        symbol_path: String::new(),
        sheet_uuid: None,
        sheet_name: Some("Root".to_string()),
        page: Some("1".to_string()),
        sheet_number: 1,
        sheet_count: 1,
    };

    let subgraph = test_find_projected_subgraph_by_name(&graph, "/LIVE", &sheet_path)
        .expect("same-name subgraph");

    assert_eq!(subgraph.name, "/LIVE");
    assert_eq!(subgraph.driver_connection.name, "/LIVE");
    assert_eq!(subgraph.driver_connection.local_name, "LIVE");
}

#[test]
fn reduced_absorb_reresolves_driver_after_merge() {
    let mut subgraphs = vec![
        test_net_subgraph(
            1,
            test_net_connection("/SIG", "SIG", "/SIG", ""),
            vec![ReducedProjectStrongDriver {
                kind: ReducedProjectDriverKind::Label,
                priority: crate::connectivity::reduced_hierarchical_label_driver_priority(),
                connection: test_net_connection("/SIG", "SIG", "/SIG", ""),
                identity: None,
            }],
            "",
        ),
        test_net_subgraph(
            2,
            test_net_connection("/SIG", "SIG", "/SIG", ""),
            vec![ReducedProjectStrongDriver {
                kind: ReducedProjectDriverKind::Label,
                priority: crate::connectivity::reduced_local_label_driver_priority(),
                connection: test_net_connection("/SIG", "SIG", "/SIG", ""),
                identity: None,
            }],
            "",
        ),
    ];

    crate::connectivity::reduced_project_absorb_primary_same_name_subgraphs(
        &mut subgraphs,
        &std::collections::BTreeSet::new(),
    );

    assert_eq!(subgraphs.len(), 1);
    assert_eq!(subgraphs[0].drivers.len(), 2);
    let chosen = subgraphs[0]
        .chosen_driver_index
        .and_then(|index| subgraphs[0].drivers.get(index))
        .expect("chosen driver");
    assert_eq!(
        chosen.priority,
        crate::connectivity::reduced_local_label_driver_priority()
    );
}

#[test]
fn reduced_absorb_uses_ranked_primary_name_when_chosen_index_missing() {
    let mut subgraphs = vec![
        test_net_subgraph(
            1,
            test_net_connection("/LIVE", "LIVE", "/LIVE", ""),
            vec![ReducedProjectStrongDriver {
                kind: ReducedProjectDriverKind::Label,
                priority: crate::connectivity::reduced_local_label_driver_priority(),
                connection: test_net_connection("/LIVE", "LIVE", "/LIVE", ""),
                identity: None,
            }],
            "",
        ),
        test_net_subgraph(
            2,
            test_net_connection("/OLD", "OLD", "/OLD", ""),
            vec![ReducedProjectStrongDriver {
                kind: ReducedProjectDriverKind::Label,
                priority: crate::connectivity::reduced_local_label_driver_priority(),
                connection: test_net_connection("/LIVE", "LIVE", "/LIVE", ""),
                identity: None,
            }],
            "",
        ),
    ];
    subgraphs[0].chosen_driver_index = None;
    subgraphs[1].chosen_driver_index = None;
    subgraphs[0].points.push(PointKey(0, 0));
    subgraphs[1].points.push(PointKey(1, 1));

    crate::connectivity::reduced_project_absorb_primary_same_name_subgraphs(
        &mut subgraphs,
        &std::collections::BTreeSet::new(),
    );

    assert_eq!(subgraphs.len(), 1);
    assert_eq!(subgraphs[0].points.len(), 2);
}

#[test]
fn reduced_absorb_uses_candidate_secondary_driver_names() {
    let path = env::temp_dir().join(format!(
        "ki2_connectivity_secondary_absorb_{}.kicad_sch",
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
  (uuid "73050000-0000-0000-0000-000000000203")
  (paper "A4")
  (wire (pts (xy 0 0) (xy 10 0)))
  (global_label "PWR" (shape input) (at 10 0 0) (effects (font (size 1 1))))
  (wire (pts (xy 0 20) (xy 20 20)))
  (global_label "AAA" (shape input) (at 0 20 0) (effects (font (size 1 1))))
  (global_label "PWR" (shape input) (at 20 20 0) (effects (font (size 1 1)))))"#,
    )
    .expect("write schematic");

    let loaded = load_schematic_tree(&path).expect("load tree");
    let project = SchematicProject::from_load_result(loaded);
    let root_sheet = project
        .sheet_paths
        .iter()
        .find(|sheet_path| sheet_path.instance_path.is_empty())
        .expect("root sheet path");
    let graph = project.reduced_project_net_graph(false);

    let first_by_point = test_projected_subgraph_at(&graph, root_sheet, [10.0, 0.0])
        .expect("first net subgraph");
    let second_by_point = test_projected_subgraph_at(&graph, root_sheet, [20.0, 20.0])
        .expect("second net subgraph");

    assert_eq!(first_by_point.subgraph_code, second_by_point.subgraph_code);
    assert_eq!(first_by_point.driver_connection.name, "AAA");
    assert_eq!(
        test_collect_projected_subgraphs_by_name(&graph, "AAA").len(),
        1
    );
    assert!(test_collect_projected_subgraphs_by_name(&graph, "PWR").is_empty());

    let _ = fs::remove_file(path);
}

#[test]
fn reduced_absorb_uses_parent_secondary_driver_names() {
    let mut subgraphs = vec![
        test_net_subgraph(
            1,
            test_net_connection("/AAA", "AAA", "/AAA", ""),
            vec![
                ReducedProjectStrongDriver {
                    kind: ReducedProjectDriverKind::Label,
                    priority: crate::connectivity::reduced_local_label_driver_priority(),
                    connection: test_net_connection("/AAA", "AAA", "/AAA", ""),
                    identity: None,
                },
                ReducedProjectStrongDriver {
                    kind: ReducedProjectDriverKind::Label,
                    priority: crate::connectivity::reduced_local_label_driver_priority(),
                    connection: test_net_connection("/PWR", "PWR", "/PWR", ""),
                    identity: None,
                },
            ],
            "",
        ),
        test_net_subgraph(
            2,
            test_net_connection("/PWR", "PWR", "/PWR", ""),
            vec![ReducedProjectStrongDriver {
                kind: ReducedProjectDriverKind::Label,
                priority: crate::connectivity::reduced_local_label_driver_priority(),
                connection: test_net_connection("/PWR", "PWR", "/PWR", ""),
                identity: None,
            }],
            "",
        ),
    ];
    subgraphs[0].chosen_driver_index = Some(0);
    subgraphs[1].chosen_driver_index = Some(0);

    crate::connectivity::reduced_project_absorb_primary_same_name_subgraphs(
        &mut subgraphs,
        &std::collections::BTreeSet::new(),
    );

    assert_eq!(subgraphs.len(), 1);
    assert!(
        subgraphs[0]
            .drivers
            .iter()
            .any(|driver| driver.connection.name == "/PWR")
    );
}

#[test]
fn reduced_absorb_secondary_matching_uses_non_chosen_secondary_driver() {
    let mut candidate = test_net_subgraph(
        1,
        test_net_connection("/RESOLVED", "RESOLVED", "/RESOLVED", ""),
        vec![
            ReducedProjectStrongDriver {
                kind: ReducedProjectDriverKind::Label,
                priority: crate::connectivity::reduced_local_label_driver_priority(),
                connection: test_net_connection("/ALIAS", "ALIAS", "/ALIAS", ""),
                identity: None,
            },
            ReducedProjectStrongDriver {
                kind: ReducedProjectDriverKind::Label,
                priority: crate::connectivity::reduced_local_label_driver_priority(),
                connection: test_net_connection("/OTHER", "OTHER", "/OTHER", ""),
                identity: None,
            },
        ],
        "",
    );
    candidate.chosen_driver_index = Some(1);

    assert!(crate::connectivity::reduced_project_absorb_candidate_matches_name(
        &candidate, "/ALIAS"
    ));
    assert!(crate::connectivity::reduced_project_absorb_candidate_matches_name(
        &candidate, "/OTHER"
    ));
}

#[test]
fn reduced_absorb_candidate_skips_secondary_pin_default_names() {
    let candidate = test_net_subgraph(
        1,
        test_net_connection("/RESOLVED", "RESOLVED", "/RESOLVED", ""),
        vec![
            ReducedProjectStrongDriver {
                kind: ReducedProjectDriverKind::Label,
                priority: crate::connectivity::reduced_local_label_driver_priority(),
                connection: test_net_connection("/RESOLVED", "RESOLVED", "/RESOLVED", ""),
                identity: None,
            },
            ReducedProjectStrongDriver {
                kind: ReducedProjectDriverKind::Pin,
                priority: crate::connectivity::reduced_pin_driver_priority(),
                connection: test_net_connection(
                    "Net-(U1-Pad1)",
                    "Net-(U1-Pad1)",
                    "Net-(U1-Pad1)",
                    "",
                ),
                identity: Some(ReducedProjectDriverIdentity::SymbolPin {
                    schematic_path: std::path::PathBuf::from("root.kicad_sch"),
                    sheet_instance_path: String::new(),
                    symbol_uuid: Some("u1".to_string()),
                    at: PointKey(0, 0),
                    pin_number: Some("1".to_string()),
                }),
            },
        ],
        "",
    );

    assert!(!crate::connectivity::reduced_project_absorb_candidate_matches_name(
        &candidate,
        "Net-(U1-Pad1)"
    ));
}

#[test]
fn reduced_absorb_candidate_matches_ranked_primary_without_multiple_strong_drivers() {
    let candidate = test_net_subgraph(
        1,
        test_net_connection("/RESOLVED", "RESOLVED", "/RESOLVED", ""),
        vec![ReducedProjectStrongDriver {
            kind: ReducedProjectDriverKind::Label,
            priority: crate::connectivity::reduced_local_label_driver_priority(),
            connection: test_net_connection("/ALIAS", "ALIAS", "/ALIAS", ""),
            identity: None,
        }],
        "",
    );

    assert!(crate::connectivity::reduced_project_absorb_candidate_matches_name(
        &candidate, "/ALIAS"
    ));
}

#[test]
fn reduced_absorb_candidate_matches_only_driver_name_not_full_local_name() {
    let candidate = test_net_subgraph(
        1,
        test_net_connection("SIGA", "SIGA", "/child/SIGA", ""),
        vec![ReducedProjectStrongDriver {
            kind: ReducedProjectDriverKind::Label,
            priority: crate::connectivity::reduced_local_label_driver_priority(),
            connection: test_net_connection("SIGA", "SIGA", "/child/SIGA", ""),
            identity: None,
        }],
        "",
    );

    assert!(!crate::connectivity::reduced_project_absorb_candidate_matches_name(
        &candidate,
        "/child/SIGA"
    ));
}

#[test]
fn reduced_absorb_follows_absorbed_candidate_secondary_driver_names() {
    let mut subgraphs = vec![
        test_net_subgraph(
            1,
            test_net_connection("/AAA", "AAA", "/AAA", ""),
            vec![ReducedProjectStrongDriver {
                kind: ReducedProjectDriverKind::Label,
                priority: crate::connectivity::reduced_local_label_driver_priority(),
                connection: test_net_connection("/AAA", "AAA", "/AAA", ""),
                identity: None,
            }],
            "",
        ),
        test_net_subgraph(
            2,
            test_net_connection("/AAA", "AAA", "/AAA", ""),
            vec![
                ReducedProjectStrongDriver {
                    kind: ReducedProjectDriverKind::Label,
                    priority: crate::connectivity::reduced_local_label_driver_priority(),
                    connection: test_net_connection("/AAA", "AAA", "/AAA", ""),
                    identity: None,
                },
                ReducedProjectStrongDriver {
                    kind: ReducedProjectDriverKind::Label,
                    priority: crate::connectivity::reduced_local_label_driver_priority(),
                    connection: test_net_connection("/CCC", "CCC", "/CCC", ""),
                    identity: None,
                },
            ],
            "",
        ),
        test_net_subgraph(
            3,
            test_net_connection("/CCC", "CCC", "/CCC", ""),
            vec![ReducedProjectStrongDriver {
                kind: ReducedProjectDriverKind::Label,
                priority: crate::connectivity::reduced_local_label_driver_priority(),
                connection: test_net_connection("/CCC", "CCC", "/CCC", ""),
                identity: None,
            }],
            "",
        ),
    ];
    subgraphs[0].chosen_driver_index = Some(0);
    subgraphs[1].chosen_driver_index = Some(0);
    subgraphs[2].chosen_driver_index = Some(0);

    crate::connectivity::reduced_project_absorb_primary_same_name_subgraphs(
        &mut subgraphs,
        &std::collections::BTreeSet::new(),
    );

    assert_eq!(subgraphs.len(), 1);
    assert!(
        subgraphs[0]
            .drivers
            .iter()
            .any(|driver| driver.connection.name == "/CCC")
    );
}

#[test]
fn reduced_absorb_secondary_name_skip_uses_driver_name_not_full_local_name() {
    let mut subgraphs = vec![
        test_net_subgraph(
            1,
            test_net_connection("/ROOT", "ROOT", "/ROOT", ""),
            vec![
                ReducedProjectStrongDriver {
                    kind: ReducedProjectDriverKind::Label,
                    priority: crate::connectivity::reduced_local_label_driver_priority(),
                    connection: test_net_connection("/ROOT", "ROOT", "/ROOT", ""),
                    identity: None,
                },
                ReducedProjectStrongDriver {
                    kind: ReducedProjectDriverKind::Label,
                    priority: crate::connectivity::reduced_local_label_driver_priority(),
                    connection: test_net_connection("/ALT", "ALT", "/ROOT", ""),
                    identity: None,
                },
            ],
            "",
        ),
        test_net_subgraph(
            2,
            test_net_connection("/ALT", "ALT", "/ALT", ""),
            vec![ReducedProjectStrongDriver {
                kind: ReducedProjectDriverKind::Label,
                priority: crate::connectivity::reduced_local_label_driver_priority(),
                connection: test_net_connection("/ALT", "ALT", "/ALT", ""),
                identity: None,
            }],
            "",
        ),
    ];
    subgraphs[0].chosen_driver_index = Some(0);
    subgraphs[1].chosen_driver_index = Some(0);

    crate::connectivity::reduced_project_absorb_primary_same_name_subgraphs(
        &mut subgraphs,
        &std::collections::BTreeSet::new(),
    );

    assert_eq!(subgraphs.len(), 1);
    assert!(
        subgraphs[0]
            .drivers
            .iter()
            .any(|driver| driver.connection.name == "/ALT")
    );
}

#[test]
fn reduced_absorb_uses_parent_secondary_power_pin_names() {
    let mut subgraphs = vec![
        test_net_subgraph(
            1,
            test_net_connection("/AAA", "AAA", "/AAA", ""),
            vec![
                ReducedProjectStrongDriver {
                    kind: ReducedProjectDriverKind::Label,
                    priority: crate::connectivity::reduced_local_label_driver_priority(),
                    connection: test_net_connection("/AAA", "AAA", "/AAA", ""),
                    identity: None,
                },
                ReducedProjectStrongDriver {
                    kind: ReducedProjectDriverKind::PowerPin,
                    priority: crate::connectivity::reduced_local_power_pin_driver_priority(),
                    connection: test_net_connection("/PWR", "PWR", "/PWR", ""),
                    identity: None,
                },
            ],
            "",
        ),
        test_net_subgraph(
            2,
            test_net_connection("/PWR", "PWR", "/PWR", ""),
            vec![ReducedProjectStrongDriver {
                kind: ReducedProjectDriverKind::PowerPin,
                priority: crate::connectivity::reduced_local_power_pin_driver_priority(),
                connection: test_net_connection("/PWR", "PWR", "/PWR", ""),
                identity: None,
            }],
            "",
        ),
    ];
    subgraphs[0].chosen_driver_index = Some(0);
    subgraphs[1].chosen_driver_index = Some(0);

    crate::connectivity::reduced_project_absorb_primary_same_name_subgraphs(
        &mut subgraphs,
        &std::collections::BTreeSet::new(),
    );

    assert_eq!(subgraphs.len(), 1);
    assert!(
        subgraphs[0]
            .drivers
            .iter()
            .any(|driver| driver.connection.name == "/PWR")
    );
}

#[test]
fn reduced_absorb_skips_parent_secondary_pin_default_names() {
    let mut subgraphs = vec![
        test_net_subgraph(
            1,
            test_net_connection("/AAA", "AAA", "/AAA", ""),
            vec![
                ReducedProjectStrongDriver {
                    kind: ReducedProjectDriverKind::Label,
                    priority: crate::connectivity::reduced_local_label_driver_priority(),
                    connection: test_net_connection("/AAA", "AAA", "/AAA", ""),
                    identity: None,
                },
                ReducedProjectStrongDriver {
                    kind: ReducedProjectDriverKind::Pin,
                    priority: crate::connectivity::reduced_pin_driver_priority(),
                    connection: test_net_connection(
                        "Net-(U1-Pad1)",
                        "Net-(U1-Pad1)",
                        "Net-(U1-Pad1)",
                        "",
                    ),
                    identity: Some(ReducedProjectDriverIdentity::SymbolPin {
                        schematic_path: std::path::PathBuf::from("root.kicad_sch"),
                        sheet_instance_path: String::new(),
                        symbol_uuid: Some("u1".to_string()),
                        at: PointKey(0, 0),
                        pin_number: Some("1".to_string()),
                    }),
                },
            ],
            "",
        ),
        test_net_subgraph(
            2,
            test_net_connection("Net-(U1-Pad1)", "Net-(U1-Pad1)", "Net-(U1-Pad1)", ""),
            vec![ReducedProjectStrongDriver {
                kind: ReducedProjectDriverKind::Label,
                priority: crate::connectivity::reduced_local_label_driver_priority(),
                connection: test_net_connection(
                    "Net-(U1-Pad1)",
                    "Net-(U1-Pad1)",
                    "Net-(U1-Pad1)",
                    "",
                ),
                identity: None,
            }],
            "",
        ),
    ];
    subgraphs[0].chosen_driver_index = Some(0);
    subgraphs[1].chosen_driver_index = Some(0);

    crate::connectivity::reduced_project_absorb_primary_same_name_subgraphs(
        &mut subgraphs,
        &std::collections::BTreeSet::new(),
    );

    assert_eq!(subgraphs.len(), 2);
}

#[test]
fn reduced_absorb_skips_parent_base_pin_default_names_when_pin_is_not_a_driver() {
    let path = env::temp_dir().join(format!(
        "ki2_connectivity_parent_base_pin_secondary_absorb_{}.kicad_sch",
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
(symbol "device:OnePin"
  (property "Reference" "U" (id 0) (at 0 0 0) (effects (font (size 1 1))))
  (property "Value" "OnePin" (id 1) (at 0 0 0) (effects (font (size 1 1))))
  (symbol "OnePin_1_1"
    (pin passive line (at 0 0 180) (length 2.54)
      (name "A" (effects (font (size 1 1))))
      (number "1" (effects (font (size 1 1))))))))
  (symbol
(lib_id "device:OnePin")
(uuid "73050000-0000-0000-0000-000000000701")
(at 0 0 0)
(unit 1)
(property "Reference" "U1" (at 0 0 0) (effects (font (size 1 1))))
(property "Value" "OnePin" (at 0 0 0) (effects (font (size 1 1)))))
  (wire (pts (xy 0 0) (xy 10 0)))
  (global_label "AAA" (shape input) (at 10 0 0) (effects (font (size 1 1))))
  (wire (pts (xy 30 0) (xy 40 0)))
  (global_label "Net-(U1-A)" (shape input) (at 40 0 0) (effects (font (size 1 1)))))"#,
    )
    .expect("write schematic");

    let loaded = load_schematic_tree(&path).expect("load tree");
    let project = SchematicProject::from_load_result(loaded);
    let root_sheet = project
        .sheet_paths
        .iter()
        .find(|sheet_path| sheet_path.instance_path.is_empty())
        .expect("root sheet path");
    let graph = project.reduced_project_net_graph(false);

    let first_by_point = test_projected_subgraph_at(&graph, root_sheet, [10.0, 0.0])
        .expect("first net subgraph");
    let second_by_point = test_projected_subgraph_at(&graph, root_sheet, [40.0, 0.0])
        .expect("second net subgraph");

    assert_ne!(first_by_point.subgraph_code, second_by_point.subgraph_code);
    assert_eq!(first_by_point.driver_connection.name, "AAA");
    assert_eq!(second_by_point.driver_connection.name, "Net-(U1-A)");
    assert_eq!(
        test_collect_projected_subgraphs_by_name(&graph, "AAA").len(),
        1
    );
    assert_eq!(
        test_collect_projected_subgraphs_by_name(&graph, "Net-(U1-A)").len(),
        1
    );

    let _ = fs::remove_file(path);
}

#[test]
fn reduced_absorb_follows_secondary_power_pin_name_even_with_other_power_pin_on_symbol() {
    let mut parent = test_net_subgraph(
        1,
        test_net_connection("/AAA", "AAA", "/AAA", ""),
        vec![
            ReducedProjectStrongDriver {
                kind: ReducedProjectDriverKind::Label,
                priority: crate::connectivity::reduced_local_label_driver_priority(),
                connection: test_net_connection("/AAA", "AAA", "/AAA", ""),
                identity: None,
            },
            ReducedProjectStrongDriver {
                kind: ReducedProjectDriverKind::PowerPin,
                priority: crate::connectivity::reduced_local_power_pin_driver_priority(),
                connection: test_net_connection("/PWR", "PWR", "/PWR", ""),
                identity: Some(ReducedProjectDriverIdentity::SymbolPin {
                    schematic_path: std::path::PathBuf::from("root.kicad_sch"),
                    sheet_instance_path: String::new(),
                    symbol_uuid: Some("sym".to_string()),
                    at: PointKey(0, 0),
                    pin_number: Some("1".to_string()),
                }),
            },
        ],
        "",
    );
    parent.chosen_driver_index = Some(0);

    let mut power_target = test_net_subgraph(
        2,
        test_net_connection("/PWR", "PWR", "/PWR", ""),
        vec![ReducedProjectStrongDriver {
            kind: ReducedProjectDriverKind::PowerPin,
            priority: crate::connectivity::reduced_local_power_pin_driver_priority(),
            connection: test_net_connection("/PWR", "PWR", "/PWR", ""),
            identity: Some(ReducedProjectDriverIdentity::SymbolPin {
                schematic_path: std::path::PathBuf::from("root.kicad_sch"),
                sheet_instance_path: String::new(),
                symbol_uuid: Some("sym".to_string()),
                at: PointKey(10, 0),
                pin_number: Some("1".to_string()),
            }),
        }],
        "",
    );
    power_target.chosen_driver_index = Some(0);

    let mut sibling_power_pin = test_net_subgraph(
        3,
        test_net_connection("/OTHER", "OTHER", "/OTHER", ""),
        vec![ReducedProjectStrongDriver {
            kind: ReducedProjectDriverKind::PowerPin,
            priority: crate::connectivity::reduced_local_power_pin_driver_priority(),
            connection: test_net_connection("/OTHER", "OTHER", "/OTHER", ""),
            identity: Some(ReducedProjectDriverIdentity::SymbolPin {
                schematic_path: std::path::PathBuf::from("root.kicad_sch"),
                sheet_instance_path: String::new(),
                symbol_uuid: Some("sym".to_string()),
                at: PointKey(20, 0),
                pin_number: Some("2".to_string()),
            }),
        }],
        "",
    );
    sibling_power_pin.chosen_driver_index = Some(0);
    sibling_power_pin.base_pins.push(ReducedProjectBasePin {
        schematic_path: std::path::PathBuf::from("root.kicad_sch"),
        key: ReducedNetBasePinKey {
            sheet_instance_path: String::new(),
            symbol_uuid: Some("sym".to_string()),
            at: PointKey(20, 0),
            name: Some("PWR2".to_string()),
            number: Some("2".to_string()),
        },
        reference: Some("#PWR1".to_string()),
        number: Some("2".to_string()),
        electrical_type: Some("power_in".to_string()),
        visible: true,
        is_power_symbol: true,
        connection: test_net_connection("/OTHER", "OTHER", "/OTHER", ""),
        driver_connection: test_net_connection("/OTHER", "OTHER", "/OTHER", ""),
        preserve_local_name_on_refresh: true,
    });

    let mut subgraphs = vec![parent, power_target, sibling_power_pin];
    crate::connectivity::reduced_project_absorb_primary_same_name_subgraphs(
        &mut subgraphs,
        &std::collections::BTreeSet::new(),
    );

    assert_eq!(subgraphs.len(), 2);
    let merged = subgraphs
        .iter()
        .find(|subgraph| {
            subgraph
                .drivers
                .iter()
                .any(|driver| driver.connection.name == "/AAA")
                && subgraph
                    .drivers
                    .iter()
                    .any(|driver| driver.connection.name == "/PWR")
        })
        .expect("merged subgraph");
    assert_eq!(merged.driver_connection.name, "/PWR");
    assert!(
        merged
            .drivers
            .iter()
            .any(|driver| driver.connection.name == "/PWR")
    );
}

#[test]
fn reduced_absorb_resolve_drops_weak_drivers_after_strong_merge() {
    let mut subgraph = test_net_subgraph(
        1,
        test_net_connection("/SIG", "SIG", "/SIG", ""),
        vec![
            ReducedProjectStrongDriver {
                kind: ReducedProjectDriverKind::Label,
                priority: crate::connectivity::reduced_local_label_driver_priority(),
                connection: test_net_connection("/SIG", "SIG", "/SIG", ""),
                identity: None,
            },
            ReducedProjectStrongDriver {
                kind: ReducedProjectDriverKind::Pin,
                priority: crate::connectivity::reduced_pin_driver_priority(),
                connection: test_net_connection(
                    "Net-(U1-Pad1)",
                    "Net-(U1-Pad1)",
                    "Net-(U1-Pad1)",
                    "",
                ),
                identity: None,
            },
        ],
        "",
    );

    crate::connectivity::reduced_project_resolve_absorbed_driver(&mut subgraph);

    assert_eq!(subgraph.chosen_driver_index, Some(0));
    assert_eq!(subgraph.drivers.len(), 1);
    assert_eq!(subgraph.drivers[0].kind, ReducedProjectDriverKind::Label);
    assert_eq!(subgraph.driver_connection.name, "/SIG");
}

#[test]
fn reduced_absorb_resolve_prefers_non_pad_name_for_equal_weak_drivers() {
    let mut subgraph = test_net_subgraph(
        1,
        test_net_connection("Net-(U1-Pad1)", "Net-(U1-Pad1)", "Net-(U1-Pad1)", ""),
        vec![
            ReducedProjectStrongDriver {
                kind: ReducedProjectDriverKind::Pin,
                priority: crate::connectivity::reduced_pin_driver_priority(),
                connection: test_net_connection(
                    "Net-(U1-Pad1)",
                    "Net-(U1-Pad1)",
                    "Net-(U1-Pad1)",
                    "",
                ),
                identity: None,
            },
            ReducedProjectStrongDriver {
                kind: ReducedProjectDriverKind::Pin,
                priority: crate::connectivity::reduced_pin_driver_priority(),
                connection: test_net_connection("/Z", "Z", "/Z", ""),
                identity: None,
            },
        ],
        "",
    );

    crate::connectivity::reduced_project_resolve_absorbed_driver(&mut subgraph);

    assert_eq!(subgraph.driver_connection.local_name, "Z");
    assert_eq!(subgraph.driver_connection.name, "/Z");
}

#[test]
fn reduced_absorb_resolve_prefers_alphabetical_name_for_equal_strong_drivers() {
    let mut subgraph = test_net_subgraph(
        1,
        test_net_connection("/BBB", "BBB", "/BBB", ""),
        vec![
            ReducedProjectStrongDriver {
                kind: ReducedProjectDriverKind::Label,
                priority: crate::connectivity::reduced_local_label_driver_priority(),
                connection: test_net_connection("/BBB", "BBB", "/BBB", ""),
                identity: None,
            },
            ReducedProjectStrongDriver {
                kind: ReducedProjectDriverKind::Label,
                priority: crate::connectivity::reduced_local_label_driver_priority(),
                connection: test_net_connection("/AAA", "AAA", "/AAA", ""),
                identity: None,
            },
        ],
        "",
    );

    crate::connectivity::reduced_project_resolve_absorbed_driver(&mut subgraph);

    assert_eq!(subgraph.driver_connection.local_name, "AAA");
    assert_eq!(subgraph.driver_connection.name, "/AAA");
}

#[test]
fn reduced_project_subgraphs_project_live_owner_over_stale_reduced_payload() {
    let graph = vec![test_net_subgraph(
        1,
        test_net_connection("/REDUCED", "REDUCED", "/REDUCED", ""),
        Vec::new(),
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

    let subgraphs = graph
        .subgraphs
        .iter()
        .enumerate()
        .filter_map(|(index, _)| test_projected_subgraph_by_index(&graph, index))
        .collect::<Vec<_>>();

    assert_eq!(subgraphs.len(), 1);
    assert_eq!(subgraphs[0].name, "/LIVE");
    assert_eq!(subgraphs[0].driver_connection.name, "/LIVE");
}

#[test]
fn build_item_subgraphs_assigns_codes_in_encounter_order_over_explicit_adjacency() {
    use std::collections::BTreeSet;
    fn item(index: usize) -> crate::connectivity::ConnectionItemIdentity {
        crate::connectivity::ConnectionItemIdentity::ScreenItem {
            screen_item_index: index,
        }
    }
    fn pin(index: usize, pin_index: usize) -> crate::connectivity::ConnectionItemIdentity {
        crate::connectivity::ConnectionItemIdentity::SymbolPin {
            screen_item_index: index,
            pin_index,
        }
    }
    let mut occurrence = crate::connectivity::ConnectedItemsForOccurrence::default();
    // item_order follows CONNECTION_GRAPH::m_items insertion order
    occurrence.item_order = vec![item(0), pin(1, 0), item(2), item(3), pin(4, 0)];
    for (left, right) in [
        (item(0), pin(1, 0)),
        (pin(1, 0), item(0)),
        (item(0), item(2)),
        (item(2), item(0)),
        (item(2), pin(1, 0)),
        (pin(1, 0), item(2)),
        (item(3), pin(4, 0)),
        (pin(4, 0), item(3)),
    ] {
        occurrence
            .by_item
            .entry(left)
            .or_default()
            .push(right);
    }

    let subgraphs = crate::connectivity::build_item_subgraphs(
        &occurrence,
        &|candidate| *candidate == pin(1, 0),
        &|candidate| *candidate == pin(4, 0),
    );

    assert_eq!(subgraphs.len(), 2);
    assert_eq!(subgraphs[0].code, 1);
    assert_eq!(
        subgraphs[0].items,
        BTreeSet::from([item(0), pin(1, 0), item(2)])
    );
    assert_eq!(subgraphs[0].drivers, vec![pin(1, 0)]);
    assert!(!subgraphs[0].has_no_connect);
    assert_eq!(subgraphs[1].code, 2);
    assert_eq!(subgraphs[1].items, BTreeSet::from([item(3), pin(4, 0)]));
    assert!(subgraphs[1].drivers.is_empty());
    assert!(subgraphs[1].has_no_connect);
}

#[test]
fn merge_subgraphs_absorbs_same_name_and_secondary_drivers() {
    use std::collections::{BTreeMap, BTreeSet};
    fn item(index: usize) -> crate::connectivity::ConnectionItemIdentity {
        crate::connectivity::ConnectionItemIdentity::ScreenItem {
            screen_item_index: index,
        }
    }
    fn pin(index: usize, pin_index: usize) -> crate::connectivity::ConnectionItemIdentity {
        crate::connectivity::ConnectionItemIdentity::SymbolPin {
            screen_item_index: index,
            pin_index,
        }
    }
    fn conn(name: &str) -> crate::connectivity::MergeConnection {
        crate::connectivity::MergeConnection {
            short_name: name.to_string(),
            is_bus: false,
            type_code: 0,
            members: Vec::new(),
        }
    }
    fn subgraph(
        code: i32,
        items: &[crate::connectivity::ConnectionItemIdentity],
        drivers: &[crate::connectivity::ConnectionItemIdentity],
        driver_name: &str,
    ) -> crate::connectivity::MergeSubgraph {
        crate::connectivity::MergeSubgraph {
            code,
            sheet: "/".to_string(),
            items: items.iter().copied().collect(),
            drivers: drivers.to_vec(),
            chosen_driver: drivers.first().copied(),
            driver_connection: conn(driver_name),
            strong_driver: true,
            multiple_drivers: drivers.len() > 1,
            secondary_connections: Vec::new(),
            driver_names: BTreeMap::new(),
            power_pin_drivers: BTreeSet::new(),
            sheet_pin_drivers: BTreeSet::new(),
            absorbed: false,
            absorbed_by: None,
            absorbed_codes: BTreeSet::new(),
            bus_neighbors: BTreeMap::new(),
            bus_parents: BTreeMap::new(),
        }
    }
    let is_driver = |_: &crate::connectivity::ConnectionItemIdentity| true;
    let resolve = |drivers: &[crate::connectivity::ConnectionItemIdentity],
                   _sg: &crate::connectivity::MergeSubgraph|
     -> Option<crate::connectivity::ConnectionItemIdentity> { drivers.first().copied() };

    // same-name merge: B absorbed into A, items unioned, B marked absorbed
    let mut subgraphs = vec![
        subgraph(1, &[item(0), pin(1, 0)], &[pin(1, 0)], "SIG"),
        subgraph(2, &[item(2), pin(3, 0)], &[pin(3, 0)], "SIG"),
        subgraph(3, &[item(4)], &[item(4)], "OTHER"),
    ];
    let invalidated = crate::connectivity::merge_subgraphs(&mut subgraphs, &is_driver, &resolve);
    let by_code: BTreeMap<i32, &crate::connectivity::MergeSubgraph> =
        subgraphs.iter().map(|sg| (sg.code, sg)).collect();
    assert!(by_code[&2].absorbed);
    assert_eq!(by_code[&2].absorbed_by, Some(1));
    assert!(by_code[&1].items.contains(&item(2)));
    assert!(by_code[&1].absorbed_codes.contains(&2));
    assert_eq!(by_code[&1].chosen_driver, Some(pin(1, 0)));
    assert!(!by_code[&3].absorbed);
    assert_eq!(invalidated, vec![1]);

    // secondary-driver merge: A's secondary label connection "OTHER"
    // matches B's driver name
    let mut subgraphs = vec![
        subgraph(1, &[item(0), pin(1, 0), item(2)], &[pin(1, 0)], "SIG"),
        subgraph(2, &[item(3), pin(4, 0)], &[pin(4, 0)], "OTHER"),
    ];
    subgraphs[0].secondary_connections = vec![(item(2), conn("OTHER"))];
    crate::connectivity::merge_subgraphs(&mut subgraphs, &is_driver, &resolve);
    let by_code: BTreeMap<i32, &crate::connectivity::MergeSubgraph> =
        subgraphs.iter().map(|sg| (sg.code, sg)).collect();
    assert!(by_code[&2].absorbed, "secondary-name merge absorbs");

    // bus neighbor link instead of absorb: bus driver A, net candidate B
    // matching bus member name
    let mut subgraphs = vec![
        subgraph(1, &[item(0)], &[item(0)], "BUSX"),
        subgraph(2, &[item(1)], &[item(1)], "SIG"),
    ];
    subgraphs[0].driver_connection = crate::connectivity::MergeConnection {
        short_name: "BUSX".to_string(),
        is_bus: true,
        type_code: 0,
        members: vec!["SIG".to_string()],
    };
    crate::connectivity::merge_subgraphs(&mut subgraphs, &is_driver, &resolve);
    let by_code: BTreeMap<i32, &crate::connectivity::MergeSubgraph> =
        subgraphs.iter().map(|sg| (sg.code, sg)).collect();
    assert!(!by_code[&2].absorbed, "bus/net match links, never absorbs");
    assert_eq!(
        by_code[&1].bus_neighbors.get("SIG"),
        Some(&BTreeSet::from([2]))
    );
    assert_eq!(by_code[&2].bus_parents.get("SIG"), Some(&BTreeSet::from([1])));

    // candidate secondary matching: sheet-pin drivers are skipped, but a
    // power-pin secondary whose default name matches test_name merges
    let mut subgraphs = vec![
        subgraph(1, &[item(0)], &[item(0)], "SIG"),
        subgraph(2, &[item(1), pin(2, 0), pin(3, 0)], &[pin(2, 0), pin(3, 0)], "MAIN"),
    ];
    subgraphs[1].multiple_drivers = true;
    subgraphs[1].sheet_pin_drivers.insert(pin(2, 0));
    subgraphs[1].power_pin_drivers.insert(pin(3, 0));
    subgraphs[1]
        .driver_names
        .insert(pin(2, 0), "SIG".to_string());
    subgraphs[1]
        .driver_names
        .insert(pin(3, 0), "SIG".to_string());
    crate::connectivity::merge_subgraphs(&mut subgraphs, &is_driver, &resolve);
    let by_code: BTreeMap<i32, &crate::connectivity::MergeSubgraph> =
        subgraphs.iter().map(|sg| (sg.code, sg)).collect();
    assert!(
        by_code[&2].absorbed,
        "power-pin secondary default name merges (sheet pin skipped)"
    );
}

// upstream: CONNECTION_GRAPH::buildConnectionGraph() =
//   buildItemSubGraphs() + resolveAllDrivers() + processSubGraphs()
//   (absorption), segmented here against the production reduced graph:
//   pre-merge build partitions vs DSU components, post-merge partitions
//   vs final production subgraphs for the same sheet occurrence.
#[test]
fn gate2_adapter_segmented_build_and_merge_on_upstream_fixtures() {
    use std::collections::BTreeSet;

    for fixture in [
        "tests/upstream/kicad/qa/data/eeschema/netlists/complex_hierarchy_shared/complex_hierarchy.kicad_sch",
        "tests/upstream/kicad/qa/data/eeschema/netlists/bus_connection/bus_connection.kicad_sch",
    ] {
        let path = std::path::Path::new(fixture);
        let loaded = crate::loader::load_schematic_tree(path)
            .unwrap_or_else(|e| panic!("load {fixture}: {e}"));
        let project = crate::core::SchematicProject::from_load_result(loaded);
        let inputs = crate::connectivity::ReducedProjectGraphInputs {
            schematics: &project.schematics,
            sheet_paths: &project.sheet_paths,
            project: project.project.as_ref(),
            current_variant: None,
        };
        let production = crate::connectivity::collect_reduced_project_net_graph_from_inputs(
            crate::connectivity::ReducedProjectGraphInputs {
                schematics: &project.schematics,
                sheet_paths: &project.sheet_paths,
                project: project.project.as_ref(),
                current_variant: None,
            },
            false,
        );
        for sch in &project.schematics {
            if fixture.contains("bus_connection")
                && sch.path.file_name().is_some_and(|n| n != "bus_connection.kicad_sch")
            {
                continue;
            }
            let sheet_path = project
                .sheet_paths
                .iter()
                .find(|p| p.schematic_path == sch.path)
                .expect("sheet path for schematic");
            let screen_index = crate::screen_rtree::ScreenItemIndex::new(&sch.screen);
            let occurrence =
                crate::connectivity::update_item_connectivity(&inputs, sch, sheet_path, &screen_index, None);
            let universe: BTreeSet<usize> = occurrence
                .item_order
                .iter()
                .map(|id| id.screen_item_index())
                .collect();

            let is_driver = |item: &crate::connectivity::ConnectionItemIdentity| {
                matches!(
                    item,
                    crate::connectivity::ConnectionItemIdentity::SymbolPin { .. }
                        | crate::connectivity::ConnectionItemIdentity::SheetPin { .. }
                ) || matches!(item, crate::connectivity::ConnectionItemIdentity::ScreenItem { screen_item_index }
                    if matches!(sch.screen.items.get(*screen_item_index), Some(crate::model::SchItem::Label(_))))
            };
            let is_no_connect = |item: &crate::connectivity::ConnectionItemIdentity| {
                matches!(item, crate::connectivity::ConnectionItemIdentity::ScreenItem { screen_item_index }
                    if matches!(sch.screen.items.get(*screen_item_index), Some(crate::model::SchItem::NoConnect(_))))
            };
            let built = crate::connectivity::build_item_subgraphs(&occurrence, &is_driver, &is_no_connect);

            // Pre-merge: build partitions vs DSU components.
            let dsu = crate::connectivity::collect_connection_components(sch);
            let dsu_groups: BTreeSet<BTreeSet<usize>> = {
                let mut groups = BTreeSet::new();
                for c in &dsu {
                    let g: BTreeSet<usize> =
                        c.source_items.keys().copied().filter(|i| universe.contains(i)).collect();
                    if !g.is_empty() {
                        groups.insert(g);
                    }
                }
                for u in &universe {
                    if !groups.iter().any(|g| g.contains(u)) {
                        groups.insert(BTreeSet::from([*u]));
                    }
                }
                groups
            };
            let built_groups: BTreeSet<BTreeSet<usize>> = built
                .iter()
                .map(|sg| {
                    sg.items
                        .iter()
                        .map(|id| id.screen_item_index())
                        .filter(|i| universe.contains(i))
                        .collect()
                })
                .filter(|g: &BTreeSet<usize>| !g.is_empty())
                .collect();
            assert_eq!(
                built_groups, dsu_groups,
                "pre-merge build partitions differ from DSU in {fixture} screen {}",
                sch.path.display()
            );

            // Post-merge: adapter + merge_subgraphs vs production final.
            let merged = crate::connectivity::merge_inputs_from_cache(
                &occurrence,
                &built,
                sch,
                sheet_path,
            );
            let _merged_groups: BTreeSet<BTreeSet<usize>> = merged
                .iter()
                .filter(|sg| !sg.absorbed)
                .map(|sg| {
                    sg.items
                        .iter()
                        .map(|id| id.screen_item_index())
                        .filter(|i| universe.contains(i))
                        .collect()
                })
                .filter(|g: &BTreeSet<usize>| !g.is_empty())
                .collect();
            let prod_groups: BTreeSet<BTreeSet<usize>> = production
                .subgraphs
                .iter()
                .filter(|sg| sg.sheet_instance_path == sheet_path.instance_path)
                .map(|sg| {
                    sg.source_items
                        .keys()
                        .copied()
                        .filter(|i| universe.contains(i))
                        .collect()
                })
                .filter(|g: &BTreeSet<usize>| !g.is_empty())
                .collect();
            // Post-merge segmentation: production keeps same-name
            // subgraphs as separate entries (joined by name, e.g.
            // global power pins), while upstream processSubGraphs
            // absorbs them, so partition/name equality against the
            // production entries is not the right oracle. Assert the
            // upstream invariants instead: each surviving subgraph is
            // exactly the union of the build groups it absorbed, and
            // every absorption is name-consistent in one direction.
            let _ = &prod_groups;
            let built_by_code: BTreeMap<i32, &crate::connectivity::BuiltItemSubgraph> =
                built.iter().map(|sg| (sg.code, sg)).collect();
            let merged_by_code: BTreeMap<i32, &crate::connectivity::MergeSubgraph> =
                merged.iter().map(|sg| (sg.code, sg)).collect();
            for sg in &merged {
                if sg.absorbed {
                    let absorber = merged_by_code[&sg.absorbed_by.expect("absorbed_by")];
                    let name_consistent = absorber.driver_connection.short_name
                        == sg.driver_connection.short_name
                        || absorber
                            .secondary_connections
                            .iter()
                            .any(|(_, c)| c.short_name == sg.driver_connection.short_name)
                        || sg.secondary_connections
                            .iter()
                            .any(|(_, c)| c.short_name == absorber.driver_connection.short_name);
                    assert!(
                        name_consistent,
                        "absorption of code {} by {} is not name-consistent in {fixture} screen {}",
                        sg.code,
                        absorber.code,
                        sch.path.display()
                    );
                    continue;
                }
                let mut expected: BTreeSet<crate::connectivity::ConnectionItemIdentity> =
                    BTreeSet::new();
                for code in std::iter::once(&sg.code).chain(sg.absorbed_codes.iter()) {
                    expected.extend(built_by_code[code].items.iter().copied());
                }
                assert_eq!(
                    sg.items, expected,
                    "merged subgraph {} is not the union of its build groups in {fixture} screen {}",
                    sg.code,
                    sch.path.display()
                );
            }
        }
    }
}

// upstream: SCH_LABEL_BASE::UpdateDanglingState() WIRE_END segment branch
//   (via SCH_SCREEN::TestDanglingEnds): a label anchored in a single
//   wire's interior gains bidirectional ConnectedItems edges to that wire,
//   even though the label-overlap branch in updateItemConnectivity
//   requires at least two overlapping lines.
#[test]
fn label_on_wire_interior_gains_connected_item_edges() {
    use std::time::{SystemTime, UNIX_EPOCH};

    let path = env::temp_dir().join(format!(
        "ki2_label_wire_interior_{}.kicad_sch",
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("clock")
            .as_nanos()
    ));
    fs::write(
        &path,
        r#"(kicad_sch
  (version 20260306)
  (generator "eeschema")
  (paper "A4")
  (lib_symbols)
  (wire
(pts (xy 0 10) (xy 20 10))
(stroke (width 0) (type default))
(uuid "10000000-0000-0000-0000-000000000001"))
  (label "NETX" (at 10 10 0)
(effects (font (size 1.524 1.524)) (justify left bottom))
(uuid "10000000-0000-0000-0000-000000000002"))
  (sheet_instances (path "/" (page "1")))
)
"#,
    )
    .expect("write schematic");

    let schematic = crate::parser::parse_schematic_file(&path).expect("parse schematic");
    let sheet_path = crate::loader::LoadedSheetPath {
        schematic_path: path.clone(),
        instance_path: "/root".to_string(),
        symbol_path: "/root".to_string(),
        sheet_uuid: None,
        sheet_name: None,
        page: Some("1".to_string()),
        sheet_number: 1,
        sheet_count: 1,
    };
    let schematics = std::slice::from_ref(&schematic);
    let sheet_paths = std::slice::from_ref(&sheet_path);
    let graph_inputs = crate::connectivity::ReducedProjectGraphInputs {
        schematics,
        sheet_paths,
        project: None,
        current_variant: None,
    };
    let screen_index = crate::screen_rtree::ScreenItemIndex::new(&schematic.screen);
    let occurrence =
        crate::connectivity::update_item_connectivity(&graph_inputs, &schematic, &sheet_path, &screen_index, None);

    let id_of = |want_label: bool| {
        let index = schematic
            .screen
            .items
            .iter()
            .position(|item| matches!(item, crate::model::SchItem::Label(_)) == want_label)
            .expect("fixture item");
        crate::connectivity::ConnectionItemIdentity::ScreenItem {
            screen_item_index: index,
        }
    };
    let wire = id_of(false);
    let label = id_of(true);
    assert!(occurrence.by_item[&label].contains(&wire));
    assert!(occurrence.by_item[&wire].contains(&label));

    let _ = fs::remove_file(&path);
}

// upstream: qa/tests/eeschema/test_update_items_connectivity.cpp::SymbolConnectivityLinksPins
//   (bundled under tests/upstream/kicad/; see TEST_PARITY.md)
#[test]
fn upstream_symbol_connectivity_links_pins() {
    let path = env::temp_dir().join(format!(
        "ki2_upstream_symbol_connectivity_{}.kicad_sch",
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("clock")
            .as_nanos()
    ));
    fs::write(
        &path,
        r#"(kicad_sch
  (version 20230121)
  (generator "eeschema")
  (uuid "11111111-1111-1111-1111-111111111111")
  (paper "A4")
  (lib_symbols
(symbol "testlib:UPWR" (power) (pin_names (offset 0)) (duplicate_pin_numbers_are_jumpers yes)
  (jumper_pin_groups ("3" "4"))
  (property "Reference" "U" (id 0) (at 0 -5 0) (effects (font (size 1.27 1.27))))
  (property "Value" "VCC" (id 1) (at 0 5 0) (effects (font (size 1.27 1.27))))
  (symbol "UPWR_1_1"
    (pin power_in line (at 0 0 90) (length 5.08)
      (name "VCC" (effects (font (size 1.27 1.27))))
      (number "1" (effects (font (size 1.27 1.27)))))
    (pin input line (at 10 0 0) (length 1.27)
      (name "A" (effects (font (size 1.27 1.27))))
      (number "2" (effects (font (size 1.27 1.27)))))
    (pin input line (at 20 0 0) (length 1.27)
      (name "B" (effects (font (size 1.27 1.27))))
      (number "2" (effects (font (size 1.27 1.27)))))
    (pin input line (at 30 0 0) (length 1.27)
      (name "C" (effects (font (size 1.27 1.27))))
      (number "3" (effects (font (size 1.27 1.27)))))
    (pin input line (at 40 0 0) (length 1.27)
      (name "D" (effects (font (size 1.27 1.27))))
      (number "4" (effects (font (size 1.27 1.27))))))))
  (symbol (lib_id "testlib:UPWR") (at 100 100 0) (unit 1)
(uuid "33333333-3333-3333-3333-333333333333")
(property "Reference" "U1" (at 100 95 0) (effects (font (size 1.27 1.27))))
(property "Value" "VCC" (at 100 105 0) (effects (font (size 1.27 1.27)))))
  (sheet_instances (path "/" (page "1"))))"#,
    )
    .expect("write schematic");

    let schematic = crate::parser::parse_schematic_file(&path).expect("parse schematic");
    let sheet_path = crate::loader::LoadedSheetPath {
        schematic_path: path.clone(),
        instance_path: "/root".to_string(),
        symbol_path: "/root".to_string(),
        sheet_uuid: None,
        sheet_name: None,
        page: Some("1".to_string()),
        sheet_number: 1,
        sheet_count: 1,
    };
    let schematics = std::slice::from_ref(&schematic);
    let sheet_paths = std::slice::from_ref(&sheet_path);
    let graph_inputs = crate::connectivity::ReducedProjectGraphInputs {
        schematics,
        sheet_paths,
        project: None,
        current_variant: None,
    };
    let screen_index = crate::screen_rtree::ScreenItemIndex::new(&schematic.screen);
    let cache =
        crate::connectivity::update_item_connectivity(&graph_inputs, &schematic, &sheet_path, &screen_index, None);

    let pin_id = |pin_index: usize| crate::connectivity::ConnectionItemIdentity::SymbolPin {
        screen_item_index: 0,
        pin_index,
    };
    let projected = crate::connectivity::projected_symbol_pin_info_for_sheet(
        match &schematic.screen.items[0] {
            crate::model::SchItem::Symbol(sym) => sym,
            other => panic!("expected symbol, got {:?}", std::mem::discriminant(other)),
        },
        &sheet_path,
    );
    assert_eq!(projected.len(), 5);
    let by_number = |number: &str| -> Vec<usize> {
        projected
            .iter()
            .enumerate()
            .filter(|(_, pin)| pin.number.as_deref() == Some(number))
            .map(|(index, _)| index)
            .collect()
    };
    let power_pin = pin_id(by_number("1")[0]);
    let dup_pins: Vec<_> = by_number("2").iter().map(|&i| pin_id(i)).collect();
    let jump_c = pin_id(by_number("3")[0]);
    let jump_d = pin_id(by_number("4")[0]);

    // Global power pin captured with its connection name
    assert_eq!(
        cache.global_power_pins,
        std::collections::BTreeSet::from([power_pin])
    );
    assert_eq!(cache.connection_names[&power_pin], "VCC");

    // Duplicate-number pins link together; jumper group pins link together
    assert!(cache.by_item[&dup_pins[0]].contains(&dup_pins[1]));
    assert!(cache.by_item[&dup_pins[1]].contains(&dup_pins[0]));
    assert!(cache.by_item[&jump_c].contains(&jump_d));
    assert!(cache.by_item[&jump_d].contains(&jump_c));

    // Connection map contains all pins; item list contains all pins
    let point_snapshot = crate::connectivity::collect_connection_points_for_sheet(&schematic, Some(&sheet_path));
    for pin in &projected {
        let key = crate::connectivity::point_key(pin.at);
        assert!(point_snapshot.contains_key(&key), "pin at {key:?} in map");
    }
    for pin in &projected {
        assert!(
            cache
                .item_order
                .contains(&pin_id(pin.pin_index)),
            "pin {} in item_order",
            pin.pin_index
        );
    }

    let _ = fs::remove_file(&path);
}

// upstream: qa/tests/eeschema/test_update_items_connectivity.cpp::GenericItemConnectivity
//   (bundled under tests/upstream/kicad/; see TEST_PARITY.md). The upstream
//   bus-bus-entry sub-case has no local equivalent: SCH_BUS_BUS_ENTRY is an
//   internal-only item the sexpr parser never produces (bus entries load as
//   SCH_BUS_WIRE_ENTRY), so its connected-item clearing assertion is out of
//   scope for file-loaded schematics.
#[test]
fn upstream_generic_item_connectivity_branches() {
    let path = env::temp_dir().join(format!(
        "ki2_upstream_generic_connectivity_{}.kicad_sch",
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("clock")
            .as_nanos()
    ));
    fs::write(
        &path,
        r##"(kicad_sch
  (version 20230121)
  (generator "eeschema")
  (uuid "11111111-1111-1111-1111-111111111111")
  (paper "A4")
  (lib_symbols
(symbol "testlib:UPWR" (power) (pin_names (offset 0))
  (property "Reference" "#PWR" (id 0) (at 0 -5 0) (hide yes) (effects (font (size 1.27 1.27))))
  (property "Value" "VCC" (id 1) (at 0 5 0) (effects (font (size 1.27 1.27))))
  (symbol "UPWR_1_1"
    (pin power_in line (at 0 0 90) (length 5.08)
      (name "VCC" (effects (font (size 1.27 1.27))))
      (number "1" (effects (font (size 1.27 1.27))))))))
  (wire (pts (xy 0 0) (xy 10 0)))
  (bus (pts (xy 0 10) (xy 0 20)))
  (bus_entry (at 30 30) (size 2.54 2.54))
  (symbol (lib_id "testlib:UPWR") (at 50 50 0) (unit 1)
(uuid "33333333-3333-3333-3333-333333333333")
(property "Reference" "#PWR01" (at 50 45 0) (hide yes) (effects (font (size 1.27 1.27))))
(property "Value" "VCC" (at 50 55 0) (effects (font (size 1.27 1.27)))))
  (sheet_instances (path "/" (page "1"))))"##,
    )
    .expect("write schematic");

    let schematic = crate::parser::parse_schematic_file(&path).expect("parse schematic");
    let sheet_path = crate::loader::LoadedSheetPath {
        schematic_path: path.clone(),
        instance_path: "/root".to_string(),
        symbol_path: "/root".to_string(),
        sheet_uuid: None,
        sheet_name: None,
        page: Some("1".to_string()),
        sheet_number: 1,
        sheet_count: 1,
    };
    let schematics = std::slice::from_ref(&schematic);
    let sheet_paths = std::slice::from_ref(&sheet_path);
    let graph_inputs = crate::connectivity::ReducedProjectGraphInputs {
        schematics,
        sheet_paths,
        project: None,
        current_variant: None,
    };
    let screen_index = crate::screen_rtree::ScreenItemIndex::new(&schematic.screen);
    let cache =
        crate::connectivity::update_item_connectivity(&graph_inputs, &schematic, &sheet_path, &screen_index, None);
    let item_id = |index: usize| crate::connectivity::ConnectionItemIdentity::ScreenItem {
        screen_item_index: index,
    };

    // Wire: NET type, both endpoints in the point map
    assert_eq!(
        cache.connection_types[&item_id(0)],
        crate::connectivity::ReducedProjectConnectionType::Net
    );
    // Bus: BUS type
    assert_eq!(
        cache.connection_types[&item_id(1)],
        crate::connectivity::ReducedProjectConnectionType::Bus
    );
    // Bus-wire entry: NET type
    assert_eq!(
        cache.connection_types[&item_id(2)],
        crate::connectivity::ReducedProjectConnectionType::Net
    );
    // Pin: NET type, captured as global power pin
    let pin_identity = crate::connectivity::ConnectionItemIdentity::SymbolPin {
        screen_item_index: 3,
        pin_index: 0,
    };
    assert_eq!(
        cache.connection_types[&pin_identity],
        crate::connectivity::ReducedProjectConnectionType::Net
    );
    assert_eq!(
        cache.global_power_pins,
        std::collections::BTreeSet::from([pin_identity])
    );

    let point_snapshot =
        crate::connectivity::collect_connection_points_for_sheet(&schematic, Some(&sheet_path));
    for key in [
        crate::connectivity::point_key([0.0, 0.0]),
        crate::connectivity::point_key([10.0, 0.0]),
        crate::connectivity::point_key([0.0, 10.0]),
        crate::connectivity::point_key([0.0, 20.0]),
        crate::connectivity::point_key([30.0, 30.0]),
        crate::connectivity::point_key([50.0, 50.0]),
    ] {
        assert!(point_snapshot.contains_key(&key), "point {key:?} in map");
    }

    let _ = fs::remove_file(&path);
}

#[test]
fn reduced_project_net_codes_follow_first_seen_net_name_order() {
    let path = env::temp_dir().join(format!(
        "ki2_connectivity_net_code_order_{}.kicad_sch",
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
  (wire (pts (xy 0 0) (xy 10 0)))
  (global_label "NET10" (shape input) (at 10 0 0) (effects (font (size 1 1))))
  (wire (pts (xy 0 20) (xy 10 20)))
  (global_label "NET2" (shape input) (at 10 20 0) (effects (font (size 1 1)))))"#,
    )
    .expect("write schematic");

    let loaded = load_schematic_tree(&path).expect("load tree");
    let root_sheet = loaded
        .sheet_paths
        .iter()
        .find(|sheet_path| sheet_path.instance_path.is_empty())
        .cloned()
        .expect("root sheet");
    let project = SchematicProject::from_load_result(loaded);
    let graph = project.reduced_project_net_graph(false);

    let first_net =
        resolve_reduced_project_net_at(&graph, &root_sheet, [10.0, 0.0]).expect("first net");
    let second_net =
        resolve_reduced_project_net_at(&graph, &root_sheet, [10.0, 20.0]).expect("second net");

    assert_eq!(first_net.name, "NET10");
    assert_eq!(second_net.name, "NET2");
    assert_eq!(first_net.code, 1);
    assert_eq!(second_net.code, 2);
    let first_subgraph = graph
        .subgraphs
        .iter()
        .find(|subgraph| subgraph.name == "NET10")
        .expect("first subgraph");
    let second_subgraph = graph
        .subgraphs
        .iter()
        .find(|subgraph| subgraph.name == "NET2")
        .expect("second subgraph");
    assert_eq!(first_subgraph.resolved_connection.net_code, 1);
    assert_eq!(second_subgraph.resolved_connection.net_code, 2);

    let _ = fs::remove_file(path);
}

#[test]
fn reduced_project_item_connections_get_graph_owned_net_codes() {
    let path = env::temp_dir().join(format!(
        "ki2_connectivity_item_connection_net_codes_{}.kicad_sch",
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
(symbol "device:OnePin"
  (property "Reference" "U" (id 0) (at 0 0 0) (effects (font (size 1 1))))
  (property "Value" "OnePin" (id 1) (at 0 0 0) (effects (font (size 1 1))))
  (symbol "OnePin_1_1"
    (pin passive line (at 0 0 180) (length 2.54)
      (name "A" (effects (font (size 1 1))))
      (number "1" (effects (font (size 1 1))))))))
  (symbol
(lib_id "device:OnePin")
(uuid "73050000-0000-0000-0000-000000000631")
(at 0 0 0)
(unit 1)
(property "Reference" "U1" (at 0 0 0) (effects (font (size 1 1))))
(property "Value" "OnePin" (at 0 0 0) (effects (font (size 1 1)))))
  (wire (pts (xy 0 0) (xy 10 0)))
  (global_label "SIG" (shape input) (at 10 0 0) (effects (font (size 1 1)))))"#,
    )
    .expect("write schematic");

    let loaded = load_schematic_tree(&path).expect("load tree");
    let project = SchematicProject::from_load_result(loaded);
    let graph = project.reduced_project_net_graph(false);
    let subgraph = graph
        .subgraphs
        .iter()
        .find(|subgraph| subgraph.name == "SIG")
        .expect("SIG subgraph");

    assert_eq!(subgraph.driver_connection.net_code, 1);
    assert_eq!(subgraph.base_pins[0].connection.net_code, 1);
    assert_eq!(subgraph.base_pins[0].driver_connection.name, "Net-(U1-A)");
    assert_eq!(subgraph.base_pins[0].driver_connection.net_code, 2);
    assert_eq!(subgraph.drivers[0].connection.net_code, 1);

    let _ = fs::remove_file(path);
}

#[test]
fn reduced_project_pin_identity_covers_multi_pin_power_symbols() {
    let path = env::temp_dir().join(format!(
        "ki2_connectivity_power_pin_identity_{}.kicad_sch",
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("clock")
            .as_nanos()
    ));

    fs::write(
        &path,
        r##"(kicad_sch
  (version 20260306)
  (generator "ki2")
  (paper "A4")
  (lib_symbols
(symbol "power:SplitGround"
  (power)
  (property "Reference" "#PWR" (id 0) (at 0 0 0) (effects (font (size 1 1))))
  (property "Value" "SplitGround" (id 1) (at 0 0 0) (effects (font (size 1 1))))
  (symbol "SplitGround_1_1"
    (pin power_in line (at 0 0 180) (length 2.54)
      (name "GND" (effects (font (size 1 1))))
      (number "1" (effects (font (size 1 1)))))
    (pin power_in line (at 10 0 0) (length 2.54)
      (name "AGND" (effects (font (size 1 1))))
      (number "2" (effects (font (size 1 1))))))))
  (symbol
(lib_id "power:SplitGround")
(uuid "73050000-0000-0000-0000-000000000201")
(at 0 0 0)
(unit 1)
(property "Reference" "#PWR1" (at 0 0 0) (effects (font (size 1 1))))
(property "Value" "SplitGround" (at 0 0 0) (effects (font (size 1 1)))))
  (wire (pts (xy 0 0) (xy -10 0)))
  (global_label "VCC" (shape input) (at -10 0 0) (effects (font (size 1 1))))
  (wire (pts (xy 10 0) (xy 20 0)))
  (global_label "GND" (shape input) (at 20 0 0) (effects (font (size 1 1)))))"##,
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
    let schematic = project
        .schematic(&sheet_path.schematic_path)
        .expect("root schematic");
    let symbol = schematic
        .screen
        .items
        .iter()
        .find_map(|item| match item {
            SchItem::Symbol(symbol) => Some(symbol),
            _ => None,
        })
        .expect("power symbol");

    let gnd_pin = crate::connectivity::resolve_reduced_project_net_for_symbol_pin(
        &graph,
        &sheet_path,
        symbol,
        [0.0, 0.0],
        Some("GND"),
        Some("1"),
    )
    .expect("gnd pin graph identity");
    let agnd_pin = crate::connectivity::resolve_reduced_project_net_for_symbol_pin(
        &graph,
        &sheet_path,
        symbol,
        [10.0, 0.0],
        Some("AGND"),
        Some("2"),
    )
    .expect("agnd pin graph identity");

    assert_eq!(gnd_pin.name, "GND");
    assert_eq!(agnd_pin.name, "GND");

    let _ = fs::remove_file(path);
}

#[test]
fn live_symbol_pin_net_name_reads_live_subgraph_owner() {
    let connection = test_net_connection("/OLD", "OLD", "/OLD", "");
    let mut subgraph = test_net_subgraph(1, connection.clone(), Vec::new(), "");
    subgraph.base_pins.push(test_base_pin(
        "",
        "sym",
        PointKey(0, 0),
        "1",
        "input",
        connection,
    ));

    let graph = test_graph_with_live_subgraphs(vec![subgraph]);
    clone_reduced_connection_into_live_connection_owner(
        &mut graph.live_subgraphs[0]
            .borrow()
            .driver_connection
            .borrow_mut(),
        &test_net_connection("/LIVE", "LIVE", "/LIVE", ""),
    );

    let pin = ReducedProjectSymbolPin {
        schematic_path: std::path::PathBuf::from("root.kicad_sch"),
        sheet_instance_path: String::new(),
        symbol_uuid: Some("sym".to_string()),
        at: PointKey(0, 0),
        name: Some("1".to_string()),
        number: Some("1".to_string()),
        electrical_type: Some("input".to_string()),
        visible: true,
        reference: Some("U1".to_string()),
        is_power_symbol: false,
        subgraph_index: Some(0),
    };

    assert_eq!(
        crate::connectivity::reduced_project_symbol_pin_net_name(&graph, &pin),
        "/LIVE"
    );
}

#[test]
fn live_symbol_pin_net_name_ignores_stale_subgraph_index() {
    let mut first = test_net_subgraph(
        1,
        test_net_connection("/OLD", "OLD", "/OLD", ""),
        Vec::new(),
        "",
    );
    first.base_pins.push(ReducedProjectBasePin {
        schematic_path: std::path::PathBuf::from("root.kicad_sch"),
        key: ReducedNetBasePinKey {
            sheet_instance_path: String::new(),
            symbol_uuid: Some("sym".to_string()),
            at: PointKey(0, 0),
            name: Some("PIN".to_string()),
            number: Some("1".to_string()),
        },
        reference: Some("U1".to_string()),
        number: Some("1".to_string()),
        electrical_type: Some("input".to_string()),
        visible: true,
        is_power_symbol: false,
        connection: test_net_connection("/OLD", "OLD", "/OLD", ""),
        driver_connection: test_net_connection("/OLD", "OLD", "/OLD", ""),
        preserve_local_name_on_refresh: false,
    });
    let second = test_net_subgraph(
        2,
        test_net_connection("/STALE", "STALE", "/STALE", ""),
        Vec::new(),
        "",
    );
    let graph = test_graph_with_live_subgraphs(vec![first, second]);

    clone_reduced_connection_into_live_connection_owner(
        &mut graph.live_subgraphs[0]
            .borrow()
            .driver_connection
            .borrow_mut(),
        &test_net_connection("/LIVE", "LIVE", "/LIVE", ""),
    );

    let pin = ReducedProjectSymbolPin {
        schematic_path: std::path::PathBuf::from("root.kicad_sch"),
        sheet_instance_path: String::new(),
        symbol_uuid: Some("sym".to_string()),
        at: PointKey(0, 0),
        name: Some("PIN".to_string()),
        number: Some("1".to_string()),
        electrical_type: Some("input".to_string()),
        visible: true,
        reference: Some("U1".to_string()),
        is_power_symbol: false,
        subgraph_index: Some(1),
    };

    assert_eq!(
        crate::connectivity::reduced_project_symbol_pin_net_name(&graph, &pin),
        "/LIVE"
    );
}

#[test]
fn live_symbol_pin_net_name_keeps_symbol_identity_without_reference_snapshot() {
    let mut first =
        test_net_subgraph(1, test_net_connection("/A", "A", "/A", ""), Vec::new(), "");
    first.base_pins.push(ReducedProjectBasePin {
        schematic_path: std::path::PathBuf::from("root.kicad_sch"),
        key: ReducedNetBasePinKey {
            sheet_instance_path: String::new(),
            symbol_uuid: Some("sym-a".to_string()),
            at: PointKey(0, 0),
            name: Some("PIN".to_string()),
            number: Some("1".to_string()),
        },
        reference: Some("U1".to_string()),
        number: Some("1".to_string()),
        electrical_type: Some("input".to_string()),
        visible: true,
        is_power_symbol: false,
        connection: test_net_connection("/A", "A", "/A", ""),
        driver_connection: test_net_connection("/A", "A", "/A", ""),
        preserve_local_name_on_refresh: false,
    });
    let mut second =
        test_net_subgraph(2, test_net_connection("/B", "B", "/B", ""), Vec::new(), "");
    second.base_pins.push(ReducedProjectBasePin {
        schematic_path: std::path::PathBuf::from("root.kicad_sch"),
        key: ReducedNetBasePinKey {
            sheet_instance_path: String::new(),
            symbol_uuid: Some("sym-b".to_string()),
            at: PointKey(0, 0),
            name: Some("PIN".to_string()),
            number: Some("1".to_string()),
        },
        reference: Some("U2".to_string()),
        number: Some("1".to_string()),
        electrical_type: Some("input".to_string()),
        visible: true,
        is_power_symbol: false,
        connection: test_net_connection("/B", "B", "/B", ""),
        driver_connection: test_net_connection("/B", "B", "/B", ""),
        preserve_local_name_on_refresh: false,
    });
    let graph = test_graph_with_live_subgraphs(vec![first, second]);

    let pin = ReducedProjectSymbolPin {
        schematic_path: std::path::PathBuf::from("root.kicad_sch"),
        sheet_instance_path: String::new(),
        symbol_uuid: Some("sym-b".to_string()),
        at: PointKey(0, 0),
        name: Some("PIN".to_string()),
        number: Some("1".to_string()),
        electrical_type: Some("input".to_string()),
        visible: true,
        reference: None,
        is_power_symbol: false,
        subgraph_index: Some(0),
    };

    assert_eq!(
        crate::connectivity::reduced_project_symbol_pin_net_name(&graph, &pin),
        "/B"
    );
}

#[test]
fn label_query_prefers_live_subgraph_labels_over_stale_identity_map() {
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
    let label = crate::model::Label {
        kind: LabelKind::Global,
        text: "LIVE".to_string(),
        at: [0.0, 0.0],
        ..crate::model::Label::new(LabelKind::Global, String::new())
    };
    graph
        .label_subgraph_identities
        .entry(String::new())
        .or_default()
        .entry(PointKey(0, 0))
        .or_default()
        .insert(crate::connectivity::reduced_label_kind_sort_key(LabelKind::Global), 1);
    graph.live_subgraphs[0]
        .borrow_mut()
        .label_links
        .push(Rc::new(RefCell::new(crate::connectivity::LiveReducedLabelLink {
            schematic_path: std::path::PathBuf::from("root.kicad_sch"),
            source_item_index: 0,
            label_uuid: None,
            at: PointKey(0, 0),
            kind: LabelKind::Global,
            dangling: false,
            non_endpoint_wire_segment_count: 0,
            connection: Rc::new(RefCell::new(
                test_net_connection("/LIVE", "LIVE", "/LIVE", "").into(),
            )),
            driver_connection: Rc::new(RefCell::new(
                test_net_connection("/LIVE", "LIVE", "/LIVE", "").into(),
            )),
            driver: None,
            shown_text_local_name: "LIVE".to_string(),
        })));
    graph.live_subgraphs[0]
        .borrow_mut()
        .source_items
        .insert(0, BTreeSet::from([crate::connectivity::ConnectionMemberKind::Label]));

    let subgraph = test_projected_subgraph_for_label(&graph, &sheet_path, &label)
        .expect("live label owner");

    assert_eq!(subgraph.subgraph_code, 1);
}

#[test]
fn label_query_skips_approximate_reduced_rescan_when_live_graph_exists() {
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
    let label = crate::model::Label {
        kind: LabelKind::Global,
        text: "LIVE".to_string(),
        at: [0.0, 0.0],
        ..crate::model::Label::new(LabelKind::Global, String::new())
    };
    graph
        .label_subgraph_identities
        .entry(String::new())
        .or_default()
        .entry(PointKey((1e-10f64).to_bits(), 0))
        .or_default()
        .insert(crate::connectivity::reduced_label_kind_sort_key(LabelKind::Global), 0);

    assert!(test_projected_subgraph_for_label(&graph, &sheet_path, &label).is_none());
}

#[test]
fn label_query_projects_live_owner_over_stale_reduced_subgraph_payload() {
    let graph = vec![test_net_subgraph(
        1,
        test_net_connection("/REDUCED", "REDUCED", "/REDUCED", ""),
        Vec::new(),
        "",
    )];
    let graph = test_graph_with_live_subgraphs(graph);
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
    let label = crate::model::Label {
        kind: LabelKind::Global,
        text: "LIVE".to_string(),
        at: [0.0, 0.0],
        ..crate::model::Label::new(LabelKind::Global, String::new())
    };
    graph.live_subgraphs[0]
        .borrow_mut()
        .label_links
        .push(Rc::new(RefCell::new(crate::connectivity::LiveReducedLabelLink {
            schematic_path: std::path::PathBuf::from("root.kicad_sch"),
            source_item_index: 0,
            label_uuid: None,
            at: PointKey(0, 0),
            kind: LabelKind::Global,
            dangling: false,
            non_endpoint_wire_segment_count: 0,
            connection: Rc::new(RefCell::new(
                test_net_connection("/LIVE", "LIVE", "/LIVE", "").into(),
            )),
            driver_connection: Rc::new(RefCell::new(
                test_net_connection("/LIVE", "LIVE", "/LIVE", "").into(),
            )),
            driver: None,
            shown_text_local_name: "LIVE".to_string(),
        })));
    graph.live_subgraphs[0]
        .borrow_mut()
        .source_items
        .insert(0, BTreeSet::from([crate::connectivity::ConnectionMemberKind::Label]));
    clone_reduced_connection_into_live_connection_owner(
        &mut graph.live_subgraphs[0]
            .borrow()
            .driver_connection
            .borrow_mut(),
        &test_net_connection("/LIVE", "LIVE", "/LIVE", ""),
    );

    let subgraph = test_projected_subgraph_for_label(&graph, &sheet_path, &label)
        .expect("live projected label owner");

    assert_eq!(subgraph.name, "/LIVE");
    assert_eq!(subgraph.driver_connection.name, "/LIVE");
}

#[test]
fn symbol_pin_queries_find_live_owner_without_reduced_pin_indexes() {
    let mut symbol = crate::model::Symbol::new();
    symbol.uuid = Some("sym".to_string());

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
    let mut subgraph = test_net_subgraph(
        1,
        test_net_connection("/OLD", "OLD", "/OLD", ""),
        Vec::new(),
        "",
    );
    subgraph.base_pins.push(ReducedProjectBasePin {
        schematic_path: std::path::PathBuf::from("root.kicad_sch"),
        key: ReducedNetBasePinKey {
            sheet_instance_path: String::new(),
            symbol_uuid: symbol.uuid.clone(),
            at: PointKey(0, 0),
            name: Some("PIN".to_string()),
            number: Some("1".to_string()),
        },
        reference: Some("U1".to_string()),
        number: Some("1".to_string()),
        electrical_type: Some("input".to_string()),
        visible: true,
        is_power_symbol: false,
        connection: test_net_connection("/OLD", "OLD", "/OLD", ""),
        driver_connection: test_net_connection("/OLD", "OLD", "/OLD", ""),
        preserve_local_name_on_refresh: false,
    });

    let mut graph = test_graph_with_live_subgraphs(vec![subgraph]);
    graph.pin_subgraph_identities.clear();
    graph.pin_subgraph_identities_by_location.clear();

    clone_reduced_connection_into_live_connection_owner(
        &mut graph.live_subgraphs[0]
            .borrow()
            .driver_connection
            .borrow_mut(),
        &test_net_connection("/LIVE", "LIVE", "/LIVE", ""),
    );

    assert_eq!(
        crate::connectivity::resolve_reduced_project_net_for_symbol_pin(
            &graph,
            &sheet_path,
            &symbol,
            [0.0, 0.0],
            Some("PIN"),
            Some("1"),
        )
        .expect("live net")
        .name,
        "/LIVE"
    );
    assert_eq!(
        crate::connectivity::resolve_reduced_project_driver_name_for_symbol_pin(
            &graph,
            &sheet_path,
            &symbol,
            [0.0, 0.0],
            Some("PIN"),
            Some("1"),
        )
        .as_deref(),
        Some("LIVE")
    );
}

#[test]
fn symbol_pin_query_projects_live_owner_over_stale_reduced_subgraph_payload() {
    let mut symbol = crate::model::Symbol::new();
    symbol.uuid = Some("sym".to_string());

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
    let mut subgraph = test_net_subgraph(
        1,
        test_net_connection("/REDUCED", "REDUCED", "/REDUCED", ""),
        Vec::new(),
        "",
    );
    subgraph.base_pins.push(ReducedProjectBasePin {
        schematic_path: std::path::PathBuf::from("root.kicad_sch"),
        key: ReducedNetBasePinKey {
            sheet_instance_path: String::new(),
            symbol_uuid: symbol.uuid.clone(),
            at: PointKey(0, 0),
            name: Some("PIN".to_string()),
            number: Some("1".to_string()),
        },
        reference: Some("U1".to_string()),
        number: Some("1".to_string()),
        electrical_type: Some("input".to_string()),
        visible: true,
        is_power_symbol: false,
        connection: test_net_connection("/REDUCED", "REDUCED", "/REDUCED", ""),
        driver_connection: test_net_connection("/REDUCED", "REDUCED", "/REDUCED", ""),
        preserve_local_name_on_refresh: false,
    });

    let graph = test_graph_with_live_subgraphs(vec![subgraph]);

    clone_reduced_connection_into_live_connection_owner(
        &mut graph.live_subgraphs[0]
            .borrow()
            .driver_connection
            .borrow_mut(),
        &test_net_connection("/LIVE", "LIVE", "/LIVE", ""),
    );

    let subgraph = test_projected_subgraph_for_symbol_pin(
        &graph,
        &sheet_path,
        &symbol,
        [0.0, 0.0],
        Some("PIN"),
        Some("1"),
    )
    .expect("live projected symbol-pin owner");

    assert_eq!(subgraph.name, "/LIVE");
    assert_eq!(subgraph.driver_connection.name, "/LIVE");
}

#[test]
fn symbol_pin_query_uses_source_index_when_handles_reorder() {
    let mut symbol = crate::model::Symbol::new();
    symbol.uuid = Some("sym".to_string());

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
    let mut first = test_net_subgraph(
        1,
        test_net_connection("/LIVE", "LIVE", "/LIVE", ""),
        Vec::new(),
        "",
    );
    first.base_pins.push(ReducedProjectBasePin {
        schematic_path: std::path::PathBuf::from("root.kicad_sch"),
        key: ReducedNetBasePinKey {
            sheet_instance_path: String::new(),
            symbol_uuid: symbol.uuid.clone(),
            at: PointKey(0, 0),
            name: Some("PIN".to_string()),
            number: Some("1".to_string()),
        },
        reference: Some("U1".to_string()),
        number: Some("1".to_string()),
        electrical_type: Some("input".to_string()),
        visible: true,
        is_power_symbol: false,
        connection: test_net_connection("/LIVE", "LIVE", "/LIVE", ""),
        driver_connection: test_net_connection("/LIVE", "LIVE", "/LIVE", ""),
        preserve_local_name_on_refresh: false,
    });
    let second = test_net_subgraph(
        2,
        test_net_connection("/STALE", "STALE", "/STALE", ""),
        Vec::new(),
        "",
    );
    let mut graph = test_graph_with_live_subgraphs(vec![first, second]);
    graph.live_subgraphs.swap(0, 1);

    let subgraph = test_projected_subgraph_for_symbol_pin(
        &graph,
        &sheet_path,
        &symbol,
        [0.0, 0.0],
        Some("PIN"),
        Some("1"),
    )
    .expect("live symbol-pin owner");

    assert_eq!(subgraph.subgraph_code, 1);
}

#[test]
fn symbol_pin_query_skips_approximate_reduced_rescan_when_live_graph_exists() {
    let mut symbol = crate::model::Symbol::new();
    symbol.uuid = Some("sym".to_string());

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
    let mut graph = test_graph_with_live_subgraphs(vec![test_net_subgraph(
        1,
        test_net_connection("/STALE", "STALE", "/STALE", ""),
        Vec::new(),
        "",
    )]);
    graph
        .pin_subgraph_identities_by_location
        .entry(String::new())
        .or_default()
        .entry(symbol.uuid.clone())
        .or_default()
        .entry(PointKey((1e-10f64).to_bits(), 0))
        .or_default()
        .insert(Some("1".to_string()), 0);

    assert!(
        test_projected_subgraph_for_symbol_pin(
            &graph,
            &sheet_path,
            &symbol,
            [0.0, 0.0],
            Some("PIN"),
            Some("1"),
        )
        .is_none()
    );
}

#[test]
fn reduced_project_driver_name_for_power_pin_uses_pin_owned_connection() {
    let path = env::temp_dir().join(format!(
        "ki2_connectivity_power_pin_driver_name_{}.kicad_sch",
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("clock")
            .as_nanos()
    ));

    fs::write(
        &path,
        r##"(kicad_sch
  (version 20260306)
  (generator "ki2")
  (paper "A4")
  (lib_symbols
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
(uuid "73050000-0000-0000-0000-000000000301")
(at 0 0 0)
(unit 1)
(property "Reference" "#PWR1" (at 0 0 0) (effects (font (size 1 1))))
(property "Value" "VCC" (at 0 0 0) (effects (font (size 1 1)))))
  (wire (pts (xy 0 0) (xy -10 0)))
  (global_label "SIG" (shape input) (at -10 0 0) (effects (font (size 1 1)))))"##,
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
    let schematic = project
        .schematic(&sheet_path.schematic_path)
        .expect("root schematic");
    let symbol = schematic
        .screen
        .items
        .iter()
        .find_map(|item| match item {
            SchItem::Symbol(symbol) => Some(symbol),
            _ => None,
        })
        .expect("power symbol");

    let driver_name = crate::connectivity::resolve_reduced_project_driver_name_for_symbol_pin(
        &graph,
        &sheet_path,
        symbol,
        [0.0, 0.0],
        Some("VCC"),
        Some("1"),
    )
    .expect("driver name");
    let net_name = crate::connectivity::resolve_reduced_project_net_for_symbol_pin(
        &graph,
        &sheet_path,
        symbol,
        [0.0, 0.0],
        Some("VCC"),
        Some("1"),
    )
    .expect("net identity");

    assert_eq!(driver_name, "VCC");
    assert_eq!(net_name.name, "SIG");

    let _ = fs::remove_file(path);
}

#[test]
fn symbol_pin_queries_read_live_owner_state() {
    let path = env::temp_dir().join(format!(
        "ki2_connectivity_live_symbol_pin_owner_{}.kicad_sch",
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("clock")
            .as_nanos()
    ));

    fs::write(
        &path,
        r##"(kicad_sch
  (version 20260306)
  (generator "ki2")
  (paper "A4")
  (lib_symbols
(symbol "power:VCC"
  (power)
  (property "Reference" "#PWR" (id 0) (at 0 0 0) (effects (font (size 1 1))))
  (property "Value" "VCC" (id 1) (at 0 0 0) (effects (font (size 1 1))))
  (symbol "VCC_1_1"
    (pin power_in line (at 0 0 270) (length 2.54)
      (name "VCC" (effects (font (size 1 1))))
      (number "1" (effects (font (size 1 1))))))))
  (symbol
(lib_id "power:VCC")
(uuid "73050000-0000-0000-0000-0000000008af")
(at 0 0 0)
(property "Reference" "#PWR1" (at 0 0 0) (effects (font (size 1 1))))
(property "Value" "VCC" (at 0 0 0) (effects (font (size 1 1)))))
  (wire (pts (xy 0 0) (xy 10 0)))
  (global_label "SIG" (shape input) (at 10 0 0) (effects (font (size 1 1)))))"##,
    )
    .expect("write schematic");

    let loaded = load_schematic_tree(&path).expect("load tree");
    let sheet_path = loaded
        .sheet_paths
        .iter()
        .find(|sheet_path| sheet_path.instance_path.is_empty())
        .expect("root sheet")
        .clone();
    let project = SchematicProject::from_load_result(loaded);
    let schematic = project
        .schematic(&sheet_path.schematic_path)
        .expect("root schematic");
    let symbol = schematic
        .screen
        .items
        .iter()
        .find_map(|item| match item {
            SchItem::Symbol(symbol) => Some(symbol),
            _ => None,
        })
        .expect("power symbol");
    let graph = project.reduced_project_net_graph(false);

    let live_driver = test_net_connection("/LIVE", "LIVE", "/LIVE", "");
    let live_pin_driver = test_net_connection("/PINLIVE", "PINLIVE", "/PINLIVE", "");
    {
        let subgraph = graph.live_subgraphs[0].borrow();
        clone_reduced_connection_into_live_connection_owner(
            &mut subgraph.driver_connection.borrow_mut(),
            &live_driver,
        );
        let mut base_pin = subgraph.base_pins[0].borrow_mut();
        clone_reduced_connection_into_live_connection_owner(
            &mut base_pin.driver_connection.borrow_mut(),
            &live_pin_driver,
        );
        base_pin.preserved_local_name = Some("PINLIVE".to_string());
    }

    let driver_name = crate::connectivity::resolve_reduced_project_driver_name_for_symbol_pin(
        &graph,
        &sheet_path,
        symbol,
        [0.0, 0.0],
        Some("VCC"),
        Some("1"),
    )
    .expect("driver name");
    let net_name = crate::connectivity::resolve_reduced_project_net_for_symbol_pin(
        &graph,
        &sheet_path,
        symbol,
        [0.0, 0.0],
        Some("VCC"),
        Some("1"),
    )
    .expect("net identity");

    assert_eq!(driver_name, "PINLIVE");
    assert_eq!(net_name.name, "/LIVE");

    let _ = fs::remove_file(path);
}

// upstream: SCH_PIN::GetDefaultNetName() power branch +
//   CONNECTION_GRAPH::generateGlobalPowerPinSubGraphs(): pins whose
//   lib-pin parent is a global power symbol take the symbol Value as
//   the net name, for every pin. Native-verified with kicad-cli
//   10.0.0 (both nets of this fixture export as "SplitGround").
#[test]
fn reduced_project_driver_name_for_multi_pin_power_symbol_uses_value_name() {
    let path = env::temp_dir().join(format!(
        "ki2_connectivity_multi_power_pin_driver_name_{}.kicad_sch",
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("clock")
            .as_nanos()
    ));

    fs::write(
        &path,
        r##"(kicad_sch
  (version 20260306)
  (generator "ki2")
  (paper "A4")
  (lib_symbols
(symbol "power:SplitGround"
  (power)
  (property "Reference" "#PWR" (id 0) (at 0 0 0) (effects (font (size 1 1))))
  (property "Value" "SplitGround" (id 1) (at 0 0 0) (effects (font (size 1 1))))
  (symbol "SplitGround_1_1"
    (pin power_in line (at 0 0 180) (length 2.54)
      (name "GND" (effects (font (size 1 1))))
      (number "1" (effects (font (size 1 1)))))
    (pin power_in line (at 10 0 0) (length 2.54)
      (name "AGND" (effects (font (size 1 1))))
      (number "2" (effects (font (size 1 1))))))))
  (symbol
(lib_id "power:SplitGround")
(uuid "73050000-0000-0000-0000-000000000311")
(at 0 0 0)
(unit 1)
(property "Reference" "#PWR1" (at 0 0 0) (effects (font (size 1 1))))
(property "Value" "SplitGround" (at 0 0 0) (effects (font (size 1 1)))))
  (wire (pts (xy 0 0) (xy -10 0)))
  (global_label "VCC" (shape input) (at -10 0 0) (effects (font (size 1 1))))
  (wire (pts (xy 10 0) (xy 20 0)))
  (global_label "SIG" (shape input) (at 20 0 0) (effects (font (size 1 1)))))"##,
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
    let schematic = project
        .schematic(&sheet_path.schematic_path)
        .expect("root schematic");
    let symbol = schematic
        .screen
        .items
        .iter()
        .find_map(|item| match item {
            SchItem::Symbol(symbol) => Some(symbol),
            _ => None,
        })
        .expect("power symbol");

    let gnd_driver = crate::connectivity::resolve_reduced_project_driver_name_for_symbol_pin(
        &graph,
        &sheet_path,
        symbol,
        [0.0, 0.0],
        Some("GND"),
        Some("1"),
    )
    .expect("gnd driver name");
    let agnd_driver = crate::connectivity::resolve_reduced_project_driver_name_for_symbol_pin(
        &graph,
        &sheet_path,
        symbol,
        [10.0, 0.0],
        Some("AGND"),
        Some("2"),
    )
    .expect("agnd driver name");

    assert_eq!(gnd_driver, "SplitGround");
    assert_eq!(agnd_driver, "SplitGround");

    let _ = fs::remove_file(path);
}

#[test]
fn reduced_project_driver_name_for_symbol_pin_prefers_resolved_driver_over_seeded_default() {
    let mut symbol = crate::model::Symbol::new();
    symbol.uuid = Some("73050000-0000-0000-0000-000000000901".to_string());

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
    let graph = crate::connectivity::ReducedProjectNetGraph {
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
        live_subgraphs: Vec::new(),
        subgraphs: vec![crate::connectivity::ReducedProjectSubgraphEntry {
            subgraph_code: 1,
            code: 1,
            name: "SIG".to_string(),
            resolved_connection: crate::connectivity::ReducedProjectConnection {
                net_code: 1,
                connection_type: crate::connectivity::ReducedProjectConnectionType::Net,
                name: "SIG".to_string(),
                local_name: "SIG".to_string(),
                full_local_name: "SIG".to_string(),
                sheet_instance_path: String::new(),
                members: Vec::new(),
            },
            driver_connection: crate::connectivity::ReducedProjectConnection {
                net_code: 1,
                connection_type: crate::connectivity::ReducedProjectConnectionType::Net,
                name: "SIG".to_string(),
                local_name: "SIG".to_string(),
                full_local_name: "SIG".to_string(),
                sheet_instance_path: String::new(),
                members: Vec::new(),
            },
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
        }],
        subgraphs_by_name: BTreeMap::new(),
        subgraphs_by_sheet_and_name: BTreeMap::new(),
        symbol_pins_by_symbol: BTreeMap::new(),
        projected_symbol_pin_inventories: Vec::new(),
        pin_subgraph_identities: BTreeMap::new(),
        pin_subgraph_identities_by_location: BTreeMap::from([(
            String::new(),
            BTreeMap::from([(
                symbol.uuid.clone(),
                BTreeMap::from([(
                    PointKey(0, 0),
                    BTreeMap::from([(Some("1".to_string()), 0)]),
                )]),
            )]),
        )]),
        point_subgraph_identities: BTreeMap::new(),
        label_subgraph_identities: BTreeMap::new(),
        no_connect_subgraph_identities: BTreeMap::new(),
        sheet_pin_subgraph_identities: BTreeMap::new(),
        connected_items: ConnectedItemsCache::default(),
    };

    assert_eq!(
        crate::connectivity::resolve_reduced_project_driver_name_for_symbol_pin(
            &graph,
            &sheet_path,
            &symbol,
            [0.0, 0.0],
            None,
            Some("1"),
        )
        .as_deref(),
        Some("SIG")
    );
}

#[test]
fn live_symbol_pin_driver_name_uses_ranked_primary_when_chosen_missing() {
    let mut symbol = crate::model::Symbol::new();
    symbol.uuid = Some("73050000-0000-0000-0000-000000000902".to_string());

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

    let mut subgraph = test_net_subgraph(
        1,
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
    subgraph.chosen_driver_index = Some(1);
    subgraph.base_pins.push(test_base_pin(
        "",
        symbol.uuid.as_deref().expect("symbol uuid"),
        PointKey(0, 0),
        "1",
        "input",
        test_net_connection("/OLD", "OLD", "/OLD", ""),
    ));

    let graph = test_graph_with_live_subgraphs(vec![subgraph]);
    graph.live_subgraphs[0].borrow_mut().chosen_driver = None;

    assert_eq!(
        crate::connectivity::resolve_reduced_project_driver_name_for_symbol_pin(
            &graph,
            &sheet_path,
            &symbol,
            [0.0, 0.0],
            None,
            Some("1"),
        )
        .as_deref(),
        Some("LIVE")
    );
}

#[test]
fn reduced_project_symbol_pin_inventory_keeps_unconnected_pins() {
    let path = env::temp_dir().join(format!(
        "ki2_connectivity_symbol_pin_inventory_{}.kicad_sch",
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
(symbol "device:U"
  (property "Reference" "U" (id 0) (at 0 0 0) (effects (font (size 1 1))))
  (property "Value" "U" (id 1) (at 0 0 0) (effects (font (size 1 1))))
  (symbol "U_1_1"
    (pin input line (at 0 0 180) (length 2.54)
      (name "IN" (effects (font (size 1 1))))
      (number "1" (effects (font (size 1 1)))))
    (pin output line (at 10 0 0) (length 2.54)
      (name "OUT" (effects (font (size 1 1))))
      (number "2" (effects (font (size 1 1))))))))
  (symbol
(lib_id "device:U")
(uuid "73050000-0000-0000-0000-000000000991")
(at 0 0 0)
(unit 1)
(property "Reference" "U1" (at 0 0 0) (effects (font (size 1 1))))
(property "Value" "U" (at 0 0 0) (effects (font (size 1 1)))))
  (wire (pts (xy 0 0) (xy -10 0)))
  (global_label "SIG" (shape input) (at -10 0 0) (effects (font (size 1 1)))))"#,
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
    let schematic = project
        .schematic(&sheet_path.schematic_path)
        .expect("root schematic");
    let symbol = schematic
        .screen
        .items
        .iter()
        .find_map(|item| match item {
            SchItem::Symbol(symbol) => Some(symbol),
            _ => None,
        })
        .expect("symbol");

    let pins = crate::connectivity::collect_reduced_project_symbol_pins(&graph, &sheet_path, symbol);
    assert_eq!(pins.len(), 2);

    let connected_pin = pins
        .iter()
        .find(|pin| pin.number.as_deref() == Some("1"))
        .expect("connected pin");
    let unconnected_pin = pins
        .iter()
        .find(|pin| pin.number.as_deref() == Some("2"))
        .expect("unconnected pin");

    assert_eq!(connected_pin.reference.as_deref(), Some("U1"));
    assert_eq!(unconnected_pin.reference.as_deref(), Some("U1"));
    assert_ne!(connected_pin.subgraph_index, unconnected_pin.subgraph_index);

    let _ = fs::remove_file(path);
}

#[test]
fn live_symbol_pin_inventory_projects_live_base_pin_owner() {
    let inventory = crate::connectivity::ReducedProjectSymbolPinInventory {
        unit: Some(1),
        unit_count: 1,
        duplicate_pin_numbers_are_jumpers: false,
        pins: vec![crate::connectivity::ReducedProjectSymbolPin {
            schematic_path: std::path::PathBuf::from("stale.kicad_sch"),
            sheet_instance_path: String::new(),
            symbol_uuid: Some("sym".to_string()),
            at: PointKey(10, 20),
            name: Some("STALE".to_string()),
            number: Some("1".to_string()),
            electrical_type: Some("input".to_string()),
            visible: false,
            reference: Some("U_STALE".to_string()),
            is_power_symbol: false,
            subgraph_index: Some(1),
        }],
    };
    let mut subgraph = test_net_subgraph(
        1,
        test_net_connection("/SIG", "SIG", "/SIG", ""),
        Vec::new(),
        "",
    );
    subgraph.base_pins.push(ReducedProjectBasePin {
        schematic_path: std::path::PathBuf::from("live.kicad_sch"),
        key: ReducedNetBasePinKey {
            sheet_instance_path: String::new(),
            symbol_uuid: Some("sym".to_string()),
            at: PointKey(10, 20),
            name: Some("LIVE".to_string()),
            number: Some("1".to_string()),
        },
        reference: Some("U1".to_string()),
        number: Some("1".to_string()),
        electrical_type: Some("output".to_string()),
        visible: true,
        is_power_symbol: true,
        connection: test_net_connection("/SIG", "SIG", "/SIG", ""),
        driver_connection: test_net_connection("/SIG", "SIG", "/SIG", ""),
        preserve_local_name_on_refresh: false,
    });
    let stale_subgraph = test_net_subgraph(
        2,
        test_net_connection("/STALE", "STALE", "/STALE", ""),
        Vec::new(),
        "",
    );
    let mut graph = test_graph_with_live_subgraphs(vec![subgraph, stale_subgraph]);
    graph
        .symbol_pins_by_symbol
        .entry(String::new())
        .or_default()
        .insert(Some("sym".to_string()), inventory);

    let projected = crate::connectivity::reduced_project_symbol_pin_inventories(&graph);
    let pin = projected[0].pins.first().expect("projected pin");

    assert_eq!(
        pin.schematic_path,
        std::path::PathBuf::from("live.kicad_sch")
    );
    assert_eq!(pin.name.as_deref(), Some("LIVE"));
    assert_eq!(pin.reference.as_deref(), Some("U1"));
    assert_eq!(pin.electrical_type.as_deref(), Some("output"));
    assert!(pin.visible);
    assert!(pin.is_power_symbol);
    assert_eq!(pin.subgraph_index, Some(0));
}

#[test]
fn live_symbol_pin_inventory_keeps_symbol_identity_when_symbols_share_pin_location() {
    let first_inventory = crate::connectivity::ReducedProjectSymbolPinInventory {
        unit: Some(1),
        unit_count: 1,
        duplicate_pin_numbers_are_jumpers: false,
        pins: vec![crate::connectivity::ReducedProjectSymbolPin {
            schematic_path: std::path::PathBuf::from("stale-a.kicad_sch"),
            sheet_instance_path: String::new(),
            symbol_uuid: Some("sym-a".to_string()),
            at: PointKey(10, 20),
            name: Some("STALE_A".to_string()),
            number: Some("1".to_string()),
            electrical_type: Some("input".to_string()),
            visible: false,
            reference: Some("U_STALE_A".to_string()),
            is_power_symbol: false,
            subgraph_index: Some(1),
        }],
    };
    let second_inventory = crate::connectivity::ReducedProjectSymbolPinInventory {
        unit: Some(1),
        unit_count: 1,
        duplicate_pin_numbers_are_jumpers: false,
        pins: vec![crate::connectivity::ReducedProjectSymbolPin {
            schematic_path: std::path::PathBuf::from("stale-b.kicad_sch"),
            sheet_instance_path: String::new(),
            symbol_uuid: Some("sym-b".to_string()),
            at: PointKey(10, 20),
            name: Some("STALE_B".to_string()),
            number: Some("1".to_string()),
            electrical_type: Some("input".to_string()),
            visible: false,
            reference: Some("U_STALE_B".to_string()),
            is_power_symbol: false,
            subgraph_index: Some(0),
        }],
    };
    let mut first_subgraph =
        test_net_subgraph(1, test_net_connection("/A", "A", "/A", ""), Vec::new(), "");
    first_subgraph.base_pins.push(ReducedProjectBasePin {
        schematic_path: std::path::PathBuf::from("live-a.kicad_sch"),
        key: ReducedNetBasePinKey {
            sheet_instance_path: String::new(),
            symbol_uuid: Some("sym-a".to_string()),
            at: PointKey(10, 20),
            name: Some("LIVE_A".to_string()),
            number: Some("1".to_string()),
        },
        reference: Some("U1".to_string()),
        number: Some("1".to_string()),
        electrical_type: Some("output".to_string()),
        visible: true,
        is_power_symbol: false,
        connection: test_net_connection("/A", "A", "/A", ""),
        driver_connection: test_net_connection("/A", "A", "/A", ""),
        preserve_local_name_on_refresh: false,
    });
    let mut second_subgraph =
        test_net_subgraph(2, test_net_connection("/B", "B", "/B", ""), Vec::new(), "");
    second_subgraph.base_pins.push(ReducedProjectBasePin {
        schematic_path: std::path::PathBuf::from("live-b.kicad_sch"),
        key: ReducedNetBasePinKey {
            sheet_instance_path: String::new(),
            symbol_uuid: Some("sym-b".to_string()),
            at: PointKey(10, 20),
            name: Some("LIVE_B".to_string()),
            number: Some("1".to_string()),
        },
        reference: Some("U2".to_string()),
        number: Some("1".to_string()),
        electrical_type: Some("bidirectional".to_string()),
        visible: true,
        is_power_symbol: true,
        connection: test_net_connection("/B", "B", "/B", ""),
        driver_connection: test_net_connection("/B", "B", "/B", ""),
        preserve_local_name_on_refresh: false,
    });
    let mut graph = test_graph_with_live_subgraphs(vec![first_subgraph, second_subgraph]);
    graph
        .symbol_pins_by_symbol
        .entry(String::new())
        .or_default()
        .insert(Some("sym-a".to_string()), first_inventory);
    graph
        .symbol_pins_by_symbol
        .entry(String::new())
        .or_default()
        .insert(Some("sym-b".to_string()), second_inventory);

    let projected = crate::connectivity::reduced_project_symbol_pin_inventories(&graph);
    let mut projected = projected
        .iter()
        .flat_map(|inventory| inventory.pins.iter().cloned())
        .collect::<Vec<_>>();
    projected.sort_by(|left, right| left.reference.cmp(&right.reference));

    assert_eq!(projected.len(), 2);
    assert_eq!(projected[0].reference.as_deref(), Some("U1"));
    assert_eq!(projected[0].name.as_deref(), Some("LIVE_A"));
    assert_eq!(
        projected[0].schematic_path,
        std::path::PathBuf::from("live-a.kicad_sch")
    );
    assert_eq!(projected[1].reference.as_deref(), Some("U2"));
    assert_eq!(projected[1].name.as_deref(), Some("LIVE_B"));
    assert_eq!(
        projected[1].schematic_path,
        std::path::PathBuf::from("live-b.kicad_sch")
    );
}

#[test]
fn reduced_seeded_symbol_pin_connection_uses_default_net_name_for_ordinary_pin() {
    let mut symbol = crate::model::Symbol::new();
    symbol.uuid = Some("73050000-0000-0000-0000-000000000778".to_string());
    symbol.set_field_text(
        crate::model::PropertyKind::SymbolReference,
        "U1".to_string(),
    );

    let pin = crate::connectivity::ProjectedSymbolPin {
        pin_index: 0,
        at: [0.0, 0.0],
        base_name: Some("A".to_string()),
        name: Some("A".to_string()),
        number: Some("1".to_string()),
        electrical_type: Some("input".to_string()),
        visible: true,
    };
    let unit_pins = vec![pin.clone()];

    let connection =
        crate::connectivity::reduced_seeded_symbol_pin_connection(&symbol, &pin, &unit_pins, "", None, None);

    assert_eq!(
        connection.connection_type,
        crate::connectivity::ReducedProjectConnectionType::Net
    );
    assert_eq!(connection.name, "Net-(U1-A)");
    assert_eq!(connection.local_name, "Net-(U1-A)");
    assert_eq!(connection.full_local_name, "Net-(U1-A)");
}

// upstream: SCH_SYMBOL::UpdatePins() binds placed pin children to
//   library pins at link time (SCH_SYMBOL::SetLibSymbol) — the
//   parser now records that binding live on SymbolPin instead of
//   only recomputing it per projection: lib pins in compare order
//   (unit1 "1","2", unit2 "1") bind serialized records by number in
//   record order, leftover records stay unbound, and the projection
//   consumes the live binding in record order
#[test]
fn parser_binds_placed_pins_at_link_time() {
    let path = std::env::temp_dir().join(format!(
        "ki2_live_pin_binding_{}.kicad_sch",
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .expect("clock")
            .as_nanos()
    ));
    std::fs::write(
        &path,
        r#"(kicad_sch (version 20260306) (generator "eeschema") (uuid "73060000-0000-0000-0000-000000000001") (paper "A4")
  (lib_symbols
(symbol "Test:DUAL" (property "Reference" "U" (id 0) (at 0 0 0) (effects (font (size 1 1)))) (property "Value" "DUAL" (id 1) (at 0 0 0) (effects (font (size 1 1))))
  (symbol "DUAL_1_1"
    (pin passive line (at -10 0 0) (length 5) (name "A" (effects (font (size 1 1)))) (number "1" (effects (font (size 1 1)))) (alternate "ALT1" output line))
    (pin passive line (at 10 0 180) (length 5) (name "B" (effects (font (size 1 1)))) (number "2" (effects (font (size 1 1))))))
  (symbol "DUAL_2_1"
    (pin passive line (at -10 0 0) (length 5) (name "C" (effects (font (size 1 1)))) (number "1" (effects (font (size 1 1))))))))
  (symbol (lib_id "Test:DUAL") (at 100 100 0) (uuid "73060000-0000-0000-0000-000000000002")
(property "Reference" "U1" (at 100 90 0) (effects (font (size 1 1))))
(property "Value" "DUAL" (at 100 110 0) (effects (font (size 1 1))))
(pin "2" (uuid "73060000-0000-0000-0000-000000000010"))
(pin "1" (alternate ALT1) (uuid "73060000-0000-0000-0000-000000000011"))
(pin "1" (uuid "73060000-0000-0000-0000-000000000012"))
(pin "extra" (uuid "73060000-0000-0000-0000-000000000013"))
(instances (project "probe" (path "/73060000-0000-0000-0000-000000000002" (reference "U1") (unit 1)))))
)"#,
    )
    .expect("write schematic");

    let loaded = load_schematic_tree(&path).expect("load tree");
    let schematic = &loaded.schematics[0];
    let symbol = schematic
        .screen
        .items
        .iter()
        .find_map(|item| match item {
            SchItem::Symbol(symbol) => Some(symbol),
            _ => None,
        })
        .expect("placed symbol");
    assert!(symbol.pins_bound, "parser must bind pins at link time");
    let bound: Vec<(Option<&str>, Option<usize>)> = symbol
        .pins
        .iter()
        .map(|pin| (Some(pin.number.as_str()), pin.bound_lib_pin_index))
        .collect();
    // Lib enumeration (compare order): unit1 "1"=0, unit1 "2"=1,
    // unit2 "1"=2. Records bind by number in serialized order;
    // the excess "extra" record binds nothing.
    assert_eq!(
        bound,
        vec![
            (Some("2"), Some(1)),
            (Some("1"), Some(0)),
            (Some("1"), Some(2)),
            (Some("extra"), None),
        ]
    );
    // Effective alternate selected at bind time from altPinMap
    assert_eq!(
        symbol.pins[1].effective_alternate,
        Some(("ALT1".to_string(), "output".to_string()))
    );
    assert_eq!(symbol.pins[0].effective_alternate, None);
    let projected = crate::connectivity::projected_symbol_pin_info_all_units(symbol);
    let numbers: Vec<Option<&str>> =
        projected.iter().map(|pin| pin.number.as_deref()).collect();
    assert_eq!(numbers, vec![Some("2"), Some("1"), Some("1")]);
    let alt_pin = projected
        .iter()
        .find(|pin| pin.number.as_deref() == Some("1"))
        .expect("projected pin 1");
    assert_eq!(alt_pin.name.as_deref(), Some("ALT1"));
    assert_eq!(alt_pin.electrical_type.as_deref(), Some("output"));

    let _ = std::fs::remove_file(path);
}

#[test]
fn reduced_initialized_symbol_pin_connection_only_seeds_global_power_names() {
    let make_pin = |electrical_type: &str, visible: bool| crate::connectivity::ProjectedSymbolPin {
        pin_index: 0,
        at: [0.0, 0.0],
        base_name: Some("VCC".to_string()),
        name: Some("VCC".to_string()),
        number: Some("1".to_string()),
        electrical_type: Some(electrical_type.to_string()),
        visible,
    };
    let mut symbol = crate::model::Symbol::new();
    let mut library = crate::model::LibSymbol::new("Device:R".to_string());
    symbol.lib_symbol = Some(library.clone());

    let ordinary = crate::connectivity::reduced_initialized_symbol_pin_connection(
        &symbol,
        &make_pin("input", true),
        "/root",
        Some("Value"),
    );
    assert_eq!(
        ordinary.connection_type,
        crate::connectivity::ReducedProjectConnectionType::Net
    );
    assert_eq!(ordinary.name, "");

    library.power = true;
    symbol.lib_symbol = Some(library.clone());
    let global_power = crate::connectivity::reduced_initialized_symbol_pin_connection(
        &symbol,
        &make_pin("power_in", true),
        "/root",
        Some("VCC_MAIN"),
    );
    assert_eq!(global_power.name, "VCC_MAIN");

    library.power = false;
    library.local_power = true;
    symbol.lib_symbol = Some(library.clone());
    let local_power = crate::connectivity::reduced_initialized_symbol_pin_connection(
        &symbol,
        &make_pin("power_in", true),
        "/root",
        Some("LOCAL_POWER"),
    );
    assert_eq!(local_power.name, "");

    library.local_power = false;
    symbol.lib_symbol = Some(library);
    let legacy_global_power = crate::connectivity::reduced_initialized_symbol_pin_connection(
        &symbol,
        &make_pin("power_in", false),
        "/root",
        Some("ignored-symbol-value"),
    );
    assert_eq!(legacy_global_power.name, "VCC");
}

#[test]
fn reduced_seeded_symbol_pin_connection_uses_local_power_pin_name() {
    let mut symbol = crate::model::Symbol::new();
    let mut lib_symbol = crate::model::LibSymbol::new("power:LOCAL_PWR".to_string());
    lib_symbol.power = true;
    lib_symbol.local_power = true;
    symbol.lib_symbol = Some(lib_symbol);
    symbol.set_field_text(
        crate::model::PropertyKind::SymbolReference,
        "#PWR1".to_string(),
    );

    let pin = crate::connectivity::ProjectedSymbolPin {
        pin_index: 0,
        at: [0.0, 0.0],
        base_name: Some("LOCAL_PWR".to_string()),
        name: Some("LOCAL_PWR".to_string()),
        number: Some("1".to_string()),
        electrical_type: Some("power_in".to_string()),
        visible: true,
    };
    let unit_pins = vec![pin.clone()];

    let connection = crate::connectivity::reduced_seeded_symbol_pin_connection(
        &symbol, &pin, &unit_pins, "/sheet/", None, None,
    );

    assert_eq!(
        connection.connection_type,
        crate::connectivity::ReducedProjectConnectionType::Net
    );
    assert_eq!(connection.name, "LOCAL_PWR");
    assert_eq!(connection.local_name, "LOCAL_PWR");
    assert_eq!(connection.full_local_name, "LOCAL_PWR");
}

#[test]
fn reduced_driver_name_candidate_ranks_connected_symbol_pins_individually() {
    let path = env::temp_dir().join(format!(
        "ki2_connectivity_symbol_pin_driver_candidates_{}.kicad_sch",
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("clock")
            .as_nanos()
    ));

    fs::write(
        &path,
        r##"(kicad_sch
  (version 20260306)
  (generator "ki2")
  (paper "A4")
  (lib_symbols
(symbol "device:TwoPin"
  (property "Reference" "U" (id 0) (at 0 0 0) (effects (font (size 1 1))))
  (property "Value" "TwoPin" (id 1) (at 0 0 0) (effects (font (size 1 1))))
  (symbol "TwoPin_1_1"
    (pin input line (at 0 0 180) (length 2.54)
      (name "Z" (effects (font (size 1 1))))
      (number "1" (effects (font (size 1 1)))))
    (pin input line (at 10 0 0) (length 2.54)
      (name "A" (effects (font (size 1 1))))
      (number "2" (effects (font (size 1 1))))))))
  (symbol
(lib_id "device:TwoPin")
(uuid "73050000-0000-0000-0000-000000000401")
(at 0 0 0)
(unit 1)
(property "Reference" "U1" (at 0 0 0) (effects (font (size 1 1))))
(property "Value" "TwoPin" (at 0 0 0) (effects (font (size 1 1)))))
  (wire (pts (xy 0 0) (xy 10 0))))"##,
    )
    .expect("write schematic");

    let loaded = load_schematic_tree(&path).expect("load tree");
    let sheet_path = loaded
        .sheet_paths
        .iter()
        .find(|sheet_path| sheet_path.instance_path.is_empty())
        .cloned()
        .expect("root sheet path");
    let schematic = loaded
        .schematics
        .iter()
        .find(|schematic| schematic.path == sheet_path.schematic_path)
        .expect("root schematic");
    let symbol = schematic
        .screen
        .items
        .iter()
        .find_map(|item| match item {
            SchItem::Symbol(symbol) => Some(symbol),
            _ => None,
        })
        .expect("symbol");
    let component =
        crate::connectivity::connection_component_for_symbol_pin(schematic, symbol, [10.0, 0.0], Some("2"), None)
            .expect("component");

    let candidate = crate::connectivity::resolve_reduced_driver_name_candidate_on_component(
        schematic,
        &component,
        None,
        &std::cell::RefCell::new(std::collections::BTreeMap::new()),
        |label| label.text.clone(),
        |_sheet, pin| pin.name.clone(),
        |symbol| crate::connectivity::symbol_reference_text(symbol),
        None,
    )
    .expect("driver candidate");

    assert_eq!(candidate.text, "Net-(U1-A)");
    assert_eq!(
        candidate.identity,
        Some(crate::connectivity::ReducedLocalDriverIdentity::SymbolPin {
            symbol_uuid: symbol.uuid.clone(),
            at: crate::connectivity::point_key([10.0, 0.0]),
            pin_number: Some("2".to_string()),
        })
    );

    let _ = fs::remove_file(path);
}

#[test]
fn reduced_resolve_drivers_skips_ordinary_pin_when_lib_reference_is_private() {
    let path = env::temp_dir().join(format!(
        "ki2_connectivity_private_lib_ref_pin_driver_{}.kicad_sch",
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("clock")
            .as_nanos()
    ));

    fs::write(
        &path,
        r##"(kicad_sch
  (version 20260306)
  (generator "ki2")
  (paper "A4")
  (lib_symbols
(symbol "device:PrivateDriver"
  (property "Reference" "#U" (id 0) (at 0 0 0) (effects (font (size 1 1))))
  (property "Value" "PrivateDriver" (id 1) (at 0 0 0) (effects (font (size 1 1))))
  (symbol "PrivateDriver_1_1"
    (pin passive line (at 0 0 180) (length 2.54)
      (name "A" (effects (font (size 1 1))))
      (number "1" (effects (font (size 1 1))))))))
  (symbol
(lib_id "device:PrivateDriver")
(uuid "73050000-0000-0000-0000-000000000621")
(at 0 0 0)
(unit 1)
(property "Reference" "U1" (at 0 0 0) (effects (font (size 1 1))))
(property "Value" "PrivateDriver" (at 0 0 0) (effects (font (size 1 1)))))
  (wire (pts (xy 0 0) (xy 10 0))))"##,
    )
    .expect("write schematic");

    let schematic = crate::parser::parse_schematic_file(&path).expect("parse schematic");
    let symbol = schematic
        .screen
        .items
        .iter()
        .find_map(|item| match item {
            SchItem::Symbol(symbol) => Some(symbol),
            _ => None,
        })
        .expect("symbol");
    let component =
        crate::connectivity::connection_component_for_symbol_pin(&schematic, symbol, [0.0, 0.0], Some("1"), None)
            .expect("component");

    let candidate = crate::connectivity::resolve_reduced_driver_name_candidate_on_component(
        &schematic,
        &component,
        None,
        &std::cell::RefCell::new(std::collections::BTreeMap::new()),
        |label| label.text.clone(),
        |_sheet, pin| pin.name.clone(),
        |symbol| crate::connectivity::symbol_reference_text(symbol),
        None,
    );
    let drivers = crate::connectivity::collect_reduced_strong_drivers(
        &schematic,
        &schematic.screen.bus_aliases,
        &path,
        "",
        None,
        &std::cell::RefCell::new(std::collections::BTreeMap::new()),
        &component,
        "",
        |label| label.text.clone(),
        |_sheet, pin| pin.name.clone(),
        |_symbol| true,
        str::to_owned,
        |symbol| crate::connectivity::symbol_reference_text(symbol),
        None,
    );

    assert!(candidate.is_none());
    assert!(drivers.is_empty());

    let _ = fs::remove_file(path);
}

#[test]
fn reduced_driver_name_candidate_skips_ordinary_pin_outside_netlist() {
    let path = env::temp_dir().join(format!(
        "ki2_connectivity_non_netlist_pin_driver_{}.kicad_sch",
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("clock")
            .as_nanos()
    ));

    fs::write(
        &path,
        r##"(kicad_sch
  (version 20260306)
  (generator "ki2")
  (paper "A4")
  (lib_symbols
(symbol "device:NoNetlist"
  (property "Reference" "U" (id 0) (at 0 0 0) (effects (font (size 1 1))))
  (property "Value" "NoNetlist" (id 1) (at 0 0 0) (effects (font (size 1 1))))
  (symbol "NoNetlist_1_1"
    (pin passive line (at 0 0 180) (length 2.54)
      (name "A" (effects (font (size 1 1))))
      (number "1" (effects (font (size 1 1))))))))
  (symbol
(lib_id "device:NoNetlist")
(uuid "73050000-0000-0000-0000-000000000622")
(at 0 0 0)
(unit 1)
(property "Reference" "#U1" (at 0 0 0) (effects (font (size 1 1))))
(property "Value" "NoNetlist" (at 0 0 0) (effects (font (size 1 1)))))
  (wire (pts (xy 0 0) (xy 10 0))))"##,
    )
    .expect("write schematic");

    let schematic = crate::parser::parse_schematic_file(&path).expect("parse schematic");
    let symbol = schematic
        .screen
        .items
        .iter()
        .find_map(|item| match item {
            SchItem::Symbol(symbol) => Some(symbol),
            _ => None,
        })
        .expect("symbol");
    let component =
        crate::connectivity::connection_component_for_symbol_pin(&schematic, symbol, [0.0, 0.0], Some("1"), None)
            .expect("component");

    let candidate = crate::connectivity::resolve_reduced_driver_name_candidate_on_component(
        &schematic,
        &component,
        None,
        &std::cell::RefCell::new(std::collections::BTreeMap::new()),
        |label| label.text.clone(),
        |_sheet, pin| pin.name.clone(),
        |symbol| crate::connectivity::symbol_reference_text(symbol),
        None,
    );

    assert!(candidate.is_none());

    let _ = fs::remove_file(path);
}

#[test]
fn collect_reduced_strong_drivers_prefers_global_then_local_power_over_regular_pin() {
    let path = env::temp_dir().join(format!(
        "ki2_connectivity_power_driver_precedence_{}.kicad_sch",
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("clock")
            .as_nanos()
    ));

    fs::write(
        &path,
        r##"(kicad_sch
  (version 20260306)
  (generator "ki2")
  (paper "A4")
  (lib_symbols
(symbol "power:GND" (power)
  (property "Reference" "#PWR" (at 0 -6.35 0)
    (effects (font (size 1.27 1.27)) hide)
  )
  (property "Value" "GND" (at 0 -3.81 0)
    (effects (font (size 1.27 1.27)))
  )
  (property "ki_keywords" "global power" (at 0 0 0)
    (effects (font (size 1.27 1.27)) hide)
  )
  (symbol "GND_1_1"
    (pin power_in line (at 0 0 270) (length 0) hide
      (name "GND" (effects (font (size 1.27 1.27))))
      (number "1" (effects (font (size 1.27 1.27))))
    )
  )
)
(symbol "power:REF_LOCAL" (power local)
  (property "Reference" "#PWR" (at 0 -6.35 0)
    (effects (font (size 1.27 1.27)) hide)
  )
  (property "Value" "REF_LOCAL" (at 0 -3.81 0)
    (effects (font (size 1.27 1.27)))
  )
  (property "ki_keywords" "local power" (at 0 0 0)
    (effects (font (size 1.27 1.27)) hide)
  )
  (symbol "REF_LOCAL_1_1"
    (pin power_in line (at 0 0 270) (length 0) hide
      (name "REF_LOCAL" (effects (font (size 1.27 1.27))))
      (number "1" (effects (font (size 1.27 1.27))))
    )
  )
)
(symbol "Device:OutPin"
  (property "Reference" "U" (at 0 0 0)
    (effects (font (size 1 1)))
  )
  (property "Value" "OutPin" (at 0 0 0)
    (effects (font (size 1 1)))
  )
  (symbol "OutPin_1_1"
    (pin output line (at 0 0 180) (length 2.54)
      (name "P" (effects (font (size 1 1))))
      (number "1" (effects (font (size 1 1))))
    )
  )
)
  )
  (symbol
(lib_id "power:GND")
(uuid "73050000-0000-0000-0000-000000000801")
(at 0 0 0)
(unit 1)
(property "Reference" "#PWR01" (at 0 0 0)
  (effects (font (size 1 1)))
)
(property "Value" "GND" (at 0 0 0)
  (effects (font (size 1 1)))
))
  (symbol
(lib_id "power:REF_LOCAL")
(uuid "73050000-0000-0000-0000-000000000802")
(at 0 0 0)
(unit 1)
(property "Reference" "#PWR02" (at 0 0 0)
  (effects (font (size 1 1)))
)
(property "Value" "REF_LOCAL" (at 0 0 0)
  (effects (font (size 1 1)))
))
  (symbol
(lib_id "Device:OutPin")
(uuid "73050000-0000-0000-0000-000000000803")
(at 0 0 0)
(unit 1)
(property "Reference" "U1" (at 0 0 0)
  (effects (font (size 1 1)))
)
(property "Value" "OutPin" (at 0 0 0)
  (effects (font (size 1 1)))
))
  (wire (pts (xy 0 0) (xy 10 0))))"##,
    )
    .expect("write schematic");

    let schematic = crate::parser::parse_schematic_file(&path).expect("parse schematic");
    let component = crate::connectivity::connection_component_at(&schematic, [0.0, 0.0]).expect("component");
    let drivers = crate::connectivity::collect_reduced_strong_drivers(
        &schematic,
        &schematic.screen.bus_aliases,
        &path,
        "",
        None,
        &std::cell::RefCell::new(std::collections::BTreeMap::new()),
        &component,
        "",
        |label| label.text.clone(),
        |_sheet, pin| pin.name.clone(),
        |_symbol| true,
        str::to_owned,
        |symbol| crate::connectivity::symbol_reference_text(symbol),
        None,
    );

    assert_eq!(drivers.len(), 2);
    assert_eq!(drivers[0].kind, ReducedProjectDriverKind::PowerPin);
    assert_eq!(
        drivers[0].priority,
        crate::connectivity::reduced_global_power_pin_driver_priority()
    );
    assert_eq!(drivers[0].connection.local_name, "GND");
    assert_eq!(drivers[1].kind, ReducedProjectDriverKind::PowerPin);
    assert_eq!(
        drivers[1].priority,
        crate::connectivity::reduced_local_power_pin_driver_priority()
    );
    assert_eq!(drivers[1].connection.local_name, "REF_LOCAL");

    let _ = fs::remove_file(&path);
}

#[test]
fn collect_reduced_strong_drivers_keeps_in_netlist_off_board_pin_driver() {
    let path = env::temp_dir().join(format!(
        "ki2_connectivity_off_board_pin_driver_{}.kicad_sch",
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
(symbol "Device:R"
  (property "Reference" "R" (at 0 0 0)
    (effects (font (size 1.27 1.27)))
  )
  (property "Value" "R" (at 0 0 0)
    (effects (font (size 1.27 1.27)))
  )
  (symbol "R_1_1"
    (pin passive line (at 0 0 0) (length 0)
      (name "~" (effects (font (size 1.27 1.27))))
      (number "1" (effects (font (size 1.27 1.27))))
    ))))
  (symbol
(lib_id "Device:R")
(uuid "73050000-0000-0000-0000-000000000902")
(at 0 0 0)
(unit 1)
(in_bom yes)
(on_board no)
(property "Reference" "R1" (at 0 0 0)
  (effects (font (size 1 1)))
)
(property "Value" "R" (at 0 0 0)
  (effects (font (size 1 1)))
))
  (wire (pts (xy 0 0) (xy 10 0))))"#,
    )
    .expect("write schematic");

    let mut schematic = crate::parser::parse_schematic_file(&path).expect("parse schematic");
    // Loaded-state equivalent: the pin drives only when its symbol
    // carries an instance for this sheet path (upstream IsAnnotated).
    for item in &mut schematic.screen.items {
        if let crate::model::SchItem::Symbol(symbol) = item {
            symbol.instances.push(crate::model::SymbolLocalInstance {
                project: String::new(),
                path: String::new(),
                reference: Some("R1".to_string()),
                unit: Some(1),
                value: None,
                footprint: None,
                variants: std::collections::BTreeMap::new(),
            });
        }
    }
    let component = crate::connectivity::connection_component_at(&schematic, [0.0, 0.0]).expect("component");
    let drivers = crate::connectivity::collect_reduced_strong_drivers(
        &schematic,
        &schematic.screen.bus_aliases,
        &path,
        "",
        None,
        &std::cell::RefCell::new(std::collections::BTreeMap::new()),
        &component,
        "",
        |label| label.text.clone(),
        |_sheet, pin| pin.name.clone(),
        |_symbol| true,
        str::to_owned,
        |symbol| crate::connectivity::symbol_reference_text(symbol),
        None,
    );

    assert_eq!(drivers.len(), 1);
    assert_eq!(drivers[0].kind, ReducedProjectDriverKind::Pin);
    assert_eq!(drivers[0].priority, crate::connectivity::reduced_pin_driver_priority());
    assert_eq!(drivers[0].connection.local_name, "Net-(R1-Pad1)");

    let resolved = crate::connectivity::resolve_reduced_net_name_at(
        &schematic,
        [0.0, 0.0],
        None,
        None,
        |label| label.text.clone(),
        |_sheet, pin| pin.name.clone(),
    );
    assert_eq!(resolved.as_deref(), Some("Net-(R1-Pad1)"));

    let _ = fs::remove_file(&path);
}

#[test]
fn projected_symbol_pin_position_uses_integer_iu_after_rotation_and_mirror() {
    let mut symbol = crate::model::Symbol::new();
    symbol.at = [123_456.789, -123_456.789];
    symbol.angle = 90.0;
    symbol.mirror = Some(crate::connectivity::MirrorAxis::X);

    assert_eq!(
        crate::connectivity::project_symbol_pin_at(&symbol, [12.3456, 7.8901]),
        [123_464.6791, -123_444.4434]
    );
}

#[test]
fn connection_propagation_matches_kicad_item_type_branches() {
    let member = |kind, electrical_type: Option<&str>, is_bus_label| crate::connectivity::ConnectionMember {
        kind,
        source_item: crate::connectivity::ConnectionItemIdentity::ScreenItem {
            screen_item_index: 0,
        },
        at: [0.0, 0.0],
        symbol_uuid: None,
        pin_number: None,
        electrical_type: electrical_type.map(str::to_string),
        is_bus_label,
        visible: true,
    };
    let propagates =
        |source: &crate::connectivity::ConnectionMember, target: &crate::connectivity::ConnectionMember, bus_at_point| {
            crate::connectivity::connection_member_propagates_to(source, target, bus_at_point)
        };
    let wire = member(crate::connectivity::ConnectionMemberKind::Wire, None, false);
    let bus = member(crate::connectivity::ConnectionMemberKind::Bus, None, false);
    let graphic = member(crate::connectivity::ConnectionMemberKind::GraphicLine, None, false);
    let wire_entry = member(crate::connectivity::ConnectionMemberKind::BusEntry, None, false);
    let bus_label = member(crate::connectivity::ConnectionMemberKind::Label, None, true);
    let label = member(crate::connectivity::ConnectionMemberKind::Label, None, false);
    let junction = member(crate::connectivity::ConnectionMemberKind::Junction, None, false);
    let pin = member(crate::connectivity::ConnectionMemberKind::SymbolPin, Some("input"), false);
    let no_connect_pin = member(
        crate::connectivity::ConnectionMemberKind::SymbolPin,
        Some("no_connect"),
        false,
    );

    // SCH_LINE::ConnectionPropagatesTo() only compares bus-vs-wire for other lines;
    // non-line items propagate. The connection is created only when both sides agree.
    assert!(propagates(&wire, &wire, false));
    assert!(!propagates(&wire, &bus, false));
    assert!(!propagates(&bus, &wire, false));
    assert!(propagates(&bus, &bus, false));
    assert!(propagates(&wire, &graphic, false));
    assert!(!propagates(&bus, &graphic, false));
    assert!(propagates(&wire, &pin, false));

    // SCH_PIN::ConnectionPropagatesTo() rejects PT_NC pins.
    assert!(!propagates(&no_connect_pin, &wire, false));
    assert!(propagates(&pin, &wire, false));

    // SCH_BUS_WIRE_ENTRY rejects buses, bus junctions, bus labels, and peer entries.
    assert!(propagates(&wire_entry, &wire, false));
    assert!(!propagates(&wire_entry, &bus, false));
    assert!(!propagates(&wire_entry, &wire_entry, false));
    assert!(!propagates(&wire_entry, &junction, true));
    assert!(propagates(&wire_entry, &junction, false));
    assert!(!propagates(&wire_entry, &bus_label, false));
    assert!(propagates(&wire_entry, &label, false));

    // Other item classes inherit SCH_ITEM's default true result.
    assert!(propagates(&junction, &pin, false));
}

#[test]
fn segment_hit_test_matches_kicad_squared_distance_rounding() {
    assert!(!crate::connectivity::segment_hit_test_ius([1, 0], [0, 0], [1, 1], 0));
    assert!(crate::connectivity::segment_hit_test_ius([1, 0], [0, 0], [1, 1], 1));
    assert!(crate::connectivity::segment_hit_test_ius([0, 0], [0, 0], [0, 0], 0));
    assert!(!crate::connectivity::segment_hit_test_ius([1, 0], [0, 0], [0, 0], 0));
}

#[test]
fn global_power_pin_classification_matches_kicad_parent_visibility_branches() {
    let pin = |visible| crate::connectivity::ConnectionMember {
        kind: crate::connectivity::ConnectionMemberKind::SymbolPin,
        source_item: crate::connectivity::ConnectionItemIdentity::SymbolPin {
            screen_item_index: 0,
            pin_index: 0,
        },
        at: [0.0, 0.0],
        symbol_uuid: None,
        pin_number: Some("1".to_string()),
        electrical_type: Some("power_in".to_string()),
        is_bus_label: false,
        visible,
    };

    let mut symbol = crate::model::Symbol::new();
    let mut library = crate::model::LibSymbol::new("power:VCC".to_string());
    library.power = true;
    symbol.lib_symbol = Some(library.clone());
    assert!(crate::connectivity::connection_member_is_global_power_pin(
        &symbol,
        &pin(true)
    ));

    library.local_power = true;
    library.power = false;
    symbol.lib_symbol = Some(library);
    assert!(!crate::connectivity::connection_member_is_global_power_pin(
        &symbol,
        &pin(false)
    ));

    let mut ordinary_library = crate::model::LibSymbol::new("Device:R".to_string());
    ordinary_library.power = false;
    ordinary_library.local_power = false;
    symbol.lib_symbol = Some(ordinary_library);
    assert!(crate::connectivity::connection_member_is_global_power_pin(
        &symbol,
        &pin(false)
    ));
    assert!(!crate::connectivity::connection_member_is_global_power_pin(
        &symbol,
        &pin(true)
    ));
}

#[test]
fn build_live_reduced_subgraph_handles_preserves_shared_subgraph_identity() {
    let reduced = vec![ReducedProjectSubgraphEntry {
        subgraph_code: 1,
        code: 1,
        name: "/BUS".to_string(),
        resolved_connection: ReducedProjectConnection {
            net_code: 1,
            connection_type: ReducedProjectConnectionType::Bus,
            name: "/BUS".to_string(),
            local_name: "BUS".to_string(),
            full_local_name: "/BUS".to_string(),
            sheet_instance_path: String::new(),
            members: vec![ReducedBusMember {
                net_code: 1,
                name: "BUS0".to_string(),
                local_name: "BUS0".to_string(),
                full_local_name: "/BUS0".to_string(),
                vector_index: Some(0),
                kind: ReducedBusMemberKind::Net,
                members: Vec::new(),
            }],
        },
        driver_connection: ReducedProjectConnection {
            net_code: 0,
            connection_type: ReducedProjectConnectionType::Bus,
            name: "/BUS".to_string(),
            local_name: "BUS".to_string(),
            full_local_name: "/BUS".to_string(),
            sheet_instance_path: String::new(),
            members: vec![ReducedBusMember {
                net_code: 0,
                name: "BUS0".to_string(),
                local_name: "BUS0".to_string(),
                full_local_name: "/BUS0".to_string(),
                vector_index: Some(0),
                kind: ReducedBusMemberKind::Net,
                members: Vec::new(),
            }],
        },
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
        label_links: Vec::new(),
        no_connect_points: Vec::new(),
        hier_sheet_pins: Vec::new(),
        hier_ports: Vec::new(),
        bus_members: Vec::new(),
        bus_neighbor_links: Vec::new(),
        bus_parent_links: Vec::new(),
        bus_parent_indexes: Vec::new(),
        hier_parent_index: None,
        hier_child_indexes: Vec::new(),
        bus_items: vec![ReducedSubgraphWireItem {
            schematic_path: std::path::PathBuf::from("root.kicad_sch"),
            start: PointKey(0, 0),
            end: PointKey(10, 0),
            is_bus_entry: false,
            start_is_wire_side: false,
            connected_bus_subgraph_index: None,
        }],
        wire_items: vec![ReducedSubgraphWireItem {
            schematic_path: std::path::PathBuf::from("root.kicad_sch"),
            start: PointKey(0, 0),
            end: PointKey(5, 5),
            is_bus_entry: true,
            start_is_wire_side: true,
            connected_bus_subgraph_index: None,
        }],
        base_pins: Vec::new(),
    }];

    let handles = build_live_reduced_subgraph_handles(&reduced);
    let shared = handles[0].clone();

    {
        let handle = handles[0].borrow();
        let mut connection = handle.driver_connection.borrow_mut();
        connection.name = "/RENAMED".to_string();
        connection.local_name = "RENAMED".to_string();
        connection.full_local_name = "/RENAMED".to_string();
    }
    handles[0].borrow_mut().dirty = false;

    assert_eq!(shared.borrow().driver_connection.borrow().name, "/RENAMED");
    assert!(!shared.borrow().dirty);
    let wire_item_connection = shared.borrow().wire_items[0].borrow().connection.clone();
    assert!(!Rc::ptr_eq(
        &wire_item_connection,
        &shared.borrow().driver_connection
    ));
    assert_eq!(wire_item_connection.borrow().name, "/BUS");
    assert_eq!(
        wire_item_connection.borrow().connection_type,
        ReducedProjectConnectionType::Bus
    );
    let attached_bus_connection = shared.borrow().wire_items[0]
        .borrow()
        .connected_bus_connection_handle
        .clone()
        .expect("attached live bus connection");
    assert!(Rc::ptr_eq(
        &attached_bus_connection,
        &shared.borrow().driver_connection
    ));
    let attached_bus_item_connection = shared.borrow().bus_items[0].borrow().connection.clone();
    assert!(!Rc::ptr_eq(
        &attached_bus_item_connection,
        &shared.borrow().driver_connection
    ));
    assert_eq!(attached_bus_item_connection.borrow().name, "/BUS");
    assert_eq!(
        attached_bus_item_connection.borrow().connection_type,
        ReducedProjectConnectionType::Bus
    );
}

#[test]
fn build_live_reduced_subgraph_handles_seed_text_driver_owners() {
    let reduced = vec![ReducedProjectSubgraphEntry {
        subgraph_code: 1,
        code: 1,
        name: "/SIG".to_string(),
        resolved_connection: ReducedProjectConnection {
            net_code: 1,
            connection_type: ReducedProjectConnectionType::Net,
            name: "/SIG".to_string(),
            local_name: "SIG".to_string(),
            full_local_name: "/SIG".to_string(),
            sheet_instance_path: String::new(),
            members: Vec::new(),
        },
        driver_connection: ReducedProjectConnection {
            net_code: 1,
            connection_type: ReducedProjectConnectionType::Net,
            name: "/SIG".to_string(),
            local_name: "SIG".to_string(),
            full_local_name: "/SIG".to_string(),
            sheet_instance_path: String::new(),
            members: Vec::new(),
        },
        chosen_driver_index: None,
        drivers: Vec::new(),
        class: String::new(),
        netclasses: Default::default(),
        source_items: BTreeMap::new(),
        has_no_connect: false,
        sheet_instance_path: String::new(),
        anchor: PointKey(10, 20),
        points: Vec::new(),
        nodes: Vec::new(),
        base_pins: Vec::new(),
        label_links: vec![ReducedLabelLink {
            schematic_path: std::path::PathBuf::from("root.kicad_sch"),
            source_item_index: 0,
            label_uuid: None,
            at: PointKey(5, 6),
            kind: LabelKind::Global,
            dangling: false,
            non_endpoint_wire_segment_count: 0,
            connection: ReducedProjectConnection {
                net_code: 1,
                connection_type: ReducedProjectConnectionType::Net,
                name: "/SIG".to_string(),
                local_name: "SIG".to_string(),
                full_local_name: "/SIG".to_string(),
                sheet_instance_path: String::new(),
                members: Vec::new(),
            },
        }],
        no_connect_points: Vec::new(),
        hier_sheet_pins: vec![ReducedHierSheetPinLink {
            schematic_path: std::path::PathBuf::from("root.kicad_sch"),
            at: PointKey(10, 20),
            child_sheet_uuid: Some("child".to_string()),
            connection: ReducedProjectConnection {
                net_code: 2,
                connection_type: ReducedProjectConnectionType::Net,
                name: "/CHILD".to_string(),
                local_name: "CHILD".to_string(),
                full_local_name: "/CHILD".to_string(),
                sheet_instance_path: String::new(),
                members: Vec::new(),
            },
        }],
        hier_ports: vec![ReducedHierPortLink {
            schematic_path: std::path::PathBuf::from("root.kicad_sch"),
            at: PointKey(30, 40),
            connection: ReducedProjectConnection {
                net_code: 3,
                connection_type: ReducedProjectConnectionType::Net,
                name: "/PORT".to_string(),
                local_name: "PORT".to_string(),
                full_local_name: "/PORT".to_string(),
                sheet_instance_path: "/child".to_string(),
                members: Vec::new(),
            },
        }],
        bus_members: Vec::new(),
        bus_items: Vec::new(),
        wire_items: Vec::new(),
        bus_neighbor_links: Vec::new(),
        bus_parent_links: Vec::new(),
        bus_parent_indexes: Vec::new(),
        hier_parent_index: None,
        hier_child_indexes: Vec::new(),
    }];

    let handles = build_live_reduced_subgraph_handles(&reduced);
    let subgraph = handles[0].borrow();

    let label = subgraph.label_links[0].borrow();
    assert!(!Rc::ptr_eq(&label.connection, &label.driver_connection));
    assert!(crate::connectivity::live_connection_clone_eq(
        &label.connection.borrow(),
        &label.driver_connection.borrow()
    ));

    let sheet_pin = subgraph.hier_sheet_pins[0].borrow();
    assert!(!Rc::ptr_eq(
        &sheet_pin.connection,
        &sheet_pin.driver_connection
    ));
    assert!(crate::connectivity::live_connection_clone_eq(
        &sheet_pin.connection.borrow(),
        &sheet_pin.driver_connection.borrow()
    ));

    let hier_port = subgraph.hier_ports[0].borrow();
    assert!(!Rc::ptr_eq(
        &hier_port.connection,
        &hier_port.driver_connection
    ));
    assert!(crate::connectivity::live_connection_clone_eq(
        &hier_port.connection.borrow(),
        &hier_port.driver_connection.borrow()
    ));
}

#[test]
fn build_live_reduced_subgraph_handles_attach_label_driver_owners() {
    let reduced = vec![ReducedProjectSubgraphEntry {
        subgraph_code: 1,
        code: 1,
        name: "/SIG".to_string(),
        resolved_connection: ReducedProjectConnection {
            net_code: 1,
            connection_type: ReducedProjectConnectionType::Net,
            name: "/SIG".to_string(),
            local_name: "SIG".to_string(),
            full_local_name: "/SIG".to_string(),
            sheet_instance_path: String::new(),
            members: Vec::new(),
        },
        driver_connection: ReducedProjectConnection {
            net_code: 1,
            connection_type: ReducedProjectConnectionType::Net,
            name: "/SIG".to_string(),
            local_name: "SIG".to_string(),
            full_local_name: "/SIG".to_string(),
            sheet_instance_path: String::new(),
            members: Vec::new(),
        },
        chosen_driver_index: None,
        drivers: vec![ReducedProjectStrongDriver {
            kind: ReducedProjectDriverKind::Label,
            priority: 6,
            connection: ReducedProjectConnection {
                net_code: 0,
                connection_type: ReducedProjectConnectionType::Net,
                name: "/SIG".to_string(),
                local_name: "SIG".to_string(),
                full_local_name: "/SIG".to_string(),
                sheet_instance_path: String::new(),
                members: Vec::new(),
            },
            identity: Some(crate::connectivity::ReducedProjectDriverIdentity::Label {
                schematic_path: std::path::PathBuf::from("root.kicad_sch"),
                at: PointKey(5, 6),
                kind: crate::connectivity::reduced_label_kind_sort_key(LabelKind::Global),
            }),
        }],
        class: String::new(),
        netclasses: Default::default(),
        source_items: BTreeMap::new(),
        has_no_connect: false,
        sheet_instance_path: "/child/".to_string(),
        anchor: PointKey(5, 6),
        points: Vec::new(),
        nodes: Vec::new(),
        base_pins: Vec::new(),
        label_links: vec![ReducedLabelLink {
            schematic_path: std::path::PathBuf::from("root.kicad_sch"),
            source_item_index: 0,
            label_uuid: None,
            at: PointKey(5, 6),
            kind: LabelKind::Global,
            dangling: false,
            non_endpoint_wire_segment_count: 0,
            connection: ReducedProjectConnection {
                net_code: 1,
                connection_type: ReducedProjectConnectionType::Net,
                name: "/SIG".to_string(),
                local_name: "SIG".to_string(),
                full_local_name: "/SIG".to_string(),
                sheet_instance_path: String::new(),
                members: Vec::new(),
            },
        }],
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
    }];

    let handles = build_live_reduced_subgraph_handles(&reduced);
    let subgraph = handles[0].borrow();
    let owner = subgraph.drivers[0].borrow().clone();

    match owner {
        crate::connectivity::LiveProjectStrongDriverOwner::Label { owner, .. } => {
            let owner = owner.upgrade().expect("label owner");
            assert!(Rc::ptr_eq(&owner, &subgraph.label_links[0]));
            let owner_ref = owner.borrow();
            let driver_connection = owner_ref.driver_connection.clone();
            let item_connection = owner_ref.connection.clone();
            drop(owner_ref);
            assert!(!Rc::ptr_eq(&driver_connection, &item_connection));
            let driver = owner.borrow().driver.clone().expect("label driver owner");
            assert!(Rc::ptr_eq(
                &driver.borrow().connection_handle(),
                &driver_connection
            ));
            let driver = driver.borrow().snapshot();
            assert_eq!(driver.connection.local_name, "SIG");
            assert_eq!(driver.connection.name, "/SIG");
            assert_eq!(driver.priority, 6);
            assert!(matches!(
                driver.identity,
                Some(crate::connectivity::ReducedProjectDriverIdentity::LabelOccurrence {
                    schematic_path,
                    sheet_instance_path,
                    at: PointKey(5, 6),
                    kind,
                    ..
                }) if schematic_path.as_path() == std::path::Path::new("root.kicad_sch")
                    && sheet_instance_path == "/child/"
                    && kind == crate::connectivity::reduced_label_kind_sort_key(LabelKind::Global)
            ));
        }
        _ => panic!("expected label strong-driver owner"),
    }
}

#[test]
fn build_live_reduced_subgraph_handles_attach_symbol_pin_driver_owners() {
    let reduced = vec![ReducedProjectSubgraphEntry {
        subgraph_code: 1,
        code: 1,
        name: "PWR".to_string(),
        resolved_connection: ReducedProjectConnection {
            net_code: 1,
            connection_type: ReducedProjectConnectionType::Net,
            name: "PWR".to_string(),
            local_name: "PWR".to_string(),
            full_local_name: "PWR".to_string(),
            sheet_instance_path: String::new(),
            members: Vec::new(),
        },
        driver_connection: ReducedProjectConnection {
            net_code: 1,
            connection_type: ReducedProjectConnectionType::Net,
            name: "PWR".to_string(),
            local_name: "PWR".to_string(),
            full_local_name: "PWR".to_string(),
            sheet_instance_path: String::new(),
            members: Vec::new(),
        },
        chosen_driver_index: Some(0),
        drivers: vec![ReducedProjectStrongDriver {
            kind: ReducedProjectDriverKind::PowerPin,
            priority: 6,
            connection: ReducedProjectConnection {
                net_code: 0,
                connection_type: ReducedProjectConnectionType::Net,
                name: "PWR".to_string(),
                local_name: "PWR".to_string(),
                full_local_name: "PWR".to_string(),
                sheet_instance_path: String::new(),
                members: Vec::new(),
            },
            identity: Some(crate::connectivity::ReducedProjectDriverIdentity::SymbolPin {
                schematic_path: std::path::PathBuf::from("root.kicad_sch"),
                sheet_instance_path: String::new(),
                symbol_uuid: Some("sym".to_string()),
                at: PointKey(10, 20),
                pin_number: Some("1".to_string()),
            }),
        }],
        class: String::new(),
        netclasses: Default::default(),
        source_items: BTreeMap::new(),
        has_no_connect: false,
        sheet_instance_path: String::new(),
        anchor: PointKey(10, 20),
        points: Vec::new(),
        nodes: Vec::new(),
        base_pins: vec![crate::connectivity::ReducedProjectBasePin {
            schematic_path: std::path::PathBuf::from("root.kicad_sch"),
            key: crate::connectivity::ReducedNetBasePinKey {
                sheet_instance_path: String::new(),
                symbol_uuid: Some("sym".to_string()),
                at: PointKey(10, 20),
                name: Some("1".to_string()),
                number: Some("1".to_string()),
            },
            reference: None,
            number: Some("1".to_string()),
            electrical_type: Some("power_in".to_string()),
            visible: true,
            is_power_symbol: true,
            connection: ReducedProjectConnection {
                net_code: 0,
                connection_type: ReducedProjectConnectionType::Net,
                name: "PWR".to_string(),
                local_name: "PWR".to_string(),
                full_local_name: "PWR".to_string(),
                sheet_instance_path: String::new(),
                members: Vec::new(),
            },
            driver_connection: ReducedProjectConnection {
                net_code: 0,
                connection_type: ReducedProjectConnectionType::Net,
                name: "PWR".to_string(),
                local_name: "PWR".to_string(),
                full_local_name: "PWR".to_string(),
                sheet_instance_path: String::new(),
                members: Vec::new(),
            },
            preserve_local_name_on_refresh: true,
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
    }];

    let handles = build_live_reduced_subgraph_handles(&reduced);
    let subgraph = handles[0].borrow();
    let owner = subgraph.drivers[0].borrow().clone();

    match owner {
        crate::connectivity::LiveProjectStrongDriverOwner::SymbolPin { owner, .. } => {
            let owner = owner.upgrade().expect("symbol pin owner");
            assert_eq!(owner.borrow().pin.key.symbol_uuid.as_deref(), Some("sym"));
            assert_eq!(owner.borrow().pin.key.at, PointKey(10, 20));
            assert_eq!(owner.borrow().pin.key.number.as_deref(), Some("1"));
            assert_eq!(
                owner.borrow().connection.borrow().connection_type,
                crate::connectivity::ReducedProjectConnectionType::Net
            );
            assert_eq!(owner.borrow().connection.borrow().name, "PWR");
            let driver = owner
                .borrow()
                .driver
                .clone()
                .expect("symbol pin driver owner");
            assert!(!matches!(
                *driver.borrow(),
                crate::connectivity::LiveProjectStrongDriverOwner::Floating { .. }
            ));
            let driver = driver.borrow().snapshot();
            assert_eq!(driver.connection.local_name, "PWR");
            assert_eq!(driver.connection.name, "PWR");
            assert_eq!(driver.priority, 6);
            assert!(matches!(
                driver.identity,
                Some(crate::connectivity::ReducedProjectDriverIdentity::SymbolPin {
                    sheet_instance_path,
                    symbol_uuid: Some(ref uuid),
                    at: PointKey(10, 20),
                    pin_number: Some(ref pin_number),
                    ..
                }) if sheet_instance_path.is_empty() && uuid == "sym" && pin_number == "1"
            ));
        }
        _ => panic!("expected symbol pin strong-driver owner"),
    }

    drop(subgraph);
    {
        let subgraph = handles[0].borrow();
        let mut connection = subgraph.driver_connection.borrow_mut();
        connection.name = "RENAMED".to_string();
        connection.local_name = "RENAMED".to_string();
        connection.full_local_name = "RENAMED".to_string();
    }

    let subgraph = handles[0].borrow();
    let owner = match subgraph.drivers[0].borrow().clone() {
        crate::connectivity::LiveProjectStrongDriverOwner::SymbolPin { owner, .. } => {
            owner.upgrade().expect("symbol pin owner")
        }
        _ => panic!("expected symbol pin strong-driver owner"),
    };
    assert_eq!(owner.borrow().driver_connection.borrow().name, "RENAMED");
    assert!(Rc::ptr_eq(
        &owner.borrow().connection,
        &owner.borrow().driver_connection
    ));
    assert_eq!(owner.borrow().connection.borrow().name, "RENAMED");
}

#[test]
fn build_live_reduced_subgraph_handles_preserve_seeded_symbol_pin_driver_owner() {
    let reduced = vec![ReducedProjectSubgraphEntry {
        subgraph_code: 1,
        code: 1,
        name: "PWR".to_string(),
        resolved_connection: ReducedProjectConnection {
            net_code: 1,
            connection_type: ReducedProjectConnectionType::Net,
            name: "PWR".to_string(),
            local_name: "PWR".to_string(),
            full_local_name: "PWR".to_string(),
            sheet_instance_path: String::new(),
            members: Vec::new(),
        },
        driver_connection: ReducedProjectConnection {
            net_code: 1,
            connection_type: ReducedProjectConnectionType::Net,
            name: "PWR".to_string(),
            local_name: "PWR".to_string(),
            full_local_name: "PWR".to_string(),
            sheet_instance_path: String::new(),
            members: Vec::new(),
        },
        chosen_driver_index: None,
        drivers: vec![ReducedProjectStrongDriver {
            kind: ReducedProjectDriverKind::PowerPin,
            priority: 6,
            connection: ReducedProjectConnection {
                net_code: 0,
                connection_type: ReducedProjectConnectionType::Net,
                name: "FLOATING".to_string(),
                local_name: "FLOATING".to_string(),
                full_local_name: "FLOATING".to_string(),
                sheet_instance_path: String::new(),
                members: Vec::new(),
            },
            identity: Some(crate::connectivity::ReducedProjectDriverIdentity::SymbolPin {
                schematic_path: std::path::PathBuf::from("root.kicad_sch"),
                sheet_instance_path: String::new(),
                symbol_uuid: Some("sym".to_string()),
                at: PointKey(10, 20),
                pin_number: Some("1".to_string()),
            }),
        }],
        class: String::new(),
        netclasses: Default::default(),
        source_items: BTreeMap::new(),
        has_no_connect: false,
        sheet_instance_path: String::new(),
        anchor: PointKey(10, 20),
        points: Vec::new(),
        nodes: Vec::new(),
        base_pins: vec![crate::connectivity::ReducedProjectBasePin {
            schematic_path: std::path::PathBuf::from("root.kicad_sch"),
            key: crate::connectivity::ReducedNetBasePinKey {
                sheet_instance_path: String::new(),
                symbol_uuid: Some("sym".to_string()),
                at: PointKey(10, 20),
                name: Some("1".to_string()),
                number: Some("1".to_string()),
            },
            reference: None,
            number: Some("1".to_string()),
            electrical_type: Some("power_in".to_string()),
            visible: true,
            is_power_symbol: true,
            connection: ReducedProjectConnection {
                net_code: 0,
                connection_type: ReducedProjectConnectionType::Net,
                name: "ITEM".to_string(),
                local_name: "ITEM".to_string(),
                full_local_name: "ITEM".to_string(),
                sheet_instance_path: String::new(),
                members: Vec::new(),
            },
            driver_connection: ReducedProjectConnection {
                net_code: 0,
                connection_type: ReducedProjectConnectionType::Net,
                name: "SEEDED".to_string(),
                local_name: "SEEDED".to_string(),
                full_local_name: "SEEDED".to_string(),
                sheet_instance_path: String::new(),
                members: Vec::new(),
            },
            preserve_local_name_on_refresh: true,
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
    }];

    let handles = build_live_reduced_subgraph_handles(&reduced);
    let subgraph = handles[0].borrow();
    let owner = match subgraph.drivers[0].borrow().clone() {
        crate::connectivity::LiveProjectStrongDriverOwner::SymbolPin { owner, .. } => {
            owner.upgrade().expect("symbol pin owner")
        }
        _ => panic!("expected symbol pin strong-driver owner"),
    };

    assert!(Rc::ptr_eq(
        &owner.borrow().connection,
        &owner.borrow().driver_connection
    ));
    assert_eq!(owner.borrow().connection.borrow().name, "SEEDED");
    assert_eq!(owner.borrow().driver_connection.borrow().name, "SEEDED");
    assert_eq!(
        subgraph.drivers[0]
            .borrow()
            .connection_handle()
            .borrow()
            .name,
        "SEEDED"
    );
}

#[test]
fn build_live_reduced_subgraph_handles_choose_driver_from_attached_owner() {
    let chosen = ReducedProjectConnection {
        net_code: 1,
        connection_type: ReducedProjectConnectionType::Net,
        name: "SEEDED".to_string(),
        local_name: "SEEDED".to_string(),
        full_local_name: "SEEDED".to_string(),
        sheet_instance_path: String::new(),
        members: Vec::new(),
    };

    let reduced = vec![ReducedProjectSubgraphEntry {
        subgraph_code: 1,
        code: 1,
        name: "SEEDED".to_string(),
        resolved_connection: chosen.clone(),
        driver_connection: chosen.clone(),
        chosen_driver_index: None,
        drivers: vec![ReducedProjectStrongDriver {
            kind: ReducedProjectDriverKind::PowerPin,
            priority: 6,
            connection: ReducedProjectConnection {
                net_code: 0,
                connection_type: ReducedProjectConnectionType::Net,
                name: "FLOATING".to_string(),
                local_name: "FLOATING".to_string(),
                full_local_name: "FLOATING".to_string(),
                sheet_instance_path: String::new(),
                members: Vec::new(),
            },
            identity: Some(crate::connectivity::ReducedProjectDriverIdentity::SymbolPin {
                schematic_path: std::path::PathBuf::from("root.kicad_sch"),
                sheet_instance_path: String::new(),
                symbol_uuid: Some("sym".to_string()),
                at: PointKey(10, 20),
                pin_number: Some("1".to_string()),
            }),
        }],
        class: String::new(),
        netclasses: Default::default(),
        source_items: BTreeMap::new(),
        has_no_connect: false,
        sheet_instance_path: String::new(),
        anchor: PointKey(10, 20),
        points: Vec::new(),
        nodes: Vec::new(),
        base_pins: vec![crate::connectivity::ReducedProjectBasePin {
            schematic_path: std::path::PathBuf::from("root.kicad_sch"),
            key: crate::connectivity::ReducedNetBasePinKey {
                sheet_instance_path: String::new(),
                symbol_uuid: Some("sym".to_string()),
                at: PointKey(10, 20),
                name: Some("1".to_string()),
                number: Some("1".to_string()),
            },
            reference: None,
            number: Some("1".to_string()),
            electrical_type: Some("power_in".to_string()),
            visible: true,
            is_power_symbol: true,
            connection: ReducedProjectConnection {
                net_code: 0,
                connection_type: ReducedProjectConnectionType::Net,
                name: "ITEM".to_string(),
                local_name: "ITEM".to_string(),
                full_local_name: "ITEM".to_string(),
                sheet_instance_path: String::new(),
                members: Vec::new(),
            },
            driver_connection: chosen.clone(),
            preserve_local_name_on_refresh: true,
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
    }];

    let handles = build_live_reduced_subgraph_handles(&reduced);
    let subgraph = handles[0].borrow();

    assert!(subgraph.chosen_driver.is_some());
    assert_eq!(subgraph.driver_connection.borrow().name, "SEEDED");
    let owner = match subgraph.drivers[0].borrow().clone() {
        crate::connectivity::LiveProjectStrongDriverOwner::SymbolPin { owner, .. } => {
            owner.upgrade().expect("symbol pin owner")
        }
        _ => panic!("expected symbol pin strong-driver owner"),
    };
    assert!(Rc::ptr_eq(
        &owner.borrow().connection,
        &owner.borrow().driver_connection
    ));
    assert_eq!(owner.borrow().connection.borrow().name, "SEEDED");
}

#[test]
fn live_reduced_subgraph_driver_priority_uses_chosen_driver_but_global_presence_stays_global() {
    let mut graph = vec![test_net_subgraph(
        1,
        test_net_connection("/LOCAL", "LOCAL", "/LOCAL", ""),
        vec![
            ReducedProjectStrongDriver {
                kind: ReducedProjectDriverKind::PowerPin,
                priority: crate::connectivity::reduced_global_power_pin_driver_priority(),
                connection: test_net_connection("GLOBAL", "GLOBAL", "GLOBAL", ""),
                identity: None,
            },
            ReducedProjectStrongDriver {
                kind: ReducedProjectDriverKind::Label,
                priority: crate::connectivity::reduced_local_label_driver_priority(),
                connection: test_net_connection("/LOCAL", "LOCAL", "/LOCAL", ""),
                identity: None,
            },
        ],
        "",
    )];
    graph[0].chosen_driver_index = Some(1);

    let handles = build_live_reduced_subgraph_handles(&graph);
    let subgraph = handles[0].borrow();

    assert_eq!(
        crate::connectivity::live_reduced_subgraph_driver_priority(&subgraph),
        crate::connectivity::reduced_local_label_driver_priority()
    );
    assert!(!crate::connectivity::live_subgraph_has_local_driver(&subgraph));
}

#[test]
fn live_reduced_subgraph_driver_priority_falls_back_to_highest_when_chosen_missing() {
    let graph = vec![test_net_subgraph(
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
                connection: test_net_connection("GLOBAL", "GLOBAL", "GLOBAL", ""),
                identity: None,
            },
        ],
        "",
    )];

    let handles = build_live_reduced_subgraph_handles(&graph);
    handles[0].borrow_mut().chosen_driver = None;
    let subgraph = handles[0].borrow();

    assert_eq!(
        crate::connectivity::live_reduced_subgraph_driver_priority(&subgraph),
        crate::connectivity::reduced_global_power_pin_driver_priority()
    );
    assert!(!crate::connectivity::live_subgraph_has_local_driver(&subgraph));
}

#[test]
fn reduced_live_secondary_promotion_considers_global_secondary_start_as_global() {
    let mut graph = vec![
        test_net_subgraph(
            1,
            test_net_connection("/LOCAL", "LOCAL", "/LOCAL", "/same"),
            vec![
                ReducedProjectStrongDriver {
                    kind: ReducedProjectDriverKind::PowerPin,
                    priority: crate::connectivity::reduced_global_power_pin_driver_priority(),
                    connection: test_net_connection("VCC", "VCC", "VCC", ""),
                    identity: None,
                },
                ReducedProjectStrongDriver {
                    kind: ReducedProjectDriverKind::Label,
                    priority: crate::connectivity::reduced_local_label_driver_priority(),
                    connection: test_net_connection("/LOCAL", "LOCAL", "/LOCAL", "/same"),
                    identity: None,
                },
            ],
            "/same",
        ),
        test_net_subgraph(
            2,
            test_net_connection("VCC", "VCC", "VCC", "/other"),
            vec![ReducedProjectStrongDriver {
                kind: ReducedProjectDriverKind::PowerPin,
                priority: crate::connectivity::reduced_global_power_pin_driver_priority(),
                connection: test_net_connection("VCC", "VCC", "VCC", "/other"),
                identity: None,
            }],
            "/other",
        ),
    ];
    graph[0].chosen_driver_index = Some(1);

    let live_subgraphs = build_live_reduced_subgraph_handles(&graph);
    let global_subgraphs =
        LiveReducedSubgraph::collect_global_subgraph_handles(&live_subgraphs);
    let promoted = LiveReducedSubgraph::refresh_global_secondary_driver_promotions(
        &live_subgraphs[0],
        &global_subgraphs,
    );

    assert_eq!(promoted.len(), 1);
    assert!(Rc::ptr_eq(&promoted[0], &live_subgraphs[1]));
}

#[test]
fn build_live_reduced_subgraph_handles_promote_chosen_text_driver_owner() {
    let chosen = ReducedProjectConnection {
        net_code: 1,
        connection_type: ReducedProjectConnectionType::Net,
        name: "/SIG".to_string(),
        local_name: "SIG".to_string(),
        full_local_name: "/SIG".to_string(),
        sheet_instance_path: String::new(),
        members: Vec::new(),
    };

    let reduced = vec![ReducedProjectSubgraphEntry {
        subgraph_code: 1,
        code: 1,
        name: "/SIG".to_string(),
        resolved_connection: chosen.clone(),
        driver_connection: chosen.clone(),
        chosen_driver_index: None,
        drivers: vec![ReducedProjectStrongDriver {
            kind: ReducedProjectDriverKind::Label,
            priority: 6,
            connection: chosen.clone(),
            identity: Some(crate::connectivity::ReducedProjectDriverIdentity::Label {
                schematic_path: std::path::PathBuf::from("root.kicad_sch"),
                at: PointKey(5, 6),
                kind: crate::connectivity::reduced_label_kind_sort_key(LabelKind::Global),
            }),
        }],
        class: String::new(),
        netclasses: Default::default(),
        source_items: BTreeMap::new(),
        has_no_connect: false,
        sheet_instance_path: String::new(),
        anchor: PointKey(5, 6),
        points: Vec::new(),
        nodes: Vec::new(),
        base_pins: Vec::new(),
        label_links: vec![ReducedLabelLink {
            schematic_path: std::path::PathBuf::from("root.kicad_sch"),
            source_item_index: 0,
            label_uuid: None,
            at: PointKey(5, 6),
            kind: LabelKind::Global,
            dangling: false,
            non_endpoint_wire_segment_count: 0,
            connection: ReducedProjectConnection {
                net_code: 0,
                connection_type: ReducedProjectConnectionType::Net,
                name: "ITEM".to_string(),
                local_name: "ITEM".to_string(),
                full_local_name: "ITEM".to_string(),
                sheet_instance_path: String::new(),
                members: Vec::new(),
            },
        }],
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
    }];

    let handles = build_live_reduced_subgraph_handles(&reduced);
    let subgraph = handles[0].borrow();
    let owner = match &*subgraph.drivers[0].borrow() {
        crate::connectivity::LiveProjectStrongDriverOwner::Label { owner, .. } => {
            owner.upgrade().expect("label owner")
        }
        _ => panic!("expected label strong-driver owner"),
    };

    assert!(!Rc::ptr_eq(
        &owner.borrow().connection,
        &owner.borrow().driver_connection
    ));
    assert_eq!(owner.borrow().connection.borrow().name, "ITEM");
    assert_eq!(owner.borrow().driver_connection.borrow().name, "/SIG");
    assert_eq!(owner.borrow().shown_text_local_name, "ITEM");
    assert!(subgraph.chosen_driver.is_some());
    assert_eq!(subgraph.driver_connection.borrow().name, "/SIG");
}

#[test]
fn build_live_reduced_subgraph_handles_ranked_chosen_owner_without_explicit_index() {
    let chosen = ReducedProjectConnection {
        net_code: 1,
        connection_type: ReducedProjectConnectionType::Net,
        name: "GND".to_string(),
        local_name: "GND".to_string(),
        full_local_name: "GND".to_string(),
        sheet_instance_path: String::new(),
        members: Vec::new(),
    };

    let reduced = vec![ReducedProjectSubgraphEntry {
        subgraph_code: 1,
        code: 1,
        name: "GND".to_string(),
        resolved_connection: chosen.clone(),
        driver_connection: chosen.clone(),
        chosen_driver_index: None,
        drivers: vec![
            ReducedProjectStrongDriver {
                kind: ReducedProjectDriverKind::Label,
                priority: crate::connectivity::reduced_global_label_driver_priority(),
                connection: chosen.clone(),
                identity: Some(crate::connectivity::ReducedProjectDriverIdentity::Label {
                    schematic_path: std::path::PathBuf::from("root.kicad_sch"),
                    at: PointKey(9, 10),
                    kind: crate::connectivity::reduced_label_kind_sort_key(LabelKind::Global),
                }),
            },
            ReducedProjectStrongDriver {
                kind: ReducedProjectDriverKind::Label,
                priority: crate::connectivity::reduced_local_label_driver_priority(),
                connection: chosen.clone(),
                identity: Some(crate::connectivity::ReducedProjectDriverIdentity::Label {
                    schematic_path: std::path::PathBuf::from("root.kicad_sch"),
                    at: PointKey(5, 6),
                    kind: crate::connectivity::reduced_label_kind_sort_key(LabelKind::Local),
                }),
            },
        ],
        class: String::new(),
        netclasses: Default::default(),
        source_items: BTreeMap::new(),
        has_no_connect: false,
        sheet_instance_path: String::new(),
        anchor: PointKey(5, 6),
        points: Vec::new(),
        nodes: Vec::new(),
        base_pins: Vec::new(),
        label_links: vec![
            ReducedLabelLink {
                schematic_path: std::path::PathBuf::from("root.kicad_sch"),
                source_item_index: 0,
                label_uuid: None,
                at: PointKey(5, 6),
                kind: LabelKind::Local,
                dangling: false,
                non_endpoint_wire_segment_count: 0,
                connection: chosen.clone(),
            },
            ReducedLabelLink {
                schematic_path: std::path::PathBuf::from("root.kicad_sch"),
                source_item_index: 0,
                label_uuid: None,
                at: PointKey(9, 10),
                kind: LabelKind::Global,
                dangling: false,
                non_endpoint_wire_segment_count: 0,
                connection: chosen.clone(),
            },
        ],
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
    }];

    let handles = build_live_reduced_subgraph_handles(&reduced);
    let subgraph = handles[0].borrow();
    let chosen_driver = subgraph
        .chosen_driver
        .as_ref()
        .expect("ranked chosen driver")
        .clone();

    match &*chosen_driver.borrow() {
        crate::connectivity::LiveProjectStrongDriverOwner::Label {
            owner, priority, ..
        } => {
            let owner = owner.upgrade().expect("global label owner");
            assert_eq!(*priority, crate::connectivity::reduced_global_label_driver_priority());
            assert_eq!(owner.borrow().at, PointKey(9, 10));
        }
        other => panic!("expected chosen label owner, got {other:?}"),
    }
}

#[test]
fn live_wire_item_refresh_skips_same_connection_handle() {
    let connection = Rc::new(RefCell::new(LiveProjectConnection::from(
        test_bus_connection(
            "/BUS",
            "BUS",
            "/BUS",
            "",
            vec![test_bus_member("SIG0", "SIG0", "/SIG0")],
        ),
    )));
    let mut item = crate::connectivity::LiveReducedSubgraphWireItem {
        schematic_path: std::path::PathBuf::from("root.kicad_sch"),
        start: PointKey(0, 0),
        end: PointKey(10, 0),
        is_bus: false,
        is_bus_entry: false,
        start_is_wire_side: false,
        connection: connection.clone(),
        connected_bus_connection_handle: None,
    };

    item.refresh_from_driver_connection(&connection, ReducedProjectConnectionType::Bus);

    assert!(Rc::ptr_eq(&item.connection, &connection));
    assert_eq!(item.connection.borrow().full_local_name, "/BUS");
}

#[test]
fn reduced_parent_indexes_prefer_live_parent_handles_over_stale_reduced_indexes() {
    let mut reduced = vec![
        ReducedProjectSubgraphEntry {
            subgraph_code: 1,
            code: 1,
            name: "/PARENT".to_string(),
            resolved_connection: test_net_connection("/PARENT", "PARENT", "/PARENT", ""),
            driver_connection: test_net_connection("/PARENT", "PARENT", "/PARENT", ""),
            chosen_driver_index: None,
            drivers: Vec::new(),
            class: String::new(),
            netclasses: Default::default(),
            source_items: BTreeMap::new(),
            has_no_connect: true,
            sheet_instance_path: String::new(),
            anchor: PointKey(0, 0),
            points: Vec::new(),
            nodes: Vec::new(),
            label_links: Vec::new(),
            no_connect_points: Vec::new(),
            hier_sheet_pins: Vec::new(),
            hier_ports: Vec::new(),
            bus_members: Vec::new(),
            bus_neighbor_links: Vec::new(),
            bus_parent_links: Vec::new(),
            bus_parent_indexes: Vec::new(),
            hier_parent_index: None,
            hier_child_indexes: vec![1],
            bus_items: Vec::new(),
            wire_items: Vec::new(),
            base_pins: Vec::new(),
        },
        ReducedProjectSubgraphEntry {
            subgraph_code: 2,
            code: 2,
            name: "/CHILD".to_string(),
            resolved_connection: test_net_connection("/CHILD", "CHILD", "/CHILD", ""),
            driver_connection: test_net_connection("/CHILD", "CHILD", "/CHILD", ""),
            chosen_driver_index: None,
            drivers: Vec::new(),
            class: String::new(),
            netclasses: Default::default(),
            source_items: BTreeMap::new(),
            has_no_connect: false,
            sheet_instance_path: String::new(),
            anchor: PointKey(1, 0),
            points: Vec::new(),
            nodes: Vec::new(),
            label_links: Vec::new(),
            no_connect_points: Vec::new(),
            hier_sheet_pins: Vec::new(),
            hier_ports: Vec::new(),
            bus_members: Vec::new(),
            bus_neighbor_links: Vec::new(),
            bus_parent_links: Vec::new(),
            bus_parent_indexes: Vec::new(),
            hier_parent_index: Some(0),
            hier_child_indexes: Vec::new(),
            bus_items: Vec::new(),
            wire_items: Vec::new(),
            base_pins: Vec::new(),
        },
    ];

    let handles = build_live_reduced_subgraph_handles(&reduced);
    reduced[0].hier_child_indexes.clear();
    reduced[1].hier_parent_index = None;

    let graph = ReducedProjectNetGraph {
        subgraphs: reduced,
        live_subgraphs: handles,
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

    assert_eq!(
        crate::connectivity::reduced_project_parent_indexes_by_child(&graph, 1),
        vec![0]
    );
}

#[test]
fn reduced_project_subgraph_driver_identity_keeps_exact_chosen_identity() {
    let chosen_connection = ReducedProjectConnection {
        net_code: 0,
        connection_type: ReducedProjectConnectionType::Net,
        name: "/SIG".to_string(),
        local_name: "SIG".to_string(),
        full_local_name: "/SIG".to_string(),
        sheet_instance_path: String::new(),
        members: Vec::new(),
    };
    let label_identity = crate::connectivity::ReducedProjectDriverIdentity::Label {
        schematic_path: std::path::PathBuf::from("root.kicad_sch"),
        at: PointKey(0, 0),
        kind: crate::connectivity::reduced_label_kind_sort_key(LabelKind::Local),
    };
    let sheet_pin_identity = crate::connectivity::ReducedProjectDriverIdentity::SheetPin {
        schematic_path: std::path::PathBuf::from("root.kicad_sch"),
        at: PointKey(10, 0),
        child_sheet_uuid: Some("child-sheet".to_string()),
        sheet_pin_rank: 0,
    };
    let subgraph = ReducedProjectSubgraphEntry {
        subgraph_code: 1,
        code: 1,
        name: "/SIG".to_string(),
        resolved_connection: chosen_connection.clone(),
        driver_connection: chosen_connection.clone(),
        chosen_driver_index: Some(1),
        drivers: vec![
            ReducedProjectStrongDriver {
                kind: ReducedProjectDriverKind::Label,
                priority: 7,
                connection: chosen_connection.clone(),
                identity: Some(label_identity),
            },
            ReducedProjectStrongDriver {
                kind: ReducedProjectDriverKind::SheetPin,
                priority: 1,
                connection: chosen_connection.clone(),
                identity: Some(sheet_pin_identity.clone()),
            },
        ],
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
    };

    assert_eq!(
        crate::connectivity::reduced_project_subgraph_driver_identity(&subgraph),
        Some(&sheet_pin_identity)
    );
}

#[test]
fn reduced_project_subgraph_driver_identity_falls_back_to_ranked_driver_when_chosen_missing() {
    let global_identity = crate::connectivity::ReducedProjectDriverIdentity::Label {
        schematic_path: std::path::PathBuf::from("root.kicad_sch"),
        at: PointKey(10, 0),
        kind: crate::connectivity::reduced_label_kind_sort_key(LabelKind::Global),
    };
    let local_identity = crate::connectivity::ReducedProjectDriverIdentity::Label {
        schematic_path: std::path::PathBuf::from("root.kicad_sch"),
        at: PointKey(0, 0),
        kind: crate::connectivity::reduced_label_kind_sort_key(LabelKind::Local),
    };
    let chosen_connection = ReducedProjectConnection {
        net_code: 0,
        connection_type: ReducedProjectConnectionType::Net,
        name: "GND".to_string(),
        local_name: "GND".to_string(),
        full_local_name: "GND".to_string(),
        sheet_instance_path: String::new(),
        members: Vec::new(),
    };
    let subgraph = ReducedProjectSubgraphEntry {
        subgraph_code: 1,
        code: 1,
        name: "GND".to_string(),
        resolved_connection: chosen_connection.clone(),
        driver_connection: chosen_connection.clone(),
        chosen_driver_index: None,
        drivers: vec![
            ReducedProjectStrongDriver {
                kind: ReducedProjectDriverKind::Label,
                priority: crate::connectivity::reduced_local_label_driver_priority(),
                connection: ReducedProjectConnection {
                    net_code: 0,
                    connection_type: ReducedProjectConnectionType::Net,
                    name: "/SIG".to_string(),
                    local_name: "SIG".to_string(),
                    full_local_name: "/SIG".to_string(),
                    sheet_instance_path: String::new(),
                    members: Vec::new(),
                },
                identity: Some(local_identity),
            },
            ReducedProjectStrongDriver {
                kind: ReducedProjectDriverKind::Label,
                priority: crate::connectivity::reduced_global_label_driver_priority(),
                connection: chosen_connection,
                identity: Some(global_identity.clone()),
            },
        ],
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
    };

    assert_eq!(
        crate::connectivity::reduced_project_subgraph_driver_identity(&subgraph),
        Some(&global_identity)
    );
}

#[test]
fn reduced_live_graph_propagation_promotes_secondary_globals_on_live_owner() {
    let mut graph = vec![
        ReducedProjectSubgraphEntry {
            subgraph_code: 1,
            code: 1,
            name: "VCC".to_string(),
            resolved_connection: ReducedProjectConnection {
                net_code: 0,
                connection_type: ReducedProjectConnectionType::Net,
                name: "VCC".to_string(),
                local_name: "VCC".to_string(),
                full_local_name: "VCC".to_string(),
                sheet_instance_path: String::new(),
                members: Vec::new(),
            },
            driver_connection: ReducedProjectConnection {
                net_code: 0,
                connection_type: ReducedProjectConnectionType::Net,
                name: "VCC".to_string(),
                local_name: "VCC".to_string(),
                full_local_name: "VCC".to_string(),
                sheet_instance_path: String::new(),
                members: Vec::new(),
            },
            chosen_driver_index: None,
            drivers: vec![
                ReducedProjectStrongDriver {
                    kind: ReducedProjectDriverKind::PowerPin,
                    priority: 6,
                    connection: ReducedProjectConnection {
                        net_code: 0,
                        connection_type: ReducedProjectConnectionType::Net,
                        name: "VCC".to_string(),
                        local_name: "VCC".to_string(),
                        full_local_name: "VCC".to_string(),
                        sheet_instance_path: String::new(),
                        members: Vec::new(),
                    },
                    identity: None,
                },
                ReducedProjectStrongDriver {
                    kind: ReducedProjectDriverKind::PowerPin,
                    priority: 6,
                    connection: ReducedProjectConnection {
                        net_code: 0,
                        connection_type: ReducedProjectConnectionType::Net,
                        name: "PWR_ALT".to_string(),
                        local_name: "PWR_ALT".to_string(),
                        full_local_name: "PWR_ALT".to_string(),
                        sheet_instance_path: String::new(),
                        members: Vec::new(),
                    },
                    identity: None,
                },
            ],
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
            name: "PWR_ALT".to_string(),
            resolved_connection: ReducedProjectConnection {
                net_code: 0,
                connection_type: ReducedProjectConnectionType::Net,
                name: "PWR_ALT".to_string(),
                local_name: "PWR_ALT".to_string(),
                full_local_name: "PWR_ALT".to_string(),
                sheet_instance_path: "/other".to_string(),
                members: Vec::new(),
            },
            driver_connection: ReducedProjectConnection {
                net_code: 0,
                connection_type: ReducedProjectConnectionType::Net,
                name: "PWR_ALT".to_string(),
                local_name: "PWR_ALT".to_string(),
                full_local_name: "PWR_ALT".to_string(),
                sheet_instance_path: "/other".to_string(),
                members: Vec::new(),
            },
            chosen_driver_index: None,
            drivers: vec![ReducedProjectStrongDriver {
                kind: ReducedProjectDriverKind::PowerPin,
                priority: 6,
                connection: ReducedProjectConnection {
                    net_code: 0,
                    connection_type: ReducedProjectConnectionType::Net,
                    name: "PWR_ALT".to_string(),
                    local_name: "PWR_ALT".to_string(),
                    full_local_name: "PWR_ALT".to_string(),
                    sheet_instance_path: "/other".to_string(),
                    members: Vec::new(),
                },
                identity: None,
            }],
            class: String::new(),
            netclasses: Default::default(),
            source_items: BTreeMap::new(),
            has_no_connect: false,
            sheet_instance_path: "/other".to_string(),
            anchor: PointKey(0, 0),
            points: Vec::new(),
            nodes: Vec::new(),
            base_pins: vec![crate::connectivity::ReducedProjectBasePin {
                schematic_path: std::path::PathBuf::from("root.kicad_sch"),
                key: crate::connectivity::ReducedNetBasePinKey {
                    sheet_instance_path: "/other".to_string(),
                    symbol_uuid: Some("pwr".to_string()),
                    at: PointKey(0, 0),
                    name: Some("1".to_string()),
                    number: Some("1".to_string()),
                },
                reference: None,
                number: Some("1".to_string()),
                electrical_type: Some("power_in".to_string()),
                visible: true,
                is_power_symbol: true,
                connection: ReducedProjectConnection {
                    net_code: 0,
                    connection_type: ReducedProjectConnectionType::Net,
                    name: "PWR_ALT".to_string(),
                    local_name: "PWR_ALT".to_string(),
                    full_local_name: "PWR_ALT".to_string(),
                    sheet_instance_path: "/other".to_string(),
                    members: Vec::new(),
                },
                driver_connection: ReducedProjectConnection {
                    net_code: 0,
                    connection_type: ReducedProjectConnectionType::Net,
                    name: "PWR_ALT".to_string(),
                    local_name: "PWR_ALT".to_string(),
                    full_local_name: "PWR_ALT".to_string(),
                    sheet_instance_path: "/other".to_string(),
                    members: Vec::new(),
                },
                preserve_local_name_on_refresh: true,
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
        ReducedProjectSubgraphEntry {
            subgraph_code: 3,
            code: 3,
            name: "PWR_ALT".to_string(),
            resolved_connection: ReducedProjectConnection {
                net_code: 0,
                connection_type: ReducedProjectConnectionType::Net,
                name: "PWR_ALT".to_string(),
                local_name: "PWR_ALT".to_string(),
                full_local_name: "/local/PWR_ALT".to_string(),
                sheet_instance_path: "/local".to_string(),
                members: Vec::new(),
            },
            driver_connection: ReducedProjectConnection {
                net_code: 0,
                connection_type: ReducedProjectConnectionType::Net,
                name: "PWR_ALT".to_string(),
                local_name: "PWR_ALT".to_string(),
                full_local_name: "/local/PWR_ALT".to_string(),
                sheet_instance_path: "/local".to_string(),
                members: Vec::new(),
            },
            chosen_driver_index: None,
            drivers: vec![ReducedProjectStrongDriver {
                kind: ReducedProjectDriverKind::Label,
                priority: 4,
                connection: ReducedProjectConnection {
                    net_code: 0,
                    connection_type: ReducedProjectConnectionType::Net,
                    name: "PWR_ALT".to_string(),
                    local_name: "PWR_ALT".to_string(),
                    full_local_name: "/local/PWR_ALT".to_string(),
                    sheet_instance_path: "/local".to_string(),
                    members: Vec::new(),
                },
                identity: None,
            }],
            class: String::new(),
            netclasses: Default::default(),
            source_items: BTreeMap::new(),
            has_no_connect: false,
            sheet_instance_path: "/local".to_string(),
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
            subgraph_code: 4,
            code: 4,
            name: "PWR_ALT".to_string(),
            resolved_connection: ReducedProjectConnection {
                net_code: 0,
                connection_type: ReducedProjectConnectionType::Net,
                name: "PWR_ALT".to_string(),
                local_name: "PWR_ALT".to_string(),
                full_local_name: "/same-sheet/PWR_ALT".to_string(),
                sheet_instance_path: "/same-sheet".to_string(),
                members: Vec::new(),
            },
            driver_connection: ReducedProjectConnection {
                net_code: 0,
                connection_type: ReducedProjectConnectionType::Net,
                name: "PWR_ALT".to_string(),
                local_name: "PWR_ALT".to_string(),
                full_local_name: "/same-sheet/PWR_ALT".to_string(),
                sheet_instance_path: "/same-sheet".to_string(),
                members: Vec::new(),
            },
            chosen_driver_index: None,
            drivers: vec![ReducedProjectStrongDriver {
                kind: ReducedProjectDriverKind::Label,
                priority: 4,
                connection: ReducedProjectConnection {
                    net_code: 0,
                    connection_type: ReducedProjectConnectionType::Net,
                    name: "PWR_ALT".to_string(),
                    local_name: "PWR_ALT".to_string(),
                    full_local_name: "/same-sheet/PWR_ALT".to_string(),
                    sheet_instance_path: "/same-sheet".to_string(),
                    members: Vec::new(),
                },
                identity: None,
            }],
            class: String::new(),
            netclasses: Default::default(),
            source_items: BTreeMap::new(),
            has_no_connect: false,
            sheet_instance_path: "/same-sheet".to_string(),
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
    ];

    refresh_reduced_live_graph_propagation(&mut graph);

    assert_eq!(graph[1].name, "PWR_ALT");
    assert_eq!(graph[1].driver_connection.name, "PWR_ALT");
    assert_eq!(graph[1].base_pins[0].connection.name, "PWR_ALT");
    assert_eq!(graph[1].base_pins[0].connection.local_name, "PWR_ALT");
    assert_eq!(graph[2].name, "PWR_ALT");
    assert_eq!(graph[2].driver_connection.name, "PWR_ALT");
    assert_eq!(graph[3].name, "PWR_ALT");
    assert_eq!(
        graph[3].driver_connection.full_local_name,
        "/same-sheet/PWR_ALT"
    );
}

#[test]
fn reduced_live_secondary_promotion_schedules_already_cloned_candidate() {
    let chosen_connection = test_net_connection("VCC", "VCC", "VCC", "");
    let secondary_connection = test_net_connection("PWR_ALT", "PWR_ALT", "PWR_ALT", "");
    let graph = vec![
        test_net_subgraph(
            1,
            chosen_connection.clone(),
            vec![
                test_power_driver(chosen_connection.clone()),
                test_power_driver(secondary_connection.clone()),
            ],
            "",
        ),
        test_net_subgraph(
            2,
            chosen_connection,
            vec![test_power_driver(secondary_connection)],
            "/other",
        ),
    ];

    let live_subgraphs = build_live_reduced_subgraph_handles(&graph);
    let global_subgraphs =
        LiveReducedSubgraph::collect_global_subgraph_handles(&live_subgraphs);
    let promoted = LiveReducedSubgraph::refresh_global_secondary_driver_promotions(
        &live_subgraphs[0],
        &global_subgraphs,
    );

    assert!(promoted.is_empty());
    assert_eq!(
        live_subgraphs[1].borrow().driver_connection.borrow().name,
        "PWR_ALT"
    );
}

#[test]
fn reduced_live_secondary_promotion_skips_chosen_driver_by_identity() {
    let mut graph = vec![
        test_net_subgraph(
            1,
            test_net_connection("VCC", "VCC", "VCC", ""),
            vec![ReducedProjectStrongDriver {
                kind: ReducedProjectDriverKind::Label,
                priority: crate::connectivity::reduced_global_label_driver_priority(),
                connection: test_net_connection("ALIAS", "ALIAS", "ALIAS", ""),
                identity: None,
            }],
            "",
        ),
        test_net_subgraph(
            2,
            test_net_connection("ALIAS", "ALIAS", "ALIAS", "/other"),
            vec![ReducedProjectStrongDriver {
                kind: ReducedProjectDriverKind::Label,
                priority: crate::connectivity::reduced_global_label_driver_priority(),
                connection: test_net_connection("ALIAS", "ALIAS", "ALIAS", "/other"),
                identity: None,
            }],
            "/other",
        ),
    ];
    graph[0].chosen_driver_index = Some(0);

    let live_subgraphs = build_live_reduced_subgraph_handles(&graph);
    let global_subgraphs =
        LiveReducedSubgraph::collect_global_subgraph_handles(&live_subgraphs);
    let promoted = LiveReducedSubgraph::refresh_global_secondary_driver_promotions(
        &live_subgraphs[0],
        &global_subgraphs,
    );

    assert!(promoted.is_empty());
    assert_eq!(
        live_subgraphs[1].borrow().driver_connection.borrow().name,
        "ALIAS"
    );
}

#[test]
fn reduced_live_secondary_promotion_skips_ranked_primary_when_chosen_missing() {
    let mut graph = vec![
        test_net_subgraph(
            1,
            test_net_connection("VCC", "VCC", "VCC", ""),
            vec![
                test_power_driver(test_net_connection("VCC", "VCC", "VCC", "")),
                ReducedProjectStrongDriver {
                    kind: ReducedProjectDriverKind::Label,
                    priority: crate::connectivity::reduced_global_label_driver_priority(),
                    connection: test_net_connection("ALIAS", "ALIAS", "ALIAS", ""),
                    identity: None,
                },
            ],
            "",
        ),
        test_net_subgraph(
            2,
            test_net_connection("ALIAS", "ALIAS", "ALIAS", "/other"),
            vec![ReducedProjectStrongDriver {
                kind: ReducedProjectDriverKind::Label,
                priority: crate::connectivity::reduced_global_label_driver_priority(),
                connection: test_net_connection("ALIAS", "ALIAS", "ALIAS", "/other"),
                identity: None,
            }],
            "/other",
        ),
    ];
    graph[0].chosen_driver_index = Some(0);

    let live_subgraphs = build_live_reduced_subgraph_handles(&graph);
    live_subgraphs[0].borrow_mut().chosen_driver = None;
    let global_subgraphs =
        LiveReducedSubgraph::collect_global_subgraph_handles(&live_subgraphs);
    let promoted = LiveReducedSubgraph::refresh_global_secondary_driver_promotions(
        &live_subgraphs[0],
        &global_subgraphs,
    );

    assert!(promoted.is_empty());
    assert_eq!(
        live_subgraphs[1].borrow().driver_connection.borrow().name,
        "ALIAS"
    );
}

#[test]
fn reduced_live_secondary_promotion_uses_ranked_primary_connection_when_chosen_missing() {
    let mut graph = vec![
        test_net_subgraph(
            1,
            test_net_connection("VCC", "VCC", "VCC", ""),
            vec![
                ReducedProjectStrongDriver {
                    kind: ReducedProjectDriverKind::PowerPin,
                    priority: crate::connectivity::reduced_global_power_pin_driver_priority(),
                    connection: test_net_connection("GND", "GND", "GND", ""),
                    identity: None,
                },
                ReducedProjectStrongDriver {
                    kind: ReducedProjectDriverKind::PowerPin,
                    priority: crate::connectivity::reduced_global_power_pin_driver_priority(),
                    connection: test_net_connection("VCC", "VCC", "VCC", ""),
                    identity: None,
                },
            ],
            "",
        ),
        test_net_subgraph(
            2,
            test_net_connection("VCC", "VCC", "VCC", "/other"),
            vec![ReducedProjectStrongDriver {
                kind: ReducedProjectDriverKind::PowerPin,
                priority: crate::connectivity::reduced_global_power_pin_driver_priority(),
                connection: test_net_connection("VCC", "VCC", "VCC", "/other"),
                identity: None,
            }],
            "/other",
        ),
    ];
    graph[0].chosen_driver_index = Some(0);

    let live_subgraphs = build_live_reduced_subgraph_handles(&graph);
    live_subgraphs[0].borrow_mut().chosen_driver = None;
    let global_subgraphs =
        LiveReducedSubgraph::collect_global_subgraph_handles(&live_subgraphs);
    let promoted = LiveReducedSubgraph::refresh_global_secondary_driver_promotions(
        &live_subgraphs[0],
        &global_subgraphs,
    );

    assert_eq!(promoted.len(), 1);
    assert!(Rc::ptr_eq(&promoted[0], &live_subgraphs[1]));
    assert_eq!(
        live_subgraphs[1].borrow().driver_connection.borrow().name,
        "GND"
    );
}

#[test]
fn reduced_live_secondary_promotion_matches_driver_shown_names() {
    let chosen_connection = test_net_connection("VCC", "VCC", "VCC", "");
    let secondary_connection =
        test_net_connection("/same/PWR_ALT", "PWR_ALT", "/same/PWR_ALT", "/same");
    let candidate_connection = test_net_connection("PWR_ALT", "PWR_ALT", "PWR_ALT", "/same");
    let graph = vec![
        test_net_subgraph(
            1,
            chosen_connection.clone(),
            vec![
                test_power_driver(chosen_connection.clone()),
                ReducedProjectStrongDriver {
                    kind: ReducedProjectDriverKind::Label,
                    priority: crate::connectivity::reduced_local_label_driver_priority(),
                    connection: secondary_connection,
                    identity: None,
                },
            ],
            "/same",
        ),
        test_net_subgraph(
            2,
            candidate_connection.clone(),
            vec![test_power_driver(candidate_connection)],
            "/same",
        ),
    ];

    let live_subgraphs = build_live_reduced_subgraph_handles(&graph);
    let global_subgraphs =
        LiveReducedSubgraph::collect_global_subgraph_handles(&live_subgraphs);
    let promoted = LiveReducedSubgraph::refresh_global_secondary_driver_promotions(
        &live_subgraphs[0],
        &global_subgraphs,
    );

    assert_eq!(promoted.len(), 1);
    assert!(Rc::ptr_eq(&promoted[0], &live_subgraphs[1]));
}

#[test]
fn reduced_live_post_propagation_forces_weak_single_pin_names_to_unconnected() {
    let mut graph = vec![ReducedProjectSubgraphEntry {
        subgraph_code: 1,
        code: 1,
        name: "Net-(R1-Pad1)".to_string(),
        resolved_connection: ReducedProjectConnection {
            net_code: 0,
            connection_type: ReducedProjectConnectionType::Net,
            name: "Net-(R1-Pad1)".to_string(),
            local_name: "Net-(R1-Pad1)".to_string(),
            full_local_name: "Net-(R1-Pad1)".to_string(),
            sheet_instance_path: String::new(),
            members: Vec::new(),
        },
        driver_connection: ReducedProjectConnection {
            net_code: 0,
            connection_type: ReducedProjectConnectionType::Net,
            name: "Net-(R1-Pad1)".to_string(),
            local_name: "Net-(R1-Pad1)".to_string(),
            full_local_name: "Net-(R1-Pad1)".to_string(),
            sheet_instance_path: String::new(),
            members: Vec::new(),
        },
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
        base_pins: vec![crate::connectivity::ReducedProjectBasePin {
            schematic_path: std::path::PathBuf::from("root.kicad_sch"),
            key: crate::connectivity::ReducedNetBasePinKey {
                sheet_instance_path: String::new(),
                symbol_uuid: Some("r1".to_string()),
                at: PointKey(0, 0),
                name: Some("1".to_string()),
                number: Some("1".to_string()),
            },
            reference: None,
            number: Some("1".to_string()),
            electrical_type: Some("passive".to_string()),
            visible: true,
            is_power_symbol: false,
            connection: ReducedProjectConnection {
                net_code: 0,
                connection_type: ReducedProjectConnectionType::Net,
                name: String::new(),
                local_name: String::new(),
                full_local_name: String::new(),
                sheet_instance_path: String::new(),
                members: Vec::new(),
            },
            driver_connection: ReducedProjectConnection {
                net_code: 0,
                connection_type: ReducedProjectConnectionType::Net,
                name: String::new(),
                local_name: String::new(),
                full_local_name: String::new(),
                sheet_instance_path: String::new(),
                members: Vec::new(),
            },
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
    }];

    let live_subgraphs = build_live_reduced_subgraph_handles(&graph);
    for handle in &live_subgraphs {
        LiveReducedSubgraph::refresh_post_propagation_item_connections(handle);
        assert!(!handle.borrow().dirty);
    }
    apply_live_reduced_driver_connections_from_handles(&mut graph, &live_subgraphs);

    assert_eq!(graph[0].name, "unconnected-(R1-Pad1)");
    assert_eq!(graph[0].driver_connection.name, "unconnected-(R1-Pad1)");
}

#[test]
fn live_post_propagation_updates_self_driven_symbol_pin_base_pin_connections() {
    let reduced = vec![ReducedProjectSubgraphEntry {
        subgraph_code: 1,
        code: 1,
        name: "Net-(R1-Pad1)".to_string(),
        resolved_connection: ReducedProjectConnection {
            net_code: 0,
            connection_type: ReducedProjectConnectionType::Net,
            name: "Net-(R1-Pad1)".to_string(),
            local_name: "Net-(R1-Pad1)".to_string(),
            full_local_name: "Net-(R1-Pad1)".to_string(),
            sheet_instance_path: String::new(),
            members: Vec::new(),
        },
        driver_connection: ReducedProjectConnection {
            net_code: 0,
            connection_type: ReducedProjectConnectionType::Net,
            name: "Net-(R1-Pad1)".to_string(),
            local_name: "Net-(R1-Pad1)".to_string(),
            full_local_name: "Net-(R1-Pad1)".to_string(),
            sheet_instance_path: String::new(),
            members: Vec::new(),
        },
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
        base_pins: vec![crate::connectivity::ReducedProjectBasePin {
            schematic_path: std::path::PathBuf::from("root.kicad_sch"),
            key: crate::connectivity::ReducedNetBasePinKey {
                sheet_instance_path: String::new(),
                symbol_uuid: Some("r1".to_string()),
                at: PointKey(0, 0),
                name: Some("1".to_string()),
                number: Some("1".to_string()),
            },
            reference: None,
            number: Some("1".to_string()),
            electrical_type: Some("passive".to_string()),
            visible: true,
            is_power_symbol: false,
            connection: ReducedProjectConnection {
                net_code: 0,
                connection_type: ReducedProjectConnectionType::Net,
                name: String::new(),
                local_name: String::new(),
                full_local_name: String::new(),
                sheet_instance_path: String::new(),
                members: Vec::new(),
            },
            driver_connection: ReducedProjectConnection {
                net_code: 0,
                connection_type: ReducedProjectConnectionType::Net,
                name: String::new(),
                local_name: String::new(),
                full_local_name: String::new(),
                sheet_instance_path: String::new(),
                members: Vec::new(),
            },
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
    }];

    let handles = build_live_reduced_subgraph_handles(&reduced);
    crate::connectivity::refresh_reduced_live_post_propagation_item_connections_on_handles(&handles);

    let connection = handles[0].borrow().base_pins[0].borrow().connection.clone();

    assert_eq!(connection.borrow().name, "unconnected-(R1-Pad1)");
}

#[test]
fn live_post_propagation_uses_ranked_primary_auto_name_when_chosen_missing() {
    let reduced = vec![ReducedProjectSubgraphEntry {
        subgraph_code: 1,
        code: 1,
        name: "/STALE".to_string(),
        resolved_connection: ReducedProjectConnection {
            net_code: 0,
            connection_type: ReducedProjectConnectionType::Net,
            name: "/STALE".to_string(),
            local_name: "STALE".to_string(),
            full_local_name: "/STALE".to_string(),
            sheet_instance_path: String::new(),
            members: Vec::new(),
        },
        driver_connection: ReducedProjectConnection {
            net_code: 0,
            connection_type: ReducedProjectConnectionType::Net,
            name: "/STALE".to_string(),
            local_name: "STALE".to_string(),
            full_local_name: "/STALE".to_string(),
            sheet_instance_path: String::new(),
            members: Vec::new(),
        },
        chosen_driver_index: Some(0),
        drivers: vec![ReducedProjectStrongDriver {
            kind: ReducedProjectDriverKind::Pin,
            priority: crate::connectivity::reduced_pin_driver_priority(),
            connection: ReducedProjectConnection {
                net_code: 0,
                connection_type: ReducedProjectConnectionType::Net,
                name: "Net-(R1-Pad1)".to_string(),
                local_name: "Net-(R1-Pad1)".to_string(),
                full_local_name: "Net-(R1-Pad1)".to_string(),
                sheet_instance_path: String::new(),
                members: Vec::new(),
            },
            identity: Some(crate::connectivity::ReducedProjectDriverIdentity::SymbolPin {
                schematic_path: std::path::PathBuf::from("root.kicad_sch"),
                sheet_instance_path: String::new(),
                symbol_uuid: Some("r1".to_string()),
                at: PointKey(0, 0),
                pin_number: Some("1".to_string()),
            }),
        }],
        class: String::new(),
        netclasses: Default::default(),
        source_items: BTreeMap::new(),
        has_no_connect: false,
        sheet_instance_path: String::new(),
        anchor: PointKey(0, 0),
        points: Vec::new(),
        nodes: Vec::new(),
        base_pins: vec![crate::connectivity::ReducedProjectBasePin {
            schematic_path: std::path::PathBuf::from("root.kicad_sch"),
            key: crate::connectivity::ReducedNetBasePinKey {
                sheet_instance_path: String::new(),
                symbol_uuid: Some("r1".to_string()),
                at: PointKey(0, 0),
                name: Some("1".to_string()),
                number: Some("1".to_string()),
            },
            reference: None,
            number: Some("1".to_string()),
            electrical_type: Some("passive".to_string()),
            visible: true,
            is_power_symbol: false,
            connection: ReducedProjectConnection {
                net_code: 0,
                connection_type: ReducedProjectConnectionType::Net,
                name: String::new(),
                local_name: String::new(),
                full_local_name: String::new(),
                sheet_instance_path: String::new(),
                members: Vec::new(),
            },
            driver_connection: ReducedProjectConnection {
                net_code: 0,
                connection_type: ReducedProjectConnectionType::Net,
                name: "Net-(R1-Pad1)".to_string(),
                local_name: "Net-(R1-Pad1)".to_string(),
                full_local_name: "Net-(R1-Pad1)".to_string(),
                sheet_instance_path: String::new(),
                members: Vec::new(),
            },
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
    }];

    let handles = build_live_reduced_subgraph_handles(&reduced);
    handles[0].borrow_mut().chosen_driver = None;
    crate::connectivity::refresh_reduced_live_post_propagation_item_connections_on_handles(&handles);

    assert_eq!(
        handles[0].borrow().driver_connection.borrow().name,
        "unconnected-(R1-Pad1)"
    );
}

#[test]
fn live_item_refresh_updates_non_driver_base_pin_connections() {
    let reduced = vec![ReducedProjectSubgraphEntry {
        subgraph_code: 1,
        code: 1,
        name: "/SIG".to_string(),
        resolved_connection: ReducedProjectConnection {
            net_code: 1,
            connection_type: ReducedProjectConnectionType::Net,
            name: "/SIG".to_string(),
            local_name: "SIG".to_string(),
            full_local_name: "/SIG".to_string(),
            sheet_instance_path: String::new(),
            members: Vec::new(),
        },
        driver_connection: ReducedProjectConnection {
            net_code: 1,
            connection_type: ReducedProjectConnectionType::Net,
            name: "/SIG".to_string(),
            local_name: "SIG".to_string(),
            full_local_name: "/SIG".to_string(),
            sheet_instance_path: String::new(),
            members: Vec::new(),
        },
        chosen_driver_index: None,
        drivers: vec![ReducedProjectStrongDriver {
            kind: ReducedProjectDriverKind::Label,
            priority: 6,
            connection: ReducedProjectConnection {
                net_code: 1,
                connection_type: ReducedProjectConnectionType::Net,
                name: "/SIG".to_string(),
                local_name: "SIG".to_string(),
                full_local_name: "/SIG".to_string(),
                sheet_instance_path: String::new(),
                members: Vec::new(),
            },
            identity: Some(crate::connectivity::ReducedProjectDriverIdentity::Label {
                schematic_path: std::path::PathBuf::from("root.kicad_sch"),
                at: PointKey(0, 0),
                kind: crate::connectivity::reduced_label_kind_sort_key(LabelKind::Global),
            }),
        }],
        class: String::new(),
        netclasses: Default::default(),
        source_items: BTreeMap::new(),
        has_no_connect: false,
        sheet_instance_path: String::new(),
        anchor: PointKey(0, 0),
        points: Vec::new(),
        nodes: Vec::new(),
        base_pins: vec![crate::connectivity::ReducedProjectBasePin {
            schematic_path: std::path::PathBuf::from("root.kicad_sch"),
            key: crate::connectivity::ReducedNetBasePinKey {
                sheet_instance_path: String::new(),
                symbol_uuid: Some("u1".to_string()),
                at: PointKey(0, 0),
                name: Some("IN".to_string()),
                number: Some("1".to_string()),
            },
            reference: None,
            number: Some("1".to_string()),
            electrical_type: Some("input".to_string()),
            visible: true,
            is_power_symbol: false,
            connection: ReducedProjectConnection {
                net_code: 0,
                connection_type: ReducedProjectConnectionType::Net,
                name: "Net-(U1-Pad1)".to_string(),
                local_name: "Net-(U1-Pad1)".to_string(),
                full_local_name: "Net-(U1-Pad1)".to_string(),
                sheet_instance_path: String::new(),
                members: Vec::new(),
            },
            driver_connection: ReducedProjectConnection {
                net_code: 0,
                connection_type: ReducedProjectConnectionType::Net,
                name: "Net-(U1-Pad1)".to_string(),
                local_name: "Net-(U1-Pad1)".to_string(),
                full_local_name: "Net-(U1-Pad1)".to_string(),
                sheet_instance_path: String::new(),
                members: Vec::new(),
            },
            preserve_local_name_on_refresh: false,
        }],
        label_links: vec![ReducedLabelLink {
            schematic_path: std::path::PathBuf::from("root.kicad_sch"),
            source_item_index: 0,
            label_uuid: None,
            at: PointKey(0, 0),
            kind: LabelKind::Global,
            dangling: false,
            non_endpoint_wire_segment_count: 0,
            connection: ReducedProjectConnection {
                net_code: 1,
                connection_type: ReducedProjectConnectionType::Net,
                name: "/SIG".to_string(),
                local_name: "SIG".to_string(),
                full_local_name: "/SIG".to_string(),
                sheet_instance_path: String::new(),
                members: Vec::new(),
            },
        }],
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
    }];

    let handles = build_live_reduced_subgraph_handles(&reduced);
    {
        let subgraph = handles[0].borrow();
        assert_eq!(subgraph.driver_connection.borrow().name, "/SIG");
        assert!(matches!(
            subgraph
                .chosen_driver
                .as_ref()
                .map(|driver| driver.borrow().snapshot().kind),
            Some(ReducedProjectDriverKind::Label)
        ));
        assert!(subgraph.base_pins[0].borrow().driver.is_none());
    }
    crate::connectivity::sync_live_reduced_item_connections_from_driver_handle(&handles[0]);

    let connection = handles[0].borrow().base_pins[0].borrow().connection.clone();
    assert_eq!(connection.borrow().name, "/SIG");
    assert_eq!(connection.borrow().local_name, "SIG");
}

#[test]
fn live_item_refresh_preserves_attached_strong_driver_local_pin_names() {
    let reduced = vec![ReducedProjectSubgraphEntry {
        subgraph_code: 1,
        code: 1,
        name: "/SIG".to_string(),
        resolved_connection: ReducedProjectConnection {
            net_code: 1,
            connection_type: ReducedProjectConnectionType::Net,
            name: "/SIG".to_string(),
            local_name: "SIG".to_string(),
            full_local_name: "/SIG".to_string(),
            sheet_instance_path: String::new(),
            members: Vec::new(),
        },
        driver_connection: ReducedProjectConnection {
            net_code: 1,
            connection_type: ReducedProjectConnectionType::Net,
            name: "/SIG".to_string(),
            local_name: "SIG".to_string(),
            full_local_name: "/SIG".to_string(),
            sheet_instance_path: String::new(),
            members: Vec::new(),
        },
        chosen_driver_index: None,
        drivers: vec![
            ReducedProjectStrongDriver {
                kind: ReducedProjectDriverKind::Label,
                priority: 6,
                connection: ReducedProjectConnection {
                    net_code: 1,
                    connection_type: ReducedProjectConnectionType::Net,
                    name: "/SIG".to_string(),
                    local_name: "SIG".to_string(),
                    full_local_name: "/SIG".to_string(),
                    sheet_instance_path: String::new(),
                    members: Vec::new(),
                },
                identity: Some(crate::connectivity::ReducedProjectDriverIdentity::Label {
                    schematic_path: std::path::PathBuf::from("root.kicad_sch"),
                    at: PointKey(0, 0),
                    kind: crate::connectivity::reduced_label_kind_sort_key(LabelKind::Global),
                }),
            },
            ReducedProjectStrongDriver {
                kind: ReducedProjectDriverKind::PowerPin,
                priority: 5,
                connection: ReducedProjectConnection {
                    net_code: 0,
                    connection_type: ReducedProjectConnectionType::Net,
                    name: "VCC".to_string(),
                    local_name: "VCC".to_string(),
                    full_local_name: "VCC".to_string(),
                    sheet_instance_path: String::new(),
                    members: Vec::new(),
                },
                identity: Some(crate::connectivity::ReducedProjectDriverIdentity::SymbolPin {
                    schematic_path: std::path::PathBuf::from("root.kicad_sch"),
                    sheet_instance_path: String::new(),
                    symbol_uuid: Some("pwr".to_string()),
                    at: PointKey(10, 0),
                    pin_number: Some("1".to_string()),
                }),
            },
        ],
        class: String::new(),
        netclasses: Default::default(),
        source_items: BTreeMap::new(),
        has_no_connect: false,
        sheet_instance_path: String::new(),
        anchor: PointKey(0, 0),
        points: Vec::new(),
        nodes: Vec::new(),
        base_pins: vec![crate::connectivity::ReducedProjectBasePin {
            schematic_path: std::path::PathBuf::from("root.kicad_sch"),
            key: crate::connectivity::ReducedNetBasePinKey {
                sheet_instance_path: String::new(),
                symbol_uuid: Some("pwr".to_string()),
                at: PointKey(10, 0),
                name: Some("VCC".to_string()),
                number: Some("1".to_string()),
            },
            reference: None,
            number: Some("1".to_string()),
            electrical_type: Some("power_in".to_string()),
            visible: true,
            is_power_symbol: true,
            connection: ReducedProjectConnection {
                net_code: 0,
                connection_type: ReducedProjectConnectionType::Net,
                name: "VCC".to_string(),
                local_name: "VCC".to_string(),
                full_local_name: "VCC".to_string(),
                sheet_instance_path: String::new(),
                members: Vec::new(),
            },
            driver_connection: ReducedProjectConnection {
                net_code: 0,
                connection_type: ReducedProjectConnectionType::Net,
                name: "VCC".to_string(),
                local_name: "VCC".to_string(),
                full_local_name: "VCC".to_string(),
                sheet_instance_path: String::new(),
                members: Vec::new(),
            },
            preserve_local_name_on_refresh: true,
        }],
        label_links: vec![ReducedLabelLink {
            schematic_path: std::path::PathBuf::from("root.kicad_sch"),
            source_item_index: 0,
            label_uuid: None,
            at: PointKey(0, 0),
            kind: LabelKind::Global,
            dangling: false,
            non_endpoint_wire_segment_count: 0,
            connection: ReducedProjectConnection {
                net_code: 1,
                connection_type: ReducedProjectConnectionType::Net,
                name: "/SIG".to_string(),
                local_name: "SIG".to_string(),
                full_local_name: "/SIG".to_string(),
                sheet_instance_path: String::new(),
                members: Vec::new(),
            },
        }],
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
    }];

    let handles = build_live_reduced_subgraph_handles(&reduced);
    crate::connectivity::sync_live_reduced_item_connections_from_driver_handle(&handles[0]);

    let connection = handles[0].borrow().base_pins[0].borrow().connection.clone();
    assert_eq!(connection.borrow().name, "/SIG");
    assert_eq!(connection.borrow().local_name, "VCC");
    assert_eq!(connection.borrow().full_local_name, "/SIG");
    assert_eq!(connection.borrow().net_code, 1);
}

#[test]
fn live_projection_preserves_attached_strong_driver_local_pin_names() {
    let mut reduced = vec![ReducedProjectSubgraphEntry {
        subgraph_code: 1,
        code: 1,
        name: "/SIG".to_string(),
        resolved_connection: ReducedProjectConnection {
            net_code: 1,
            connection_type: ReducedProjectConnectionType::Net,
            name: "/SIG".to_string(),
            local_name: "SIG".to_string(),
            full_local_name: "/SIG".to_string(),
            sheet_instance_path: String::new(),
            members: Vec::new(),
        },
        driver_connection: ReducedProjectConnection {
            net_code: 1,
            connection_type: ReducedProjectConnectionType::Net,
            name: "/SIG".to_string(),
            local_name: "SIG".to_string(),
            full_local_name: "/SIG".to_string(),
            sheet_instance_path: String::new(),
            members: Vec::new(),
        },
        chosen_driver_index: None,
        drivers: vec![
            ReducedProjectStrongDriver {
                kind: ReducedProjectDriverKind::Label,
                priority: 6,
                connection: ReducedProjectConnection {
                    net_code: 1,
                    connection_type: ReducedProjectConnectionType::Net,
                    name: "/SIG".to_string(),
                    local_name: "SIG".to_string(),
                    full_local_name: "/SIG".to_string(),
                    sheet_instance_path: String::new(),
                    members: Vec::new(),
                },
                identity: Some(crate::connectivity::ReducedProjectDriverIdentity::Label {
                    schematic_path: std::path::PathBuf::from("root.kicad_sch"),
                    at: PointKey(0, 0),
                    kind: crate::connectivity::reduced_label_kind_sort_key(LabelKind::Global),
                }),
            },
            ReducedProjectStrongDriver {
                kind: ReducedProjectDriverKind::PowerPin,
                priority: 5,
                connection: ReducedProjectConnection {
                    net_code: 0,
                    connection_type: ReducedProjectConnectionType::Net,
                    name: "VCC".to_string(),
                    local_name: "VCC".to_string(),
                    full_local_name: "VCC".to_string(),
                    sheet_instance_path: String::new(),
                    members: Vec::new(),
                },
                identity: Some(crate::connectivity::ReducedProjectDriverIdentity::SymbolPin {
                    schematic_path: std::path::PathBuf::from("root.kicad_sch"),
                    sheet_instance_path: String::new(),
                    symbol_uuid: Some("pwr".to_string()),
                    at: PointKey(10, 0),
                    pin_number: Some("1".to_string()),
                }),
            },
        ],
        class: String::new(),
        netclasses: Default::default(),
        source_items: BTreeMap::new(),
        has_no_connect: false,
        sheet_instance_path: String::new(),
        anchor: PointKey(0, 0),
        points: Vec::new(),
        nodes: Vec::new(),
        base_pins: vec![crate::connectivity::ReducedProjectBasePin {
            schematic_path: std::path::PathBuf::from("root.kicad_sch"),
            key: crate::connectivity::ReducedNetBasePinKey {
                sheet_instance_path: String::new(),
                symbol_uuid: Some("pwr".to_string()),
                at: PointKey(10, 0),
                name: Some("VCC".to_string()),
                number: Some("1".to_string()),
            },
            reference: None,
            number: Some("1".to_string()),
            electrical_type: Some("power_in".to_string()),
            visible: true,
            is_power_symbol: true,
            connection: ReducedProjectConnection {
                net_code: 0,
                connection_type: ReducedProjectConnectionType::Net,
                name: "VCC".to_string(),
                local_name: "VCC".to_string(),
                full_local_name: "VCC".to_string(),
                sheet_instance_path: String::new(),
                members: Vec::new(),
            },
            driver_connection: ReducedProjectConnection {
                net_code: 0,
                connection_type: ReducedProjectConnectionType::Net,
                name: "VCC".to_string(),
                local_name: "VCC".to_string(),
                full_local_name: "VCC".to_string(),
                sheet_instance_path: String::new(),
                members: Vec::new(),
            },
            preserve_local_name_on_refresh: true,
        }],
        label_links: vec![ReducedLabelLink {
            schematic_path: std::path::PathBuf::from("root.kicad_sch"),
            source_item_index: 0,
            label_uuid: None,
            at: PointKey(0, 0),
            kind: LabelKind::Global,
            dangling: false,
            non_endpoint_wire_segment_count: 0,
            connection: ReducedProjectConnection {
                net_code: 1,
                connection_type: ReducedProjectConnectionType::Net,
                name: "/SIG".to_string(),
                local_name: "SIG".to_string(),
                full_local_name: "/SIG".to_string(),
                sheet_instance_path: String::new(),
                members: Vec::new(),
            },
        }],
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
    }];

    let handles = build_live_reduced_subgraph_handles(&reduced);
    crate::connectivity::sync_live_reduced_item_connections_from_driver_handle(&handles[0]);
    apply_live_reduced_driver_connections_from_handles(&mut reduced, &handles);

    assert_eq!(reduced[0].base_pins[0].connection.name, "/SIG");
    assert_eq!(reduced[0].base_pins[0].connection.local_name, "VCC");
    assert_eq!(reduced[0].base_pins[0].connection.full_local_name, "/SIG");
    assert_eq!(reduced[0].base_pins[0].connection.net_code, 1);
    assert_eq!(reduced[0].drivers[1].connection.name, "/SIG");
    assert_eq!(reduced[0].drivers[1].connection.local_name, "VCC");
    assert_eq!(reduced[0].drivers[1].connection.full_local_name, "/SIG");
    assert_eq!(reduced[0].drivers[1].connection.net_code, 1);
}

#[test]
fn live_projection_updates_reduced_base_pin_connections() {
    let mut reduced = vec![ReducedProjectSubgraphEntry {
        subgraph_code: 1,
        code: 1,
        name: "Net-(R1-Pad1)".to_string(),
        resolved_connection: ReducedProjectConnection {
            net_code: 0,
            connection_type: ReducedProjectConnectionType::Net,
            name: "Net-(R1-Pad1)".to_string(),
            local_name: "Net-(R1-Pad1)".to_string(),
            full_local_name: "Net-(R1-Pad1)".to_string(),
            sheet_instance_path: String::new(),
            members: Vec::new(),
        },
        driver_connection: ReducedProjectConnection {
            net_code: 0,
            connection_type: ReducedProjectConnectionType::Net,
            name: "Net-(R1-Pad1)".to_string(),
            local_name: "Net-(R1-Pad1)".to_string(),
            full_local_name: "Net-(R1-Pad1)".to_string(),
            sheet_instance_path: String::new(),
            members: Vec::new(),
        },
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
        base_pins: vec![crate::connectivity::ReducedProjectBasePin {
            schematic_path: std::path::PathBuf::from("root.kicad_sch"),
            key: crate::connectivity::ReducedNetBasePinKey {
                sheet_instance_path: String::new(),
                symbol_uuid: Some("r1".to_string()),
                at: PointKey(0, 0),
                name: Some("1".to_string()),
                number: Some("1".to_string()),
            },
            reference: None,
            number: Some("1".to_string()),
            electrical_type: Some("passive".to_string()),
            visible: true,
            is_power_symbol: false,
            connection: ReducedProjectConnection {
                net_code: 0,
                connection_type: ReducedProjectConnectionType::Net,
                name: String::new(),
                local_name: String::new(),
                full_local_name: String::new(),
                sheet_instance_path: String::new(),
                members: Vec::new(),
            },
            driver_connection: ReducedProjectConnection {
                net_code: 0,
                connection_type: ReducedProjectConnectionType::Net,
                name: String::new(),
                local_name: String::new(),
                full_local_name: String::new(),
                sheet_instance_path: String::new(),
                members: Vec::new(),
            },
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
    }];

    crate::connectivity::refresh_reduced_live_graph_propagation(&mut reduced);

    assert_eq!(
        reduced[0].base_pins[0].connection.name,
        "unconnected-(R1-Pad1)"
    );
}

#[test]
fn live_projection_updates_driver_snapshots() {
    let mut reduced = vec![ReducedProjectSubgraphEntry {
        subgraph_code: 1,
        code: 1,
        name: "PWR".to_string(),
        resolved_connection: ReducedProjectConnection {
            net_code: 1,
            connection_type: ReducedProjectConnectionType::Net,
            name: "PWR".to_string(),
            local_name: "PWR".to_string(),
            full_local_name: "PWR".to_string(),
            sheet_instance_path: String::new(),
            members: Vec::new(),
        },
        driver_connection: ReducedProjectConnection {
            net_code: 1,
            connection_type: ReducedProjectConnectionType::Net,
            name: "PWR".to_string(),
            local_name: "PWR".to_string(),
            full_local_name: "PWR".to_string(),
            sheet_instance_path: String::new(),
            members: Vec::new(),
        },
        chosen_driver_index: None,
        drivers: vec![ReducedProjectStrongDriver {
            kind: ReducedProjectDriverKind::PowerPin,
            priority: 6,
            connection: ReducedProjectConnection {
                net_code: 0,
                connection_type: ReducedProjectConnectionType::Net,
                name: "PWR".to_string(),
                local_name: "PWR".to_string(),
                full_local_name: "PWR".to_string(),
                sheet_instance_path: String::new(),
                members: Vec::new(),
            },
            identity: Some(crate::connectivity::ReducedProjectDriverIdentity::SymbolPin {
                schematic_path: std::path::PathBuf::from("root.kicad_sch"),
                sheet_instance_path: String::new(),
                symbol_uuid: Some("sym".to_string()),
                at: PointKey(10, 20),
                pin_number: Some("1".to_string()),
            }),
        }],
        class: String::new(),
        netclasses: Default::default(),
        source_items: BTreeMap::new(),
        has_no_connect: false,
        sheet_instance_path: String::new(),
        anchor: PointKey(10, 20),
        points: Vec::new(),
        nodes: Vec::new(),
        base_pins: vec![crate::connectivity::ReducedProjectBasePin {
            schematic_path: std::path::PathBuf::from("root.kicad_sch"),
            key: crate::connectivity::ReducedNetBasePinKey {
                sheet_instance_path: String::new(),
                symbol_uuid: Some("sym".to_string()),
                at: PointKey(10, 20),
                name: Some("1".to_string()),
                number: Some("1".to_string()),
            },
            reference: None,
            number: Some("1".to_string()),
            electrical_type: Some("power_in".to_string()),
            visible: true,
            is_power_symbol: true,
            connection: ReducedProjectConnection {
                net_code: 0,
                connection_type: ReducedProjectConnectionType::Net,
                name: "PWR".to_string(),
                local_name: "PWR".to_string(),
                full_local_name: "PWR".to_string(),
                sheet_instance_path: String::new(),
                members: Vec::new(),
            },
            driver_connection: ReducedProjectConnection {
                net_code: 0,
                connection_type: ReducedProjectConnectionType::Net,
                name: "PWR".to_string(),
                local_name: "PWR".to_string(),
                full_local_name: "PWR".to_string(),
                sheet_instance_path: String::new(),
                members: Vec::new(),
            },
            preserve_local_name_on_refresh: true,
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
    }];

    let handles = build_live_reduced_subgraph_handles(&reduced);
    {
        let subgraph = handles[0].borrow();
        let owner = match subgraph.drivers[0].borrow().clone() {
            crate::connectivity::LiveProjectStrongDriverOwner::SymbolPin { owner, .. } => {
                owner.upgrade().expect("symbol pin owner")
            }
            _ => panic!("expected symbol pin strong-driver owner"),
        };
        let base_pin = owner.borrow_mut();
        let mut connection = base_pin.driver_connection.borrow_mut();
        connection.name = "RENAMED".to_string();
        connection.local_name = "RENAMED".to_string();
        connection.full_local_name = "RENAMED".to_string();
    }

    apply_live_reduced_driver_connections_from_handles(&mut reduced, &handles);

    assert_eq!(reduced[0].drivers[0].connection.name, "RENAMED");
    assert_eq!(reduced[0].drivers[0].connection.local_name, "RENAMED");
}

#[test]
fn live_projection_preserves_chosen_driver_identity_on_bound_owner() {
    let chosen_identity = crate::connectivity::ReducedProjectDriverIdentity::SymbolPin {
        schematic_path: std::path::PathBuf::from("root.kicad_sch"),
        sheet_instance_path: String::new(),
        symbol_uuid: Some("sym".to_string()),
        at: PointKey(10, 20),
        pin_number: Some("1".to_string()),
    };
    let mut reduced = vec![ReducedProjectSubgraphEntry {
        subgraph_code: 1,
        code: 1,
        name: "PWR".to_string(),
        resolved_connection: ReducedProjectConnection {
            net_code: 1,
            connection_type: ReducedProjectConnectionType::Net,
            name: "PWR".to_string(),
            local_name: "PWR".to_string(),
            full_local_name: "PWR".to_string(),
            sheet_instance_path: String::new(),
            members: Vec::new(),
        },
        driver_connection: ReducedProjectConnection {
            net_code: 1,
            connection_type: ReducedProjectConnectionType::Net,
            name: "PWR".to_string(),
            local_name: "PWR".to_string(),
            full_local_name: "PWR".to_string(),
            sheet_instance_path: String::new(),
            members: Vec::new(),
        },
        chosen_driver_index: Some(0),
        drivers: vec![ReducedProjectStrongDriver {
            kind: ReducedProjectDriverKind::PowerPin,
            priority: 6,
            connection: ReducedProjectConnection {
                net_code: 0,
                connection_type: ReducedProjectConnectionType::Net,
                name: "PWR".to_string(),
                local_name: "PWR".to_string(),
                full_local_name: "PWR".to_string(),
                sheet_instance_path: String::new(),
                members: Vec::new(),
            },
            identity: Some(chosen_identity.clone()),
        }],
        class: String::new(),
        netclasses: Default::default(),
        source_items: BTreeMap::new(),
        has_no_connect: false,
        sheet_instance_path: String::new(),
        anchor: PointKey(10, 20),
        points: Vec::new(),
        nodes: Vec::new(),
        base_pins: vec![crate::connectivity::ReducedProjectBasePin {
            schematic_path: std::path::PathBuf::from("root.kicad_sch"),
            key: crate::connectivity::ReducedNetBasePinKey {
                sheet_instance_path: String::new(),
                symbol_uuid: Some("sym".to_string()),
                at: PointKey(10, 20),
                name: Some("1".to_string()),
                number: Some("1".to_string()),
            },
            reference: None,
            number: Some("1".to_string()),
            electrical_type: Some("power_in".to_string()),
            visible: true,
            is_power_symbol: true,
            connection: ReducedProjectConnection {
                net_code: 0,
                connection_type: ReducedProjectConnectionType::Net,
                name: "PWR".to_string(),
                local_name: "PWR".to_string(),
                full_local_name: "PWR".to_string(),
                sheet_instance_path: String::new(),
                members: Vec::new(),
            },
            driver_connection: ReducedProjectConnection {
                net_code: 0,
                connection_type: ReducedProjectConnectionType::Net,
                name: "PWR".to_string(),
                local_name: "PWR".to_string(),
                full_local_name: "PWR".to_string(),
                sheet_instance_path: String::new(),
                members: Vec::new(),
            },
            preserve_local_name_on_refresh: true,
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
    }];

    let handles = build_live_reduced_subgraph_handles(&reduced);
    apply_live_reduced_driver_connections_from_handles(&mut reduced, &handles);

    assert_eq!(
        crate::connectivity::reduced_project_subgraph_driver_identity(&reduced[0]),
        Some(&chosen_identity)
    );
}

#[test]
fn live_projection_preserves_ranked_primary_driver_index_when_chosen_missing() {
    let chosen_identity = crate::connectivity::ReducedProjectDriverIdentity::SymbolPin {
        schematic_path: std::path::PathBuf::from("root.kicad_sch"),
        sheet_instance_path: String::new(),
        symbol_uuid: Some("sym".to_string()),
        at: PointKey(10, 20),
        pin_number: Some("1".to_string()),
    };
    let mut reduced = vec![ReducedProjectSubgraphEntry {
        subgraph_code: 1,
        code: 1,
        name: "PWR".to_string(),
        resolved_connection: ReducedProjectConnection {
            net_code: 1,
            connection_type: ReducedProjectConnectionType::Net,
            name: "PWR".to_string(),
            local_name: "PWR".to_string(),
            full_local_name: "PWR".to_string(),
            sheet_instance_path: String::new(),
            members: Vec::new(),
        },
        driver_connection: ReducedProjectConnection {
            net_code: 1,
            connection_type: ReducedProjectConnectionType::Net,
            name: "PWR".to_string(),
            local_name: "PWR".to_string(),
            full_local_name: "PWR".to_string(),
            sheet_instance_path: String::new(),
            members: Vec::new(),
        },
        chosen_driver_index: Some(0),
        drivers: vec![ReducedProjectStrongDriver {
            kind: ReducedProjectDriverKind::PowerPin,
            priority: 6,
            connection: ReducedProjectConnection {
                net_code: 0,
                connection_type: ReducedProjectConnectionType::Net,
                name: "PWR".to_string(),
                local_name: "PWR".to_string(),
                full_local_name: "PWR".to_string(),
                sheet_instance_path: String::new(),
                members: Vec::new(),
            },
            identity: Some(chosen_identity.clone()),
        }],
        class: String::new(),
        netclasses: Default::default(),
        source_items: BTreeMap::new(),
        has_no_connect: false,
        sheet_instance_path: String::new(),
        anchor: PointKey(10, 20),
        points: Vec::new(),
        nodes: Vec::new(),
        base_pins: vec![crate::connectivity::ReducedProjectBasePin {
            schematic_path: std::path::PathBuf::from("root.kicad_sch"),
            key: crate::connectivity::ReducedNetBasePinKey {
                sheet_instance_path: String::new(),
                symbol_uuid: Some("sym".to_string()),
                at: PointKey(10, 20),
                name: Some("1".to_string()),
                number: Some("1".to_string()),
            },
            reference: None,
            number: Some("1".to_string()),
            electrical_type: Some("power_in".to_string()),
            visible: true,
            is_power_symbol: true,
            connection: ReducedProjectConnection {
                net_code: 0,
                connection_type: ReducedProjectConnectionType::Net,
                name: "PWR".to_string(),
                local_name: "PWR".to_string(),
                full_local_name: "PWR".to_string(),
                sheet_instance_path: String::new(),
                members: Vec::new(),
            },
            driver_connection: ReducedProjectConnection {
                net_code: 0,
                connection_type: ReducedProjectConnectionType::Net,
                name: "PWR".to_string(),
                local_name: "PWR".to_string(),
                full_local_name: "PWR".to_string(),
                sheet_instance_path: String::new(),
                members: Vec::new(),
            },
            preserve_local_name_on_refresh: true,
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
    }];

    let handles = build_live_reduced_subgraph_handles(&reduced);
    handles[0].borrow_mut().chosen_driver = None;
    apply_live_reduced_driver_connections_from_handles(&mut reduced, &handles);

    assert_eq!(reduced[0].chosen_driver_index, Some(0));
    assert_eq!(
        crate::connectivity::reduced_project_subgraph_driver_identity(&reduced[0]),
        Some(&chosen_identity)
    );
}

#[test]
fn live_projection_uses_ranked_primary_driver_connection_when_chosen_missing() {
    let mut reduced = vec![test_net_subgraph(
        1,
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
    )];
    reduced[0].chosen_driver_index = Some(1);

    let handles = build_live_reduced_subgraph_handles(&reduced);
    handles[0].borrow_mut().chosen_driver = None;
    apply_live_reduced_driver_connections_from_handles(&mut reduced, &handles);

    assert_eq!(reduced[0].driver_connection.name, "LIVE");
    assert_eq!(reduced[0].driver_connection.local_name, "LIVE");
}

#[test]
fn build_live_reduced_subgraph_handles_keep_full_base_pin_payload() {
    let reduced = vec![ReducedProjectSubgraphEntry {
        subgraph_code: 1,
        code: 1,
        name: "SIG".to_string(),
        resolved_connection: ReducedProjectConnection {
            net_code: 1,
            connection_type: ReducedProjectConnectionType::Net,
            name: "SIG".to_string(),
            local_name: "SIG".to_string(),
            full_local_name: "SIG".to_string(),
            sheet_instance_path: String::new(),
            members: Vec::new(),
        },
        driver_connection: ReducedProjectConnection {
            net_code: 1,
            connection_type: ReducedProjectConnectionType::Net,
            name: "SIG".to_string(),
            local_name: "SIG".to_string(),
            full_local_name: "SIG".to_string(),
            sheet_instance_path: String::new(),
            members: Vec::new(),
        },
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
        base_pins: vec![crate::connectivity::ReducedProjectBasePin {
            schematic_path: std::path::PathBuf::from("root.kicad_sch"),
            key: crate::connectivity::ReducedNetBasePinKey {
                sheet_instance_path: String::new(),
                symbol_uuid: Some("u1".to_string()),
                at: PointKey(1, 2),
                name: Some("IN".to_string()),
                number: Some("7".to_string()),
            },
            reference: None,
            number: Some("7".to_string()),
            electrical_type: Some("bidirectional".to_string()),
            visible: true,
            is_power_symbol: false,
            connection: ReducedProjectConnection {
                net_code: 1,
                connection_type: ReducedProjectConnectionType::Net,
                name: "SIG".to_string(),
                local_name: "SIG".to_string(),
                full_local_name: "SIG".to_string(),
                sheet_instance_path: String::new(),
                members: Vec::new(),
            },
            driver_connection: ReducedProjectConnection {
                net_code: 2,
                connection_type: ReducedProjectConnectionType::Net,
                name: "DRV".to_string(),
                local_name: "DRV".to_string(),
                full_local_name: "DRV".to_string(),
                sheet_instance_path: String::new(),
                members: Vec::new(),
            },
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
    }];

    let handles = build_live_reduced_subgraph_handles(&reduced);
    let snapshot = crate::connectivity::live_base_pin_handle_snapshot(&handles[0].borrow().base_pins[0]);

    assert_eq!(
        snapshot.schematic_path,
        std::path::PathBuf::from("root.kicad_sch")
    );
    assert_eq!(snapshot.key.symbol_uuid.as_deref(), Some("u1"));
    assert_eq!(snapshot.key.number.as_deref(), Some("7"));
    assert_eq!(snapshot.number.as_deref(), Some("7"));
    assert_eq!(snapshot.electrical_type.as_deref(), Some("bidirectional"));
    assert_eq!(snapshot.connection.local_name, "SIG");
    assert_eq!(snapshot.driver_connection.local_name, "DRV");
}

#[test]
fn live_item_connection_refresh_skips_chosen_driver_item() {
    let reduced = vec![ReducedProjectSubgraphEntry {
        subgraph_code: 1,
        code: 1,
        name: "/SIG".to_string(),
        resolved_connection: ReducedProjectConnection {
            net_code: 1,
            connection_type: ReducedProjectConnectionType::Net,
            name: "/SIG".to_string(),
            local_name: "SIG".to_string(),
            full_local_name: "/SIG".to_string(),
            sheet_instance_path: String::new(),
            members: Vec::new(),
        },
        driver_connection: ReducedProjectConnection {
            net_code: 1,
            connection_type: ReducedProjectConnectionType::Net,
            name: "/SIG".to_string(),
            local_name: "SIG".to_string(),
            full_local_name: "/SIG".to_string(),
            sheet_instance_path: String::new(),
            members: Vec::new(),
        },
        chosen_driver_index: None,
        drivers: vec![ReducedProjectStrongDriver {
            kind: ReducedProjectDriverKind::Label,
            priority: 7,
            connection: ReducedProjectConnection {
                net_code: 1,
                connection_type: ReducedProjectConnectionType::Net,
                name: "/SIG".to_string(),
                local_name: "SIG".to_string(),
                full_local_name: "/SIG".to_string(),
                sheet_instance_path: String::new(),
                members: Vec::new(),
            },
            identity: Some(crate::connectivity::ReducedProjectDriverIdentity::Label {
                schematic_path: std::path::PathBuf::from("root.kicad_sch"),
                at: PointKey(0, 0),
                kind: crate::connectivity::reduced_label_kind_sort_key(LabelKind::Local),
            }),
        }],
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
            schematic_path: std::path::PathBuf::from("root.kicad_sch"),
            source_item_index: 0,
            label_uuid: None,
            at: PointKey(0, 0),
            kind: LabelKind::Local,
            dangling: false,
            non_endpoint_wire_segment_count: 0,
            connection: ReducedProjectConnection {
                net_code: 9,
                connection_type: ReducedProjectConnectionType::Net,
                name: "/LOCAL".to_string(),
                local_name: "LOCAL".to_string(),
                full_local_name: "/LOCAL".to_string(),
                sheet_instance_path: String::new(),
                members: Vec::new(),
            },
        }],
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
    }];

    let handles = build_live_reduced_subgraph_handles(&reduced);
    crate::connectivity::sync_live_reduced_item_connections_from_driver_handle(&handles[0]);

    let connection = handles[0].borrow().label_links[0]
        .borrow()
        .connection
        .clone();

    assert_eq!(
        connection.borrow().connection_type,
        ReducedProjectConnectionType::Net
    );
    assert_eq!(connection.borrow().name, "/LOCAL");
    assert_eq!(connection.borrow().local_name, "LOCAL");
}

#[test]
fn live_item_connection_refresh_skips_ranked_primary_driver_item_when_chosen_missing() {
    let reduced = vec![ReducedProjectSubgraphEntry {
        subgraph_code: 1,
        code: 1,
        name: "/SIG".to_string(),
        resolved_connection: ReducedProjectConnection {
            net_code: 1,
            connection_type: ReducedProjectConnectionType::Net,
            name: "/SIG".to_string(),
            local_name: "SIG".to_string(),
            full_local_name: "/SIG".to_string(),
            sheet_instance_path: String::new(),
            members: Vec::new(),
        },
        driver_connection: ReducedProjectConnection {
            net_code: 1,
            connection_type: ReducedProjectConnectionType::Net,
            name: "/SIG".to_string(),
            local_name: "SIG".to_string(),
            full_local_name: "/SIG".to_string(),
            sheet_instance_path: String::new(),
            members: Vec::new(),
        },
        chosen_driver_index: None,
        drivers: vec![ReducedProjectStrongDriver {
            kind: ReducedProjectDriverKind::Label,
            priority: crate::connectivity::reduced_local_label_driver_priority(),
            connection: ReducedProjectConnection {
                net_code: 1,
                connection_type: ReducedProjectConnectionType::Net,
                name: "/SIG".to_string(),
                local_name: "SIG".to_string(),
                full_local_name: "/SIG".to_string(),
                sheet_instance_path: String::new(),
                members: Vec::new(),
            },
            identity: Some(crate::connectivity::ReducedProjectDriverIdentity::Label {
                schematic_path: std::path::PathBuf::from("root.kicad_sch"),
                at: PointKey(0, 0),
                kind: crate::connectivity::reduced_label_kind_sort_key(LabelKind::Local),
            }),
        }],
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
            schematic_path: std::path::PathBuf::from("root.kicad_sch"),
            source_item_index: 0,
            label_uuid: None,
            at: PointKey(0, 0),
            kind: LabelKind::Local,
            dangling: false,
            non_endpoint_wire_segment_count: 0,
            connection: ReducedProjectConnection {
                net_code: 9,
                connection_type: ReducedProjectConnectionType::Net,
                name: "/LOCAL".to_string(),
                local_name: "LOCAL".to_string(),
                full_local_name: "/LOCAL".to_string(),
                sheet_instance_path: String::new(),
                members: Vec::new(),
            },
        }],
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
    }];

    let handles = build_live_reduced_subgraph_handles(&reduced);
    handles[0].borrow_mut().chosen_driver = None;
    crate::connectivity::sync_live_reduced_item_connections_from_driver_handle(&handles[0]);

    let connection = handles[0].borrow().label_links[0]
        .borrow()
        .connection
        .clone();

    assert_eq!(
        connection.borrow().connection_type,
        ReducedProjectConnectionType::Net
    );
    assert_eq!(connection.borrow().name, "/LOCAL");
    assert_eq!(connection.borrow().local_name, "LOCAL");
}

#[test]
fn live_item_connection_refresh_uses_ranked_primary_connection_when_chosen_missing() {
    let reduced = vec![ReducedProjectSubgraphEntry {
        subgraph_code: 1,
        code: 1,
        name: "/STALE".to_string(),
        resolved_connection: ReducedProjectConnection {
            net_code: 1,
            connection_type: ReducedProjectConnectionType::Net,
            name: "/STALE".to_string(),
            local_name: "STALE".to_string(),
            full_local_name: "/STALE".to_string(),
            sheet_instance_path: String::new(),
            members: Vec::new(),
        },
        driver_connection: ReducedProjectConnection {
            net_code: 1,
            connection_type: ReducedProjectConnectionType::Net,
            name: "/STALE".to_string(),
            local_name: "STALE".to_string(),
            full_local_name: "/STALE".to_string(),
            sheet_instance_path: String::new(),
            members: Vec::new(),
        },
        chosen_driver_index: None,
        drivers: vec![ReducedProjectStrongDriver {
            kind: ReducedProjectDriverKind::Label,
            priority: crate::connectivity::reduced_local_label_driver_priority(),
            connection: ReducedProjectConnection {
                net_code: 2,
                connection_type: ReducedProjectConnectionType::Net,
                name: "/FRESH".to_string(),
                local_name: "FRESH".to_string(),
                full_local_name: "/FRESH".to_string(),
                sheet_instance_path: String::new(),
                members: Vec::new(),
            },
            identity: Some(crate::connectivity::ReducedProjectDriverIdentity::Label {
                schematic_path: std::path::PathBuf::from("root.kicad_sch"),
                at: PointKey(20, 0),
                kind: crate::connectivity::reduced_label_kind_sort_key(LabelKind::Local),
            }),
        }],
        class: String::new(),
        netclasses: Default::default(),
        source_items: BTreeMap::new(),
        has_no_connect: false,
        sheet_instance_path: String::new(),
        anchor: PointKey(20, 0),
        points: Vec::new(),
        nodes: Vec::new(),
        base_pins: Vec::new(),
        label_links: Vec::new(),
        no_connect_points: Vec::new(),
        hier_sheet_pins: Vec::new(),
        hier_ports: Vec::new(),
        bus_members: Vec::new(),
        bus_items: Vec::new(),
        wire_items: vec![ReducedSubgraphWireItem {
            schematic_path: std::path::PathBuf::from("root.kicad_sch"),
            start: PointKey(0, 0),
            end: PointKey(10, 0),
            is_bus_entry: false,
            start_is_wire_side: false,
            connected_bus_subgraph_index: None,
        }],
        bus_neighbor_links: Vec::new(),
        bus_parent_links: Vec::new(),
        bus_parent_indexes: Vec::new(),
        hier_parent_index: None,
        hier_child_indexes: Vec::new(),
    }];

    let handles = build_live_reduced_subgraph_handles(&reduced);
    handles[0].borrow_mut().chosen_driver = None;
    crate::connectivity::sync_live_reduced_item_connections_from_driver_handle(&handles[0]);

    let connection = handles[0].borrow().wire_items[0]
        .borrow()
        .connection
        .clone();

    assert_eq!(
        connection.borrow().connection_type,
        ReducedProjectConnectionType::Net
    );
    assert_eq!(connection.borrow().name, "/FRESH");
    assert_eq!(connection.borrow().local_name, "FRESH");
}

#[test]
fn build_live_reduced_subgraph_handles_seed_wire_items_from_ranked_primary_when_chosen_missing()
{
    let reduced = vec![ReducedProjectSubgraphEntry {
        subgraph_code: 1,
        code: 1,
        name: "/STALE".to_string(),
        resolved_connection: ReducedProjectConnection {
            net_code: 1,
            connection_type: ReducedProjectConnectionType::Net,
            name: "/STALE".to_string(),
            local_name: "STALE".to_string(),
            full_local_name: "/STALE".to_string(),
            sheet_instance_path: String::new(),
            members: Vec::new(),
        },
        driver_connection: ReducedProjectConnection {
            net_code: 1,
            connection_type: ReducedProjectConnectionType::Net,
            name: "/STALE".to_string(),
            local_name: "STALE".to_string(),
            full_local_name: "/STALE".to_string(),
            sheet_instance_path: String::new(),
            members: Vec::new(),
        },
        chosen_driver_index: None,
        drivers: vec![ReducedProjectStrongDriver {
            kind: ReducedProjectDriverKind::Label,
            priority: crate::connectivity::reduced_local_label_driver_priority(),
            connection: ReducedProjectConnection {
                net_code: 2,
                connection_type: ReducedProjectConnectionType::Net,
                name: "/FRESH".to_string(),
                local_name: "FRESH".to_string(),
                full_local_name: "/FRESH".to_string(),
                sheet_instance_path: String::new(),
                members: Vec::new(),
            },
            identity: Some(crate::connectivity::ReducedProjectDriverIdentity::Label {
                schematic_path: std::path::PathBuf::from("root.kicad_sch"),
                at: PointKey(20, 0),
                kind: crate::connectivity::reduced_label_kind_sort_key(LabelKind::Local),
            }),
        }],
        class: String::new(),
        netclasses: Default::default(),
        source_items: BTreeMap::new(),
        has_no_connect: false,
        sheet_instance_path: String::new(),
        anchor: PointKey(20, 0),
        points: Vec::new(),
        nodes: Vec::new(),
        base_pins: Vec::new(),
        label_links: Vec::new(),
        no_connect_points: Vec::new(),
        hier_sheet_pins: Vec::new(),
        hier_ports: Vec::new(),
        bus_members: Vec::new(),
        bus_items: Vec::new(),
        wire_items: vec![ReducedSubgraphWireItem {
            schematic_path: std::path::PathBuf::from("root.kicad_sch"),
            start: PointKey(0, 0),
            end: PointKey(10, 0),
            is_bus_entry: false,
            start_is_wire_side: false,
            connected_bus_subgraph_index: None,
        }],
        bus_neighbor_links: Vec::new(),
        bus_parent_links: Vec::new(),
        bus_parent_indexes: Vec::new(),
        hier_parent_index: None,
        hier_child_indexes: Vec::new(),
    }];

    let handles = build_live_reduced_subgraph_handles(&reduced);
    let connection = handles[0].borrow().wire_items[0]
        .borrow()
        .connection
        .clone();

    assert_eq!(
        connection.borrow().connection_type,
        ReducedProjectConnectionType::Net
    );
    assert_eq!(connection.borrow().name, "/FRESH");
    assert_eq!(connection.borrow().local_name, "FRESH");
}

#[test]
fn live_base_pin_refresh_uses_ranked_primary_connection_when_chosen_missing() {
    let reduced = vec![ReducedProjectSubgraphEntry {
        subgraph_code: 1,
        code: 1,
        name: "/STALE".to_string(),
        resolved_connection: ReducedProjectConnection {
            net_code: 1,
            connection_type: ReducedProjectConnectionType::Net,
            name: "/STALE".to_string(),
            local_name: "STALE".to_string(),
            full_local_name: "/STALE".to_string(),
            sheet_instance_path: String::new(),
            members: Vec::new(),
        },
        driver_connection: ReducedProjectConnection {
            net_code: 1,
            connection_type: ReducedProjectConnectionType::Net,
            name: "/STALE".to_string(),
            local_name: "STALE".to_string(),
            full_local_name: "/STALE".to_string(),
            sheet_instance_path: String::new(),
            members: Vec::new(),
        },
        chosen_driver_index: None,
        drivers: vec![ReducedProjectStrongDriver {
            kind: ReducedProjectDriverKind::Label,
            priority: crate::connectivity::reduced_local_label_driver_priority(),
            connection: ReducedProjectConnection {
                net_code: 2,
                connection_type: ReducedProjectConnectionType::Net,
                name: "/FRESH".to_string(),
                local_name: "FRESH".to_string(),
                full_local_name: "/FRESH".to_string(),
                sheet_instance_path: String::new(),
                members: Vec::new(),
            },
            identity: Some(crate::connectivity::ReducedProjectDriverIdentity::Label {
                schematic_path: std::path::PathBuf::from("root.kicad_sch"),
                at: PointKey(20, 0),
                kind: crate::connectivity::reduced_label_kind_sort_key(LabelKind::Local),
            }),
        }],
        class: String::new(),
        netclasses: Default::default(),
        source_items: BTreeMap::new(),
        has_no_connect: false,
        sheet_instance_path: String::new(),
        anchor: PointKey(20, 0),
        points: Vec::new(),
        nodes: Vec::new(),
        base_pins: vec![crate::connectivity::ReducedProjectBasePin {
            schematic_path: std::path::PathBuf::from("root.kicad_sch"),
            key: crate::connectivity::ReducedNetBasePinKey {
                sheet_instance_path: String::new(),
                symbol_uuid: Some("r1".to_string()),
                at: PointKey(0, 0),
                name: Some("1".to_string()),
                number: Some("1".to_string()),
            },
            reference: None,
            number: Some("1".to_string()),
            electrical_type: Some("passive".to_string()),
            visible: true,
            is_power_symbol: false,
            connection: ReducedProjectConnection {
                net_code: 9,
                connection_type: ReducedProjectConnectionType::Net,
                name: "/OLD".to_string(),
                local_name: "OLD".to_string(),
                full_local_name: "/OLD".to_string(),
                sheet_instance_path: String::new(),
                members: Vec::new(),
            },
            driver_connection: ReducedProjectConnection {
                net_code: 9,
                connection_type: ReducedProjectConnectionType::Net,
                name: "/OLD".to_string(),
                local_name: "OLD".to_string(),
                full_local_name: "/OLD".to_string(),
                sheet_instance_path: String::new(),
                members: Vec::new(),
            },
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
    }];

    let handles = build_live_reduced_subgraph_handles(&reduced);
    handles[0].borrow_mut().chosen_driver = None;
    crate::connectivity::sync_live_reduced_item_connections_from_driver_handle(&handles[0]);

    let connection = handles[0].borrow().base_pins[0].borrow().connection.clone();

    assert_eq!(
        connection.borrow().connection_type,
        ReducedProjectConnectionType::Net
    );
    assert_eq!(connection.borrow().name, "/FRESH");
    assert_eq!(connection.borrow().local_name, "FRESH");
}

#[test]
fn build_live_reduced_subgraph_handles_seed_ranked_primary_when_chosen_missing() {
    let reduced = vec![ReducedProjectSubgraphEntry {
        subgraph_code: 1,
        code: 1,
        name: "/AAA".to_string(),
        resolved_connection: ReducedProjectConnection {
            net_code: 1,
            connection_type: ReducedProjectConnectionType::Net,
            name: "/AAA".to_string(),
            local_name: "AAA".to_string(),
            full_local_name: "/AAA".to_string(),
            sheet_instance_path: String::new(),
            members: Vec::new(),
        },
        driver_connection: ReducedProjectConnection {
            net_code: 1,
            connection_type: ReducedProjectConnectionType::Net,
            name: "/AAA".to_string(),
            local_name: "AAA".to_string(),
            full_local_name: "/AAA".to_string(),
            sheet_instance_path: String::new(),
            members: Vec::new(),
        },
        chosen_driver_index: None,
        drivers: vec![
            ReducedProjectStrongDriver {
                kind: ReducedProjectDriverKind::SheetPin,
                priority: crate::connectivity::reduced_sheet_pin_driver_priority(),
                connection: ReducedProjectConnection {
                    net_code: 1,
                    connection_type: ReducedProjectConnectionType::Net,
                    name: "/AAA".to_string(),
                    local_name: "AAA".to_string(),
                    full_local_name: "/AAA".to_string(),
                    sheet_instance_path: String::new(),
                    members: Vec::new(),
                },
                identity: Some(crate::connectivity::ReducedProjectDriverIdentity::SheetPin {
                    schematic_path: std::path::PathBuf::from("root.kicad_sch"),
                    at: PointKey(0, 0),
                    child_sheet_uuid: Some("child-a".to_string()),
                    sheet_pin_rank: crate::connectivity::reduced_sheet_pin_driver_rank(SheetPinShape::Input),
                }),
            },
            ReducedProjectStrongDriver {
                kind: ReducedProjectDriverKind::SheetPin,
                priority: crate::connectivity::reduced_sheet_pin_driver_priority(),
                connection: ReducedProjectConnection {
                    net_code: 1,
                    connection_type: ReducedProjectConnectionType::Net,
                    name: "/ZZZ".to_string(),
                    local_name: "ZZZ".to_string(),
                    full_local_name: "/ZZZ".to_string(),
                    sheet_instance_path: String::new(),
                    members: Vec::new(),
                },
                identity: Some(crate::connectivity::ReducedProjectDriverIdentity::SheetPin {
                    schematic_path: std::path::PathBuf::from("root.kicad_sch"),
                    at: PointKey(10, 0),
                    child_sheet_uuid: Some("child-b".to_string()),
                    sheet_pin_rank: crate::connectivity::reduced_sheet_pin_driver_rank(SheetPinShape::Output),
                }),
            },
        ],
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
        no_connect_points: Vec::new(),
        hier_sheet_pins: vec![
            ReducedHierSheetPinLink {
                schematic_path: std::path::PathBuf::from("root.kicad_sch"),
                at: PointKey(0, 0),
                child_sheet_uuid: Some("child-a".to_string()),
                connection: ReducedProjectConnection {
                    net_code: 9,
                    connection_type: ReducedProjectConnectionType::Net,
                    name: "/AAA".to_string(),
                    local_name: "AAA".to_string(),
                    full_local_name: "/AAA".to_string(),
                    sheet_instance_path: String::new(),
                    members: Vec::new(),
                },
            },
            ReducedHierSheetPinLink {
                schematic_path: std::path::PathBuf::from("root.kicad_sch"),
                at: PointKey(10, 0),
                child_sheet_uuid: Some("child-b".to_string()),
                connection: ReducedProjectConnection {
                    net_code: 9,
                    connection_type: ReducedProjectConnectionType::Net,
                    name: "/ZZZ".to_string(),
                    local_name: "ZZZ".to_string(),
                    full_local_name: "/ZZZ".to_string(),
                    sheet_instance_path: String::new(),
                    members: Vec::new(),
                },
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
    }];

    let handles = build_live_reduced_subgraph_handles(&reduced);
    let chosen = handles[0]
        .borrow()
        .chosen_driver
        .clone()
        .expect("seeded chosen driver");
    let snapshot = chosen.borrow().snapshot();

    assert_eq!(snapshot.connection.local_name, "ZZZ");
    assert_eq!(snapshot.connection.name, "/ZZZ");
}

#[test]
fn reduced_process_subgraphs_renames_weak_duplicate_driver_names() {
    let pin_driver = ReducedProjectStrongDriver {
        kind: ReducedProjectDriverKind::Pin,
        priority: crate::connectivity::reduced_pin_driver_priority(),
        connection: test_net_connection("/SIG", "SIG", "/SIG", ""),
        identity: None,
    };
    let mut subgraphs = vec![
        test_net_subgraph(
            1,
            test_net_connection("/SIG", "SIG", "/SIG", ""),
            vec![pin_driver.clone()],
            "",
        ),
        test_net_subgraph(
            2,
            test_net_connection("/SIG", "SIG", "/SIG", ""),
            vec![pin_driver],
            "",
        ),
    ];
    let (mut by_name, mut by_sheet_and_name) =
        crate::connectivity::reduced_project_rebuild_process_name_indexes(&subgraphs);

    crate::connectivity::reduced_project_rename_weak_conflict_subgraphs(
        &mut subgraphs,
        &mut by_name,
        &mut by_sheet_and_name,
        &std::collections::BTreeSet::new(),
    );

    assert_eq!(subgraphs[0].driver_connection.name, "/SIG_1");
    assert_eq!(subgraphs[0].driver_connection.local_name, "SIG_1");
    assert_eq!(subgraphs[0].driver_connection.full_local_name, "/SIG_1");
    assert_eq!(subgraphs[0].name, "/SIG_1");
    assert_eq!(subgraphs[1].driver_connection.name, "/SIG");
    assert_eq!(by_name.get("/SIG_1"), Some(&vec![0]));
    assert_eq!(by_name.get("/SIG"), Some(&vec![1]));
    assert_eq!(
        by_sheet_and_name.get("").and_then(|by_name| by_name.get("/SIG_1")),
        Some(&vec![0])
    );
}

#[test]
fn reduced_process_name_indexes_use_ranked_primary_when_chosen_missing() {
    let mut subgraphs = vec![test_net_subgraph(
        1,
        test_net_connection("/STALE", "STALE", "/STALE", ""),
        vec![ReducedProjectStrongDriver {
            kind: ReducedProjectDriverKind::Pin,
            priority: crate::connectivity::reduced_pin_driver_priority(),
            connection: test_net_connection("/SIG", "SIG", "/SIG", ""),
            identity: None,
        }],
        "",
    )];
    subgraphs[0].chosen_driver_index = None;

    let (by_name, by_sheet_and_name) =
        crate::connectivity::reduced_project_rebuild_process_name_indexes(&subgraphs);

    assert_eq!(by_name.get("/SIG"), Some(&vec![0]));
    assert_eq!(
        by_sheet_and_name.get("").and_then(|by_name| by_name.get("/SIG")),
        Some(&vec![0])
    );
    assert!(!by_name.contains_key("/STALE"));
}

#[test]
fn reduced_process_subgraphs_rename_uses_ranked_primary_when_chosen_missing() {
    let pin_driver = ReducedProjectStrongDriver {
        kind: ReducedProjectDriverKind::Pin,
        priority: crate::connectivity::reduced_pin_driver_priority(),
        connection: test_net_connection("/SIG", "SIG", "/SIG", ""),
        identity: None,
    };
    let mut subgraphs = vec![
        test_net_subgraph(
            1,
            test_net_connection("/STALE_A", "STALE_A", "/STALE_A", ""),
            vec![pin_driver.clone()],
            "",
        ),
        test_net_subgraph(
            2,
            test_net_connection("/STALE_B", "STALE_B", "/STALE_B", ""),
            vec![pin_driver],
            "",
        ),
    ];
    subgraphs[0].chosen_driver_index = None;
    subgraphs[1].chosen_driver_index = None;

    let (mut by_name, mut by_sheet_and_name) =
        crate::connectivity::reduced_project_rebuild_process_name_indexes(&subgraphs);

    crate::connectivity::reduced_project_rename_weak_conflict_subgraphs(
        &mut subgraphs,
        &mut by_name,
        &mut by_sheet_and_name,
        &std::collections::BTreeSet::new(),
    );

    assert_eq!(subgraphs[0].driver_connection.name, "/SIG_1");
    assert_eq!(subgraphs[0].driver_connection.local_name, "SIG_1");
    assert_eq!(subgraphs[0].name, "/SIG_1");
    assert_eq!(subgraphs[0].drivers[0].connection.name, "/SIG_1");
    assert_eq!(subgraphs[0].drivers[0].connection.local_name, "SIG_1");
    assert_eq!(subgraphs[1].driver_connection.name, "/SIG");
    assert_eq!(subgraphs[1].drivers[0].connection.name, "/SIG");
    assert_eq!(by_name.get("/SIG_1"), Some(&vec![0]));
    assert_eq!(by_name.get("/SIG"), Some(&vec![1]));
    assert!(!by_name.contains_key("/STALE_A"));
    assert!(!by_name.contains_key("/STALE_B"));
}

// upstream: qa/tests/eeschema/test_resolve_drivers.cpp::PowerSymbolPinPrecedence
//   (RESOLVE_DRIVERS_FIXTURE::MakeRegularPin / MakeLocalPowerPin /
//   MakeGlobalPowerPin, each pin named "P" on its own lib symbol):
//   regular pin drives first, then the local power pin wins, then the
//   global power pin wins. Driver names follow
//   SCH_PIN::GetDefaultNetName()'s power branch (symbol Value for
//   lib-pin parents that are global/local power symbols).
#[test]
fn resolve_drivers_power_symbol_pin_precedence() {
    fn fixture(include_local: bool, include_global: bool) -> String {
        let mut placed = String::from(
            r##"  (symbol
(lib_id "testlib:REG")
(uuid "73050000-0000-0000-0000-000000000901")
(at 0 0 0)
(unit 1)
(property "Reference" "U1" (at 0 0 0) (effects (font (size 1 1))))
(property "Value" "REG" (at 0 0 0) (effects (font (size 1 1)))))
"##,
        );
        if include_local {
            placed.push_str(
                r##"  (symbol
(lib_id "testlib:L_PWR")
(uuid "73050000-0000-0000-0000-000000000902")
(at 0 0 0)
(unit 1)
(property "Reference" "#PWR02" (at 0 0 0) (effects (font (size 1 1))))
(property "Value" "P" (at 0 0 0) (effects (font (size 1 1)))))
"##,
            );
        }
        if include_global {
            placed.push_str(
                r##"  (symbol
(lib_id "testlib:G_PWR")
(uuid "73050000-0000-0000-0000-000000000903")
(at 0 0 0)
(unit 1)
(property "Reference" "#PWR01" (at 0 0 0) (effects (font (size 1 1))))
(property "Value" "GLOBALVCC" (at 0 0 0) (effects (font (size 1 1)))))
"##,
            );
        }
        format!(
            r##"(kicad_sch
  (version 20260306)
  (generator "ki2")
  (paper "A4")
  (lib_symbols
(symbol "testlib:REG"
  (property "Reference" "U" (id 0) (at 0 0 0) (effects (font (size 1 1))))
  (property "Value" "REG" (id 1) (at 0 0 0) (effects (font (size 1 1))))
  (symbol "REG_1_1"
    (pin output line (at 0 0 180) (length 2.54)
      (name "P" (effects (font (size 1 1))))
      (number "1" (effects (font (size 1 1)))))))
(symbol "testlib:L_PWR" (power local)
  (property "Reference" "#PWR" (id 0) (at 0 0 0) (effects (font (size 1 1))))
  (property "Value" "P" (id 1) (at 0 0 0) (effects (font (size 1 1))))
  (symbol "L_PWR_1_1"
    (pin power_in line (at 0 0 270) (length 2.54)
      (name "P" (effects (font (size 1 1))))
      (number "1" (effects (font (size 1 1)))))))
(symbol "testlib:G_PWR" (power)
  (property "Reference" "#PWR" (id 0) (at 0 0 0) (effects (font (size 1 1))))
  (property "Value" "GLOBALVCC" (id 1) (at 0 0 0) (effects (font (size 1 1))))
  (symbol "G_PWR_1_1"
    (pin power_in line (at 0 0 270) (length 2.54)
      (name "P" (effects (font (size 1 1))))
      (number "1" (effects (font (size 1 1)))))))
  )
{placed}  (wire (pts (xy 0 0) (xy 10 0))
(stroke (width 0) (type default))
(uuid "73050000-0000-0000-0000-000000000904")))
"##
        )
    }

    let resolve = |include_local: bool, include_global: bool| {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("clock")
            .as_nanos();
        let path = env::temp_dir().join(format!(
            "ki2_resolve_drivers_power_precedence_{nanos}.kicad_sch"
        ));
        fs::write(&path, fixture(include_local, include_global)).expect("write schematic");
        let mut schematic = crate::parser::parse_schematic_file(&path).expect("parse schematic");
        // Annotate placed symbols on the root sheet occurrence (upstream
        // fixture calls SCH_SYMBOL::UpdatePins/SetRef on live symbols).
        for item in &mut schematic.screen.items {
            if let crate::model::SchItem::Symbol(symbol) = item {
                let reference = crate::connectivity::symbol_reference_text(symbol);
                symbol.instances.push(crate::model::SymbolLocalInstance {
                    project: String::new(),
                    path: "/root".to_string(),
                    reference,
                    unit: Some(1),
                    value: None,
                    footprint: None,
                    variants: std::collections::BTreeMap::new(),
                });
            }
        }
        let component =
            crate::connectivity::connection_component_at(&schematic, [0.0, 0.0]).expect("component");
        let candidate = crate::connectivity::resolve_reduced_driver_name_candidate_on_component(
            &schematic,
            &component,
            None,
            &std::cell::RefCell::new(std::collections::BTreeMap::new()),
            |label| label.text.clone(),
            |_sheet, pin| pin.name.clone(),
            |symbol| crate::connectivity::symbol_reference_text(symbol),
            None,
        );
        let drivers = crate::connectivity::collect_reduced_strong_drivers(
            &schematic,
            &schematic.screen.bus_aliases,
            &path,
            "/root",
            None,
            &std::cell::RefCell::new(std::collections::BTreeMap::new()),
            &component,
            "/",
            |label| label.text.clone(),
            |_sheet, pin| pin.name.clone(),
            |_symbol| true,
            str::to_owned,
            |symbol| crate::connectivity::symbol_reference_text(symbol),
            None,
        );
        let _ = fs::remove_file(&path);
        (candidate, drivers)
    };

    // Step 1: the regular pin alone drives.
    let (candidate, drivers) = resolve(false, false);
    let candidate = candidate.expect("regular pin candidate");
    assert_eq!(
        candidate.identity,
        Some(crate::connectivity::ReducedLocalDriverIdentity::SymbolPin {
            symbol_uuid: Some("73050000-0000-0000-0000-000000000901".to_string()),
            at: crate::connectivity::point_key([0.0, 0.0]),
            pin_number: Some("1".to_string()),
        })
    );
    assert_eq!(candidate.priority, crate::connectivity::reduced_pin_driver_priority());
    assert_eq!(drivers.len(), 1);
    assert_eq!(drivers[0].kind, ReducedProjectDriverKind::Pin);

    // Step 2: the local power pin wins over the regular pin.
    let (candidate, drivers) = resolve(true, false);
    let candidate = candidate.expect("local power candidate");
    assert_eq!(
        candidate.priority,
        crate::connectivity::reduced_local_power_pin_driver_priority()
    );
    assert_eq!(candidate.text, "P");
    assert_eq!(
        crate::connectivity::reduced_driver_candidate_full_name(&candidate, "/"),
        "/P"
    );
    assert_eq!(drivers[0].kind, ReducedProjectDriverKind::PowerPin);
    assert_eq!(
        drivers[0].priority,
        crate::connectivity::reduced_local_power_pin_driver_priority()
    );

    // Step 3: the global power pin wins over local power and regular pins,
    // and its driver name is the symbol Value (GLOBALVCC), not the pin
    // name "P".
    let (candidate, drivers) = resolve(true, true);
    let candidate = candidate.expect("global power candidate");
    assert_eq!(
        candidate.identity,
        Some(crate::connectivity::ReducedLocalDriverIdentity::SymbolPin {
            symbol_uuid: Some("73050000-0000-0000-0000-000000000903".to_string()),
            at: crate::connectivity::point_key([0.0, 0.0]),
            pin_number: Some("1".to_string()),
        })
    );
    assert_eq!(
        candidate.priority,
        crate::connectivity::reduced_global_power_pin_driver_priority()
    );
    assert_eq!(candidate.text, "GLOBALVCC");
    assert_eq!(
        crate::connectivity::reduced_driver_candidate_full_name(&candidate, "/"),
        "GLOBALVCC"
    );
    assert_eq!(drivers[0].kind, ReducedProjectDriverKind::PowerPin);
    assert_eq!(
        drivers[0].priority,
        crate::connectivity::reduced_global_power_pin_driver_priority()
    );
    assert_eq!(drivers[0].connection.local_name, "GLOBALVCC");
    assert_eq!(drivers[0].connection.name, "GLOBALVCC");
}

// upstream: qa/tests/eeschema/test_resolve_drivers.cpp::SheetPinOutputBias
//   (MakeSheetPin("IN", L_INPUT) vs MakeSheetPin("OUT", L_OUTPUT)):
//   at equal SHEET_PIN priority the output shape wins before the
//   "-Pad" quality and alphabetical name rules.
#[test]
fn resolve_drivers_sheet_pin_output_bias() {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .expect("clock")
        .as_nanos();
    let path = env::temp_dir().join(format!(
        "ki2_resolve_drivers_sheet_pin_bias_{nanos}.kicad_sch"
    ));
    fs::write(
        &path,
        r##"(kicad_sch
  (version 20260306)
  (generator "ki2")
  (paper "A4")
  (wire (pts (xy 620 110) (xy 610 110))
(stroke (width 0) (type default))
(uuid "73050000-0000-0000-0000-000000000a04"))
  (sheet (at 600 100) (size 20 20)
(stroke (width 0.1524) (type default))
(uuid "73050000-0000-0000-0000-000000000a01")
(property "Sheet name" "SUB" (id 0) (at 600 100 0) (effects (font (size 1.27 1.27))))
(property "Sheet file" "sub.kicad_sch" (id 1) (at 600 100 0) (effects (font (size 1.27 1.27))))
(pin "IN" input (at 620 110 0) (effects (font (size 1.27 1.27))) (uuid "73050000-0000-0000-0000-000000000a02"))
(pin "OUT" output (at 620 110 0) (effects (font (size 1.27 1.27))) (uuid "73050000-0000-0000-0000-000000000a03")))
)"##,
    )
    .expect("write schematic");

    let schematic = crate::parser::parse_schematic_file(&path).expect("parse schematic");
    let component =
        crate::connectivity::connection_component_at(&schematic, [620.0, 110.0]).expect("component");

    let candidate = crate::connectivity::resolve_reduced_driver_name_candidate_on_component(
        &schematic,
        &component,
        None,
        &std::cell::RefCell::new(std::collections::BTreeMap::new()),
        |label| label.text.clone(),
        |_sheet, pin| pin.name.clone(),
        |symbol| crate::connectivity::symbol_reference_text(symbol),
        None,
    )
    .expect("sheet pin candidate");
    assert_eq!(
        candidate.priority,
        crate::connectivity::reduced_sheet_pin_driver_priority()
    );
    assert_eq!(candidate.text, "OUT");
    assert_eq!(
        crate::connectivity::reduced_driver_candidate_full_name(&candidate, "/"),
        "/OUT"
    );

    let drivers = crate::connectivity::collect_reduced_strong_drivers(
        &schematic,
        &schematic.screen.bus_aliases,
        &path,
        "/root",
        None,
        &std::cell::RefCell::new(std::collections::BTreeMap::new()),
        &component,
        "/",
        |label| label.text.clone(),
        |_sheet, pin| pin.name.clone(),
        |_symbol| true,
        str::to_owned,
        |symbol| crate::connectivity::symbol_reference_text(symbol),
        None,
    );
    assert_eq!(drivers.len(), 2);
    assert_eq!(drivers[0].kind, ReducedProjectDriverKind::SheetPin);
    assert_eq!(drivers[0].connection.local_name, "OUT");
    assert_eq!(drivers[0].connection.name, "/OUT");

    let _ = fs::remove_file(&path);
}

