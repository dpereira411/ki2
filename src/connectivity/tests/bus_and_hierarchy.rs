#[allow(unused_imports)]
use super::*;
#[allow(unused_imports)]
use crate::connectivity::*;

#[test]
fn connected_item_vectors_keep_distinct_source_objects_and_deduplicate_repeated_identity() {
    use crate::connectivity::{ConnectedItemsForOccurrence, ConnectionItemIdentity, add_connected_item};

    let owner = ConnectionItemIdentity::ScreenItem {
        screen_item_index: 0,
    };
    let first = ConnectionItemIdentity::SymbolPin {
        screen_item_index: 0,
        pin_index: 0,
    };
    let second = ConnectionItemIdentity::SymbolPin {
        screen_item_index: 0,
        pin_index: 1,
    };
    let mut cache = ConnectedItemsForOccurrence::default();

    // KiCad stores SCH_ITEM pointers in these vectors; sort/unique and AddConnectionTo compare
    // pointer identity. Separate source objects stay distinct even with equal object fields.
    add_connected_item(&mut cache, owner, second);
    add_connected_item(&mut cache, owner, first);
    add_connected_item(&mut cache, owner, first);
    assert_eq!(cache.by_item[&owner], vec![first, second]);
}

use std::time::{SystemTime, UNIX_EPOCH};

#[test]
fn reduced_net_name_prefers_wider_bus_driver() {
    let path = env::temp_dir().join(format!(
        "ki2_connectivity_bus_driver_{}.kicad_sch",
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
  (uuid "73050000-0000-0000-0000-000000000001")
  (paper "A4")
  (bus (pts (xy 0 0) (xy 20 0)))
  (global_label "DATA[0..3]" (shape input) (at 0 0 0) (effects (font (size 1 1))))
  (global_label "DATA[0..7]" (shape input) (at 20 0 0) (effects (font (size 1 1)))))"#,
    )
    .expect("write schematic");

    let schematic = parse_schematic_file(&path).expect("parse schematic");
    let resolved = resolve_reduced_net_name_at(
        &schematic,
        [0.0, 0.0],
        None,
        None,
        |label| label.text.clone(),
        |_sheet, pin| pin.name.clone(),
    );

    assert_eq!(resolved.as_deref(), Some("DATA[0..7]"));

    let _ = fs::remove_file(path);
}

#[test]
fn reduced_bus_members_expand_top_level_alias_vectors() {
    let path = env::temp_dir().join(format!(
        "ki2_connectivity_bus_alias_{}.kicad_sch",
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
  (uuid "73050000-0000-0000-0000-000000000002")
  (paper "A4")
  (bus_alias "DATA" (members D[0..3]))
  (bus_alias "PAIR" (members DP DM))
  (bus_alias "USBPAIR" (members PAIR))
)"#,
    )
    .expect("write schematic");

    let schematic = parse_schematic_file(&path).expect("parse schematic");

    assert_eq!(
        crate::connectivity::reduced_bus_members(&schematic, "DATA"),
        vec!["D0", "D1", "D2", "D3"]
    );
    assert_eq!(
        crate::connectivity::reduced_bus_members(&schematic, "USBPAIR"),
        vec!["DP", "DM"]
    );
    assert_eq!(
        crate::connectivity::reduced_bus_members(&schematic, "USB{PAIR{DP DM} AUX}"),
        vec!["USB.PAIR.DP", "USB.PAIR.DM", "USB.AUX"]
    );

    let _ = fs::remove_file(path);
}

#[test]
fn reduced_bus_members_keep_self_named_alias_member() {
    let path = env::temp_dir().join(format!(
        "ki2_connectivity_bus_alias_self_member_{}.kicad_sch",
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
  (uuid "73050000-0000-0000-0000-000000000072")
  (paper "A4")
  (bus_alias "A" (members A B C))
)"#,
    )
    .expect("write schematic");

    let schematic = parse_schematic_file(&path).expect("parse schematic");

    assert_eq!(
        crate::connectivity::reduced_bus_members(&schematic, "{A}"),
        vec!["A", "B", "C"]
    );
    assert_eq!(
        crate::connectivity::reduced_bus_members(&schematic, "PFX{A}"),
        vec!["PFX.A", "PFX.B", "PFX.C"]
    );

    let _ = fs::remove_file(path);
}

#[test]
fn reduced_bus_member_objects_keep_nested_bus_children() {
    let path = env::temp_dir().join(format!(
        "ki2_connectivity_bus_member_objects_{}.kicad_sch",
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
  (uuid "73050000-0000-0000-0000-000000000071")
  (paper "A4")
  (bus_alias "PAIR" (members DP DM))
)"#,
    )
    .expect("write schematic");

    let schematic = parse_schematic_file(&path).expect("parse schematic");
    let members = reduced_bus_member_objects(&schematic, "USB{PAIR{DP DM} AUX}");

    assert_eq!(members.len(), 2);
    assert_eq!(members[0].kind, ReducedBusMemberKind::Bus);
    assert_eq!(members[0].local_name, "USB.PAIR{DP DM}");
    assert_eq!(members[0].members.len(), 2);
    assert_eq!(members[0].members[0].vector_index, None);
    assert_eq!(members[0].members[0].full_local_name, "USB.PAIR.DP");
    assert_eq!(members[0].members[1].full_local_name, "USB.PAIR.DM");
    assert_eq!(members[1].kind, ReducedBusMemberKind::Net);
    assert_eq!(members[1].full_local_name, "USB.AUX");

    let _ = fs::remove_file(path);
}

#[test]
fn reduced_bus_member_match_uses_vector_index_before_name() {
    let path = env::temp_dir().join(format!(
        "ki2_connectivity_bus_member_match_vector_{}.kicad_sch",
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
  (uuid "73050000-0000-0000-0000-000000000073")
  (paper "A4")
)"#,
    )
    .expect("write schematic");

    let schematic = parse_schematic_file(&path).expect("parse schematic");
    let bus = reduced_bus_member_objects(&schematic, "DATA[0..3]");

    let search = ReducedBusMember {
        net_code: 0,
        name: "ALT9".to_string(),
        local_name: "ALT9".to_string(),
        full_local_name: "/ALT9".to_string(),
        vector_index: Some(2),
        kind: ReducedBusMemberKind::Net,
        members: Vec::new(),
    };

    let matched = crate::connectivity::match_reduced_bus_member(&bus, &search).expect("matched member");
    assert_eq!(matched.name, "DATA2");
    assert_eq!(matched.vector_index, Some(2));

    let _ = fs::remove_file(path);
}

#[test]
fn reduced_bus_subset_cmp_uses_direct_member_objects() {
    let path = env::temp_dir().join(format!(
        "ki2_connectivity_bus_subset_cmp_{}.kicad_sch",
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
  (uuid "73050000-0000-0000-0000-000000000072")
  (paper "A4")
  (bus_alias "PAIR" (members DP DM))
)"#,
    )
    .expect("write schematic");

    let schematic = parse_schematic_file(&path).expect("parse schematic");

    assert_eq!(
        crate::connectivity::reduced_bus_subset_cmp(&schematic, "USB{PAIR AUX}", "USB{PAIR}"),
        std::cmp::Ordering::Less
    );
    assert_eq!(
        crate::connectivity::reduced_bus_subset_cmp(&schematic, "USB{PAIR}", "USB{PAIR AUX}"),
        std::cmp::Ordering::Greater
    );

    let _ = fs::remove_file(path);
}

#[test]
fn reduced_match_bus_member_vector_bus_does_not_fallback_to_local_name() {
    let bus = vec![
        test_bus_member("DATA0", "DATA0", "/DATA0"),
        test_bus_member("DATA1", "DATA1", "/DATA1"),
    ];
    let search = ReducedBusMember {
        net_code: 0,
        name: "DATA0".to_string(),
        local_name: "DATA0".to_string(),
        full_local_name: "/DATA0".to_string(),
        vector_index: Some(9),
        kind: ReducedBusMemberKind::Net,
        members: Vec::new(),
    };

    assert!(crate::connectivity::match_reduced_bus_member(&bus, &search).is_none());
}

#[test]
fn live_reduced_connection_clone_preserves_existing_bus_member_identity() {
    let target = Rc::new(RefCell::new(crate::connectivity::LiveProjectConnection::from(
        ReducedProjectConnection {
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
    )));
    let source = Rc::new(RefCell::new(crate::connectivity::LiveProjectConnection::from(
        ReducedProjectConnection {
            net_code: 0,
            connection_type: ReducedProjectConnectionType::Bus,
            name: "/RENAMED".to_string(),
            local_name: "RENAMED".to_string(),
            full_local_name: "/RENAMED".to_string(),
            sheet_instance_path: "/child".to_string(),
            members: vec![ReducedBusMember {
                net_code: 7,
                name: "RENAMED1".to_string(),
                local_name: "RENAMED1".to_string(),
                full_local_name: "/RENAMED1".to_string(),
                vector_index: None,
                kind: ReducedBusMemberKind::Net,
                members: Vec::new(),
            }],
        },
    )));

    crate::connectivity::clone_live_connection_owner_into_live_connection_owner(
        &mut target.borrow_mut(),
        &source.borrow(),
    );

    let target_connection = target.borrow().snapshot();
    assert_eq!(target_connection.name, "/RENAMED");
    assert_eq!(target_connection.local_name, "OLD");
    assert_eq!(target_connection.sheet_instance_path, "/child");
    assert_eq!(target_connection.members[0].name, "RENAMED1");
    assert_eq!(target_connection.members[0].local_name, "OLD1");
    assert_eq!(target_connection.members[0].vector_index, Some(1));
}

#[test]
fn handle_projection_resolves_bus_entry_owner_from_live_handle() {
    let mut reduced = vec![
        ReducedProjectSubgraphEntry {
            subgraph_code: 1,
            code: 1,
            name: "/BUS".to_string(),
            resolved_connection: ReducedProjectConnection {
                net_code: 0,
                connection_type: ReducedProjectConnectionType::Bus,
                name: "/BUS".to_string(),
                local_name: "BUS".to_string(),
                full_local_name: "/BUS".to_string(),
                sheet_instance_path: String::new(),
                members: Vec::new(),
            },
            driver_connection: ReducedProjectConnection {
                net_code: 0,
                connection_type: ReducedProjectConnectionType::Bus,
                name: "/BUS".to_string(),
                local_name: "BUS".to_string(),
                full_local_name: "/BUS".to_string(),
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
            anchor: PointKey(0.0f64.to_bits(), 0.0f64.to_bits()),
            points: vec![PointKey(0.0f64.to_bits(), 0.0f64.to_bits())],
            nodes: Vec::new(),
            base_pins: Vec::new(),
            label_links: Vec::new(),
            no_connect_points: Vec::new(),
            hier_sheet_pins: Vec::new(),
            hier_ports: Vec::new(),
            bus_members: Vec::new(),
            bus_items: vec![ReducedSubgraphWireItem {
                schematic_path: std::path::PathBuf::from("root.kicad_sch"),
                start: PointKey(0, 0),
                end: PointKey(10, 0),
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
            name: "/ENTRY".to_string(),
            resolved_connection: ReducedProjectConnection {
                net_code: 0,
                connection_type: ReducedProjectConnectionType::Net,
                name: "/ENTRY".to_string(),
                local_name: "ENTRY".to_string(),
                full_local_name: "/ENTRY".to_string(),
                sheet_instance_path: String::new(),
                members: Vec::new(),
            },
            driver_connection: ReducedProjectConnection {
                net_code: 0,
                connection_type: ReducedProjectConnectionType::Net,
                name: "/ENTRY".to_string(),
                local_name: "ENTRY".to_string(),
                full_local_name: "/ENTRY".to_string(),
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
            anchor: PointKey(5, 5),
            points: vec![PointKey(5, 5)],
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
                end: PointKey(5, 5),
                is_bus_entry: true,
                start_is_wire_side: true,
                connected_bus_subgraph_index: None,
            }],
            bus_neighbor_links: Vec::new(),
            bus_parent_links: Vec::new(),
            bus_parent_indexes: Vec::new(),
            hier_parent_index: None,
            hier_child_indexes: Vec::new(),
        },
    ];

    let handles = build_live_reduced_subgraph_handles(&reduced);
    handles[1].borrow_mut().wire_items[0]
        .borrow_mut()
        .connected_bus_connection_handle = Some(handles[0].borrow().driver_connection.clone());

    apply_live_reduced_driver_connections_from_handles(&mut reduced, &handles);

    assert_eq!(
        reduced[1].wire_items[0].connected_bus_subgraph_index,
        Some(0)
    );

    let connected_bus_index = crate::connectivity::reduced_connected_bus_subgraph_index_for_wire_item_in(
        &reduced,
        &reduced[1],
        &reduced[1].wire_items[0],
    )
    .expect("attached bus subgraph");
    let connected_bus = reduced
        .get(connected_bus_index)
        .expect("attached bus index resolves");
    assert_eq!(connected_bus.subgraph_code, reduced[0].subgraph_code);
}

#[test]
fn handle_projection_resolves_bus_parent_indexes_from_live_handles() {
    let mut reduced = vec![
        ReducedProjectSubgraphEntry {
            subgraph_code: 1,
            code: 1,
            name: "/BUS".to_string(),
            resolved_connection: ReducedProjectConnection {
                net_code: 0,
                connection_type: ReducedProjectConnectionType::Bus,
                name: "/BUS".to_string(),
                local_name: "BUS".to_string(),
                full_local_name: "/BUS".to_string(),
                sheet_instance_path: String::new(),
                members: vec![ReducedBusMember {
                    net_code: 0,
                    name: "SIG0".to_string(),
                    local_name: "SIG0".to_string(),
                    full_local_name: "/SIG0".to_string(),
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
                    name: "SIG0".to_string(),
                    local_name: "SIG0".to_string(),
                    full_local_name: "/SIG0".to_string(),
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
            bus_items: vec![ReducedSubgraphWireItem {
                schematic_path: std::path::PathBuf::from("root.kicad_sch"),
                start: PointKey(0, 0),
                end: PointKey(10, 0),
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
            base_pins: Vec::new(),
        },
        ReducedProjectSubgraphEntry {
            subgraph_code: 2,
            code: 2,
            name: "/SIG0".to_string(),
            resolved_connection: ReducedProjectConnection {
                net_code: 0,
                connection_type: ReducedProjectConnectionType::Net,
                name: "/SIG0".to_string(),
                local_name: "SIG0".to_string(),
                full_local_name: "/SIG0".to_string(),
                sheet_instance_path: String::new(),
                members: Vec::new(),
            },
            driver_connection: ReducedProjectConnection {
                net_code: 0,
                connection_type: ReducedProjectConnectionType::Net,
                name: "/SIG0".to_string(),
                local_name: "SIG0".to_string(),
                full_local_name: "/SIG0".to_string(),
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
            anchor: PointKey(1, 1),
            points: Vec::new(),
            nodes: Vec::new(),
            label_links: Vec::new(),
            no_connect_points: Vec::new(),
            hier_sheet_pins: Vec::new(),
            hier_ports: Vec::new(),
            bus_members: Vec::new(),
            bus_items: Vec::new(),
            wire_items: Vec::new(),
            bus_neighbor_links: Vec::new(),
            bus_parent_links: Vec::new(),
            bus_parent_indexes: vec![0],
            hier_parent_index: None,
            hier_child_indexes: Vec::new(),
            base_pins: Vec::new(),
        },
    ];

    let handles = build_live_reduced_subgraph_handles(&reduced);
    handles[1].borrow_mut().bus_parent_indexes.clear();

    apply_live_reduced_driver_connections_from_handles(&mut reduced, &handles);

    assert_eq!(reduced[1].bus_parent_indexes, vec![0]);
}

#[test]
fn handle_projection_resolves_connected_bus_index_from_effective_bus_driver_when_chosen_missing()
 {
    let right_bus = test_bus_connection("/RIGHT", "RIGHT", "/RIGHT", "", Vec::new());
    let mut reduced = vec![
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
                connection: right_bus.clone(),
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
                start: PointKey(0, 0),
                end: PointKey(10, 0),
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
            base_pins: Vec::new(),
            label_links: Vec::new(),
            no_connect_points: Vec::new(),
            hier_sheet_pins: Vec::new(),
            hier_ports: Vec::new(),
            bus_members: Vec::new(),
            bus_items: Vec::new(),
            wire_items: vec![ReducedSubgraphWireItem {
                schematic_path: std::path::PathBuf::from("root.kicad_sch"),
                start: PointKey(5, 0),
                end: PointKey(6, 1),
                is_bus_entry: true,
                start_is_wire_side: true,
                connected_bus_subgraph_index: None,
            }],
            bus_neighbor_links: Vec::new(),
            bus_parent_links: Vec::new(),
            bus_parent_indexes: Vec::new(),
            hier_parent_index: None,
            hier_child_indexes: Vec::new(),
        },
    ];

    let handles = build_live_reduced_subgraph_handles(&reduced);
    handles[1].borrow_mut().wire_items[0]
        .borrow_mut()
        .connected_bus_connection_handle =
        Some(handles[0].borrow().drivers[0].borrow().connection_handle());

    apply_live_reduced_driver_connections_from_handles(&mut reduced, &handles);

    assert_eq!(
        reduced[1].wire_items[0].connected_bus_subgraph_index,
        Some(0)
    );
}

#[test]
fn reduced_connected_bus_lookup_skips_bus_touching_wire_side_of_entry() {
    let reduced = vec![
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
            drivers: Vec::new(),
            class: String::new(),
            netclasses: Default::default(),
            source_items: BTreeMap::new(),
            has_no_connect: false,
            sheet_instance_path: String::new(),
            anchor: PointKey(0.0f64.to_bits(), 0.0f64.to_bits()),
            points: vec![PointKey(0.0f64.to_bits(), 0.0f64.to_bits())],
            nodes: Vec::new(),
            base_pins: Vec::new(),
            label_links: Vec::new(),
            no_connect_points: Vec::new(),
            hier_sheet_pins: Vec::new(),
            hier_ports: Vec::new(),
            bus_members: Vec::new(),
            bus_items: vec![ReducedSubgraphWireItem {
                schematic_path: std::path::PathBuf::from("root.kicad_sch"),
                start: PointKey((-5.0f64).to_bits(), 0.0f64.to_bits()),
                end: PointKey(0.0f64.to_bits(), 0.0f64.to_bits()),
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
            name: "/RIGHT".to_string(),
            resolved_connection: test_bus_connection(
                "/RIGHT",
                "RIGHT",
                "/RIGHT",
                "",
                Vec::new(),
            ),
            driver_connection: test_bus_connection("/RIGHT", "RIGHT", "/RIGHT", "", Vec::new()),
            chosen_driver_index: None,
            drivers: Vec::new(),
            class: String::new(),
            netclasses: Default::default(),
            source_items: BTreeMap::new(),
            has_no_connect: false,
            sheet_instance_path: String::new(),
            anchor: PointKey(5.0f64.to_bits(), 5.0f64.to_bits()),
            points: vec![PointKey(5.0f64.to_bits(), 5.0f64.to_bits())],
            nodes: Vec::new(),
            base_pins: Vec::new(),
            label_links: Vec::new(),
            no_connect_points: Vec::new(),
            hier_sheet_pins: Vec::new(),
            hier_ports: Vec::new(),
            bus_members: Vec::new(),
            bus_items: vec![ReducedSubgraphWireItem {
                schematic_path: std::path::PathBuf::from("root.kicad_sch"),
                start: PointKey(5.0f64.to_bits(), 5.0f64.to_bits()),
                end: PointKey(10.0f64.to_bits(), 5.0f64.to_bits()),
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
            subgraph_code: 3,
            code: 3,
            name: "/ENTRY".to_string(),
            resolved_connection: test_net_connection("/ENTRY", "ENTRY", "/ENTRY", ""),
            driver_connection: test_net_connection("/ENTRY", "ENTRY", "/ENTRY", ""),
            chosen_driver_index: None,
            drivers: Vec::new(),
            class: String::new(),
            netclasses: Default::default(),
            source_items: BTreeMap::new(),
            has_no_connect: false,
            sheet_instance_path: String::new(),
            anchor: PointKey(0.0f64.to_bits(), 0.0f64.to_bits()),
            points: vec![PointKey(0.0f64.to_bits(), 0.0f64.to_bits())],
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
                start: PointKey(0.0f64.to_bits(), 0.0f64.to_bits()),
                end: PointKey(5.0f64.to_bits(), 5.0f64.to_bits()),
                is_bus_entry: true,
                start_is_wire_side: true,
                connected_bus_subgraph_index: None,
            }],
            bus_neighbor_links: Vec::new(),
            bus_parent_links: Vec::new(),
            bus_parent_indexes: Vec::new(),
            hier_parent_index: None,
            hier_child_indexes: Vec::new(),
        },
    ];

    let connected_bus_index = crate::connectivity::reduced_connected_bus_subgraph_index_for_wire_item_in(
        &reduced,
        &reduced[2],
        &reduced[2].wire_items[0],
    )
    .expect("attached bus subgraph");
    let connected_bus = reduced
        .get(connected_bus_index)
        .expect("attached bus index resolves");
    assert_eq!(connected_bus.subgraph_code, reduced[1].subgraph_code);
}

#[test]
fn reduced_connected_bus_lookup_prefers_projected_owner_index_over_geometry() {
    let reduced = vec![
        ReducedProjectSubgraphEntry {
            subgraph_code: 1,
            code: 1,
            name: "/INDEXED".to_string(),
            resolved_connection: test_bus_connection(
                "/INDEXED",
                "INDEXED",
                "/INDEXED",
                "",
                Vec::new(),
            ),
            driver_connection: test_bus_connection(
                "/INDEXED",
                "INDEXED",
                "/INDEXED",
                "",
                Vec::new(),
            ),
            chosen_driver_index: None,
            drivers: Vec::new(),
            class: String::new(),
            netclasses: Default::default(),
            source_items: BTreeMap::new(),
            has_no_connect: false,
            sheet_instance_path: String::new(),
            anchor: PointKey((-10.0f64).to_bits(), 5.0f64.to_bits()),
            points: vec![PointKey((-10.0f64).to_bits(), 5.0f64.to_bits())],
            nodes: Vec::new(),
            base_pins: Vec::new(),
            label_links: Vec::new(),
            no_connect_points: Vec::new(),
            hier_sheet_pins: Vec::new(),
            hier_ports: Vec::new(),
            bus_members: Vec::new(),
            bus_items: vec![ReducedSubgraphWireItem {
                schematic_path: std::path::PathBuf::from("root.kicad_sch"),
                start: PointKey((-10.0f64).to_bits(), 5.0f64.to_bits()),
                end: PointKey((-5.0f64).to_bits(), 5.0f64.to_bits()),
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
            name: "/GEOMETRIC".to_string(),
            resolved_connection: test_bus_connection(
                "/GEOMETRIC",
                "GEOMETRIC",
                "/GEOMETRIC",
                "",
                Vec::new(),
            ),
            driver_connection: test_bus_connection(
                "/GEOMETRIC",
                "GEOMETRIC",
                "/GEOMETRIC",
                "",
                Vec::new(),
            ),
            chosen_driver_index: None,
            drivers: Vec::new(),
            class: String::new(),
            netclasses: Default::default(),
            source_items: BTreeMap::new(),
            has_no_connect: false,
            sheet_instance_path: String::new(),
            anchor: PointKey(5.0f64.to_bits(), 5.0f64.to_bits()),
            points: vec![PointKey(5.0f64.to_bits(), 5.0f64.to_bits())],
            nodes: Vec::new(),
            base_pins: Vec::new(),
            label_links: Vec::new(),
            no_connect_points: Vec::new(),
            hier_sheet_pins: Vec::new(),
            hier_ports: Vec::new(),
            bus_members: Vec::new(),
            bus_items: vec![ReducedSubgraphWireItem {
                schematic_path: std::path::PathBuf::from("root.kicad_sch"),
                start: PointKey(5.0f64.to_bits(), 5.0f64.to_bits()),
                end: PointKey(10.0f64.to_bits(), 5.0f64.to_bits()),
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
            subgraph_code: 3,
            code: 3,
            name: "/ENTRY".to_string(),
            resolved_connection: test_net_connection("/ENTRY", "ENTRY", "/ENTRY", ""),
            driver_connection: test_net_connection("/ENTRY", "ENTRY", "/ENTRY", ""),
            chosen_driver_index: None,
            drivers: Vec::new(),
            class: String::new(),
            netclasses: Default::default(),
            source_items: BTreeMap::new(),
            has_no_connect: false,
            sheet_instance_path: String::new(),
            anchor: PointKey(0.0f64.to_bits(), 0.0f64.to_bits()),
            points: vec![PointKey(0.0f64.to_bits(), 0.0f64.to_bits())],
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
                start: PointKey(0.0f64.to_bits(), 0.0f64.to_bits()),
                end: PointKey(5.0f64.to_bits(), 5.0f64.to_bits()),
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
    ];

    let connected_bus_index = crate::connectivity::reduced_connected_bus_subgraph_index_for_wire_item_in(
        &reduced,
        &reduced[2],
        &reduced[2].wire_items[0],
    )
    .expect("attached bus subgraph");
    let connected_bus = reduced
        .get(connected_bus_index)
        .expect("attached bus index resolves");
    assert_eq!(connected_bus.subgraph_code, reduced[0].subgraph_code);
}

#[test]
fn reduced_bus_entry_owner_ignores_stale_connected_bus_index() {
    let reduced = vec![
        ReducedProjectSubgraphEntry {
            subgraph_code: 1,
            code: 1,
            name: "/LIVE_BUS".to_string(),
            resolved_connection: test_bus_connection(
                "/LIVE_BUS",
                "LIVE_BUS",
                "/LIVE_BUS",
                "",
                Vec::new(),
            ),
            driver_connection: test_bus_connection(
                "/LIVE_BUS",
                "LIVE_BUS",
                "/LIVE_BUS",
                "",
                Vec::new(),
            ),
            chosen_driver_index: None,
            drivers: Vec::new(),
            class: String::new(),
            netclasses: Default::default(),
            source_items: BTreeMap::new(),
            has_no_connect: false,
            sheet_instance_path: String::new(),
            anchor: PointKey(0.0f64.to_bits(), 0.0f64.to_bits()),
            points: vec![PointKey(0.0f64.to_bits(), 0.0f64.to_bits())],
            nodes: Vec::new(),
            base_pins: Vec::new(),
            label_links: Vec::new(),
            no_connect_points: Vec::new(),
            hier_sheet_pins: Vec::new(),
            hier_ports: Vec::new(),
            bus_members: Vec::new(),
            bus_items: vec![ReducedSubgraphWireItem {
                schematic_path: std::path::PathBuf::from("root.kicad_sch"),
                start: PointKey(0, 0),
                end: PointKey(10, 0),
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
            name: "/STALE_BUS".to_string(),
            resolved_connection: test_bus_connection(
                "/STALE_BUS",
                "STALE_BUS",
                "/STALE_BUS",
                "",
                Vec::new(),
            ),
            driver_connection: test_bus_connection(
                "/STALE_BUS",
                "STALE_BUS",
                "/STALE_BUS",
                "",
                Vec::new(),
            ),
            chosen_driver_index: None,
            drivers: Vec::new(),
            class: String::new(),
            netclasses: Default::default(),
            source_items: BTreeMap::new(),
            has_no_connect: false,
            sheet_instance_path: String::new(),
            anchor: PointKey(20.0f64.to_bits(), 0.0f64.to_bits()),
            points: vec![PointKey(20.0f64.to_bits(), 0.0f64.to_bits())],
            nodes: Vec::new(),
            base_pins: Vec::new(),
            label_links: Vec::new(),
            no_connect_points: Vec::new(),
            hier_sheet_pins: Vec::new(),
            hier_ports: Vec::new(),
            bus_members: Vec::new(),
            bus_items: vec![ReducedSubgraphWireItem {
                schematic_path: std::path::PathBuf::from("root.kicad_sch"),
                start: PointKey(20, 0),
                end: PointKey(30, 0),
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
            subgraph_code: 3,
            code: 3,
            name: "/ENTRY".to_string(),
            resolved_connection: test_net_connection("/ENTRY", "ENTRY", "/ENTRY", ""),
            driver_connection: test_net_connection("/ENTRY", "ENTRY", "/ENTRY", ""),
            chosen_driver_index: None,
            drivers: Vec::new(),
            class: String::new(),
            netclasses: Default::default(),
            source_items: BTreeMap::new(),
            has_no_connect: false,
            sheet_instance_path: String::new(),
            anchor: PointKey(5, 5),
            points: vec![PointKey(5, 5)],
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
                end: PointKey(5, 5),
                is_bus_entry: true,
                start_is_wire_side: true,
                connected_bus_subgraph_index: Some(1),
            }],
            bus_neighbor_links: Vec::new(),
            bus_parent_links: Vec::new(),
            bus_parent_indexes: Vec::new(),
            hier_parent_index: None,
            hier_child_indexes: Vec::new(),
        },
    ];

    let handles = build_live_reduced_subgraph_handles(&reduced);
    handles[2].borrow_mut().wire_items[0]
        .borrow_mut()
        .connected_bus_connection_handle = Some(handles[0].borrow().driver_connection.clone());

    let graph = ReducedProjectNetGraph {
        subgraphs: reduced.clone(),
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

    let connected_bus_index =
        crate::connectivity::reduced_project_connected_bus_subgraph_index_for_wire_item(
            &graph,
            &reduced[2],
            &reduced[2].wire_items[0],
        )
        .expect("attached bus subgraph");
    let connected_bus = graph
        .subgraphs
        .get(connected_bus_index)
        .expect("attached bus subgraph");

    assert_eq!(connected_bus.subgraph_code, reduced[0].subgraph_code);
}

#[test]
fn reduced_bus_entry_owner_uses_source_index_when_handles_reorder() {
    let reduced = vec![
        ReducedProjectSubgraphEntry {
            subgraph_code: 1,
            code: 1,
            name: "/LIVE_BUS".to_string(),
            resolved_connection: test_bus_connection(
                "/LIVE_BUS",
                "LIVE_BUS",
                "/LIVE_BUS",
                "",
                Vec::new(),
            ),
            driver_connection: test_bus_connection(
                "/LIVE_BUS",
                "LIVE_BUS",
                "/LIVE_BUS",
                "",
                Vec::new(),
            ),
            chosen_driver_index: None,
            drivers: Vec::new(),
            class: String::new(),
            netclasses: Default::default(),
            source_items: BTreeMap::new(),
            has_no_connect: false,
            sheet_instance_path: String::new(),
            anchor: PointKey(0.0f64.to_bits(), 0.0f64.to_bits()),
            points: vec![PointKey(0.0f64.to_bits(), 0.0f64.to_bits())],
            nodes: Vec::new(),
            base_pins: Vec::new(),
            label_links: Vec::new(),
            no_connect_points: Vec::new(),
            hier_sheet_pins: Vec::new(),
            hier_ports: Vec::new(),
            bus_members: Vec::new(),
            bus_items: vec![ReducedSubgraphWireItem {
                schematic_path: std::path::PathBuf::from("root.kicad_sch"),
                start: PointKey(0, 0),
                end: PointKey(10, 0),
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
            name: "/STALE_BUS".to_string(),
            resolved_connection: test_bus_connection(
                "/STALE_BUS",
                "STALE_BUS",
                "/STALE_BUS",
                "",
                Vec::new(),
            ),
            driver_connection: test_bus_connection(
                "/STALE_BUS",
                "STALE_BUS",
                "/STALE_BUS",
                "",
                Vec::new(),
            ),
            chosen_driver_index: None,
            drivers: Vec::new(),
            class: String::new(),
            netclasses: Default::default(),
            source_items: BTreeMap::new(),
            has_no_connect: false,
            sheet_instance_path: String::new(),
            anchor: PointKey(20.0f64.to_bits(), 0.0f64.to_bits()),
            points: vec![PointKey(20.0f64.to_bits(), 0.0f64.to_bits())],
            nodes: Vec::new(),
            base_pins: Vec::new(),
            label_links: Vec::new(),
            no_connect_points: Vec::new(),
            hier_sheet_pins: Vec::new(),
            hier_ports: Vec::new(),
            bus_members: Vec::new(),
            bus_items: vec![ReducedSubgraphWireItem {
                schematic_path: std::path::PathBuf::from("root.kicad_sch"),
                start: PointKey(20, 0),
                end: PointKey(30, 0),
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
            subgraph_code: 3,
            code: 3,
            name: "/ENTRY".to_string(),
            resolved_connection: test_net_connection("/ENTRY", "ENTRY", "/ENTRY", ""),
            driver_connection: test_net_connection("/ENTRY", "ENTRY", "/ENTRY", ""),
            chosen_driver_index: None,
            drivers: Vec::new(),
            class: String::new(),
            netclasses: Default::default(),
            source_items: BTreeMap::new(),
            has_no_connect: false,
            sheet_instance_path: String::new(),
            anchor: PointKey(5, 5),
            points: vec![PointKey(5, 5)],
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
                end: PointKey(5, 5),
                is_bus_entry: true,
                start_is_wire_side: true,
                connected_bus_subgraph_index: Some(1),
            }],
            bus_neighbor_links: Vec::new(),
            bus_parent_links: Vec::new(),
            bus_parent_indexes: Vec::new(),
            hier_parent_index: None,
            hier_child_indexes: Vec::new(),
        },
    ];

    let mut handles = build_live_reduced_subgraph_handles(&reduced);
    handles[2].borrow_mut().wire_items[0]
        .borrow_mut()
        .connected_bus_connection_handle = Some(handles[0].borrow().driver_connection.clone());
    handles.swap(0, 1);

    let graph = ReducedProjectNetGraph {
        subgraphs: reduced.clone(),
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

    let connected_bus_index =
        crate::connectivity::reduced_project_connected_bus_subgraph_index_for_wire_item(
            &graph,
            &reduced[2],
            &reduced[2].wire_items[0],
        )
        .expect("attached bus subgraph");
    let connected_bus = graph
        .subgraphs
        .get(connected_bus_index)
        .expect("attached bus subgraph");

    assert_eq!(connected_bus.subgraph_code, reduced[0].subgraph_code);
}

#[test]
fn handle_projection_resolves_hierarchy_indexes_from_live_handles() {
    let mut reduced = vec![
        ReducedProjectSubgraphEntry {
            subgraph_code: 1,
            code: 1,
            name: "/TOP".to_string(),
            resolved_connection: ReducedProjectConnection {
                net_code: 0,
                connection_type: ReducedProjectConnectionType::Net,
                name: "/TOP".to_string(),
                local_name: "TOP".to_string(),
                full_local_name: "/TOP".to_string(),
                sheet_instance_path: String::new(),
                members: Vec::new(),
            },
            driver_connection: ReducedProjectConnection {
                net_code: 0,
                connection_type: ReducedProjectConnectionType::Net,
                name: "/TOP".to_string(),
                local_name: "TOP".to_string(),
                full_local_name: "/TOP".to_string(),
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
            label_links: Vec::new(),
            no_connect_points: Vec::new(),
            hier_sheet_pins: vec![ReducedHierSheetPinLink {
                schematic_path: std::path::PathBuf::from("root.kicad_sch"),
                at: PointKey(0, 0),
                child_sheet_uuid: Some("child-sheet".to_string()),
                connection: ReducedProjectConnection {
                    net_code: 0,
                    connection_type: ReducedProjectConnectionType::Net,
                    name: "/TOP".to_string(),
                    local_name: "TOP".to_string(),
                    full_local_name: "/TOP".to_string(),
                    sheet_instance_path: String::new(),
                    members: Vec::new(),
                },
            }],
            hier_ports: Vec::new(),
            bus_members: Vec::new(),
            bus_items: Vec::new(),
            wire_items: Vec::new(),
            bus_neighbor_links: Vec::new(),
            bus_parent_links: Vec::new(),
            bus_parent_indexes: Vec::new(),
            hier_parent_index: None,
            hier_child_indexes: vec![1],
            base_pins: Vec::new(),
        },
        ReducedProjectSubgraphEntry {
            subgraph_code: 2,
            code: 2,
            name: "/CHILD".to_string(),
            resolved_connection: ReducedProjectConnection {
                net_code: 0,
                connection_type: ReducedProjectConnectionType::Net,
                name: "/CHILD".to_string(),
                local_name: "CHILD".to_string(),
                full_local_name: "/CHILD".to_string(),
                sheet_instance_path: "/child".to_string(),
                members: Vec::new(),
            },
            driver_connection: ReducedProjectConnection {
                net_code: 0,
                connection_type: ReducedProjectConnectionType::Net,
                name: "/CHILD".to_string(),
                local_name: "CHILD".to_string(),
                full_local_name: "/CHILD".to_string(),
                sheet_instance_path: "/child".to_string(),
                members: Vec::new(),
            },
            chosen_driver_index: None,
            drivers: Vec::new(),
            class: String::new(),
            netclasses: Default::default(),
            source_items: BTreeMap::new(),
            has_no_connect: false,
            sheet_instance_path: "/child".to_string(),
            anchor: PointKey(1, 1),
            points: Vec::new(),
            nodes: Vec::new(),
            label_links: Vec::new(),
            no_connect_points: Vec::new(),
            hier_sheet_pins: vec![ReducedHierSheetPinLink {
                schematic_path: std::path::PathBuf::from("root.kicad_sch"),
                at: PointKey(1, 1),
                child_sheet_uuid: None,
                connection: ReducedProjectConnection {
                    net_code: 0,
                    connection_type: ReducedProjectConnectionType::Net,
                    name: "/CHILD".to_string(),
                    local_name: "CHILD".to_string(),
                    full_local_name: "/CHILD".to_string(),
                    sheet_instance_path: "/child".to_string(),
                    members: Vec::new(),
                },
            }],
            hier_ports: Vec::new(),
            bus_members: Vec::new(),
            bus_items: Vec::new(),
            wire_items: Vec::new(),
            bus_neighbor_links: Vec::new(),
            bus_parent_links: Vec::new(),
            bus_parent_indexes: Vec::new(),
            hier_parent_index: Some(0),
            hier_child_indexes: Vec::new(),
            base_pins: Vec::new(),
        },
    ];

    let handles = build_live_reduced_subgraph_handles(&reduced);
    {
        let mut parent = handles[0].borrow_mut();
        parent.hier_child_indexes.clear();
    }
    {
        let mut child = handles[1].borrow_mut();
        child.hier_parent_index = None;
    }

    apply_live_reduced_driver_connections_from_handles(&mut reduced, &handles);

    assert_eq!(reduced[0].hier_child_indexes, vec![1]);
    assert_eq!(reduced[1].hier_parent_index, Some(0));
}

#[test]
fn live_bus_entry_connected_bus_owner_refreshes_bus_item_clone_after_driver_update() {
    let reduced = vec![
        ReducedProjectSubgraphEntry {
            subgraph_code: 1,
            code: 1,
            name: "/BUS".to_string(),
            resolved_connection: ReducedProjectConnection {
                net_code: 0,
                connection_type: ReducedProjectConnectionType::Bus,
                name: "/BUS".to_string(),
                local_name: "BUS".to_string(),
                full_local_name: "/BUS".to_string(),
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
                name: "/BUS".to_string(),
                local_name: "BUS".to_string(),
                full_local_name: "/BUS".to_string(),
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
            label_links: Vec::new(),
            no_connect_points: Vec::new(),
            hier_sheet_pins: Vec::new(),
            hier_ports: Vec::new(),
            bus_members: Vec::new(),
            bus_items: vec![ReducedSubgraphWireItem {
                schematic_path: std::path::PathBuf::from("root.kicad_sch"),
                start: PointKey(0, 0),
                end: PointKey(10, 0),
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
            name: "/OLD1".to_string(),
            resolved_connection: ReducedProjectConnection {
                net_code: 0,
                connection_type: ReducedProjectConnectionType::Net,
                name: "/OLD1".to_string(),
                local_name: "OLD1".to_string(),
                full_local_name: "/OLD1".to_string(),
                sheet_instance_path: String::new(),
                members: Vec::new(),
            },
            driver_connection: ReducedProjectConnection {
                net_code: 0,
                connection_type: ReducedProjectConnectionType::Net,
                name: "/OLD1".to_string(),
                local_name: "OLD1".to_string(),
                full_local_name: "/OLD1".to_string(),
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
            anchor: PointKey(5, 0),
            points: vec![PointKey(5, 0)],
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
                start: PointKey(5, 0),
                end: PointKey(6, 1),
                is_bus_entry: true,
                start_is_wire_side: true,
                connected_bus_subgraph_index: None,
            }],
            bus_neighbor_links: Vec::new(),
            bus_parent_links: vec![ReducedProjectBusNeighborLink {
                member: ReducedBusMember {
                    net_code: 0,
                    name: "OLD1".to_string(),
                    local_name: "OLD1".to_string(),
                    full_local_name: "/OLD1".to_string(),
                    vector_index: Some(1),
                    kind: ReducedBusMemberKind::Net,
                    members: Vec::new(),
                },
                subgraph_index: 0,
            }],
            bus_parent_indexes: vec![0],
            hier_parent_index: None,
            hier_child_indexes: Vec::new(),
        },
    ];

    let live = build_live_reduced_subgraph_handles(&reduced);
    let component = vec![live[0].clone()];
    LiveReducedSubgraph::refresh_bus_neighbor_drivers(&live, &component, &mut Vec::new());

    let live_bus_entry = live[1].borrow();
    let attached_bus_connection = live_bus_entry.wire_items[0]
        .borrow()
        .connected_bus_connection_handle
        .clone()
        .expect("connected bus connection owner");
    assert!(Rc::ptr_eq(
        &attached_bus_connection,
        &live[0].borrow().driver_connection
    ));
    let connected_bus_subgraph = live
        .iter()
        .find(|candidate| {
            Rc::ptr_eq(
                &candidate.borrow().driver_connection,
                &attached_bus_connection,
            )
        })
        .expect("connected bus subgraph owner");
    let connected_bus_connection = connected_bus_subgraph.borrow().bus_items[0]
        .borrow()
        .connection
        .clone();
    assert_eq!(
        connected_bus_connection.borrow().members[0]
            .borrow()
            .full_local_name,
        "/OLD1"
    );

    clone_reduced_connection_into_live_connection_owner(
        &mut live[0].borrow().driver_connection.borrow_mut(),
        &ReducedProjectConnection {
            net_code: 0,
            connection_type: ReducedProjectConnectionType::Bus,
            name: "/BUS".to_string(),
            local_name: "BUS".to_string(),
            full_local_name: "/BUS".to_string(),
            sheet_instance_path: String::new(),
            members: vec![ReducedBusMember {
                net_code: 0,
                name: "PWR".to_string(),
                local_name: "PWR".to_string(),
                full_local_name: "/PWR".to_string(),
                vector_index: Some(1),
                kind: ReducedBusMemberKind::Net,
                members: Vec::new(),
            }],
        },
    );

    assert_eq!(
        attached_bus_connection.borrow().members[0]
            .borrow()
            .full_local_name,
        "/PWR"
    );
    assert_eq!(
        connected_bus_connection.borrow().members[0]
            .borrow()
            .full_local_name,
        "/OLD1"
    );

    crate::connectivity::sync_live_reduced_item_connections_from_driver_handle(&live[0]);

    assert_eq!(
        connected_bus_connection.borrow().members[0]
            .borrow()
            .full_local_name,
        "/PWR"
    );
}

#[test]
fn live_bus_entry_attachment_skips_bus_touching_wire_side_of_entry() {
    let reduced = vec![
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
            drivers: Vec::new(),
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
                start: PointKey((-5.0f64).to_bits(), 0.0f64.to_bits()),
                end: PointKey(0.0f64.to_bits(), 0.0f64.to_bits()),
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
            name: "/RIGHT".to_string(),
            resolved_connection: test_bus_connection(
                "/RIGHT",
                "RIGHT",
                "/RIGHT",
                "",
                Vec::new(),
            ),
            driver_connection: test_bus_connection("/RIGHT", "RIGHT", "/RIGHT", "", Vec::new()),
            chosen_driver_index: None,
            drivers: Vec::new(),
            class: String::new(),
            netclasses: Default::default(),
            source_items: BTreeMap::new(),
            has_no_connect: false,
            sheet_instance_path: String::new(),
            anchor: PointKey(5.0f64.to_bits(), 5.0f64.to_bits()),
            points: vec![PointKey(5.0f64.to_bits(), 5.0f64.to_bits())],
            nodes: Vec::new(),
            base_pins: Vec::new(),
            label_links: Vec::new(),
            no_connect_points: Vec::new(),
            hier_sheet_pins: Vec::new(),
            hier_ports: Vec::new(),
            bus_members: Vec::new(),
            bus_items: vec![ReducedSubgraphWireItem {
                schematic_path: std::path::PathBuf::from("root.kicad_sch"),
                start: PointKey(5.0f64.to_bits(), 5.0f64.to_bits()),
                end: PointKey(10.0f64.to_bits(), 5.0f64.to_bits()),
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
            subgraph_code: 3,
            code: 3,
            name: "/ENTRY".to_string(),
            resolved_connection: test_net_connection("/ENTRY", "ENTRY", "/ENTRY", ""),
            driver_connection: test_net_connection("/ENTRY", "ENTRY", "/ENTRY", ""),
            chosen_driver_index: None,
            drivers: Vec::new(),
            class: String::new(),
            netclasses: Default::default(),
            source_items: BTreeMap::new(),
            has_no_connect: false,
            sheet_instance_path: String::new(),
            anchor: PointKey(0.0f64.to_bits(), 0.0f64.to_bits()),
            points: vec![PointKey(0.0f64.to_bits(), 0.0f64.to_bits())],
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
                start: PointKey(0.0f64.to_bits(), 0.0f64.to_bits()),
                end: PointKey(5.0f64.to_bits(), 5.0f64.to_bits()),
                is_bus_entry: true,
                start_is_wire_side: true,
                connected_bus_subgraph_index: None,
            }],
            bus_neighbor_links: Vec::new(),
            bus_parent_links: Vec::new(),
            bus_parent_indexes: Vec::new(),
            hier_parent_index: None,
            hier_child_indexes: Vec::new(),
        },
    ];

    let live = build_live_reduced_subgraph_handles(&reduced);
    LiveReducedSubgraph::attach_connected_bus_items(&live);

    let attached_bus_connection = live[2].borrow().wire_items[0]
        .borrow()
        .connected_bus_connection_handle
        .clone()
        .expect("connected bus connection owner");

    assert!(Rc::ptr_eq(
        &attached_bus_connection,
        &live[1].borrow().driver_connection
    ));
    assert!(!Rc::ptr_eq(
        &attached_bus_connection,
        &live[0].borrow().driver_connection
    ));
}

#[test]
fn reduced_project_sheet_pin_identity_uses_child_sheet_uuid() {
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
        subgraphs: vec![
            ReducedProjectSubgraphEntry {
                subgraph_code: 1,
                code: 1,
                name: "/A".to_string(),
                resolved_connection: test_net_connection("/A", "A", "/A", ""),
                driver_connection: test_net_connection("/A", "A", "/A", ""),
                chosen_driver_index: None,
                drivers: Vec::new(),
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
                hier_sheet_pins: vec![ReducedHierSheetPinLink {
                    schematic_path: std::path::PathBuf::from("root.kicad_sch"),
                    at: PointKey(0, 0),
                    child_sheet_uuid: Some("sheet-a".to_string()),
                    connection: test_net_connection("/A", "A", "/A", ""),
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
            },
            ReducedProjectSubgraphEntry {
                subgraph_code: 2,
                code: 2,
                name: "/B".to_string(),
                resolved_connection: test_net_connection("/B", "B", "/B", ""),
                driver_connection: test_net_connection("/B", "B", "/B", ""),
                chosen_driver_index: None,
                drivers: Vec::new(),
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
                hier_sheet_pins: vec![ReducedHierSheetPinLink {
                    schematic_path: std::path::PathBuf::from("root.kicad_sch"),
                    at: PointKey(0, 0),
                    child_sheet_uuid: Some("sheet-b".to_string()),
                    connection: test_net_connection("/B", "B", "/B", ""),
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
            },
        ],
        subgraphs_by_name: BTreeMap::new(),
        subgraphs_by_sheet_and_name: BTreeMap::new(),
        symbol_pins_by_symbol: BTreeMap::new(),
        projected_symbol_pin_inventories: Vec::new(),
        pin_subgraph_identities: BTreeMap::new(),
        pin_subgraph_identities_by_location: BTreeMap::new(),
        point_subgraph_identities: BTreeMap::from([(
            String::new(),
            BTreeMap::from([(PointKey(0, 0), 1)]),
        )]),
        label_subgraph_identities: BTreeMap::new(),
        no_connect_subgraph_identities: BTreeMap::new(),
        sheet_pin_subgraph_identities: BTreeMap::from([
            (
                String::new(),
                BTreeMap::from([(
                    PointKey(0, 0),
                    BTreeMap::from([
                        (Some("sheet-a".to_string()), 0),
                        (Some("sheet-b".to_string()), 1),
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

    let by_sheet_pin = test_projected_subgraph_for_sheet_pin(
        &reduced,
        &sheet_path,
        [0.0, 0.0],
        Some("sheet-a"),
    )
    .expect("sheet pin subgraph");
    let by_point =
        test_projected_subgraph_at(&reduced, &sheet_path, [0.0, 0.0]).expect("point");

    assert_eq!(by_sheet_pin.subgraph_code, 1);
    assert_eq!(by_point.subgraph_code, 2);
}

#[test]
fn shown_sheet_pin_text_prefers_sheet_pin_identity_over_generic_point_identity() {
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
        subgraphs: vec![
            ReducedProjectSubgraphEntry {
                subgraph_code: 1,
                code: 1,
                name: "sheet-net".to_string(),
                resolved_connection: test_net_connection(
                    "sheet-net",
                    "SHEET_LOCAL",
                    "/Child/SHEET_LOCAL",
                    "",
                ),
                driver_connection: test_net_connection(
                    "sheet-net",
                    "SHEET_LOCAL",
                    "/Child/SHEET_LOCAL",
                    "",
                ),
                chosen_driver_index: None,
                drivers: Vec::new(),
                class: "SheetClass".to_string(),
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
                hier_sheet_pins: vec![ReducedHierSheetPinLink {
                    schematic_path: std::path::PathBuf::from("root.kicad_sch"),
                    at: PointKey(0, 0),
                    child_sheet_uuid: Some("child-sheet".to_string()),
                    connection: test_net_connection(
                        "sheet-net",
                        "SHEET_LOCAL",
                        "/Child/SHEET_LOCAL",
                        "",
                    ),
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
            },
            ReducedProjectSubgraphEntry {
                subgraph_code: 2,
                code: 2,
                name: "point-net".to_string(),
                resolved_connection: test_net_connection(
                    "point-net",
                    "POINT_LOCAL",
                    "/POINT_LOCAL",
                    "",
                ),
                driver_connection: test_net_connection(
                    "point-net",
                    "POINT_LOCAL",
                    "/POINT_LOCAL",
                    "",
                ),
                chosen_driver_index: None,
                drivers: Vec::new(),
                class: "PointClass".to_string(),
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
                bus_items: Vec::new(),
                wire_items: Vec::new(),
                bus_neighbor_links: Vec::new(),
                bus_parent_links: Vec::new(),
                bus_parent_indexes: Vec::new(),
                hier_parent_index: None,
                hier_child_indexes: Vec::new(),
            },
        ],
        subgraphs_by_name: BTreeMap::new(),
        subgraphs_by_sheet_and_name: BTreeMap::new(),
        symbol_pins_by_symbol: BTreeMap::new(),
        projected_symbol_pin_inventories: Vec::new(),
        pin_subgraph_identities: BTreeMap::new(),
        pin_subgraph_identities_by_location: BTreeMap::new(),
        point_subgraph_identities: BTreeMap::from([(
            String::new(),
            BTreeMap::from([(PointKey(0, 0), 1)]),
        )]),
        label_subgraph_identities: BTreeMap::new(),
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
    let parent_sheet_path = crate::loader::LoadedSheetPath {
        schematic_path: std::path::PathBuf::from("root.kicad_sch"),
        instance_path: String::new(),
        symbol_path: String::new(),
        sheet_uuid: None,
        sheet_name: Some("Root".to_string()),
        page: Some("1".to_string()),
        sheet_number: 1,
        sheet_count: 2,
    };
    let child_sheet_path = crate::loader::LoadedSheetPath {
        schematic_path: std::path::PathBuf::from("child.kicad_sch"),
        instance_path: "/child-sheet".to_string(),
        symbol_path: String::new(),
        sheet_uuid: Some("child-sheet".to_string()),
        sheet_name: Some("Child".to_string()),
        page: Some("2".to_string()),
        sheet_number: 2,
        sheet_count: 2,
    };
    let sheet = crate::model::Sheet {
        uuid: Some("child-sheet".to_string()),
        ..crate::model::Sheet::new()
    };
    let pin = crate::model::SheetPin {
        name: "${SHORT_NET_NAME}/${NET_CLASS}/${NET_NAME}".to_string(),
        at: [0.0, 0.0],
        ..crate::model::SheetPin::new("SIG".to_string(), &sheet)
    };

    let shown = crate::loader::shown_sheet_pin_text(
        &[],
        &[parent_sheet_path.clone(), child_sheet_path.clone()],
        &parent_sheet_path,
        &child_sheet_path,
        None,
        None,
        Some(&reduced),
        &pin,
    );

    assert_eq!(shown, "SHEET_LOCAL/SheetClass/sheet-net");
}

#[test]
fn live_sheet_pin_queries_read_live_subgraph_owner() {
    let connection = test_net_connection("/OLD", "OLD", "/OLD", "");
    let mut subgraph = test_net_subgraph(1, connection.clone(), Vec::new(), "");
    subgraph.hier_sheet_pins.push(ReducedHierSheetPinLink {
        schematic_path: std::path::PathBuf::from("root.kicad_sch"),
        at: PointKey(0, 0),
        child_sheet_uuid: Some("child-sheet".to_string()),
        connection,
    });

    let mut graph = test_graph_with_live_subgraphs(vec![subgraph]);
    graph
        .sheet_pin_subgraph_identities
        .entry(String::new())
        .or_default()
        .entry(PointKey(0, 0))
        .or_default()
        .insert(Some("child-sheet".to_string()), 0);
    clone_reduced_connection_into_live_connection_owner(
        &mut graph.live_subgraphs[0]
            .borrow()
            .driver_connection
            .borrow_mut(),
        &test_net_connection("/LIVE", "LIVE", "/LIVE", ""),
    );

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

    assert_eq!(
        crate::connectivity::resolve_reduced_project_net_for_sheet_pin(
            &graph,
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
            &graph,
            &sheet_path,
            [0.0, 0.0],
            Some("child-sheet"),
        )
        .expect("sheet pin driver"),
        "LIVE"
    );
}

#[test]
fn reduced_project_subgraph_lookup_uses_sheet_and_full_net_name() {
    let dir = env::temp_dir().join(format!(
        "ki2_connectivity_project_subgraphs_{}",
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
(uuid "73050000-0000-0000-0000-000000000014")
(at 0 0 0)
(property "Reference" "R1" (at 0 0 0) (effects (font (size 1 1))))
(property "Value" "10k" (at 0 0 0) (effects (font (size 1 1)))))
  (wire (pts (xy 0 0) (xy 10 0)))
  (label "SIG" (at 10 0 0) (effects (font (size 1 1)))))"#,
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
(uuid "73050000-0000-0000-0000-000000000013")
(property "Sheetname" "Child" (id 0) (at 0 0 0) (effects (font (size 1 1))))
(property "Sheetfile" "{}" (id 1) (at 0 0 0) (effects (font (size 1 1)))))
  (sheet_instances
(path "" (page "1"))
(path "/73050000-0000-0000-0000-000000000013" (page "2"))))"#,
            child_path.display()
        ),
    )
    .expect("write root");

    let loaded = load_schematic_tree(&root_path).expect("load tree");
    let project = SchematicProject::from_load_result(loaded);
    let child_sheet = project
        .sheet_paths
        .iter()
        .find(|sheet_path| !sheet_path.instance_path.is_empty())
        .expect("child sheet path");
    let graph = project.reduced_project_net_graph(false);

    let by_sheet = test_find_projected_subgraph_by_name(&graph, "/Child/SIG", child_sheet)
        .expect("sheet-local subgraph");
    assert_eq!(by_sheet.subgraph_code, 1);
    assert_eq!(by_sheet.code, 1);
    assert_eq!(by_sheet.name, "/Child/SIG");
    assert_eq!(by_sheet.resolved_connection.name, "/Child/SIG");
    assert_eq!(by_sheet.resolved_connection.local_name, "SIG");
    assert_eq!(by_sheet.driver_connection.local_name, "SIG");

    let by_point =
        test_projected_subgraph_at(&graph, child_sheet, [10.0, 0.0]).expect("point subgraph");
    assert_eq!(by_point.subgraph_code, by_sheet.subgraph_code);
    assert_eq!(by_point.name, "/Child/SIG");

    let child_schematic = project
        .schematic(&child_sheet.schematic_path)
        .expect("child schematic");
    let child_symbol = child_schematic
        .screen
        .items
        .iter()
        .find_map(|item| match item {
            SchItem::Symbol(symbol) => Some(symbol),
            _ => None,
        })
        .expect("child symbol");
    let by_pin = test_projected_subgraph_for_symbol_pin(
        &graph,
        child_sheet,
        child_symbol,
        [0.0, 0.0],
        Some("~"),
        Some("1"),
    )
    .expect("pin subgraph");
    assert_eq!(by_pin.subgraph_code, by_sheet.subgraph_code);
    assert_eq!(by_pin.name, "/Child/SIG");

    let by_full_name = test_find_first_projected_subgraph_by_name(&graph, "/Child/SIG")
        .expect("full-name subgraph");
    assert_eq!(by_full_name.subgraph_code, by_sheet.subgraph_code);
    assert_eq!(by_full_name.sheet_instance_path, child_sheet.instance_path);
    assert_eq!(by_full_name.resolved_connection.local_name, "SIG");

    let _ = fs::remove_file(root_path);
    let _ = fs::remove_file(child_path);
    let _ = fs::remove_dir(dir);
}

#[test]
fn reduced_project_subgraph_lookup_absorbs_same_sheet_duplicate_name() {
    let path = env::temp_dir().join(format!(
        "ki2_connectivity_duplicate_sheet_name_{}.kicad_sch",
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
  (uuid "73050000-0000-0000-0000-000000000201")
  (paper "A4")
  (wire (pts (xy 0 0) (xy 10 0)))
  (label "SIG" (at 10 0 0) (effects (font (size 1 1))))
  (wire (pts (xy 0 20) (xy 10 20)))
  (label "SIG" (at 10 20 0) (effects (font (size 1 1)))))"#,
    )
    .expect("write schematic");

    let loaded = load_schematic_tree(&path).expect("load tree");
    let mut project = SchematicProject::from_load_result(loaded);
    let root_instance_path = project
        .sheet_paths
        .iter()
        .find(|sheet_path| sheet_path.instance_path.is_empty())
        .expect("root sheet")
        .instance_path
        .clone();
    for schematic in &mut project.schematics {
        for item in &mut schematic.screen.items {
            if let crate::model::SchItem::Symbol(symbol) = item {
                symbol.instances.push(crate::model::SymbolLocalInstance {
                    project: String::new(),
                    path: root_instance_path.clone(),
                    reference: Some("U1".to_string()),
                    unit: Some(1),
                    value: None,
                    footprint: None,
                    variants: std::collections::BTreeMap::new(),
                });
            }
        }
    }
    let root_sheet = project
        .sheet_paths
        .iter()
        .find(|sheet_path| sheet_path.instance_path.is_empty())
        .expect("root sheet path");
    let graph = project.reduced_project_net_graph(false);

    let first_by_point = test_projected_subgraph_at(&graph, root_sheet, [10.0, 0.0])
        .expect("first point subgraph");
    let second_by_point = test_projected_subgraph_at(&graph, root_sheet, [10.0, 20.0])
        .expect("second point subgraph");
    assert_eq!(first_by_point.subgraph_code, second_by_point.subgraph_code);
    assert!(
        first_by_point
            .points
            .contains(&crate::connectivity::point_key([10.0, 0.0]))
    );
    assert!(
        first_by_point
            .points
            .contains(&crate::connectivity::point_key([10.0, 20.0]))
    );

    let by_name =
        test_find_projected_subgraph_by_name(&graph, &first_by_point.name, root_sheet)
            .expect("same-sheet lookup");
    let by_first = test_find_first_projected_subgraph_by_name(&graph, &first_by_point.name)
        .expect("global same-name lookup");
    assert_eq!(by_name.subgraph_code, first_by_point.subgraph_code);
    assert_eq!(by_first.subgraph_code, first_by_point.subgraph_code);
    assert_eq!(
        test_collect_projected_subgraphs_by_name(&graph, &first_by_point.name).len(),
        1
    );

    let _ = fs::remove_file(path);
}

#[test]
fn reduced_absorb_merges_same_sheet_duplicate_bus_drivers() {
    let path = env::temp_dir().join(format!(
        "ki2_connectivity_duplicate_bus_absorb_{}.kicad_sch",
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
  (uuid "73050000-0000-0000-0000-000000000202")
  (paper "A4")
  (bus (pts (xy 0 0) (xy 10 0)))
  (label "DATA[0..1]" (at 10 0 0) (effects (font (size 1 1))))
  (bus (pts (xy 0 20) (xy 10 20)))
  (label "DATA[0..1]" (at 10 20 0) (effects (font (size 1 1)))))"#,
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
        .expect("first bus subgraph");
    let second_by_point = test_projected_subgraph_at(&graph, root_sheet, [10.0, 20.0])
        .expect("second bus subgraph");

    assert_eq!(first_by_point.subgraph_code, second_by_point.subgraph_code);
    assert_eq!(
        first_by_point.driver_connection.connection_type,
        ReducedProjectConnectionType::Bus
    );
    assert_eq!(
        test_collect_projected_subgraphs_by_name(&graph, &first_by_point.name).len(),
        1
    );

    let _ = fs::remove_file(path);
}

#[test]
fn reduced_absorb_uses_parent_secondary_sheet_pin_names() {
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
                    kind: ReducedProjectDriverKind::SheetPin,
                    priority: crate::connectivity::reduced_sheet_pin_driver_priority(),
                    connection: test_net_connection("/PORT", "PORT", "/PORT", ""),
                    identity: Some(ReducedProjectDriverIdentity::SheetPin {
                        schematic_path: std::path::PathBuf::from("root.kicad_sch"),
                        at: PointKey(0, 0),
                        child_sheet_uuid: Some("sheet".to_string()),
                        sheet_pin_rank: crate::connectivity::reduced_sheet_pin_driver_rank(
                            SheetPinShape::Output,
                        ),
                    }),
                },
            ],
            "",
        ),
        test_net_subgraph(
            2,
            test_net_connection("/PORT", "PORT", "/PORT", ""),
            vec![ReducedProjectStrongDriver {
                kind: ReducedProjectDriverKind::Label,
                priority: crate::connectivity::reduced_local_label_driver_priority(),
                connection: test_net_connection("/PORT", "PORT", "/PORT", ""),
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
            .any(|driver| driver.connection.name == "/PORT")
    );
}

#[test]
fn reduced_absorb_bus_member_guard_uses_full_member_name_not_local_name() {
    let mut subgraphs = vec![
        test_net_subgraph(
            1,
            test_net_connection("ROOT", "ROOT", "/ROOT", ""),
            vec![
                ReducedProjectStrongDriver {
                    kind: ReducedProjectDriverKind::Label,
                    priority: crate::connectivity::reduced_local_label_driver_priority(),
                    connection: test_net_connection("ROOT", "ROOT", "/ROOT", ""),
                    identity: None,
                },
                ReducedProjectStrongDriver {
                    kind: ReducedProjectDriverKind::Label,
                    priority: crate::connectivity::reduced_local_label_driver_priority(),
                    connection: test_net_connection("ALT", "ALT", "/ALT", ""),
                    identity: None,
                },
            ],
            "",
        ),
        test_net_subgraph(
            2,
            test_bus_connection(
                "/BUS",
                "BUS",
                "/BUS",
                "",
                vec![test_bus_member("ROOT", "ROOT", "/child/ROOT")],
            ),
            vec![ReducedProjectStrongDriver {
                kind: ReducedProjectDriverKind::Label,
                priority: crate::connectivity::reduced_local_label_driver_priority(),
                connection: test_bus_connection(
                    "/BUS",
                    "BUS",
                    "/BUS",
                    "",
                    vec![test_bus_member("ROOT", "ROOT", "/child/ROOT")],
                ),
                identity: None,
            }],
            "",
        ),
        test_net_subgraph(
            3,
            test_net_connection("ALT", "ALT", "/ALT", ""),
            vec![ReducedProjectStrongDriver {
                kind: ReducedProjectDriverKind::Label,
                priority: crate::connectivity::reduced_local_label_driver_priority(),
                connection: test_net_connection("ALT", "ALT", "/ALT", ""),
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

    assert_eq!(subgraphs.len(), 2);
    assert!(
        subgraphs[0]
            .drivers
            .iter()
            .any(|driver| driver.connection.name == "ALT")
    );
}

#[test]
fn reduced_absorb_follows_absorbed_candidate_secondary_sheet_pin_names() {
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
                    kind: ReducedProjectDriverKind::SheetPin,
                    priority: crate::connectivity::reduced_sheet_pin_driver_priority(),
                    connection: test_net_connection("/PORT", "PORT", "/PORT", ""),
                    identity: Some(ReducedProjectDriverIdentity::SheetPin {
                        schematic_path: std::path::PathBuf::from("root.kicad_sch"),
                        at: PointKey(10, 0),
                        child_sheet_uuid: Some("child".to_string()),
                        sheet_pin_rank: crate::connectivity::reduced_sheet_pin_driver_rank(
                            SheetPinShape::Output,
                        ),
                    }),
                },
            ],
            "",
        ),
        test_net_subgraph(
            3,
            test_net_connection("/PORT", "PORT", "/PORT", ""),
            vec![ReducedProjectStrongDriver {
                kind: ReducedProjectDriverKind::Label,
                priority: crate::connectivity::reduced_local_label_driver_priority(),
                connection: test_net_connection("/PORT", "PORT", "/PORT", ""),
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
            .any(|driver| driver.connection.name == "/PORT")
    );
}

#[test]
fn reduced_absorb_resolve_prefers_output_sheet_pin_for_equal_priority() {
    let mut subgraph = test_net_subgraph(
        1,
        test_net_connection("/AAA", "AAA", "/AAA", ""),
        vec![
            ReducedProjectStrongDriver {
                kind: ReducedProjectDriverKind::SheetPin,
                priority: crate::connectivity::reduced_sheet_pin_driver_priority(),
                connection: test_net_connection("/AAA", "AAA", "/AAA", ""),
                identity: Some(ReducedProjectDriverIdentity::SheetPin {
                    schematic_path: std::path::PathBuf::from("root.kicad_sch"),
                    at: PointKey(0, 0),
                    child_sheet_uuid: Some("child-a".to_string()),
                    sheet_pin_rank: crate::connectivity::reduced_sheet_pin_driver_rank(SheetPinShape::Input),
                }),
            },
            ReducedProjectStrongDriver {
                kind: ReducedProjectDriverKind::SheetPin,
                priority: crate::connectivity::reduced_sheet_pin_driver_priority(),
                connection: test_net_connection("/ZZZ", "ZZZ", "/ZZZ", ""),
                identity: Some(ReducedProjectDriverIdentity::SheetPin {
                    schematic_path: std::path::PathBuf::from("root.kicad_sch"),
                    at: PointKey(10, 0),
                    child_sheet_uuid: Some("child-b".to_string()),
                    sheet_pin_rank: crate::connectivity::reduced_sheet_pin_driver_rank(SheetPinShape::Output),
                }),
            },
        ],
        "",
    );

    crate::connectivity::reduced_project_resolve_absorbed_driver(&mut subgraph);

    assert_eq!(subgraph.driver_connection.local_name, "ZZZ");
    assert_eq!(subgraph.driver_connection.name, "/ZZZ");
}

#[test]
fn reduced_absorb_resolve_prefers_bus_superset_for_equal_strong_drivers() {
    let mut subgraph = test_net_subgraph(
        1,
        test_bus_connection(
            "/BUS",
            "BUS",
            "/BUS",
            "",
            vec![
                test_bus_member("SIG1", "SIG1", "/SIG1"),
                test_bus_member("SIG2", "SIG2", "/SIG2"),
            ],
        ),
        vec![
            ReducedProjectStrongDriver {
                kind: ReducedProjectDriverKind::Label,
                priority: crate::connectivity::reduced_local_label_driver_priority(),
                connection: test_bus_connection(
                    "/BUS",
                    "BUS",
                    "/BUS",
                    "",
                    vec![
                        test_bus_member("SIG1", "SIG1", "/SIG1"),
                        test_bus_member("SIG2", "SIG2", "/SIG2"),
                    ],
                ),
                identity: None,
            },
            ReducedProjectStrongDriver {
                kind: ReducedProjectDriverKind::Label,
                priority: crate::connectivity::reduced_local_label_driver_priority(),
                connection: test_bus_connection(
                    "/BUS",
                    "BUS",
                    "/BUS",
                    "",
                    vec![
                        test_bus_member("SIG1", "SIG1", "/SIG1"),
                        test_bus_member("SIG2", "SIG2", "/SIG2"),
                        test_bus_member("SIG3", "SIG3", "/SIG3"),
                    ],
                ),
                identity: None,
            },
        ],
        "",
    );

    crate::connectivity::reduced_project_resolve_absorbed_driver(&mut subgraph);

    assert_eq!(subgraph.driver_connection.members.len(), 3);
    assert!(
        crate::connectivity::reduced_bus_member_leaf_objects(&subgraph.driver_connection.members)
            .iter()
            .any(|member| member.full_local_name == "/SIG3")
    );
}

#[test]
fn gate2_subgraph_membership_matches_dsu_grouping_on_jumper_fixture() {
    // Differential harness (Gate 2 acceptance groundwork): membership from
    // build_item_subgraphs over the ConnectedItems cache must partition
    // screen items identically to the production DSU grouping
    // (collect_connection_components) on this constructed fixture.
    let path = env::temp_dir().join(format!(
        "ki2_gate2_differential_{}.kicad_sch",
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
(symbol "Device:JumperGroup"
  (jumper_pin_groups ("1" "2"))
  (property "Reference" "JP" (id 0) (at 0 0 0) (effects (font (size 1 1))))
  (property "Value" "JumperGroup" (id 1) (at 0 0 0) (effects (font (size 1 1))))
  (symbol "JumperGroup_1_1"
    (pin passive line (at 0 0 180) (length 2.54)
      (name "A" (effects (font (size 1 1))))
      (number "1" (effects (font (size 1 1)))))
    (pin passive line (at 10 0 0) (length 2.54)
      (name "B" (effects (font (size 1 1))))
      (number "2" (effects (font (size 1 1))))))))
  (symbol
(lib_id "Device:JumperGroup")
(at 0 0 0)
(unit 1)
(property "Reference" "JP1" (at 0 0 0) (effects (font (size 1 1))))
(property "Value" "JumperGroup" (at 0 0 0) (effects (font (size 1 1)))))
  (wire (pts (xy 0 0) (xy -10 0)))
  (wire (pts (xy 10 0) (xy 20 0)))
  (global_label "NET_A" (shape input) (at -10 0 0) (effects (font (size 1 1))))
  (global_label "NET_B" (shape input) (at 20 0 0) (effects (font (size 1 1))))
  (wire (pts (xy 40 40) (xy 50 40))))"#,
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
    let screen_index =
        crate::screen_rtree::ScreenItemIndex::new(&schematic.screen);
    let occurrence =
        crate::connectivity::update_item_connectivity(&graph_inputs, &schematic, &sheet_path, &screen_index, None);
    let subgraphs = crate::connectivity::build_item_subgraphs(
        &occurrence,
        &|candidate| {
            matches!(
                candidate,
                crate::connectivity::ConnectionItemIdentity::SymbolPin { .. }
            )
        },
        &|_| false,
    );

    let dsu_components = crate::connectivity::collect_connection_components(&schematic);
    let main_items: Vec<usize> = (0..schematic.screen.items.len()).collect();
    let same_dsu = |a: usize, b: usize| {
        dsu_components.iter().any(|component| {
            component.source_items.contains_key(&a)
                && component.source_items.contains_key(&b)
        })
    };
    let same_gate2 = |a: usize, b: usize| {
        subgraphs.iter().any(|subgraph| {
            let parents: BTreeSet<usize> = subgraph
                .items
                .iter()
                .map(|identity| identity.screen_item_index())
                .collect();
            parents.contains(&a) && parents.contains(&b)
        })
    };
    for &a in &main_items {
        for &b in &main_items {
            assert_eq!(
                same_dsu(a, b),
                same_gate2(a, b),
                "membership mismatch for screen items {a} and {b}"
            );
        }
    }
    assert_eq!(subgraphs.iter().map(|sg| sg.code).collect::<Vec<_>>(), vec![1, 2]);

    let _ = fs::remove_file(&path);
}

// upstream: CONNECTION_GRAPH::updateItemConnectivity() ConnectedItems
//   cache on bus_connection child sheets. The raw per-point adjacency
//   cache intentionally does NOT model bus-entry member propagation
//   (m_connected_bus_item + processSubGraphs bus links), so on these
//   bus-heavy screens cache groups refine DSU components: every
//   cache/DSU membership disagreement is a DSU-only merge inside a
//   component containing a bus entry, never a cache-only merge and
//   never outside bus-entry components. Pair counts are pinned per
//   file so any drift in the cache builder or DSU oracle surfaces here
//   instead of hiding behind the child-sheet exclusion in
//   connected_items_cache_matches_dsu_components_on_upstream_fixtures.
#[test]
fn bus_connection_child_cache_refines_dsu_only_at_bus_entries() {
    use std::collections::{BTreeMap, BTreeSet};

    fn find_root(
        uf: &mut BTreeMap<crate::connectivity::ConnectionItemIdentity, crate::connectivity::ConnectionItemIdentity>,
        x: crate::connectivity::ConnectionItemIdentity,
    ) -> crate::connectivity::ConnectionItemIdentity {
        let parent = *uf.get(&x).unwrap_or(&x);
        if parent == x {
            x
        } else {
            let root = find_root(uf, parent);
            uf.insert(x, root);
            root
        }
    }

    let fixture =
        "tests/upstream/kicad/qa/data/eeschema/netlists/bus_connection/bus_connection.kicad_sch";
    let path = std::path::Path::new(fixture);
    let loaded = crate::loader::load_schematic_tree(path).expect("load bus_connection");
    let project = crate::core::SchematicProject::from_load_result(loaded);
    let inputs = crate::connectivity::ReducedProjectGraphInputs {
        schematics: &project.schematics,
        sheet_paths: &project.sheet_paths,
        project: project.project.as_ref(),
        current_variant: None,
    };
    let mut seen_files = BTreeSet::new();
    for sch in &project.schematics {
        let file_name = sch
            .path
            .file_name()
            .and_then(|name| name.to_str())
            .unwrap_or_default()
            .to_string();
        let expected_mismatches = match file_name.as_str() {
            "a.kicad_sch" => 100,
            "a2.kicad_sch" => 12,
            "b.kicad_sch" => 140,
            "bus_connection.kicad_sch" => continue,
            other => panic!("unexpected bus_connection schematic {other}"),
        };
        seen_files.insert(file_name.clone());
        let sheet_path = project
            .sheet_paths
            .iter()
            .find(|p| p.schematic_path == sch.path)
            .expect("sheet path for schematic");
        let screen_index = crate::screen_rtree::ScreenItemIndex::new(&sch.screen);
        let occurrence =
            crate::connectivity::update_item_connectivity(&inputs, sch, sheet_path, &screen_index, None);

        let mut uf: BTreeMap<crate::connectivity::ConnectionItemIdentity, crate::connectivity::ConnectionItemIdentity> =
            BTreeMap::new();
        for id in &occurrence.item_order {
            uf.entry(*id).or_insert(*id);
        }
        for (a, neighbors) in &occurrence.by_item {
            for b in neighbors {
                let ra = find_root(&mut uf, *a);
                let rb = find_root(&mut uf, *b);
                if ra != rb {
                    uf.insert(rb, ra);
                }
            }
        }
        let mut by_root: BTreeMap<crate::connectivity::ConnectionItemIdentity, BTreeSet<usize>> =
            BTreeMap::new();
        for id in &occurrence.item_order {
            let root = find_root(&mut uf, *id);
            by_root
                .entry(root)
                .or_default()
                .insert(id.screen_item_index());
        }
        let cache_groups: Vec<BTreeSet<usize>> = by_root.into_values().collect();
        let dsu = crate::connectivity::collect_connection_components(sch);
        let universe: BTreeSet<usize> = occurrence
            .item_order
            .iter()
            .map(|id| id.screen_item_index())
            .collect();
        let uni: Vec<usize> = universe.iter().copied().collect();
        let mut mismatches = Vec::new();
        for (i, &a) in uni.iter().enumerate() {
            for &b in &uni[i + 1..] {
                let same_cache =
                    cache_groups.iter().any(|g| g.contains(&a) && g.contains(&b));
                let same_dsu = dsu.iter().any(|c| {
                    c.source_items.contains_key(&a) && c.source_items.contains_key(&b)
                });
                if same_cache != same_dsu {
                    mismatches.push((a, b, same_cache, same_dsu));
                }
            }
        }
        assert_eq!(
            mismatches.len(),
            expected_mismatches,
            "cache/DSU mismatch count drift in {file_name}"
        );
        for (a, b, same_cache, same_dsu) in &mismatches {
            assert!(
                *same_dsu && !*same_cache,
                "cache must only refine DSU in {file_name} for items {a} and {b}"
            );
            assert!(
                dsu.iter().any(|c| {
                    c.source_items.contains_key(a)
                        && c.source_items.contains_key(b)
                        && c.source_items.keys().any(|idx| {
                            matches!(
                                sch.screen.items.get(*idx),
                                Some(SchItem::BusEntry(_))
                            )
                        })
                }),
                "mismatch outside bus-entry components in {file_name} for items {a} and {b}"
            );
        }
    }
    assert_eq!(
        seen_files,
        BTreeSet::from([
            "a.kicad_sch".to_string(),
            "a2.kicad_sch".to_string(),
            "b.kicad_sch".to_string()
        ])
    );
}


// upstream: SCH_ITEM::AddConnectionTo adjacency captured natively via
//   re-signed kicad-cli LLDB hook (2026-12-15, 44 calls / 8 unique
//   objects on this fixture; KIID at object offset 40, KICAD_T at +56):
//   undirected membership is exactly the seven pairs asserted below.
//   The bus line itself has NO ConnectedItems edge to the bus entry —
//   upstream links them via m_connected_bus_item instead, mirrored by
//   ki2's connected_bus_items map — and vector ordering is
//   pointer/ASLR-ordered upstream (established non-load-bearing for
//   membership outcomes; ki2 keeps its deterministic placeholder order).
#[test]
fn gate1_bus_fixture_adjacency_matches_native_capture() {
    use std::collections::BTreeSet;

    let fixture = "tests/fixtures/gate1_bus_adjacency.kicad_sch";
    let path = std::path::Path::new(fixture);
    let loaded = crate::loader::load_schematic_tree(path).expect("load gate1 fixture");
    let project = crate::core::SchematicProject::from_load_result(loaded);
    let inputs = crate::connectivity::ReducedProjectGraphInputs {
        schematics: &project.schematics,
        sheet_paths: &project.sheet_paths,
        project: project.project.as_ref(),
        current_variant: None,
    };
    let sch = &project.schematics[0];
    let sheet_path = &project.sheet_paths[0];
    let screen_index = crate::screen_rtree::ScreenItemIndex::new(&sch.screen);
    let occurrence =
        crate::connectivity::update_item_connectivity(&inputs, sch, sheet_path, &screen_index, None);

    let describe = |id: &crate::connectivity::ConnectionItemIdentity| -> String {
        match id {
            crate::connectivity::ConnectionItemIdentity::ScreenItem { screen_item_index } => {
                match &sch.screen.items[*screen_item_index] {
                    crate::model::SchItem::BusEntry(item) => {
                        format!("bus_entry:{}", item.uuid.clone().unwrap_or_default())
                    }
                    crate::model::SchItem::Wire(item) => {
                        format!("wire:{}", item.uuid.clone().unwrap_or_default())
                    }
                    crate::model::SchItem::Bus(item) => {
                        format!("bus:{}", item.uuid.clone().unwrap_or_default())
                    }
                    crate::model::SchItem::Junction(item) => {
                        format!("junction:{}", item.uuid.clone().unwrap_or_default())
                    }
                    crate::model::SchItem::Label(item) => {
                        format!("label:{}", item.uuid.clone().unwrap_or_default())
                    }
                    crate::model::SchItem::Symbol(item) => {
                        format!("symbol:{}", item.uuid.clone().unwrap_or_default())
                    }
                    other => format!("other@{screen_item_index}:{other:?}"),
                }
            }
            crate::connectivity::ConnectionItemIdentity::SymbolPin {
                screen_item_index,
                pin_index,
            } => {
                let symbol = match &sch.screen.items[*screen_item_index] {
                    crate::model::SchItem::Symbol(symbol) => symbol,
                    _ => panic!("symbol pin parent is not a symbol"),
                };
                let unit_selection = crate::rule_area::symbol_unit_selection(
                    symbol,
                    Some(&sheet_path.instance_path),
                );
                let body_style = symbol.body_style.unwrap_or(1);
                let mut pins: Vec<&crate::model::LibDrawItem> = symbol
                    .lib_symbol
                    .as_ref()
                    .map(|lib_symbol| {
                        lib_symbol
                            .units
                            .iter()
                            .filter(|unit| {
                                unit.unit_number == unit_selection
                                    && unit.body_style == body_style
                            })
                            .flat_map(|unit| unit.draw_items.iter())
                            .filter(|item| item.kind == "pin")
                            .collect()
                    })
                    .unwrap_or_default();
                pins.sort_by(|a, b| a.cmp_kicad_draw_order(b));
                format!(
                    "pin:{}:{}",
                    symbol.uuid.clone().unwrap_or_default(),
                    pins[*pin_index].number.as_deref().unwrap_or_default()
                )
            }
            crate::connectivity::ConnectionItemIdentity::SheetPin { .. } => "sheetpin".to_string(),
        }
    };

    let mut pairs = BTreeSet::new();
    for (a, neighbors) in &occurrence.by_item {
        for b in neighbors {
            let da = describe(a);
            let db = describe(b);
            pairs.insert(if da < db { (da, db) } else { (db, da) });
        }
    }

    let expected: BTreeSet<(String, String)> = [
        (
            "bus_entry:73a10000-0000-0000-0000-000000000011",
            "wire:73a10000-0000-0000-0000-000000000012",
        ),
        (
            "junction:73a10000-0000-0000-0000-000000000013",
            "label:73a10000-0000-0000-0000-000000000014",
        ),
        (
            "junction:73a10000-0000-0000-0000-000000000013",
            "wire:73a10000-0000-0000-0000-000000000012",
        ),
        (
            "label:73a10000-0000-0000-0000-000000000014",
            "wire:73a10000-0000-0000-0000-000000000012",
        ),
        (
            "label:73a10000-0000-0000-0000-000000000016",
            "wire:73a10000-0000-0000-0000-000000000015",
        ),
        (
            "pin:73a10000-0000-0000-0000-000000000002:1",
            "wire:73a10000-0000-0000-0000-000000000012",
        ),
        (
            "pin:73a10000-0000-0000-0000-000000000002:2",
            "wire:73a10000-0000-0000-0000-000000000015",
        ),
    ]
    .iter()
    .map(|(a, b)| {
        if a < b {
            (a.to_string(), b.to_string())
        } else {
            (b.to_string(), a.to_string())
        }
    })
    .collect();
    assert_eq!(pairs, expected);
}

// upstream: CONNECTION_GRAPH::updateItemConnectivity() bus pre-scan
//   (SCH_LINE* busLine = screen->GetBus(point)) and the bus-entry
//   connected-bus-item assignment that follows it
#[test]
fn update_item_connectivity_bus_prescan_uses_getbus_floored_accuracy() {
    use std::time::{SystemTime, UNIX_EPOCH};

    let path = env::temp_dir().join(format!(
        "ki2_bus_prescan_accuracy_{}.kicad_sch",
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("clock")
            .as_nanos()
    ));
    // Bus pen is the 0.3048 mm default (3048 IU, half = 1524 IU).
    // SCH_SCREEN::GetLine floors the GetBus accuracy to 1, so the
    // effective HitTest threshold is 1524 + 1 = 1525 IU. The first
    // bus entry and junction sit 1526 IU from the bus line (one IU outside
    // the GetBus threshold of pen/2 + 1); the second entry sits exactly
    // 1525 IU away (on the threshold, inclusive in TestSegmentHit).
    fs::write(
        &path,
        r#"(kicad_sch
  (version 20260306)
  (generator "eeschema")
  (paper "A4")
  (lib_symbols)
  (bus
(pts (xy 0 10) (xy 20 10))
(stroke (width 0) (type default))
(uuid "10000000-0000-0000-0000-000000000001"))
  (bus_entry
(at 10 10.1526)
(size 0 1.27)
(uuid "10000000-0000-0000-0000-000000000002"))
  (bus_entry
(at 15 10.1525)
(size 0 1.27)
(uuid "10000000-0000-0000-0000-000000000003"))
  (junction (at 10 10.1526) (diameter 1.016))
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

    let entry_at = |at: [f64; 2]| {
        let index = schematic
            .screen
            .items
            .iter()
            .position(|item| {
                matches!(item, crate::model::SchItem::BusEntry(entry) if entry.at == at)
            })
            .expect("fixture bus entry");
        crate::connectivity::ConnectionItemIdentity::ScreenItem {
            screen_item_index: index,
        }
    };
    let outside_entry = entry_at([10.0, 10.1526]);
    let inside_entry = entry_at([15.0, 10.1525]);
    let junction_index = schematic
        .screen
        .items
        .iter()
        .position(|item| {
            matches!(item, crate::model::SchItem::Junction(j) if j.at == [10.0, 10.1526])
        })
        .expect("fixture junction");
    let junction = crate::connectivity::ConnectionItemIdentity::ScreenItem {
        screen_item_index: junction_index,
    };

    assert!(
        !occurrence.connected_bus_items.contains_key(&outside_entry),
        "entry one IU outside the GetBus threshold must not gain a connected bus item"
    );
    assert!(
        occurrence.connected_bus_items.contains_key(&inside_entry),
        "entry exactly on the GetBus threshold connects to the bus"
    );
    assert!(
        !occurrence.bus_junctions.contains(&junction),
        "junction one IU outside the GetBus threshold stays off the bus layer"
    );

    let _ = fs::remove_file(&path);
}

// upstream: qa/tests/eeschema/test_issue23058_jumper_pin_groups.cpp
//   ::JumperPinGroupOutOfBounds / ::JumperPinGroupAllInvalid (bundled under
//   tests/upstream/kicad/; see TEST_PARITY.md). Upstream asserts only that
//   Recalculate does not crash; locally we also assert no jumper edge is
//   created for the invalid numbers.
#[test]
fn upstream_jumper_pin_group_invalid_numbers_do_not_link_or_crash() {
    for (stem, group) in [
        ("out_of_bounds", "\"1\" \"3\""),
        ("all_invalid", "\"5\" \"6\""),
    ] {
        let path = env::temp_dir().join(format!(
            "ki2_upstream_jumper_{}_{}.kicad_sch",
            stem,
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .expect("clock")
                .as_nanos()
        ));
        fs::write(
            &path,
            format!(
                r#"(kicad_sch
  (version 20230121)
  (generator "eeschema")
  (uuid "11111111-1111-1111-1111-111111111111")
  (paper "A4")
  (lib_symbols
(symbol "Device:SW"
  (jumper_pin_groups ({group}))
  (property "Reference" "SW" (id 0) (at 0 0 0) (effects (font (size 1 1))))
  (property "Value" "SW" (id 1) (at 0 0 0) (effects (font (size 1 1))))
  (symbol "SW_1_1"
    (pin passive line (at -5.08 0 180) (length 2.54)
      (name "A" (effects (font (size 1 1))))
      (number "1" (effects (font (size 1 1)))))
    (pin passive line (at 5.08 0 0) (length 2.54)
      (name "B" (effects (font (size 1 1))))
      (number "2" (effects (font (size 1 1))))))))
  (symbol (lib_id "Device:SW") (at 0 0 0) (unit 1)
(uuid "33333333-3333-3333-3333-333333333333")
(property "Reference" "SW1" (at 0 0 0) (effects (font (size 1 1))))
(property "Value" "SW" (at 0 0 0) (effects (font (size 1 1)))))
  (sheet_instances (path "/" (page "1"))))"#
            ),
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
        let screen_index =
            crate::screen_rtree::ScreenItemIndex::new(&schematic.screen);
        let cache = crate::connectivity::update_item_connectivity(
            &graph_inputs,
            &schematic,
            &sheet_path,
            &screen_index,
            None,
        );
        let pin0 = crate::connectivity::ConnectionItemIdentity::SymbolPin {
            screen_item_index: 0,
            pin_index: 0,
        };
        let pin1 = crate::connectivity::ConnectionItemIdentity::SymbolPin {
            screen_item_index: 0,
            pin_index: 1,
        };
        assert!(
            !cache
                .by_item
                .get(&pin0)
                .is_some_and(|neighbors| neighbors.contains(&pin1)),
            "{stem}: invalid jumper group must not link pins"
        );
        assert!(
            !cache
                .by_item
                .get(&pin1)
                .is_some_and(|neighbors| neighbors.contains(&pin0)),
            "{stem}: invalid jumper group must not link pins"
        );

        let _ = fs::remove_file(&path);
    }
}

#[test]
fn live_wire_endpoint_owner_uses_live_same_sheet_name_cache_over_stale_reduced_map() {
    let mut graph = test_graph_with_live_subgraphs(vec![
        ReducedProjectSubgraphEntry {
            subgraph_code: 1,
            code: 1,
            name: "/OLD_A".to_string(),
            resolved_connection: test_net_connection("/OLD_A", "OLD_A", "/OLD_A", ""),
            driver_connection: test_net_connection("/OLD_A", "OLD_A", "/OLD_A", ""),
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
        },
        ReducedProjectSubgraphEntry {
            subgraph_code: 2,
            code: 2,
            name: "/OLD_B".to_string(),
            resolved_connection: test_net_connection("/OLD_B", "OLD_B", "/OLD_B", ""),
            driver_connection: test_net_connection("/OLD_B", "OLD_B", "/OLD_B", ""),
            chosen_driver_index: None,
            drivers: Vec::new(),
            class: String::new(),
            netclasses: Default::default(),
            source_items: BTreeMap::new(),
            has_no_connect: false,
            sheet_instance_path: String::new(),
            anchor: PointKey(10, 0),
            points: Vec::new(),
            nodes: Vec::new(),
            base_pins: Vec::new(),
            label_links: vec![ReducedLabelLink {
                schematic_path: std::path::PathBuf::from("root.kicad_sch"),
                source_item_index: 0,
                label_uuid: None,
                at: PointKey(10, 0),
                kind: LabelKind::Local,
                dangling: false,
                non_endpoint_wire_segment_count: 0,
                connection: test_net_connection("/OLD_B", "OLD_B", "/OLD_B", ""),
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
        },
    ]);

    graph.subgraphs_by_sheet_and_name.clear();
    clone_reduced_connection_into_live_connection_owner(
        &mut graph.live_subgraphs[0]
            .borrow()
            .driver_connection
            .borrow_mut(),
        &test_net_connection("/LIVE", "LIVE", "/LIVE", ""),
    );
    clone_reduced_connection_into_live_connection_owner(
        &mut graph.live_subgraphs[1]
            .borrow()
            .driver_connection
            .borrow_mut(),
        &test_net_connection("/LIVE", "LIVE", "/LIVE", ""),
    );

    assert!(crate::connectivity::live_same_sheet_named_neighbor_endpoint_has_owner(
        &graph,
        &graph.live_subgraphs[0],
        PointKey(10, 0),
        false,
    ));
}

#[test]
fn reduced_absorb_uses_parent_bus_member_secondary_driver_names() {
    let path = env::temp_dir().join(format!(
        "ki2_connectivity_bus_secondary_absorb_{}.kicad_sch",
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
  (uuid "73050000-0000-0000-0000-000000000204")
  (paper "A4")
  (bus (pts (xy 0 0) (xy 10 0)))
  (label "DATA[0..1]" (at 10 0 0) (effects (font (size 1 1))))
  (bus (pts (xy 0 20) (xy 20 20)))
  (label "ALT[0..1]" (at 0 20 0) (effects (font (size 1 1))))
  (label "DATA0" (at 20 20 0) (effects (font (size 1 1)))))"#,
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

    let parent_bus = test_projected_subgraph_at(&graph, root_sheet, [10.0, 0.0])
        .expect("parent bus subgraph");
    let candidate_bus = test_projected_subgraph_at(&graph, root_sheet, [20.0, 20.0])
        .expect("candidate bus subgraph");

    assert_eq!(parent_bus.subgraph_code, candidate_bus.subgraph_code);
    assert_eq!(
        parent_bus.driver_connection.connection_type,
        ReducedProjectConnectionType::Bus
    );
    assert!(
        parent_bus
            .drivers
            .iter()
            .any(|driver| driver.connection.local_name == "DATA0")
    );

    let _ = fs::remove_file(path);
}

#[test]
fn reduced_project_subgraph_driver_names_include_sheet_pins() {
    let dir = env::temp_dir().join(format!(
        "ki2_connectivity_sheet_pin_drivers_{}",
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
        r#"(kicad_sch
  (version 20260306)
  (generator "ki2")
  (paper "A4"))"#,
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
(uuid "73050000-0000-0000-0000-000000000301")
(property "Sheetname" "Child" (id 0) (at 0 0 0) (effects (font (size 1 1))))
(property "Sheetfile" "{}" (id 1) (at 0 0 0) (effects (font (size 1 1))))
(pin "SIG" input (at 0 5 180) (uuid "73050000-0000-0000-0000-000000000302")))
  (wire (pts (xy 0 5) (xy 10 5))))"#,
            child_path.display()
        ),
    )
    .expect("write root");

    let loaded = load_schematic_tree(&root_path).expect("load tree");
    let project = SchematicProject::from_load_result(loaded);
    let root_sheet = project
        .sheet_paths
        .iter()
        .find(|sheet_path| sheet_path.instance_path.is_empty())
        .expect("root sheet path");
    let graph = project.reduced_project_net_graph(false);

    let by_point =
        test_projected_subgraph_at(&graph, root_sheet, [0.0, 5.0]).expect("subgraph");
    assert_eq!(by_point.resolved_connection.local_name, "SIG");
    assert!(by_point.drivers.iter().any(|driver| {
        crate::connectivity::reduced_project_strong_driver_name(driver) == "SIG"
            && matches!(
                driver.identity,
                Some(crate::connectivity::ReducedProjectDriverIdentity::SheetPin { .. })
            )
    }));

    let _ = fs::remove_file(root_path);
    let _ = fs::remove_file(child_path);
    let _ = fs::remove_dir(dir);
}

#[test]
fn reduced_project_subgraph_driver_names_use_sheet_pin_shown_text() {
    let dir = env::temp_dir().join(format!(
        "ki2_connectivity_sheet_pin_shown_text_{}",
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
        r#"(kicad_sch
  (version 20260306)
  (generator "ki2")
  (paper "A4"))"#,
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
(uuid "73050000-0000-0000-0000-000000000311")
(property "Sheetname" "Child" (id 0) (at 0 0 0) (effects (font (size 1 1))))
(property "Sheetfile" "{}" (id 1) (at 0 0 0) (effects (font (size 1 1))))
(pin "${{SHEETPATH}}" input (at 0 5 180) (uuid "73050000-0000-0000-0000-000000000312")))
  (wire (pts (xy 0 5) (xy 10 5))))"#,
            child_path.display()
        ),
    )
    .expect("write root");

    let loaded = load_schematic_tree(&root_path).expect("load tree");
    let project = SchematicProject::from_load_result(loaded);
    let root_sheet = project
        .sheet_paths
        .iter()
        .find(|sheet_path| sheet_path.instance_path.is_empty())
        .expect("root sheet path");
    let root_schematic = project
        .schematic(&root_sheet.schematic_path)
        .expect("root schematic");
    let root_sheet_item = root_schematic
        .screen
        .items
        .iter()
        .find_map(|item| match item {
            SchItem::Sheet(sheet) => Some(sheet),
            _ => None,
        })
        .expect("root sheet item");
    let child_sheet =
        crate::connectivity::child_sheet_path_for_sheet(&project.sheet_paths, root_sheet, root_sheet_item)
            .expect("child sheet path");
    let graph = project.reduced_project_net_graph(false);

    let by_point =
        test_projected_subgraph_at(&graph, root_sheet, [0.0, 5.0]).expect("subgraph");
    let shown_sheet_path = crate::loader::sheet_path_human_readable(
        &project.schematics,
        &project.sheet_paths,
        &child_sheet,
        Some(&child_sheet),
        project.project.as_ref(),
        project.current_variant(),
        true,
        false,
        false,
    );
    assert_eq!(by_point.resolved_connection.local_name, shown_sheet_path);
    assert_eq!(by_point.driver_connection.full_local_name, shown_sheet_path);
    assert!(by_point.drivers.iter().any(|driver| {
        crate::connectivity::reduced_project_strong_driver_name(driver) == shown_sheet_path
    }));

    let _ = fs::remove_file(root_path);
    let _ = fs::remove_file(child_path);
    let _ = fs::remove_dir(dir);
}

#[test]
fn reduced_project_subgraphs_link_hierarchical_parent_chains() {
    let dir = env::temp_dir().join(format!(
        "ki2_connectivity_hier_parent_links_{}",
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
        r#"(kicad_sch
  (version 20260306)
  (generator "ki2")
  (paper "A4")
  (hierarchical_label "SIG" (shape input) (at 0 5 0) (effects (font (size 1 1))))
  (wire (pts (xy 0 5) (xy 10 5)))
  (label "SIG" (at 10 5 0) (effects (font (size 1 1)))))"#,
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
(uuid "73050000-0000-0000-0000-000000000321")
(property "Sheetname" "Child" (id 0) (at 0 0 0) (effects (font (size 1 1))))
(property "Sheetfile" "{}" (id 1) (at 0 0 0) (effects (font (size 1 1))))
(pin "SIG" input (at 0 5 180) (uuid "73050000-0000-0000-0000-000000000322")))
  (wire (pts (xy 0 5) (xy 10 5)))
  (label "SIG" (at 10 5 0) (effects (font (size 1 1)))))"#,
            child_path.display()
        ),
    )
    .expect("write root");

    let loaded = load_schematic_tree(&root_path).expect("load tree");
    let project = SchematicProject::from_load_result(loaded);
    let root_sheet = project
        .sheet_paths
        .iter()
        .find(|sheet_path| sheet_path.instance_path.is_empty())
        .expect("root sheet path");
    let child_sheet = project
        .sheet_paths
        .iter()
        .find(|sheet_path| sheet_path.instance_path != root_sheet.instance_path)
        .expect("child sheet path");
    let graph = project.reduced_project_net_graph(false);

    let root_subgraph =
        test_projected_subgraph_at(&graph, root_sheet, [0.0, 5.0]).expect("root subgraph");
    let child_subgraph =
        test_projected_subgraph_at(&graph, child_sheet, [0.0, 5.0]).expect("child subgraph");
    let root_index = graph
        .subgraphs
        .iter()
        .position(|candidate| {
            candidate.subgraph_code == root_subgraph.subgraph_code
                && candidate.sheet_instance_path == root_subgraph.sheet_instance_path
        })
        .expect("root index");
    let child_index = graph
        .subgraphs
        .iter()
        .position(|candidate| {
            candidate.subgraph_code == child_subgraph.subgraph_code
                && candidate.sheet_instance_path == child_subgraph.sheet_instance_path
        })
        .expect("child index");

    assert_eq!(
        graph.subgraphs[child_index].hier_parent_index,
        Some(root_index),
        "root hier_sheet_pins={:?} child hier_ports={:?} child sheet path={} root sheet path={}",
        graph.subgraphs[root_index].hier_sheet_pins,
        graph.subgraphs[child_index].hier_ports,
        graph.subgraphs[child_index].sheet_instance_path,
        graph.subgraphs[root_index].sheet_instance_path,
    );
    assert!(
        graph.subgraphs[root_index]
            .hier_child_indexes
            .iter()
            .any(|index| *index == child_index)
    );

    let _ = fs::remove_file(root_path);
    let _ = fs::remove_file(child_path);
    let _ = fs::remove_dir(dir);
}

#[test]
fn reduced_project_subgraph_lookup_accepts_vector_bus_prefix_alias() {
    let path = env::temp_dir().join(format!(
        "ki2_connectivity_bus_prefix_lookup_{}.kicad_sch",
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
  (global_label "DATA[0..7]" (shape input) (at 0 0 0) (effects (font (size 1 1)))))"#,
    )
    .expect("write schematic");

    let loaded = load_schematic_tree(&path).expect("load tree");
    let project = SchematicProject::from_load_result(loaded);
    let graph = project.reduced_project_net_graph(false);

    let by_full_name = test_find_first_projected_subgraph_by_name(&graph, "DATA[0..7]")
        .expect("full-name bus subgraph");
    let by_prefix =
        test_find_first_projected_subgraph_by_name(&graph, "DATA[]").expect("prefix bus");

    assert_eq!(by_prefix.subgraph_code, by_full_name.subgraph_code);
    assert_eq!(by_prefix.name, by_full_name.name);

    let _ = fs::remove_file(path);
}

#[test]
fn reduced_bus_members_get_shared_connection_net_codes() {
    let path = env::temp_dir().join(format!(
        "ki2_connectivity_bus_member_net_codes_{}.kicad_sch",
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
  (global_label "DATA[0..1]" (shape input) (at 0 0 0) (effects (font (size 1 1)))))"#,
    )
    .expect("write schematic");

    let loaded = load_schematic_tree(&path).expect("load tree");
    let project = SchematicProject::from_load_result(loaded);
    let graph = project.reduced_project_net_graph(false);
    let bus_subgraph = graph
        .subgraphs
        .iter()
        .find(|subgraph| subgraph.name == "DATA[0..1]")
        .expect("bus subgraph");

    assert_eq!(bus_subgraph.resolved_connection.net_code, 1);
    assert_eq!(bus_subgraph.resolved_connection.members.len(), 2);
    assert_eq!(
        bus_subgraph.resolved_connection.members[0].full_local_name,
        "DATA0"
    );
    assert_eq!(bus_subgraph.resolved_connection.members[0].net_code, 2);
    assert_eq!(
        bus_subgraph.resolved_connection.members[1].full_local_name,
        "DATA1"
    );
    assert_eq!(bus_subgraph.resolved_connection.members[1].net_code, 3);

    let _ = fs::remove_file(path);
}

#[test]
fn reduced_bus_member_net_codes_follow_assign_net_codes_queue_order() {
    let mut connection = ReducedProjectConnection {
        net_code: 0,
        connection_type: ReducedProjectConnectionType::BusGroup,
        name: "GROUP".to_string(),
        local_name: "GROUP".to_string(),
        full_local_name: "GROUP".to_string(),
        sheet_instance_path: String::new(),
        members: vec![
            ReducedBusMember {
                net_code: 0,
                name: "A[0]".to_string(),
                local_name: "A".to_string(),
                full_local_name: "A[0]".to_string(),
                vector_index: None,
                kind: ReducedBusMemberKind::Bus,
                members: vec![ReducedBusMember {
                    net_code: 0,
                    name: "A0".to_string(),
                    local_name: "A0".to_string(),
                    full_local_name: "A0".to_string(),
                    vector_index: Some(0),
                    kind: ReducedBusMemberKind::Net,
                    members: Vec::new(),
                }],
            },
            ReducedBusMember {
                net_code: 0,
                name: "B".to_string(),
                local_name: "B".to_string(),
                full_local_name: "B".to_string(),
                vector_index: None,
                kind: ReducedBusMemberKind::Net,
                members: Vec::new(),
            },
        ],
    };
    let mut net_codes = BTreeMap::new();

    crate::connectivity::assign_reduced_connection_net_codes(&mut connection, &mut net_codes);

    assert_eq!(connection.net_code, 1);
    assert_eq!(connection.members[0].net_code, 0);
    assert_eq!(connection.members[1].net_code, 2);
    assert_eq!(connection.members[0].members[0].net_code, 3);
}

#[test]
fn sheet_pin_query_prefers_live_subgraph_pins_over_stale_identity_map() {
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
        .sheet_pin_subgraph_identities
        .entry(String::new())
        .or_default()
        .entry(PointKey(0, 0))
        .or_default()
        .insert(Some("child".to_string()), 1);
    graph.live_subgraphs[0]
        .borrow_mut()
        .hier_sheet_pins
        .push(Rc::new(RefCell::new(crate::connectivity::LiveReducedHierSheetPinLink {
            schematic_path: std::path::PathBuf::from("root.kicad_sch"),
            at: PointKey(0, 0),
            child_sheet_uuid: Some("child".to_string()),
            connection: Rc::new(RefCell::new(
                test_net_connection("/LIVE", "LIVE", "/LIVE", "").into(),
            )),
            driver_connection: Rc::new(RefCell::new(
                test_net_connection("/LIVE", "LIVE", "/LIVE", "").into(),
            )),
            driver: None,
            shown_text_local_name: "LIVE".to_string(),
        })));

    let subgraph =
        test_projected_subgraph_for_sheet_pin(&graph, &sheet_path, [0.0, 0.0], Some("child"))
            .expect("live sheet-pin owner");

    assert_eq!(subgraph.subgraph_code, 1);
}

#[test]
fn sheet_pin_query_skips_approximate_reduced_rescan_when_live_graph_exists() {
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
        .sheet_pin_subgraph_identities
        .entry(String::new())
        .or_default()
        .entry(PointKey((1e-10f64).to_bits(), 0))
        .or_default()
        .insert(Some("child".to_string()), 0);

    assert!(
        test_projected_subgraph_for_sheet_pin(&graph, &sheet_path, [0.0, 0.0], Some("child"),)
            .is_none()
    );
}

#[test]
fn sheet_pin_query_uses_source_index_when_handles_reorder() {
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
        .hier_sheet_pins
        .push(Rc::new(RefCell::new(crate::connectivity::LiveReducedHierSheetPinLink {
            schematic_path: std::path::PathBuf::from("root.kicad_sch"),
            at: PointKey(0, 0),
            child_sheet_uuid: Some("child".to_string()),
            connection: Rc::new(RefCell::new(
                test_net_connection("/LIVE", "LIVE", "/LIVE", "").into(),
            )),
            driver_connection: Rc::new(RefCell::new(
                test_net_connection("/LIVE", "LIVE", "/LIVE", "").into(),
            )),
            driver: None,
            shown_text_local_name: "LIVE".to_string(),
        })));
    graph.live_subgraphs.swap(0, 1);

    let subgraph =
        test_projected_subgraph_for_sheet_pin(&graph, &sheet_path, [0.0, 0.0], Some("child"))
            .expect("live sheet-pin owner");

    assert_eq!(subgraph.subgraph_code, 1);
}

#[test]
fn sheet_pin_query_projects_live_owner_over_stale_reduced_subgraph_payload() {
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
    graph.live_subgraphs[0]
        .borrow_mut()
        .hier_sheet_pins
        .push(Rc::new(RefCell::new(crate::connectivity::LiveReducedHierSheetPinLink {
            schematic_path: std::path::PathBuf::from("root.kicad_sch"),
            at: PointKey(0, 0),
            child_sheet_uuid: Some("child".to_string()),
            connection: Rc::new(RefCell::new(
                test_net_connection("/LIVE", "LIVE", "/LIVE", "").into(),
            )),
            driver_connection: Rc::new(RefCell::new(
                test_net_connection("/LIVE", "LIVE", "/LIVE", "").into(),
            )),
            driver: None,
            shown_text_local_name: "LIVE".to_string(),
        })));
    clone_reduced_connection_into_live_connection_owner(
        &mut graph.live_subgraphs[0]
            .borrow()
            .driver_connection
            .borrow_mut(),
        &test_net_connection("/LIVE", "LIVE", "/LIVE", ""),
    );

    let subgraph =
        test_projected_subgraph_for_sheet_pin(&graph, &sheet_path, [0.0, 0.0], Some("child"))
            .expect("live projected sheet-pin owner");

    assert_eq!(subgraph.name, "/LIVE");
    assert_eq!(subgraph.driver_connection.name, "/LIVE");
}

#[test]
fn sheet_same_name_lookup_prefers_live_subgraph_name_cache_over_stale_reduced_index() {
    let graph = vec![
        test_net_subgraph(
            1,
            test_net_connection("/OLD", "OLD", "/OLD", ""),
            Vec::new(),
            "/child",
        ),
        test_net_subgraph(
            2,
            test_net_connection("/STALE", "STALE", "/STALE", ""),
            Vec::new(),
            "/child",
        ),
    ];
    let mut graph = test_graph_with_live_subgraphs(graph);
    let sheet_path = crate::loader::LoadedSheetPath {
        instance_path: "/child".to_string(),
        schematic_path: std::path::PathBuf::from("child.kicad_sch"),
        symbol_path: String::new(),
        sheet_uuid: Some("child-sheet".to_string()),
        sheet_name: Some("Child".to_string()),
        page: Some("2".to_string()),
        sheet_number: 2,
        sheet_count: 2,
    };

    clone_reduced_connection_into_live_connection_owner(
        &mut graph.live_subgraphs[0]
            .borrow()
            .driver_connection
            .borrow_mut(),
        &test_net_connection("/LIVE", "LIVE", "/LIVE", "/child"),
    );
    graph.live_subgraphs[0].borrow_mut().chosen_driver = None;
    graph.subgraphs_by_sheet_and_name =
        BTreeMap::from([
            (
                "/child".to_string(),
                BTreeMap::from([
                    ("/LIVE".to_string(), vec![1]),
                ]),
            ),
        ]);

    let subgraph = test_find_projected_subgraph_by_name(&graph, "/LIVE", &sheet_path)
        .expect("live sheet-local name");

    assert_eq!(subgraph.subgraph_code, 1);
    assert_eq!(subgraph.sheet_instance_path, "/child");
    assert_eq!(subgraph.name, "/LIVE");
}

#[test]
fn hierarchy_name_helpers_read_live_hierarchy_owners() {
    let mut parent = test_net_subgraph(
        1,
        test_net_connection("/PARENT", "PARENT", "/PARENT", ""),
        Vec::new(),
        "",
    );
    parent.sheet_instance_path = "/parent".to_string();
    parent.hier_sheet_pins.push(ReducedHierSheetPinLink {
        schematic_path: std::path::PathBuf::from("parent.kicad_sch"),
        at: PointKey(10, 20),
        child_sheet_uuid: Some("child-sheet".to_string()),
        connection: test_net_connection("/STALE_PIN", "STALE_PIN", "/STALE_PIN", "/parent"),
    });

    let mut child = test_net_subgraph(
        2,
        test_net_connection("/CHILD", "CHILD", "/CHILD", ""),
        Vec::new(),
        "",
    );
    child.sheet_instance_path = "/parent/child".to_string();
    child.hier_ports.push(ReducedHierPortLink {
        schematic_path: std::path::PathBuf::from("child.kicad_sch"),
        at: PointKey(30, 40),
        connection: test_net_connection(
            "/STALE_PORT",
            "STALE_PORT",
            "/STALE_PORT",
            "/parent/child",
        ),
    });

    let graph = test_graph_with_live_subgraphs(vec![parent, child]);
    graph.live_subgraphs[0].borrow_mut().hier_sheet_pins[0]
        .borrow_mut()
        .shown_text_local_name = "LIVE_PIN".to_string();
    graph.live_subgraphs[1].borrow_mut().hier_ports[0]
        .borrow_mut()
        .shown_text_local_name = "LIVE_PORT".to_string();

    assert_eq!(
        crate::connectivity::reduced_project_sheet_pin_names(&graph, "/parent", Some("child-sheet")),
        BTreeSet::from(["LIVE_PIN".to_string()])
    );
    assert_eq!(
        crate::connectivity::reduced_project_hier_port_names_in_sheet(&graph, "/parent/child"),
        BTreeSet::from(["LIVE_PORT".to_string()])
    );
    assert_eq!(
        crate::connectivity::reduced_project_hier_port_entries_in_sheet(&graph, "/parent/child"),
        vec![(
            "LIVE_PORT".to_string(),
            std::path::PathBuf::from("child.kicad_sch"),
            PointKey(30, 40),
        )]
    );
}

#[test]
fn reduced_driver_name_candidate_ranks_connected_sheet_pins_individually() {
    let root_path = env::temp_dir().join(format!(
        "ki2_connectivity_sheet_pin_driver_candidates_{}.kicad_sch",
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("clock")
            .as_nanos()
    ));
    let child_path = env::temp_dir().join(format!(
        "ki2_connectivity_sheet_pin_driver_candidates_child_{}.kicad_sch",
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("clock")
            .as_nanos()
    ));

    fs::write(
        &root_path,
        format!(
            r#"(kicad_sch
  (version 20260306)
  (generator "ki2")
  (paper "A4")
  (wire (pts (xy 0 5) (xy 20 5)))
  (sheet (at 0 0) (size 20 10)
(uuid "73050000-0000-0000-0000-000000000501")
(property "Sheetname" "Child" (id 0) (at 0 0 0) (effects (font (size 1 1))))
(property "Sheetfile" "{}" (id 1) (at 0 0 0) (effects (font (size 1 1))))
(pin "Z" input (at 0 5 180) (uuid "73050000-0000-0000-0000-000000000502"))
(pin "A" input (at 20 5 0) (uuid "73050000-0000-0000-0000-000000000503"))))"#,
            child_path.display()
        ),
    )
    .expect("write root schematic");
    fs::write(
        &child_path,
        r#"(kicad_sch
  (version 20260306)
  (generator "ki2")
  (paper "A4"))"#,
    )
    .expect("write child schematic");

    let loaded = load_schematic_tree(&root_path).expect("load tree");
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
    let component = crate::connectivity::connection_component_at(schematic, [20.0, 5.0]).expect("component");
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

    assert_eq!(candidate.text, "A");
    assert_eq!(
        candidate.identity,
        Some(crate::connectivity::ReducedLocalDriverIdentity::SheetPin {
            at: crate::connectivity::point_key([20.0, 5.0]),
        })
    );

    let _ = fs::remove_file(&root_path);
    let _ = fs::remove_file(&child_path);
}

#[test]
fn collect_reduced_strong_drivers_prefers_output_sheet_pin_driver() {
    let root_path = env::temp_dir().join(format!(
        "ki2_connectivity_sheet_pin_strong_driver_rank_{}.kicad_sch",
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("clock")
            .as_nanos()
    ));
    let child_path = env::temp_dir().join(format!(
        "ki2_connectivity_sheet_pin_strong_driver_rank_child_{}.kicad_sch",
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("clock")
            .as_nanos()
    ));

    fs::write(
        &root_path,
        format!(
            r#"(kicad_sch
  (version 20260306)
  (generator "ki2")
  (paper "A4")
  (wire (pts (xy 0 5) (xy 20 5)))
  (sheet (at 0 0) (size 20 10)
(uuid "73050000-0000-0000-0000-000000000511")
(property "Sheetname" "Child" (id 0) (at 0 0 0) (effects (font (size 1 1))))
(property "Sheetfile" "{}" (id 1) (at 0 0 0) (effects (font (size 1 1))))
(pin "Z" output (at 0 5 180) (uuid "73050000-0000-0000-0000-000000000512"))
(pin "A" input (at 20 5 0) (uuid "73050000-0000-0000-0000-000000000513"))))"#,
            child_path.display()
        ),
    )
    .expect("write root schematic");
    fs::write(
        &child_path,
        r#"(kicad_sch
  (version 20260306)
  (generator "ki2")
  (paper "A4"))"#,
    )
    .expect("write child schematic");

    let loaded = load_schematic_tree(&root_path).expect("load tree");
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
    let component = crate::connectivity::connection_component_at(schematic, [20.0, 5.0]).expect("component");
    let drivers = crate::connectivity::collect_reduced_strong_drivers(
        schematic,
        &schematic.screen.bus_aliases,
        &sheet_path.schematic_path,
        &sheet_path.instance_path,
        Some(&sheet_path),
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
    assert_eq!(drivers[0].kind, ReducedProjectDriverKind::SheetPin);
    assert_eq!(drivers[0].connection.local_name, "Z");
    assert_eq!(
        drivers[0].identity,
        Some(crate::connectivity::ReducedProjectDriverIdentity::SheetPin {
            schematic_path: sheet_path.schematic_path.clone(),
            at: crate::connectivity::point_key([0.0, 5.0]),
            child_sheet_uuid: Some("73050000-0000-0000-0000-000000000511".to_string()),
            sheet_pin_rank: crate::connectivity::reduced_sheet_pin_driver_rank(SheetPinShape::Output),
        })
    );

    let _ = fs::remove_file(&root_path);
    let _ = fs::remove_file(&child_path);
}

#[test]
fn collect_reduced_strong_drivers_prefers_local_power_over_hierarchical_label() {
    let path = env::temp_dir().join(format!(
        "ki2_connectivity_local_power_vs_hier_label_{}.kicad_sch",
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
))
  (symbol
(lib_id "power:REF_LOCAL")
(uuid "73050000-0000-0000-0000-000000000901")
(at 0 0 0)
(unit 1)
(property "Reference" "#PWR01" (at 0 0 0)
  (effects (font (size 1 1)))
)
(property "Value" "REF_LOCAL" (at 0 0 0)
  (effects (font (size 1 1)))
))
  (hierarchical_label "REF_NODE" (shape input) (at 0 0 0) (effects (font (size 1 1))))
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
        crate::connectivity::reduced_local_power_pin_driver_priority()
    );
    assert_eq!(drivers[0].connection.local_name, "REF_LOCAL");
    assert_eq!(drivers[1].kind, ReducedProjectDriverKind::Label);
    assert_eq!(
        drivers[1].priority,
        crate::connectivity::reduced_hierarchical_label_driver_priority()
    );
    assert_eq!(drivers[1].connection.local_name, "REF_NODE");

    let _ = fs::remove_file(&path);
}

#[test]
fn collect_connection_components_links_jumper_pin_groups() {
    let path = env::temp_dir().join(format!(
        "ki2_connectivity_jumper_pin_groups_{}.kicad_sch",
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
(symbol "Device:JumperGroup"
  (jumper_pin_groups ("1" "2"))
  (property "Reference" "JP" (id 0) (at 0 0 0) (effects (font (size 1 1))))
  (property "Value" "JumperGroup" (id 1) (at 0 0 0) (effects (font (size 1 1))))
  (symbol "JumperGroup_1_1"
    (pin passive line (at 0 0 180) (length 2.54)
      (name "A" (effects (font (size 1 1))))
      (number "1" (effects (font (size 1 1)))))
    (pin passive line (at 10 0 0) (length 2.54)
      (name "B" (effects (font (size 1 1))))
      (number "2" (effects (font (size 1 1))))))))
  (symbol
(lib_id "Device:JumperGroup")
(uuid "73050000-0000-0000-0000-000000000602")
(at 0 0 0)
(unit 1)
(property "Reference" "JP1" (at 0 0 0) (effects (font (size 1 1))))
(property "Value" "JumperGroup" (at 0 0 0) (effects (font (size 1 1)))))
  (wire (pts (xy 0 0) (xy -10 0)))
  (global_label "NET_A" (shape input) (at -10 0 0) (effects (font (size 1 1))))
  (wire (pts (xy 10 0) (xy 20 0)))
  (global_label "NET_B" (shape input) (at 20 0 0) (effects (font (size 1 1)))))"#,
    )
    .expect("write schematic");

    let schematic = crate::parser::parse_schematic_file(&path).expect("parse schematic");
    let components = crate::connectivity::collect_connection_components(&schematic);

    assert_eq!(components.len(), 1);
    assert_eq!(
        components[0]
            .members
            .iter()
            .filter(|member| member.kind == crate::connectivity::ConnectionMemberKind::SymbolPin)
            .count(),
        2
    );
    assert!(
        components[0]
            .members
            .iter()
            .any(|member| member.kind == crate::connectivity::ConnectionMemberKind::Label
                && crate::loader::points_equal(member.at, [-10.0, 0.0]))
    );
    assert!(
        components[0]
            .members
            .iter()
            .any(|member| member.kind == crate::connectivity::ConnectionMemberKind::Label
                && crate::loader::points_equal(member.at, [20.0, 0.0]))
    );

    let _ = fs::remove_file(&path);
}

#[test]
fn reduced_bus_label_classification_requires_valid_kicad_bus_syntax() {
    for text in ["D[0..3]", "CTRL{D[0..3] CLK}"] {
        assert!(crate::connectivity::reduced_text_has_bus_syntax(text), "{text}");
    }

    for text in ["D[0..x]", "D[3]", "ordinary{note", "trailing]"] {
        assert!(!crate::connectivity::reduced_text_has_bus_syntax(text), "{text}");
    }
}

#[test]
fn plain_bus_alias_name_is_not_a_bus_label_syntax_match() {
    let path = env::temp_dir().join(format!(
        "ki2_plain_bus_alias_label_{}.kicad_sch",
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
  (uuid "73050000-0000-0000-0000-000000000250")
  (paper "A4")
  (bus_alias "DATA" (members D0 D1))
  (label "DATA" (at 0 0 0) (effects (font (size 1 1))))
  (label "D[0..1]" (at 10 0 0) (effects (font (size 1 1)))))"#,
    )
    .expect("write schematic");
    let schematic = parse_schematic_file(&path).expect("parse schematic");

    let label_bus_kinds = crate::connectivity::collect_connection_points(&schematic)
        .into_values()
        .flat_map(|point| point.members)
        .filter(|member| member.kind == crate::connectivity::ConnectionMemberKind::Label)
        .map(|member| (member.at, member.is_bus_label))
        .collect::<Vec<_>>();
    assert_eq!(
        label_bus_kinds,
        vec![([0.0, 0.0], false), ([10.0, 0.0], true)]
    );

    let _ = fs::remove_file(path);
}

#[test]
fn reduced_connection_components_keep_reversed_bus_entries_out_of_bus_component() {
    let path = env::temp_dir().join(format!(
        "ki2_connectivity_reversed_bus_entry_components_{}.kicad_sch",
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
  (wire (pts (xy -5 0) (xy 0 0)))
  (label "ADDR9" (at -5 0 0) (effects (font (size 1 1))))
  (bus (pts (xy 5 5) (xy 15 5)))
  (global_label "DATA[0..7]" (shape input) (at 15 5 0) (effects (font (size 1 1))))
  (bus_entry (at 0 0) (size 5 5)))"#,
    )
    .expect("write schematic");

    let schematic = crate::parser::parse_schematic_file(&path).expect("parse schematic");
    let (components, _) = crate::connectivity::collect_connection_components_with_options(&schematic, false, None, None, None);

    let wire_item_index = schematic
        .screen
        .items
        .iter()
        .position(|item| matches!(item, SchItem::Wire(_)))
        .expect("wire item");
    let bus_item_index = schematic
        .screen
        .items
        .iter()
        .position(|item| matches!(item, SchItem::Bus(_)))
        .expect("bus item");

    assert_eq!(components.len(), 2, "{components:#?}");
    assert!(components.iter().any(|component| {
        component.source_items.contains_key(&bus_item_index)
            && component
                .source_items
                .get(&bus_item_index)
                .is_some_and(|kinds| kinds.contains(&crate::connectivity::ConnectionMemberKind::Bus))
            && component.members.iter().any(|member| {
                member.kind == crate::connectivity::ConnectionMemberKind::Bus
                    && crate::loader::points_equal(member.at, [5.0, 5.0])
            })
            && component.members.iter().any(|member| {
                member.kind == crate::connectivity::ConnectionMemberKind::Label
                    && crate::loader::points_equal(member.at, [15.0, 5.0])
            })
    }));
    assert!(components.iter().any(|component| {
        component.source_items.contains_key(&wire_item_index)
            && component
                .source_items
                .get(&wire_item_index)
                .is_some_and(|kinds| kinds.contains(&crate::connectivity::ConnectionMemberKind::Wire))
            && component.members.iter().any(|member| {
                member.kind == crate::connectivity::ConnectionMemberKind::Wire
                    && crate::loader::points_equal(member.at, [0.0, 0.0])
            })
            && component.members.iter().any(|member| {
                member.kind == crate::connectivity::ConnectionMemberKind::Label
                    && crate::loader::points_equal(member.at, [-5.0, 0.0])
            })
    }));

    let _ = fs::remove_file(&path);
}

#[test]
fn reduced_project_subgraphs_track_bus_neighbor_links() {
    let path = env::temp_dir().join(format!(
        "ki2_connectivity_bus_neighbor_links_{}.kicad_sch",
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
  (uuid "73050000-0000-0000-0000-000000000701")
  (paper "A4")
  (wire (pts (xy 0 0) (xy 10 0)))
  (label "DATA[1..0]" (at 10 0 0) (effects (font (size 1 1))))
  (wire (pts (xy 0 20) (xy 10 20)))
  (label "DATA0" (at 10 20 0) (effects (font (size 1 1)))))"#,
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

    let bus =
        test_projected_subgraph_at(&graph, root_sheet, [10.0, 0.0]).expect("bus subgraph");
    let net =
        test_projected_subgraph_at(&graph, root_sheet, [10.0, 20.0]).expect("net subgraph");

    assert!(bus.bus_neighbor_links.iter().any(|link| {
        link.member.full_local_name == "/DATA0" && link.subgraph_index == net.subgraph_code - 1
    }));
    assert!(net.bus_parent_links.iter().any(|link| {
        link.member.full_local_name == "/DATA0" && link.subgraph_index == bus.subgraph_code - 1
    }));

    let _ = fs::remove_file(path);
}

#[test]
fn reduced_project_graph_assigns_bus_entry_connected_bus_owner_indexes() {
    let path = env::temp_dir().join(format!(
        "ki2_connectivity_bus_entry_owner_indexes_{}.kicad_sch",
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
  (uuid "73050000-0000-0000-0000-0000000007aa")
  (paper "A4")
  (wire (pts (xy -5 5) (xy 0 0)))
  (bus (pts (xy 0 0) (xy 10 0)))
  (bus_entry (at 0 0) (size -5 5))
  (label "ADDR9" (at -5 5 0) (effects (font (size 1 1))))
  (global_label "DATA[0..7]" (shape input) (at 10 0 0) (effects (font (size 1 1)))))"#,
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

    let entry =
        test_projected_subgraph_at(&graph, root_sheet, [-5.0, 5.0]).expect("entry subgraph");

    let bus_entry = entry
        .wire_items
        .iter()
        .find(|item| item.is_bus_entry)
        .expect("bus entry wire item");
    let connected_bus_index = bus_entry
        .connected_bus_subgraph_index
        .expect("connected bus owner index");
    let resolved_connected_bus_index =
        crate::connectivity::reduced_project_connected_bus_subgraph_index_for_wire_item(
            &graph, &entry, bus_entry,
        )
        .expect("connected bus subgraph");
    assert_eq!(resolved_connected_bus_index, connected_bus_index);
    assert!(
        crate::connectivity::reduced_project_wire_item_endpoint_has_connected_bus_owner(
            &graph,
            &entry,
            bus_entry,
            bus_entry.end,
        )
    );
    assert!(
        !crate::connectivity::reduced_project_wire_item_endpoint_has_connected_bus_owner(
            &graph,
            &entry,
            bus_entry,
            bus_entry.start,
        )
    );

    let _ = fs::remove_file(path);
}

#[test]
fn reduced_project_bus_links_use_secondary_driver_names() {
    let path = env::temp_dir().join(format!(
        "ki2_connectivity_bus_secondary_driver_links_{}.kicad_sch",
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
  (uuid "73050000-0000-0000-0000-000000000702")
  (paper "A4")
  (bus (pts (xy 0 0) (xy 10 0)))
  (global_label "{PWR}" (shape input) (at 10 0 0) (effects (font (size 1 1))))
  (wire (pts (xy 0 20) (xy 10 20)))
  (global_label "AAA" (shape input) (at 0 20 0) (effects (font (size 1 1))))
  (global_label "PWR" (shape input) (at 10 20 0) (effects (font (size 1 1)))))"#,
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

    let bus =
        test_projected_subgraph_at(&graph, root_sheet, [10.0, 0.0]).expect("bus subgraph");
    let net =
        test_projected_subgraph_at(&graph, root_sheet, [10.0, 20.0]).expect("net subgraph");

    assert_eq!(net.driver_connection.full_local_name, "AAA");
    assert!(bus.bus_neighbor_links.iter().any(|link| {
        link.member.local_name == "PWR"
            && link.member.full_local_name == "AAA"
            && link.subgraph_index == net.subgraph_code - 1
    }));
    assert!(net.bus_parent_links.iter().any(|link| {
        link.member.local_name == "PWR"
            && link.member.full_local_name == "AAA"
            && link.subgraph_index == bus.subgraph_code - 1
    }));

    let _ = fs::remove_file(path);
}

#[test]
fn reduced_project_bus_links_skip_base_pin_default_names_when_pin_is_not_a_driver() {
    let path = env::temp_dir().join(format!(
        "ki2_connectivity_bus_base_pin_driver_links_{}.kicad_sch",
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
  (bus (pts (xy 0 0) (xy 10 0)))
  (global_label "{Net-(U1-A)}" (shape input) (at 10 0 0) (effects (font (size 1 1))))
  (symbol
(lib_id "device:OnePin")
(uuid "73050000-0000-0000-0000-000000000708")
(at 0 20 0)
(unit 1)
(property "Reference" "U1" (at 0 20 0) (effects (font (size 1 1))))
(property "Value" "OnePin" (at 0 22 0) (effects (font (size 1 1)))))
  (wire (pts (xy 0 20) (xy 10 20)))
  (global_label "AAA" (shape input) (at 10 20 0) (effects (font (size 1 1)))))"#,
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

    let bus =
        test_projected_subgraph_at(&graph, root_sheet, [10.0, 0.0]).expect("bus subgraph");
    let net =
        test_projected_subgraph_at(&graph, root_sheet, [10.0, 20.0]).expect("net subgraph");

    assert_eq!(net.driver_connection.full_local_name, "AAA");
    assert!(
        net.base_pins
            .iter()
            .any(|base_pin| base_pin.driver_connection.name == "Net-(U1-A)")
    );
    assert!(!bus.bus_neighbor_links.iter().any(|link| {
        link.member.local_name == "Net-(U1-A)" && link.subgraph_index == net.subgraph_code - 1
    }));
    assert!(!net.bus_parent_links.iter().any(|link| {
        link.member.local_name == "Net-(U1-A)" && link.subgraph_index == bus.subgraph_code - 1
    }));

    let _ = fs::remove_file(path);
}

#[test]
fn reduced_project_bus_links_skip_secondary_sheet_pin_names() {
    let root_path = env::temp_dir().join(format!(
        "ki2_connectivity_bus_secondary_sheet_pin_links_{}.kicad_sch",
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("clock")
            .as_nanos()
    ));
    let child_path = env::temp_dir().join(format!(
        "ki2_connectivity_bus_secondary_sheet_pin_links_child_{}.kicad_sch",
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("clock")
            .as_nanos()
    ));

    fs::write(
        &root_path,
        format!(
            r#"(kicad_sch
  (version 20260306)
  (generator "ki2")
  (uuid "73050000-0000-0000-0000-000000000703")
  (paper "A4")
  (bus (pts (xy 0 0) (xy 10 0)))
  (global_label "{{B}}" (shape input) (at 10 0 0) (effects (font (size 1 1))))
  (wire (pts (xy 0 20) (xy 20 20)))
  (sheet (at 0 15) (size 20 10)
(uuid "73050000-0000-0000-0000-000000000704")
(property "Sheetname" "Child" (id 0) (at 0 15 0) (effects (font (size 1 1))))
(property "Sheetfile" "{}" (id 1) (at 0 17 0) (effects (font (size 1 1))))
(pin "A" input (at 0 20 180) (uuid "73050000-0000-0000-0000-000000000705"))
(pin "B" input (at 20 20 0) (uuid "73050000-0000-0000-0000-000000000706"))))"#,
            child_path.display()
        ),
    )
    .expect("write root schematic");
    fs::write(
        &child_path,
        r#"(kicad_sch
  (version 20260306)
  (generator "ki2")
  (paper "A4"))"#,
    )
    .expect("write child schematic");

    let loaded = load_schematic_tree(&root_path).expect("load tree");
    let project = SchematicProject::from_load_result(loaded);
    let root_sheet = project
        .sheet_paths
        .iter()
        .find(|sheet_path| sheet_path.instance_path.is_empty())
        .expect("root sheet path");
    let graph = project.reduced_project_net_graph(false);

    let bus =
        test_projected_subgraph_at(&graph, root_sheet, [10.0, 0.0]).expect("bus subgraph");
    let net = test_projected_subgraph_at(&graph, root_sheet, [20.0, 20.0])
        .expect("sheet-pin net subgraph");

    assert_eq!(net.driver_connection.local_name, "A");
    assert!(!bus.bus_neighbor_links.iter().any(|link| {
        link.member.local_name == "B" && link.subgraph_index == net.subgraph_code - 1
    }));

    let _ = fs::remove_file(root_path);
    let _ = fs::remove_file(child_path);
}

#[test]
fn reduced_project_bus_links_skip_candidate_bus_driver_connections() {
    let path = env::temp_dir().join(format!(
        "ki2_connectivity_bus_candidate_bus_driver_links_{}.kicad_sch",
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
  (uuid "73050000-0000-0000-0000-000000000707")
  (paper "A4")
  (bus (pts (xy 0 0) (xy 10 0)))
  (label "DATA[0..0]" (at 10 0 0) (effects (font (size 1 1))))
  (bus (pts (xy 0 20) (xy 10 20)))
  (global_label "{DATA0}" (shape input) (at 0 20 0) (effects (font (size 1 1))))
  (label "DATA0" (at 10 20 0) (effects (font (size 1 1)))))"#,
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

    let bus =
        test_projected_subgraph_at(&graph, root_sheet, [10.0, 0.0]).expect("bus subgraph");
    let candidate_bus = test_projected_subgraph_at(&graph, root_sheet, [10.0, 20.0])
        .expect("candidate bus subgraph");

    assert_eq!(
        candidate_bus.driver_connection.connection_type,
        ReducedProjectConnectionType::BusGroup
    );
    assert!(!bus.bus_neighbor_links.iter().any(|link| {
        link.member.local_name == "DATA0"
            && link.subgraph_index == candidate_bus.subgraph_code - 1
    }));

    let _ = fs::remove_file(path);
}

#[test]
fn reduced_live_bus_link_refresh_matches_vector_members_by_index() {
    let mut parent = ReducedProjectSubgraphEntry {
        subgraph_code: 1,
        code: 1,
        name: "BUS".to_string(),
        resolved_connection: ReducedProjectConnection {
            net_code: 0,
            connection_type: ReducedProjectConnectionType::Bus,
            name: "BUS".to_string(),
            local_name: "BUS".to_string(),
            full_local_name: "/BUS".to_string(),
            sheet_instance_path: String::new(),
            members: vec![
                ReducedBusMember {
                    net_code: 0,
                    name: "RENAMED0".to_string(),
                    local_name: "RENAMED0".to_string(),
                    full_local_name: "/RENAMED0".to_string(),
                    vector_index: Some(0),
                    kind: ReducedBusMemberKind::Net,
                    members: Vec::new(),
                },
                ReducedBusMember {
                    net_code: 0,
                    name: "RENAMED1".to_string(),
                    local_name: "RENAMED1".to_string(),
                    full_local_name: "/RENAMED1".to_string(),
                    vector_index: Some(1),
                    kind: ReducedBusMemberKind::Net,
                    members: Vec::new(),
                },
            ],
        },
        driver_connection: ReducedProjectConnection {
            net_code: 0,
            connection_type: ReducedProjectConnectionType::Bus,
            name: "BUS".to_string(),
            local_name: "BUS".to_string(),
            full_local_name: "/BUS".to_string(),
            sheet_instance_path: String::new(),
            members: vec![
                ReducedBusMember {
                    net_code: 0,
                    name: "RENAMED0".to_string(),
                    local_name: "RENAMED0".to_string(),
                    full_local_name: "/RENAMED0".to_string(),
                    vector_index: Some(0),
                    kind: ReducedBusMemberKind::Net,
                    members: Vec::new(),
                },
                ReducedBusMember {
                    net_code: 0,
                    name: "RENAMED1".to_string(),
                    local_name: "RENAMED1".to_string(),
                    full_local_name: "/RENAMED1".to_string(),
                    vector_index: Some(1),
                    kind: ReducedBusMemberKind::Net,
                    members: Vec::new(),
                },
            ],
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
        bus_neighbor_links: vec![ReducedProjectBusNeighborLink {
            member: ReducedBusMember {
                net_code: 0,
                name: "OLD1".to_string(),
                local_name: "OLD1".to_string(),
                full_local_name: "/OLD1".to_string(),
                vector_index: Some(1),
                kind: ReducedBusMemberKind::Net,
                members: Vec::new(),
            },
            subgraph_index: 1,
        }],
        bus_parent_links: Vec::new(),
        bus_parent_indexes: vec![1],
        hier_parent_index: None,
        hier_child_indexes: Vec::new(),
    };
    let child = ReducedProjectSubgraphEntry {
        subgraph_code: 2,
        code: 2,
        name: "/OLD1".to_string(),
        resolved_connection: ReducedProjectConnection {
            net_code: 0,
            connection_type: ReducedProjectConnectionType::Net,
            name: "/OLD1".to_string(),
            local_name: "OLD1".to_string(),
            full_local_name: "/OLD1".to_string(),
            sheet_instance_path: String::new(),
            members: Vec::new(),
        },
        driver_connection: ReducedProjectConnection {
            net_code: 0,
            connection_type: ReducedProjectConnectionType::Net,
            name: "/OLD1".to_string(),
            local_name: "OLD1".to_string(),
            full_local_name: "/OLD1".to_string(),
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
        bus_parent_links: vec![ReducedProjectBusNeighborLink {
            member: ReducedBusMember {
                net_code: 0,
                name: "OLD1".to_string(),
                local_name: "OLD1".to_string(),
                full_local_name: "/OLD1".to_string(),
                vector_index: Some(1),
                kind: ReducedBusMemberKind::Net,
                members: Vec::new(),
            },
            subgraph_index: 0,
        }],
        bus_parent_indexes: vec![0],
        hier_parent_index: None,
        hier_child_indexes: Vec::new(),
    };

    let mut graph = vec![parent.clone(), child];
    let live_subgraphs = build_live_reduced_subgraph_handles(&graph);
    let component = live_subgraphs.iter().cloned().collect::<Vec<_>>();
    LiveReducedSubgraph::refresh_bus_link_members(&live_subgraphs, &component);
    apply_live_reduced_driver_connections_from_handles(&mut graph, &live_subgraphs);
    parent = graph.remove(0);

    assert_eq!(parent.bus_neighbor_links[0].member.name, "RENAMED1");
    assert_eq!(parent.bus_neighbor_links[0].member.vector_index, Some(1));
}

#[test]
fn reduced_live_bus_fixpoint_replays_renamed_member_to_second_neighbor() {
    let mut graph = vec![
        ReducedProjectSubgraphEntry {
            subgraph_code: 1,
            code: 1,
            name: "/BUS".to_string(),
            resolved_connection: ReducedProjectConnection {
                net_code: 0,
                connection_type: ReducedProjectConnectionType::Bus,
                name: "/BUS".to_string(),
                local_name: "BUS".to_string(),
                full_local_name: "/BUS".to_string(),
                sheet_instance_path: String::new(),
                members: vec![ReducedBusMember {
                    net_code: 0,
                    name: "OLD1".to_string(),
                    local_name: "OLD1".to_string(),
                    full_local_name: "/OLD1".to_string(),
                    vector_index: None,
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
                    name: "OLD1".to_string(),
                    local_name: "OLD1".to_string(),
                    full_local_name: "/OLD1".to_string(),
                    vector_index: None,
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
            label_links: Vec::new(),
            no_connect_points: Vec::new(),
            hier_sheet_pins: Vec::new(),
            hier_ports: Vec::new(),
            bus_members: Vec::new(),
            bus_items: Vec::new(),
            wire_items: Vec::new(),
            bus_neighbor_links: vec![
                ReducedProjectBusNeighborLink {
                    member: ReducedBusMember {
                        net_code: 0,
                        name: "OLD1".to_string(),
                        local_name: "OLD1".to_string(),
                        full_local_name: "/OLD1".to_string(),
                        vector_index: None,
                        kind: ReducedBusMemberKind::Net,
                        members: Vec::new(),
                    },
                    subgraph_index: 1,
                },
                ReducedProjectBusNeighborLink {
                    member: ReducedBusMember {
                        net_code: 0,
                        name: "OLD1".to_string(),
                        local_name: "OLD1".to_string(),
                        full_local_name: "/OLD1".to_string(),
                        vector_index: None,
                        kind: ReducedBusMemberKind::Net,
                        members: Vec::new(),
                    },
                    subgraph_index: 2,
                },
            ],
            bus_parent_links: Vec::new(),
            bus_parent_indexes: Vec::new(),
            hier_parent_index: None,
            hier_child_indexes: Vec::new(),
        },
        ReducedProjectSubgraphEntry {
            subgraph_code: 2,
            code: 2,
            name: "/PWR".to_string(),
            resolved_connection: ReducedProjectConnection {
                net_code: 0,
                connection_type: ReducedProjectConnectionType::Net,
                name: "/PWR".to_string(),
                local_name: "PWR".to_string(),
                full_local_name: "/PWR".to_string(),
                sheet_instance_path: String::new(),
                members: Vec::new(),
            },
            driver_connection: ReducedProjectConnection {
                net_code: 0,
                connection_type: ReducedProjectConnectionType::Net,
                name: "/PWR".to_string(),
                local_name: "PWR".to_string(),
                full_local_name: "/PWR".to_string(),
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
                    name: "/PWR".to_string(),
                    local_name: "PWR".to_string(),
                    full_local_name: "/PWR".to_string(),
                    sheet_instance_path: String::new(),
                    members: Vec::new(),
                },
                identity: None,
            }],
            class: String::new(),
            netclasses: Default::default(),
            source_items: BTreeMap::new(),
            has_no_connect: false,
            sheet_instance_path: String::new(),
            anchor: PointKey(1, 1),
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
            bus_parent_links: vec![ReducedProjectBusNeighborLink {
                member: ReducedBusMember {
                    net_code: 0,
                    name: "OLD1".to_string(),
                    local_name: "OLD1".to_string(),
                    full_local_name: "/OLD1".to_string(),
                    vector_index: None,
                    kind: ReducedBusMemberKind::Net,
                    members: Vec::new(),
                },
                subgraph_index: 0,
            }],
            bus_parent_indexes: vec![0],
            hier_parent_index: None,
            hier_child_indexes: Vec::new(),
        },
        ReducedProjectSubgraphEntry {
            subgraph_code: 3,
            code: 3,
            name: "/OLD1".to_string(),
            resolved_connection: ReducedProjectConnection {
                net_code: 0,
                connection_type: ReducedProjectConnectionType::Net,
                name: "/OLD1".to_string(),
                local_name: "OLD1".to_string(),
                full_local_name: "/OLD1".to_string(),
                sheet_instance_path: String::new(),
                members: Vec::new(),
            },
            driver_connection: ReducedProjectConnection {
                net_code: 0,
                connection_type: ReducedProjectConnectionType::Net,
                name: "/OLD1".to_string(),
                local_name: "OLD1".to_string(),
                full_local_name: "/OLD1".to_string(),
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
            anchor: PointKey(2, 2),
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
            bus_parent_links: vec![ReducedProjectBusNeighborLink {
                member: ReducedBusMember {
                    net_code: 0,
                    name: "OLD1".to_string(),
                    local_name: "OLD1".to_string(),
                    full_local_name: "/OLD1".to_string(),
                    vector_index: None,
                    kind: ReducedBusMemberKind::Net,
                    members: Vec::new(),
                },
                subgraph_index: 0,
            }],
            bus_parent_indexes: vec![0],
            hier_parent_index: None,
            hier_child_indexes: Vec::new(),
        },
    ];

    refresh_reduced_live_graph_propagation(&mut graph);

    assert_eq!(
        graph[0].resolved_connection.members[0].full_local_name,
        "/PWR"
    );
    assert_eq!(graph[2].resolved_connection.full_local_name, "/PWR");
}

#[test]
fn recache_live_reduced_subgraph_name_keeps_prefix_aliases_stale() {
    let live_subgraphs = vec![LiveReducedSubgraph {
        source_index: 0,
        code: 0,
        class: String::new(),
        driver_connection: Rc::new(RefCell::new(
            ReducedProjectConnection {
                net_code: 0,
                connection_type: ReducedProjectConnectionType::Net,
                name: "/A[0]".to_string(),
                local_name: "A0".to_string(),
                full_local_name: "/A[0]".to_string(),
                sheet_instance_path: String::new(),
                members: Vec::new(),
            }
            .into(),
        )),
        drivers: Vec::new(),
        chosen_driver: None,
        sheet_instance_path: String::new(),
        has_no_connect: false,
        points: Vec::new(),
        source_items: BTreeMap::new(),
        unowned_export_nodes: Vec::new(),
        bus_neighbor_links: Vec::new(),
        bus_parent_links: Vec::new(),
        bus_parent_indexes: Vec::new(),
        bus_parent_handles: Vec::new(),
        base_pins: Vec::new(),
        hier_parent_index: None,
        hier_child_indexes: Vec::new(),
        hier_parent_handle: None,
        hier_child_handles: Vec::new(),
        label_links: Vec::new(),
        no_connect_points: Vec::new(),
        hier_sheet_pins: Vec::new(),
        hier_ports: Vec::new(),
        bus_items: Vec::new(),
        wire_items: Vec::new(),
        dirty: true,
    }];

    let handles = live_subgraphs
        .into_iter()
        .map(|subgraph| Rc::new(RefCell::new(subgraph)))
        .collect::<Vec<_>>();
    let (mut by_name, mut by_sheet_and_name) =
        build_live_reduced_name_caches_from_handles(&handles);

    {
        let subgraph = handles[0].borrow();
        let mut connection = subgraph.driver_connection.borrow_mut();
        connection.name = "/B[0]".to_string();
        connection.local_name = "B0".to_string();
        connection.full_local_name = "/B[0]".to_string();
    }

    recache_live_reduced_subgraph_name_from_handles(
        &handles,
        &mut by_name,
        &mut by_sheet_and_name,
        0,
        "/A[0]",
    );

    assert_eq!(by_name.get("/A[0]"), Some(&Vec::new()));
    assert_eq!(by_name.get("/A[]"), Some(&vec![0]));
    assert_eq!(by_name.get("/B[0]"), Some(&vec![0]));
    assert!(!by_name.contains_key("/B[]"));
}

#[test]
fn recache_live_reduced_subgraph_name_handle_cache_keeps_prefix_aliases_stale() {
    let live_subgraph = Rc::new(RefCell::new(LiveReducedSubgraph {
        source_index: 0,
        code: 0,
        class: String::new(),
        driver_connection: Rc::new(RefCell::new(
            ReducedProjectConnection {
                net_code: 0,
                connection_type: ReducedProjectConnectionType::Net,
                name: "/A[0]".to_string(),
                local_name: "A0".to_string(),
                full_local_name: "/A[0]".to_string(),
                sheet_instance_path: String::new(),
                members: Vec::new(),
            }
            .into(),
        )),
        drivers: Vec::new(),
        chosen_driver: None,
        sheet_instance_path: String::new(),
        has_no_connect: false,
        points: Vec::new(),
        source_items: BTreeMap::new(),
        unowned_export_nodes: Vec::new(),
        bus_neighbor_links: Vec::new(),
        bus_parent_links: Vec::new(),
        bus_parent_indexes: Vec::new(),
        bus_parent_handles: Vec::new(),
        base_pins: Vec::new(),
        hier_parent_index: None,
        hier_child_indexes: Vec::new(),
        hier_parent_handle: None,
        hier_child_handles: Vec::new(),
        label_links: Vec::new(),
        no_connect_points: Vec::new(),
        hier_sheet_pins: Vec::new(),
        hier_ports: Vec::new(),
        bus_items: Vec::new(),
        wire_items: Vec::new(),
        dirty: true,
    }));
    let handles = vec![live_subgraph.clone()];
    let (mut by_name, mut by_sheet_and_name) =
        crate::connectivity::build_live_reduced_name_handle_caches_from_handles(&handles);

    {
        let subgraph = live_subgraph.borrow();
        let mut connection = subgraph.driver_connection.borrow_mut();
        connection.name = "/B[0]".to_string();
        connection.local_name = "B0".to_string();
        connection.full_local_name = "/B[0]".to_string();
    }

    recache_live_reduced_subgraph_name_handle_cache_from_handles(
        &mut by_name,
        &mut by_sheet_and_name,
        &live_subgraph,
        "/A[0]",
    );

    assert!(
        by_name
            .get("/A[]")
            .into_iter()
            .flatten()
            .any(|handle| Rc::ptr_eq(handle, &live_subgraph))
    );
    assert!(
        by_name
            .get("/B[0]")
            .into_iter()
            .flatten()
            .any(|handle| Rc::ptr_eq(handle, &live_subgraph))
    );
    assert!(!by_name.contains_key("/B[]"));
}

#[test]
fn live_item_subgraph_lookup_keeps_reused_screen_occurrences_distinct() {
    let mut first = test_net_subgraph(
        1,
        test_net_connection("/N", "N", "/N", "/root/first"),
        Vec::new(),
        "/root/first",
    );
    first
        .source_items
        .insert(7, BTreeSet::from([crate::connectivity::ConnectionMemberKind::Wire]));
    let mut second = test_net_subgraph(
        2,
        test_net_connection("/N", "N", "/N", "/root/second"),
        Vec::new(),
        "/root/second",
    );
    second
        .source_items
        .insert(7, BTreeSet::from([crate::connectivity::ConnectionMemberKind::Wire]));
    let handles = build_live_reduced_subgraph_handles(&[first, second]);

    assert_eq!(
        crate::connectivity::live_reduced_project_subgraph_index_for_item(&handles, "/root/first", 7),
        Some(0)
    );
    assert_eq!(
        crate::connectivity::live_reduced_project_subgraph_index_for_item(&handles, "/root/second", 7),
        Some(1)
    );
    assert_eq!(
        crate::connectivity::live_reduced_project_subgraph_index_for_item(&handles, "/root/other", 7),
        None
    );
}

#[test]
fn build_live_reduced_subgraph_handles_attach_sheet_pin_driver_owners() {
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
            kind: ReducedProjectDriverKind::SheetPin,
            priority: 1,
            connection: ReducedProjectConnection {
                net_code: 0,
                connection_type: ReducedProjectConnectionType::Net,
                name: "/SIG".to_string(),
                local_name: "SIG".to_string(),
                full_local_name: "/SIG".to_string(),
                sheet_instance_path: String::new(),
                members: Vec::new(),
            },
            identity: Some(crate::connectivity::ReducedProjectDriverIdentity::SheetPin {
                schematic_path: std::path::PathBuf::from("root.kicad_sch"),
                at: PointKey(10, 20),
                child_sheet_uuid: Some("child".to_string()),
                sheet_pin_rank: crate::connectivity::reduced_sheet_pin_driver_rank(SheetPinShape::Output),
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
        base_pins: Vec::new(),
        label_links: Vec::new(),
        no_connect_points: Vec::new(),
        hier_sheet_pins: vec![ReducedHierSheetPinLink {
            schematic_path: std::path::PathBuf::from("root.kicad_sch"),
            at: PointKey(10, 20),
            child_sheet_uuid: Some("child".to_string()),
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
        crate::connectivity::LiveProjectStrongDriverOwner::SheetPin { owner, .. } => {
            let owner = owner.upgrade().expect("sheet pin owner");
            assert!(Rc::ptr_eq(&owner, &subgraph.hier_sheet_pins[0]));
            let owner_ref = owner.borrow();
            let driver_connection = owner_ref.driver_connection.clone();
            let item_connection = owner_ref.connection.clone();
            drop(owner_ref);
            assert!(!Rc::ptr_eq(&driver_connection, &item_connection));
            let driver = owner
                .borrow()
                .driver
                .clone()
                .expect("sheet pin driver owner");
            assert!(Rc::ptr_eq(
                &driver.borrow().connection_handle(),
                &driver_connection
            ));
            assert!(!matches!(
                *driver.borrow(),
                crate::connectivity::LiveProjectStrongDriverOwner::Floating { .. }
            ));
            let driver = driver.borrow().snapshot();
            assert_eq!(driver.connection.local_name, "SIG");
            assert_eq!(driver.connection.name, "/SIG");
            assert_eq!(driver.priority, 1);
            assert!(matches!(
                driver.identity,
                Some(crate::connectivity::ReducedProjectDriverIdentity::SheetPin {
                    schematic_path,
                    at: PointKey(10, 20),
                    child_sheet_uuid,
                    sheet_pin_rank,
                }) if schematic_path == std::path::PathBuf::from("root.kicad_sch")
                    && child_sheet_uuid.as_deref() == Some("child")
                    && sheet_pin_rank
                        == crate::connectivity::reduced_sheet_pin_driver_rank(SheetPinShape::Output)
            ));
        }
        _ => panic!("expected sheet pin strong-driver owner"),
    }
}

#[test]
fn build_live_reduced_subgraph_handles_match_sheet_pin_driver_by_child_sheet_uuid() {
    let reduced = vec![ReducedProjectSubgraphEntry {
        subgraph_code: 1,
        code: 1,
        name: "/SIG_A".to_string(),
        resolved_connection: ReducedProjectConnection {
            net_code: 1,
            connection_type: ReducedProjectConnectionType::Net,
            name: "/SIG_A".to_string(),
            local_name: "SIG_A".to_string(),
            full_local_name: "/SIG_A".to_string(),
            sheet_instance_path: String::new(),
            members: Vec::new(),
        },
        driver_connection: ReducedProjectConnection {
            net_code: 1,
            connection_type: ReducedProjectConnectionType::Net,
            name: "/SIG_A".to_string(),
            local_name: "SIG_A".to_string(),
            full_local_name: "/SIG_A".to_string(),
            sheet_instance_path: String::new(),
            members: Vec::new(),
        },
        chosen_driver_index: None,
        drivers: vec![ReducedProjectStrongDriver {
            kind: ReducedProjectDriverKind::SheetPin,
            priority: 1,
            connection: ReducedProjectConnection {
                net_code: 0,
                connection_type: ReducedProjectConnectionType::Net,
                name: "/SIG_A".to_string(),
                local_name: "SIG_A".to_string(),
                full_local_name: "/SIG_A".to_string(),
                sheet_instance_path: String::new(),
                members: Vec::new(),
            },
            identity: Some(crate::connectivity::ReducedProjectDriverIdentity::SheetPin {
                schematic_path: std::path::PathBuf::from("root.kicad_sch"),
                at: PointKey(10, 20),
                child_sheet_uuid: Some("sheet-a".to_string()),
                sheet_pin_rank: 0,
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
        base_pins: Vec::new(),
        label_links: Vec::new(),
        no_connect_points: Vec::new(),
        hier_sheet_pins: vec![
            ReducedHierSheetPinLink {
                schematic_path: std::path::PathBuf::from("root.kicad_sch"),
                at: PointKey(10, 20),
                child_sheet_uuid: Some("sheet-b".to_string()),
                connection: ReducedProjectConnection {
                    net_code: 2,
                    connection_type: ReducedProjectConnectionType::Net,
                    name: "/SIG_B".to_string(),
                    local_name: "SIG_B".to_string(),
                    full_local_name: "/SIG_B".to_string(),
                    sheet_instance_path: String::new(),
                    members: Vec::new(),
                },
            },
            ReducedHierSheetPinLink {
                schematic_path: std::path::PathBuf::from("root.kicad_sch"),
                at: PointKey(10, 20),
                child_sheet_uuid: Some("sheet-a".to_string()),
                connection: ReducedProjectConnection {
                    net_code: 1,
                    connection_type: ReducedProjectConnectionType::Net,
                    name: "/SIG_A".to_string(),
                    local_name: "SIG_A".to_string(),
                    full_local_name: "/SIG_A".to_string(),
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
    let subgraph = handles[0].borrow();

    let owner = match &*subgraph.drivers[0].borrow() {
        crate::connectivity::LiveProjectStrongDriverOwner::SheetPin { owner, .. } => {
            owner.upgrade().expect("sheet pin owner")
        }
        _ => panic!("expected sheet pin strong-driver owner"),
    };

    assert!(Rc::ptr_eq(&owner, &subgraph.hier_sheet_pins[1]));
    assert!(!Rc::ptr_eq(&owner, &subgraph.hier_sheet_pins[0]));
    assert_eq!(owner.borrow().child_sheet_uuid.as_deref(), Some("sheet-a"));
}

#[test]
fn build_live_reduced_subgraph_handles_match_symbol_pin_driver_by_sheet_instance_path() {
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
            sheet_instance_path: "/a".to_string(),
            members: Vec::new(),
        },
        driver_connection: ReducedProjectConnection {
            net_code: 1,
            connection_type: ReducedProjectConnectionType::Net,
            name: "PWR".to_string(),
            local_name: "PWR".to_string(),
            full_local_name: "PWR".to_string(),
            sheet_instance_path: "/a".to_string(),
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
                sheet_instance_path: "/a".to_string(),
                members: Vec::new(),
            },
            identity: Some(crate::connectivity::ReducedProjectDriverIdentity::SymbolPin {
                schematic_path: std::path::PathBuf::from("root.kicad_sch"),
                sheet_instance_path: "/a".to_string(),
                symbol_uuid: Some("sym".to_string()),
                at: PointKey(10, 20),
                pin_number: Some("1".to_string()),
            }),
        }],
        class: String::new(),
        netclasses: Default::default(),
        source_items: BTreeMap::new(),
        has_no_connect: false,
        sheet_instance_path: "/a".to_string(),
        anchor: PointKey(10, 20),
        points: Vec::new(),
        nodes: Vec::new(),
        base_pins: vec![
            crate::connectivity::ReducedProjectBasePin {
                schematic_path: std::path::PathBuf::from("root.kicad_sch"),
                key: crate::connectivity::ReducedNetBasePinKey {
                    sheet_instance_path: "/b".to_string(),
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
                    name: "OTHER".to_string(),
                    local_name: "OTHER".to_string(),
                    full_local_name: "OTHER".to_string(),
                    sheet_instance_path: "/b".to_string(),
                    members: Vec::new(),
                },
                driver_connection: ReducedProjectConnection {
                    net_code: 0,
                    connection_type: ReducedProjectConnectionType::Net,
                    name: "OTHER".to_string(),
                    local_name: "OTHER".to_string(),
                    full_local_name: "OTHER".to_string(),
                    sheet_instance_path: "/b".to_string(),
                    members: Vec::new(),
                },
                preserve_local_name_on_refresh: true,
            },
            crate::connectivity::ReducedProjectBasePin {
                schematic_path: std::path::PathBuf::from("root.kicad_sch"),
                key: crate::connectivity::ReducedNetBasePinKey {
                    sheet_instance_path: "/a".to_string(),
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
                    sheet_instance_path: "/a".to_string(),
                    members: Vec::new(),
                },
                driver_connection: ReducedProjectConnection {
                    net_code: 0,
                    connection_type: ReducedProjectConnectionType::Net,
                    name: "PWR".to_string(),
                    local_name: "PWR".to_string(),
                    full_local_name: "PWR".to_string(),
                    sheet_instance_path: "/a".to_string(),
                    members: Vec::new(),
                },
                preserve_local_name_on_refresh: true,
            },
        ],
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

    let owner = match &*subgraph.drivers[0].borrow() {
        crate::connectivity::LiveProjectStrongDriverOwner::SymbolPin { owner, .. } => {
            owner.upgrade().expect("symbol pin owner")
        }
        _ => panic!("expected symbol pin strong-driver owner"),
    };

    assert!(Rc::ptr_eq(&owner, &subgraph.base_pins[1]));
    assert!(!Rc::ptr_eq(&owner, &subgraph.base_pins[0]));
    assert_eq!(owner.borrow().pin.key.sheet_instance_path, "/a");
}

#[test]
fn build_live_reduced_subgraph_handles_attach_bus_link_handles() {
    let reduced = vec![
        ReducedProjectSubgraphEntry {
            subgraph_code: 1,
            code: 1,
            name: "/BUS".to_string(),
            resolved_connection: ReducedProjectConnection {
                net_code: 0,
                connection_type: ReducedProjectConnectionType::Bus,
                name: "/BUS".to_string(),
                local_name: "BUS".to_string(),
                full_local_name: "/BUS".to_string(),
                sheet_instance_path: String::new(),
                members: vec![ReducedBusMember {
                    net_code: 0,
                    name: "SIG0".to_string(),
                    local_name: "SIG0".to_string(),
                    full_local_name: "/SIG0".to_string(),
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
                    name: "SIG0".to_string(),
                    local_name: "SIG0".to_string(),
                    full_local_name: "/SIG0".to_string(),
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
            base_pins: Vec::new(),
            label_links: Vec::new(),
            no_connect_points: Vec::new(),
            hier_sheet_pins: Vec::new(),
            hier_ports: Vec::new(),
            bus_members: Vec::new(),
            bus_items: vec![ReducedSubgraphWireItem {
                schematic_path: std::path::PathBuf::from("root.kicad_sch"),
                start: PointKey(0, 0),
                end: PointKey(10, 0),
                is_bus_entry: false,
                start_is_wire_side: false,
                connected_bus_subgraph_index: None,
            }],
            wire_items: Vec::new(),
            bus_neighbor_links: vec![ReducedProjectBusNeighborLink {
                member: ReducedBusMember {
                    net_code: 0,
                    name: "SIG0".to_string(),
                    local_name: "SIG0".to_string(),
                    full_local_name: "/SIG0".to_string(),
                    vector_index: Some(0),
                    kind: ReducedBusMemberKind::Net,
                    members: Vec::new(),
                },
                subgraph_index: 1,
            }],
            bus_parent_links: Vec::new(),
            bus_parent_indexes: Vec::new(),
            hier_parent_index: None,
            hier_child_indexes: Vec::new(),
        },
        ReducedProjectSubgraphEntry {
            subgraph_code: 2,
            code: 2,
            name: "/SIG0".to_string(),
            resolved_connection: ReducedProjectConnection {
                net_code: 0,
                connection_type: ReducedProjectConnectionType::Net,
                name: "/SIG0".to_string(),
                local_name: "SIG0".to_string(),
                full_local_name: "/SIG0".to_string(),
                sheet_instance_path: String::new(),
                members: Vec::new(),
            },
            driver_connection: ReducedProjectConnection {
                net_code: 0,
                connection_type: ReducedProjectConnectionType::Net,
                name: "/SIG0".to_string(),
                local_name: "SIG0".to_string(),
                full_local_name: "/SIG0".to_string(),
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
            anchor: PointKey(0, 10),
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
            bus_parent_links: vec![ReducedProjectBusNeighborLink {
                member: ReducedBusMember {
                    net_code: 0,
                    name: "SIG0".to_string(),
                    local_name: "SIG0".to_string(),
                    full_local_name: "/SIG0".to_string(),
                    vector_index: Some(0),
                    kind: ReducedBusMemberKind::Net,
                    members: Vec::new(),
                },
                subgraph_index: 0,
            }],
            bus_parent_indexes: vec![0],
            hier_parent_index: None,
            hier_child_indexes: Vec::new(),
        },
    ];

    let handles = build_live_reduced_subgraph_handles(&reduced);
    let bus = handles[0].borrow();
    let net = handles[1].borrow();

    let bus_neighbor = bus.bus_neighbor_links[0]
        .borrow()
        .subgraph_handle
        .upgrade()
        .expect("bus neighbor handle");
    let net_parent = net.bus_parent_links[0]
        .borrow()
        .subgraph_handle
        .upgrade()
        .expect("net parent handle");

    assert!(Rc::ptr_eq(&bus_neighbor, &handles[1]));
    assert!(Rc::ptr_eq(&net_parent, &handles[0]));
    assert_eq!(net.bus_parent_handles.len(), 1);
}

#[test]
fn collect_live_reduced_propagation_component_prefers_hierarchy_handles() {
    let reduced = vec![
        ReducedProjectSubgraphEntry {
            subgraph_code: 1,
            code: 1,
            name: "/TOP".to_string(),
            resolved_connection: ReducedProjectConnection {
                net_code: 0,
                connection_type: ReducedProjectConnectionType::Net,
                name: "/TOP".to_string(),
                local_name: "TOP".to_string(),
                full_local_name: "/TOP".to_string(),
                sheet_instance_path: String::new(),
                members: Vec::new(),
            },
            driver_connection: ReducedProjectConnection {
                net_code: 0,
                connection_type: ReducedProjectConnectionType::Net,
                name: "/CHILD".to_string(),
                local_name: "CHILD".to_string(),
                full_local_name: "/CHILD".to_string(),
                sheet_instance_path: "/child".to_string(),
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
            label_links: Vec::new(),
            no_connect_points: Vec::new(),
            hier_sheet_pins: vec![ReducedHierSheetPinLink {
                schematic_path: std::path::PathBuf::from("root.kicad_sch"),
                at: PointKey(1, 0),
                child_sheet_uuid: Some("child-sheet".to_string()),
                connection: ReducedProjectConnection {
                    net_code: 0,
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
                at: PointKey(0, 0),
                connection: ReducedProjectConnection {
                    net_code: 0,
                    connection_type: ReducedProjectConnectionType::Net,
                    name: "/TOP".to_string(),
                    local_name: "TOP".to_string(),
                    full_local_name: "/TOP".to_string(),
                    sheet_instance_path: String::new(),
                    members: Vec::new(),
                },
            }],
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
            resolved_connection: ReducedProjectConnection {
                net_code: 0,
                connection_type: ReducedProjectConnectionType::Net,
                name: "/CHILD".to_string(),
                local_name: "CHILD".to_string(),
                full_local_name: "/CHILD".to_string(),
                sheet_instance_path: "/child".to_string(),
                members: Vec::new(),
            },
            driver_connection: ReducedProjectConnection {
                net_code: 0,
                connection_type: ReducedProjectConnectionType::Net,
                name: "/CHILD".to_string(),
                local_name: "CHILD".to_string(),
                full_local_name: "/CHILD".to_string(),
                sheet_instance_path: "/child".to_string(),
                members: Vec::new(),
            },
            chosen_driver_index: None,
            drivers: vec![ReducedProjectStrongDriver {
                kind: ReducedProjectDriverKind::Label,
                priority: crate::connectivity::reduced_local_label_driver_priority(),
                connection: ReducedProjectConnection {
                    net_code: 0,
                    connection_type: ReducedProjectConnectionType::Net,
                    name: "/CHILD".to_string(),
                    local_name: "CHILD".to_string(),
                    full_local_name: "/CHILD".to_string(),
                    sheet_instance_path: "/child".to_string(),
                    members: Vec::new(),
                },
                identity: None,
            }],
            class: String::new(),
            netclasses: Default::default(),
            source_items: BTreeMap::new(),
            has_no_connect: false,
            sheet_instance_path: "/child".to_string(),
            anchor: PointKey(0, 0),
            points: Vec::new(),
            nodes: Vec::new(),
            label_links: Vec::new(),
            no_connect_points: Vec::new(),
            hier_sheet_pins: Vec::new(),
            hier_ports: vec![ReducedHierPortLink {
                schematic_path: std::path::PathBuf::from("root.kicad_sch"),
                at: PointKey(0, 0),
                connection: ReducedProjectConnection {
                    net_code: 0,
                    connection_type: ReducedProjectConnectionType::Net,
                    name: "/CHILD".to_string(),
                    local_name: "CHILD".to_string(),
                    full_local_name: "/CHILD".to_string(),
                    sheet_instance_path: "/child".to_string(),
                    members: Vec::new(),
                },
            }],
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

    {
        let mut parent = handles[0].borrow_mut();
        parent.hier_child_indexes.clear();
    }
    {
        let mut child = handles[1].borrow_mut();
        child.hier_parent_index = None;
    }

    let mut component =
        LiveReducedSubgraph::collect_propagation_component_handles(&handles[0], &handles, &crate::connectivity::LiveHierarchyParentMap::default())
            .into_iter()
            .map(|handle| handle.borrow().source_index)
            .collect::<Vec<_>>();
    component.sort_unstable();

    assert_eq!(component, vec![0, 1]);
    let child_parent = handles[1]
        .borrow()
        .hier_parent_handle
        .as_ref()
        .and_then(Weak::upgrade)
        .expect("live hierarchy parent handle");
    assert!(Rc::ptr_eq(&child_parent, &handles[0]));
}

#[test]
fn collect_live_reduced_propagation_component_excludes_bus_parent_handles() {
    let reduced = vec![
        ReducedProjectSubgraphEntry {
            subgraph_code: 1,
            code: 1,
            name: "/BUS".to_string(),
            resolved_connection: ReducedProjectConnection {
                net_code: 0,
                connection_type: ReducedProjectConnectionType::Bus,
                name: "/BUS".to_string(),
                local_name: "BUS".to_string(),
                full_local_name: "/BUS".to_string(),
                sheet_instance_path: String::new(),
                members: vec![ReducedBusMember {
                    net_code: 0,
                    name: "SIG0".to_string(),
                    local_name: "SIG0".to_string(),
                    full_local_name: "/SIG0".to_string(),
                    vector_index: Some(0),
                    kind: ReducedBusMemberKind::Net,
                    members: Vec::new(),
                }],
            },
            driver_connection: ReducedProjectConnection {
                net_code: 0,
                connection_type: ReducedProjectConnectionType::Net,
                name: "/SIG0".to_string(),
                local_name: "SIG0".to_string(),
                full_local_name: "/SIG0".to_string(),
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
            wire_items: Vec::new(),
            base_pins: Vec::new(),
        },
        ReducedProjectSubgraphEntry {
            subgraph_code: 2,
            code: 2,
            name: "/SIG0".to_string(),
            resolved_connection: ReducedProjectConnection {
                net_code: 0,
                connection_type: ReducedProjectConnectionType::Net,
                name: "/SIG0".to_string(),
                local_name: "SIG0".to_string(),
                full_local_name: "/SIG0".to_string(),
                sheet_instance_path: String::new(),
                members: Vec::new(),
            },
            driver_connection: ReducedProjectConnection {
                net_code: 0,
                connection_type: ReducedProjectConnectionType::Net,
                name: "/SIG0".to_string(),
                local_name: "SIG0".to_string(),
                full_local_name: "/SIG0".to_string(),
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
            anchor: PointKey(1, 1),
            points: Vec::new(),
            nodes: Vec::new(),
            label_links: Vec::new(),
            no_connect_points: Vec::new(),
            hier_sheet_pins: Vec::new(),
            hier_ports: Vec::new(),
            bus_members: Vec::new(),
            bus_neighbor_links: Vec::new(),
            bus_parent_links: Vec::new(),
            bus_parent_indexes: vec![0],
            hier_parent_index: None,
            hier_child_indexes: Vec::new(),
            bus_items: Vec::new(),
            wire_items: Vec::new(),
            base_pins: Vec::new(),
        },
    ];

    let handles = build_live_reduced_subgraph_handles(&reduced);
    let mut component =
        LiveReducedSubgraph::collect_propagation_component_handles(&handles[1], &handles, &crate::connectivity::LiveHierarchyParentMap::default())
            .into_iter()
            .map(|handle| handle.borrow().source_index)
            .collect::<Vec<_>>();
    component.sort_unstable();

    assert_eq!(component, vec![1]);
    let child_parent = handles[1]
        .borrow()
        .bus_parent_handles
        .first()
        .and_then(Weak::upgrade)
        .expect("live bus parent handle");
    assert!(Rc::ptr_eq(&child_parent, &handles[0]));
}

#[test]
fn live_bus_link_refresh_preserves_shared_link_handles() {
    let reduced = vec![
        ReducedProjectSubgraphEntry {
            subgraph_code: 1,
            code: 1,
            name: "/BUS".to_string(),
            resolved_connection: ReducedProjectConnection {
                net_code: 0,
                connection_type: ReducedProjectConnectionType::Bus,
                name: "/BUS".to_string(),
                local_name: "BUS".to_string(),
                full_local_name: "/BUS".to_string(),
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
                name: "/BUS".to_string(),
                local_name: "BUS".to_string(),
                full_local_name: "/BUS".to_string(),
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
            label_links: Vec::new(),
            no_connect_points: Vec::new(),
            hier_sheet_pins: Vec::new(),
            hier_ports: Vec::new(),
            bus_members: Vec::new(),
            bus_items: Vec::new(),
            wire_items: Vec::new(),
            bus_neighbor_links: vec![ReducedProjectBusNeighborLink {
                member: ReducedBusMember {
                    net_code: 0,
                    name: "OLD1".to_string(),
                    local_name: "OLD1".to_string(),
                    full_local_name: "/OLD1".to_string(),
                    vector_index: Some(1),
                    kind: ReducedBusMemberKind::Net,
                    members: Vec::new(),
                },
                subgraph_index: 1,
            }],
            bus_parent_links: Vec::new(),
            bus_parent_indexes: vec![1],
            hier_parent_index: None,
            hier_child_indexes: Vec::new(),
        },
        ReducedProjectSubgraphEntry {
            subgraph_code: 2,
            code: 2,
            name: "/OLD1".to_string(),
            resolved_connection: ReducedProjectConnection {
                net_code: 0,
                connection_type: ReducedProjectConnectionType::Net,
                name: "/OLD1".to_string(),
                local_name: "OLD1".to_string(),
                full_local_name: "/OLD1".to_string(),
                sheet_instance_path: String::new(),
                members: Vec::new(),
            },
            driver_connection: ReducedProjectConnection {
                net_code: 0,
                connection_type: ReducedProjectConnectionType::Net,
                name: "/OLD1".to_string(),
                local_name: "OLD1".to_string(),
                full_local_name: "/OLD1".to_string(),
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
            bus_parent_links: vec![ReducedProjectBusNeighborLink {
                member: ReducedBusMember {
                    net_code: 0,
                    name: "OLD1".to_string(),
                    local_name: "OLD1".to_string(),
                    full_local_name: "/OLD1".to_string(),
                    vector_index: Some(1),
                    kind: ReducedBusMemberKind::Net,
                    members: Vec::new(),
                },
                subgraph_index: 0,
            }],
            bus_parent_indexes: vec![0],
            hier_parent_index: None,
            hier_child_indexes: Vec::new(),
        },
    ];

    let handles = build_live_reduced_subgraph_handles(&reduced);
    let old_parent_link = handles[1].borrow().bus_parent_links[0].clone();
    let old_neighbor_link = handles[0].borrow().bus_neighbor_links[0].clone();

    {
        let parent = handles[0].borrow_mut();
        let connection = parent.driver_connection.borrow_mut();
        let member = connection.members[0].clone();
        let mut member = member.borrow_mut();
        member.name = "RENAMED1".to_string();
        member.local_name = "RENAMED1".to_string();
        member.full_local_name = "/RENAMED1".to_string();
    }

    let component = vec![handles[0].clone(), handles[1].clone()];
    LiveReducedSubgraph::refresh_bus_link_members(&handles, &component);

    let new_parent_link = handles[1].borrow().bus_parent_links[0].clone();
    let new_neighbor_link = handles[0].borrow().bus_neighbor_links[0].clone();

    assert!(Rc::ptr_eq(&old_parent_link, &new_parent_link));
    assert!(Rc::ptr_eq(&old_neighbor_link, &new_neighbor_link));
    assert_eq!(new_parent_link.borrow().member.borrow().name, "RENAMED1");
    assert_eq!(new_neighbor_link.borrow().member.borrow().name, "RENAMED1");
}

#[test]
fn replay_reduced_live_stale_bus_members_updates_other_bus_subgraphs() {
    let live_subgraphs = vec![
        LiveReducedSubgraph {
            source_index: 0,
            code: 0,
            class: String::new(),
            driver_connection: Rc::new(RefCell::new(
                ReducedProjectConnection {
                    net_code: 0,
                    connection_type: ReducedProjectConnectionType::Bus,
                    name: "/BUS_A".to_string(),
                    local_name: "BUS_A".to_string(),
                    full_local_name: "/BUS_A".to_string(),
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
                }
                .into(),
            )),
            drivers: Vec::new(),
            chosen_driver: None,
            sheet_instance_path: String::new(),
            has_no_connect: false,
            points: Vec::new(),
            source_items: BTreeMap::new(),
            unowned_export_nodes: Vec::new(),
            bus_neighbor_links: Vec::new(),
            bus_parent_links: Vec::new(),
            bus_parent_indexes: Vec::new(),
            bus_parent_handles: Vec::new(),
            base_pins: Vec::new(),
            hier_parent_index: None,
            hier_child_indexes: Vec::new(),
            hier_parent_handle: None,
            hier_child_handles: Vec::new(),
            label_links: Vec::new(),
            no_connect_points: Vec::new(),
            hier_sheet_pins: Vec::new(),
            hier_ports: Vec::new(),
            bus_items: Vec::new(),
            wire_items: Vec::new(),
            dirty: true,
        },
        LiveReducedSubgraph {
            source_index: 1,
            code: 0,
            class: String::new(),
            driver_connection: Rc::new(RefCell::new(
                ReducedProjectConnection {
                    net_code: 0,
                    connection_type: ReducedProjectConnectionType::Bus,
                    name: "/BUS_B".to_string(),
                    local_name: "BUS_B".to_string(),
                    full_local_name: "/BUS_B".to_string(),
                    sheet_instance_path: "/child".to_string(),
                    members: vec![ReducedBusMember {
                        net_code: 0,
                        name: "OLD1".to_string(),
                        local_name: "OLD1".to_string(),
                        full_local_name: "/OLD1".to_string(),
                        vector_index: Some(1),
                        kind: ReducedBusMemberKind::Net,
                        members: Vec::new(),
                    }],
                }
                .into(),
            )),
            drivers: Vec::new(),
            chosen_driver: None,
            sheet_instance_path: "/child".to_string(),
            has_no_connect: false,
            points: Vec::new(),
            source_items: BTreeMap::new(),
            unowned_export_nodes: Vec::new(),
            bus_neighbor_links: Vec::new(),
            bus_parent_links: Vec::new(),
            bus_parent_indexes: Vec::new(),
            bus_parent_handles: Vec::new(),
            base_pins: Vec::new(),
            hier_parent_index: None,
            hier_child_indexes: Vec::new(),
            hier_parent_handle: None,
            hier_child_handles: Vec::new(),
            label_links: Vec::new(),
            no_connect_points: Vec::new(),
            hier_sheet_pins: Vec::new(),
            hier_ports: Vec::new(),
            bus_items: Vec::new(),
            wire_items: Vec::new(),
            dirty: true,
        },
    ];

    let handles = live_subgraphs
        .into_iter()
        .map(|subgraph| Rc::new(RefCell::new(subgraph)))
        .collect::<Vec<_>>();

    let component = vec![handles[0].clone(), handles[1].clone()];
    let mut stale_members = vec![Rc::new(RefCell::new(crate::connectivity::LiveProjectBusMember::from(
        ReducedBusMember {
            net_code: 0,
            name: "PWR".to_string(),
            local_name: "PWR".to_string(),
            full_local_name: "/PWR".to_string(),
            vector_index: Some(1),
            kind: ReducedBusMemberKind::Net,
            members: Vec::new(),
        },
    )))];
    LiveReducedSubgraph::replay_stale_bus_members(&handles, &component, &mut stale_members);

    assert_eq!(
        handles[0].borrow().driver_connection.borrow().members[0]
            .borrow()
            .full_local_name,
        "/PWR"
    );
    assert_eq!(
        handles[1].borrow().driver_connection.borrow().members[0]
            .borrow()
            .full_local_name,
        "/PWR"
    );
}

#[test]
fn clone_live_bus_member_handle_preserves_nested_member_handles() {
    let target_child = Rc::new(RefCell::new(crate::connectivity::LiveProjectBusMember::from(
        ReducedBusMember {
            net_code: 0,
            name: "OLD1".to_string(),
            local_name: "OLD1".to_string(),
            full_local_name: "/OLD1".to_string(),
            vector_index: Some(1),
            kind: ReducedBusMemberKind::Net,
            members: Vec::new(),
        },
    )));
    let target = Rc::new(RefCell::new(crate::connectivity::LiveProjectBusMember::from(
        ReducedBusMember {
            net_code: 0,
            name: "BUS".to_string(),
            local_name: "BUS".to_string(),
            full_local_name: "/BUS".to_string(),
            vector_index: None,
            kind: ReducedBusMemberKind::Bus,
            members: vec![target_child.borrow().snapshot()],
        },
    )));
    target.borrow_mut().members = vec![target_child.clone()];

    let source_child = Rc::new(RefCell::new(crate::connectivity::LiveProjectBusMember::from(
        ReducedBusMember {
            net_code: 0,
            name: "RENAMED1".to_string(),
            local_name: "RENAMED1".to_string(),
            full_local_name: "/RENAMED1".to_string(),
            vector_index: Some(1),
            kind: ReducedBusMemberKind::Net,
            members: Vec::new(),
        },
    )));
    let source = Rc::new(RefCell::new(crate::connectivity::LiveProjectBusMember::from(
        ReducedBusMember {
            net_code: 0,
            name: "BUS".to_string(),
            local_name: "BUS".to_string(),
            full_local_name: "/BUS".to_string(),
            vector_index: None,
            kind: ReducedBusMemberKind::Bus,
            members: vec![source_child.borrow().snapshot()],
        },
    )));
    source.borrow_mut().members = vec![source_child];

    crate::connectivity::clone_live_bus_member_handle_into_live_bus_member_handle(&target, &source);

    let refreshed_child = target.borrow().members[0].clone();
    assert!(Rc::ptr_eq(&refreshed_child, &target_child));
    assert_eq!(refreshed_child.borrow().name, "RENAMED1");
    assert_eq!(refreshed_child.borrow().full_local_name, "/RENAMED1");
}

#[test]
fn reduced_bus_member_refresh_uses_child_final_connection() {
    let mut graph = vec![
        ReducedProjectSubgraphEntry {
            subgraph_code: 1,
            code: 1,
            name: "/BUS".to_string(),
            resolved_connection: ReducedProjectConnection {
                net_code: 0,
                connection_type: ReducedProjectConnectionType::Bus,
                name: "/BUS".to_string(),
                local_name: "BUS".to_string(),
                full_local_name: "/BUS".to_string(),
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
                name: "/BUS".to_string(),
                local_name: "BUS".to_string(),
                full_local_name: "/BUS".to_string(),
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
            label_links: Vec::new(),
            no_connect_points: Vec::new(),
            hier_sheet_pins: vec![ReducedHierSheetPinLink {
                schematic_path: std::path::PathBuf::from("root.kicad_sch"),
                at: PointKey(0, 0),
                child_sheet_uuid: Some("child-sheet".to_string()),
                connection: ReducedProjectConnection {
                    net_code: 0,
                    connection_type: ReducedProjectConnectionType::Net,
                    name: "/ROOT_SIG".to_string(),
                    local_name: "ROOT_SIG".to_string(),
                    full_local_name: "/ROOT_SIG".to_string(),
                    sheet_instance_path: String::new(),
                    members: Vec::new(),
                },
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
        },
        ReducedProjectSubgraphEntry {
            subgraph_code: 2,
            code: 2,
            name: "/PWR".to_string(),
            resolved_connection: ReducedProjectConnection {
                net_code: 0,
                connection_type: ReducedProjectConnectionType::Net,
                name: "/PWR".to_string(),
                local_name: "PWR".to_string(),
                full_local_name: "/PWR".to_string(),
                sheet_instance_path: String::new(),
                members: Vec::new(),
            },
            driver_connection: ReducedProjectConnection {
                net_code: 0,
                connection_type: ReducedProjectConnectionType::Net,
                name: "/PWR".to_string(),
                local_name: "PWR".to_string(),
                full_local_name: "/PWR".to_string(),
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
            hier_ports: vec![ReducedHierPortLink {
                schematic_path: std::path::PathBuf::from("root.kicad_sch"),
                at: PointKey(0, 0),
                connection: ReducedProjectConnection {
                    net_code: 0,
                    connection_type: ReducedProjectConnectionType::Net,
                    name: "/Child/GLOBAL_SIG".to_string(),
                    local_name: "ROOT_SIG".to_string(),
                    full_local_name: "/Child/GLOBAL_SIG".to_string(),
                    sheet_instance_path: "/child".to_string(),
                    members: Vec::new(),
                },
            }],
            bus_members: Vec::new(),
            bus_items: Vec::new(),
            wire_items: Vec::new(),
            bus_neighbor_links: Vec::new(),
            bus_parent_links: vec![ReducedProjectBusNeighborLink {
                member: ReducedBusMember {
                    net_code: 0,
                    name: "OLD1".to_string(),
                    local_name: "OLD1".to_string(),
                    full_local_name: "/OLD1".to_string(),
                    vector_index: Some(1),
                    kind: ReducedBusMemberKind::Net,
                    members: Vec::new(),
                },
                subgraph_index: 0,
            }],
            bus_parent_indexes: vec![0],
            hier_parent_index: None,
            hier_child_indexes: Vec::new(),
        },
    ];

    let live_subgraphs = build_live_reduced_subgraph_handles(&graph);
    let component = live_subgraphs.iter().cloned().collect::<Vec<_>>();
    LiveReducedSubgraph::refresh_bus_parent_members(&live_subgraphs, &component);
    LiveReducedSubgraph::refresh_bus_link_members(&live_subgraphs, &component);
    apply_live_reduced_driver_connections_from_handles(&mut graph, &live_subgraphs);

    assert_eq!(graph[0].resolved_connection.members[0].name, "/PWR");
    assert_eq!(
        graph[0].resolved_connection.members[0].full_local_name,
        "/PWR"
    );
    assert_eq!(graph[1].bus_parent_links[0].member.full_local_name, "/PWR");
    assert_eq!(
        graph[0].bus_neighbor_links[0].member.full_local_name,
        "/PWR"
    );
}

#[test]
fn reduced_bus_member_refresh_preserves_other_sheet_override() {
    let mut graph = vec![
        ReducedProjectSubgraphEntry {
            subgraph_code: 1,
            code: 1,
            name: "/BUS".to_string(),
            resolved_connection: ReducedProjectConnection {
                net_code: 0,
                connection_type: ReducedProjectConnectionType::Bus,
                name: "/BUS".to_string(),
                local_name: "BUS".to_string(),
                full_local_name: "/BUS".to_string(),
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
                name: "/BUS".to_string(),
                local_name: "BUS".to_string(),
                full_local_name: "/BUS".to_string(),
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
            label_links: Vec::new(),
            no_connect_points: Vec::new(),
            hier_sheet_pins: vec![ReducedHierSheetPinLink {
                schematic_path: std::path::PathBuf::from("root.kicad_sch"),
                at: PointKey(0, 0),
                child_sheet_uuid: Some("child-sheet".to_string()),
                connection: ReducedProjectConnection {
                    net_code: 0,
                    connection_type: ReducedProjectConnectionType::Net,
                    name: "/ROOT_SIG".to_string(),
                    local_name: "ROOT_SIG".to_string(),
                    full_local_name: "/ROOT_SIG".to_string(),
                    sheet_instance_path: String::new(),
                    members: Vec::new(),
                },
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
        },
        ReducedProjectSubgraphEntry {
            subgraph_code: 2,
            code: 2,
            name: "/PWR".to_string(),
            resolved_connection: ReducedProjectConnection {
                net_code: 0,
                connection_type: ReducedProjectConnectionType::Net,
                name: "/PWR".to_string(),
                local_name: "PWR".to_string(),
                full_local_name: "/PWR".to_string(),
                sheet_instance_path: "different-sheet".to_string(),
                members: Vec::new(),
            },
            driver_connection: ReducedProjectConnection {
                net_code: 0,
                connection_type: ReducedProjectConnectionType::Net,
                name: "/PWR".to_string(),
                local_name: "PWR".to_string(),
                full_local_name: "/PWR".to_string(),
                sheet_instance_path: "different-sheet".to_string(),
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
            hier_ports: vec![ReducedHierPortLink {
                schematic_path: std::path::PathBuf::from("root.kicad_sch"),
                at: PointKey(0, 0),
                connection: ReducedProjectConnection {
                    net_code: 0,
                    connection_type: ReducedProjectConnectionType::Net,
                    name: "/Child/GLOBAL_SIG".to_string(),
                    local_name: "ROOT_SIG".to_string(),
                    full_local_name: "/Child/GLOBAL_SIG".to_string(),
                    sheet_instance_path: "/child".to_string(),
                    members: Vec::new(),
                },
            }],
            bus_members: Vec::new(),
            bus_items: Vec::new(),
            wire_items: Vec::new(),
            bus_neighbor_links: Vec::new(),
            bus_parent_links: vec![ReducedProjectBusNeighborLink {
                member: ReducedBusMember {
                    net_code: 0,
                    name: "OLD1".to_string(),
                    local_name: "OLD1".to_string(),
                    full_local_name: "/OLD1".to_string(),
                    vector_index: Some(1),
                    kind: ReducedBusMemberKind::Net,
                    members: Vec::new(),
                },
                subgraph_index: 0,
            }],
            bus_parent_indexes: vec![0],
            hier_parent_index: None,
            hier_child_indexes: Vec::new(),
        },
    ];

    let live_subgraphs = build_live_reduced_subgraph_handles(&graph);
    let component = live_subgraphs.iter().cloned().collect::<Vec<_>>();
    LiveReducedSubgraph::refresh_bus_parent_members(&live_subgraphs, &component);
    LiveReducedSubgraph::refresh_bus_link_members(&live_subgraphs, &component);
    apply_live_reduced_driver_connections_from_handles(&mut graph, &live_subgraphs);

    assert_eq!(graph[0].resolved_connection.members[0].name, "OLD1");
    assert_eq!(graph[1].bus_parent_links[0].member.full_local_name, "/OLD1");
}

#[test]
fn reduced_live_bus_neighbors_clone_member_into_neighbor_driver() {
    let mut graph = vec![
        ReducedProjectSubgraphEntry {
            subgraph_code: 1,
            code: 1,
            name: "/BUS".to_string(),
            resolved_connection: ReducedProjectConnection {
                net_code: 0,
                connection_type: ReducedProjectConnectionType::Bus,
                name: "/BUS".to_string(),
                local_name: "BUS".to_string(),
                full_local_name: "/BUS".to_string(),
                sheet_instance_path: String::new(),
                members: vec![ReducedBusMember {
                    net_code: 0,
                    name: "SIG1".to_string(),
                    local_name: "SIG1".to_string(),
                    full_local_name: "/SIG1".to_string(),
                    vector_index: Some(1),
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
                    name: "SIG1".to_string(),
                    local_name: "SIG1".to_string(),
                    full_local_name: "/SIG1".to_string(),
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
            label_links: Vec::new(),
            no_connect_points: Vec::new(),
            hier_sheet_pins: Vec::new(),
            hier_ports: Vec::new(),
            bus_members: Vec::new(),
            bus_items: Vec::new(),
            wire_items: Vec::new(),
            bus_neighbor_links: vec![ReducedProjectBusNeighborLink {
                member: ReducedBusMember {
                    net_code: 0,
                    name: "SIG1".to_string(),
                    local_name: "SIG1".to_string(),
                    full_local_name: "/SIG1".to_string(),
                    vector_index: Some(1),
                    kind: ReducedBusMemberKind::Net,
                    members: Vec::new(),
                },
                subgraph_index: 1,
            }],
            bus_parent_links: Vec::new(),
            bus_parent_indexes: Vec::new(),
            hier_parent_index: None,
            hier_child_indexes: Vec::new(),
        },
        ReducedProjectSubgraphEntry {
            subgraph_code: 2,
            code: 2,
            name: "/OLD".to_string(),
            resolved_connection: ReducedProjectConnection {
                net_code: 0,
                connection_type: ReducedProjectConnectionType::Net,
                name: "/OLD".to_string(),
                local_name: "OLD".to_string(),
                full_local_name: "/OLD".to_string(),
                sheet_instance_path: String::new(),
                members: Vec::new(),
            },
            driver_connection: ReducedProjectConnection {
                net_code: 0,
                connection_type: ReducedProjectConnectionType::Net,
                name: "/OLD".to_string(),
                local_name: "OLD".to_string(),
                full_local_name: "/OLD".to_string(),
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
            anchor: PointKey(1, 1),
            points: Vec::new(),
            nodes: Vec::new(),
            base_pins: vec![crate::connectivity::ReducedProjectBasePin {
                schematic_path: std::path::PathBuf::from("root.kicad_sch"),
                key: crate::connectivity::ReducedNetBasePinKey {
                    sheet_instance_path: String::new(),
                    symbol_uuid: Some("u1".to_string()),
                    at: PointKey(1, 1),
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
                    name: "/OLD".to_string(),
                    local_name: "OLD".to_string(),
                    full_local_name: "/OLD".to_string(),
                    sheet_instance_path: String::new(),
                    members: Vec::new(),
                },
                driver_connection: ReducedProjectConnection {
                    net_code: 0,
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
            bus_parent_links: vec![ReducedProjectBusNeighborLink {
                member: ReducedBusMember {
                    net_code: 0,
                    name: "SIG1".to_string(),
                    local_name: "SIG1".to_string(),
                    full_local_name: "/SIG1".to_string(),
                    vector_index: Some(1),
                    kind: ReducedBusMemberKind::Net,
                    members: Vec::new(),
                },
                subgraph_index: 0,
            }],
            bus_parent_indexes: vec![0],
            hier_parent_index: None,
            hier_child_indexes: Vec::new(),
        },
    ];

    let live_subgraphs = build_live_reduced_subgraph_handles(&graph);
    let component = live_subgraphs.iter().cloned().collect::<Vec<_>>();
    let mut stale_members = Vec::new();
    let recurse_targets = LiveReducedSubgraph::refresh_bus_neighbor_drivers(
        &live_subgraphs,
        &component,
        &mut stale_members,
    );
    LiveReducedSubgraph::replay_stale_bus_members(
        &live_subgraphs,
        &component,
        &mut stale_members,
    );
    for handle in &live_subgraphs {
        LiveReducedSubgraph::refresh_post_propagation_item_connections(handle);
    }
    apply_live_reduced_driver_connections_from_handles(&mut graph, &live_subgraphs);

    assert_eq!(graph[1].name, "/SIG1");
    assert_eq!(graph[1].resolved_connection.full_local_name, "/SIG1");
    assert_eq!(graph[1].driver_connection.full_local_name, "/SIG1");
    assert_eq!(graph[1].base_pins[0].connection.full_local_name, "/SIG1");
    assert_eq!(recurse_targets.len(), 1);
    assert!(Rc::ptr_eq(&recurse_targets[0].0, &live_subgraphs[1]));
}

#[test]
fn reduced_live_bus_neighbors_retry_secondary_driver_for_stale_member() {
    let mut bus_member = test_bus_member("SIG1", "SIG1", "/SIG1");
    bus_member.vector_index = Some(1);
    let stale_link_member = test_bus_member("ALT", "ALT", "/ALT");
    let sig_connection = test_net_connection("/SIG1", "SIG1", "/SIG1", "");
    let alt_connection = test_net_connection("/ALT", "ALT", "/ALT", "");
    let mut graph = vec![
        test_net_subgraph(
            1,
            test_bus_connection("/BUS", "BUS", "/BUS", "", vec![bus_member]),
            Vec::new(),
            "",
        ),
        test_net_subgraph(
            2,
            test_net_connection("/OLD", "OLD", "/OLD", ""),
            vec![
                ReducedProjectStrongDriver {
                    kind: ReducedProjectDriverKind::Label,
                    priority: crate::connectivity::reduced_local_label_driver_priority(),
                    connection: alt_connection,
                    identity: None,
                },
                ReducedProjectStrongDriver {
                    kind: ReducedProjectDriverKind::Label,
                    priority: crate::connectivity::reduced_local_label_driver_priority(),
                    connection: sig_connection,
                    identity: None,
                },
            ],
            "",
        ),
    ];
    graph[0].bus_neighbor_links = vec![ReducedProjectBusNeighborLink {
        member: stale_link_member.clone(),
        subgraph_index: 1,
    }];
    graph[1].bus_parent_links = vec![ReducedProjectBusNeighborLink {
        member: stale_link_member,
        subgraph_index: 0,
    }];
    graph[1].bus_parent_indexes = vec![0];

    let live_subgraphs = build_live_reduced_subgraph_handles(&graph);
    let component = live_subgraphs.iter().cloned().collect::<Vec<_>>();
    let mut stale_members = Vec::new();
    let recurse_targets = LiveReducedSubgraph::refresh_bus_neighbor_drivers(
        &live_subgraphs,
        &component,
        &mut stale_members,
    );
    for handle in &live_subgraphs {
        LiveReducedSubgraph::refresh_post_propagation_item_connections(handle);
    }
    apply_live_reduced_driver_connections_from_handles(&mut graph, &live_subgraphs);

    assert_eq!(graph[1].driver_connection.full_local_name, "/SIG1");
    assert_eq!(graph[1].name, "/SIG1");
    assert_eq!(recurse_targets.len(), 1);
    assert!(Rc::ptr_eq(&recurse_targets[0].0, &live_subgraphs[1]));
}

#[test]
fn reduced_live_bus_neighbors_secondary_retry_uses_ordinary_pin_driver() {
    let member_a = test_bus_member("SIGA", "SIGA", "/SIGA");
    let member_b = test_bus_member("SIGB", "SIGB", "/SIGB");
    let stale_link_member = test_bus_member("ALT", "ALT", "/ALT");
    let pin_connection = test_net_connection("/SIGA", "SIGA", "/SIGA", "");
    let label_connection = test_net_connection("/SIGB", "SIGB", "/SIGB", "");
    let other_label_connection = test_net_connection("/OTHER", "OTHER", "/OTHER", "");
    let mut graph = vec![
        test_net_subgraph(
            1,
            test_bus_connection("/BUS", "BUS", "/BUS", "", vec![member_a, member_b]),
            Vec::new(),
            "",
        ),
        test_net_subgraph(
            2,
            test_net_connection("/OLD", "OLD", "/OLD", ""),
            vec![
                ReducedProjectStrongDriver {
                    kind: ReducedProjectDriverKind::Pin,
                    priority: crate::connectivity::reduced_pin_driver_priority(),
                    connection: pin_connection,
                    identity: None,
                },
                ReducedProjectStrongDriver {
                    kind: ReducedProjectDriverKind::Label,
                    priority: crate::connectivity::reduced_local_label_driver_priority(),
                    connection: label_connection,
                    identity: None,
                },
                ReducedProjectStrongDriver {
                    kind: ReducedProjectDriverKind::Label,
                    priority: crate::connectivity::reduced_hierarchical_label_driver_priority(),
                    connection: other_label_connection,
                    identity: None,
                },
            ],
            "",
        ),
    ];
    graph[0].bus_neighbor_links = vec![ReducedProjectBusNeighborLink {
        member: stale_link_member.clone(),
        subgraph_index: 1,
    }];
    graph[1].bus_parent_links = vec![ReducedProjectBusNeighborLink {
        member: stale_link_member,
        subgraph_index: 0,
    }];
    graph[1].bus_parent_indexes = vec![0];

    let live_subgraphs = build_live_reduced_subgraph_handles(&graph);
    let component = live_subgraphs.iter().cloned().collect::<Vec<_>>();
    let mut stale_members = Vec::new();
    let recurse_targets = LiveReducedSubgraph::refresh_bus_neighbor_drivers(
        &live_subgraphs,
        &component,
        &mut stale_members,
    );
    apply_live_reduced_driver_connections_from_handles(&mut graph, &live_subgraphs);

    assert_eq!(graph[1].driver_connection.full_local_name, "/SIGA");
    assert_eq!(recurse_targets.len(), 1);
    assert!(Rc::ptr_eq(&recurse_targets[0].0, &live_subgraphs[1]));
}

#[test]
fn reduced_live_bus_neighbors_preserve_first_same_parent_member_update() {
    let mut graph = vec![
        test_net_subgraph(
            1,
            test_bus_connection(
                "/BUS",
                "BUS",
                "/BUS",
                "",
                vec![
                    test_bus_member("SIGA", "SIGA", "/SIGA"),
                    test_bus_member("SIGB", "SIGB", "/SIGB"),
                ],
            ),
            Vec::new(),
            "",
        ),
        test_net_subgraph(
            2,
            test_net_connection("/child/OLD", "OLD", "/child/OLD", "/child"),
            Vec::new(),
            "/child",
        ),
    ];
    graph[0].bus_neighbor_links = vec![
        ReducedProjectBusNeighborLink {
            member: test_bus_member("SIGA", "SIGA", "/SIGA"),
            subgraph_index: 1,
        },
        ReducedProjectBusNeighborLink {
            member: test_bus_member("SIGB", "SIGB", "/SIGB"),
            subgraph_index: 1,
        },
    ];
    graph[1].bus_parent_links = vec![
        ReducedProjectBusNeighborLink {
            member: test_bus_member("SIGA", "SIGA", "/SIGA"),
            subgraph_index: 0,
        },
        ReducedProjectBusNeighborLink {
            member: test_bus_member("SIGB", "SIGB", "/SIGB"),
            subgraph_index: 0,
        },
    ];
    graph[1].bus_parent_indexes = vec![0];

    let live_subgraphs = build_live_reduced_subgraph_handles(&graph);
    let component = live_subgraphs.iter().cloned().collect::<Vec<_>>();
    let mut stale_members = Vec::new();
    let recurse_targets = LiveReducedSubgraph::refresh_bus_neighbor_drivers(
        &live_subgraphs,
        &component,
        &mut stale_members,
    );
    apply_live_reduced_driver_connections_from_handles(&mut graph, &live_subgraphs);

    assert_eq!(graph[1].driver_connection.full_local_name, "/SIGA");
    assert_eq!(graph[1].driver_connection.sheet_instance_path, "");
    assert_eq!(recurse_targets.len(), 1);
    assert!(Rc::ptr_eq(&recurse_targets[0].0, &live_subgraphs[1]));
}

#[test]
fn reduced_live_bus_neighbors_promote_secondary_retry_member() {
    let mut bus_member = test_bus_member("SIG1", "SIG1", "/SIG1");
    bus_member.vector_index = Some(1);
    let stale_link_member = test_bus_member("ALT", "ALT", "/ALT");
    let sig_connection = test_net_connection("/SIG1", "SIG1", "/SIG1", "");
    let alt_connection = test_net_connection("/ALT", "ALT", "/ALT", "");
    let power_connection = test_net_connection("/PWR", "PWR", "/PWR", "");
    let mut graph = vec![
        test_net_subgraph(
            1,
            test_bus_connection("/BUS", "BUS", "/BUS", "", vec![bus_member]),
            Vec::new(),
            "",
        ),
        test_net_subgraph(
            2,
            power_connection.clone(),
            vec![
                ReducedProjectStrongDriver {
                    kind: ReducedProjectDriverKind::Label,
                    priority: crate::connectivity::reduced_global_label_driver_priority(),
                    connection: alt_connection,
                    identity: None,
                },
                ReducedProjectStrongDriver {
                    kind: ReducedProjectDriverKind::Label,
                    priority: crate::connectivity::reduced_global_label_driver_priority(),
                    connection: sig_connection,
                    identity: None,
                },
            ],
            "",
        ),
    ];
    graph[0].bus_neighbor_links = vec![ReducedProjectBusNeighborLink {
        member: stale_link_member.clone(),
        subgraph_index: 1,
    }];
    graph[1].bus_parent_links = vec![ReducedProjectBusNeighborLink {
        member: stale_link_member,
        subgraph_index: 0,
    }];
    graph[1].bus_parent_indexes = vec![0];

    let live_subgraphs = build_live_reduced_subgraph_handles(&graph);
    let component = live_subgraphs.iter().cloned().collect::<Vec<_>>();
    let mut stale_members = Vec::new();
    let recurse_targets = LiveReducedSubgraph::refresh_bus_neighbor_drivers(
        &live_subgraphs,
        &component,
        &mut stale_members,
    );
    apply_live_reduced_driver_connections_from_handles(&mut graph, &live_subgraphs);

    assert!(recurse_targets.is_empty());
    assert_eq!(
        graph[0].driver_connection.members[0].full_local_name,
        "/ALT"
    );
    assert_eq!(stale_members.len(), 1);
    assert_eq!(stale_members[0].borrow().full_local_name, "/ALT");
}

#[test]
fn live_group_bus_member_match_uses_local_name_inside_nested_vectors() {
    let group = LiveProjectConnection {
        net_code: 0,
        connection_type: ReducedProjectConnectionType::BusGroup,
        name: "GROUP{A[0], B[0]}".to_string(),
        local_name: "GROUP".to_string(),
        full_local_name: "/GROUP".to_string(),
        sheet_instance_path: String::new(),
        members: vec![
            Rc::new(RefCell::new(LiveProjectBusMember {
                net_code: 0,
                name: "A[0]".to_string(),
                local_name: "A".to_string(),
                full_local_name: "/A".to_string(),
                vector_index: None,
                kind: ReducedBusMemberKind::Bus,
                members: vec![Rc::new(RefCell::new(LiveProjectBusMember {
                    net_code: 0,
                    name: "A0".to_string(),
                    local_name: "A0".to_string(),
                    full_local_name: "/A0".to_string(),
                    vector_index: Some(0),
                    kind: ReducedBusMemberKind::Net,
                    members: Vec::new(),
                }))],
            })),
            Rc::new(RefCell::new(LiveProjectBusMember {
                net_code: 0,
                name: "B[0]".to_string(),
                local_name: "B".to_string(),
                full_local_name: "/B".to_string(),
                vector_index: None,
                kind: ReducedBusMemberKind::Bus,
                members: vec![Rc::new(RefCell::new(LiveProjectBusMember {
                    net_code: 0,
                    name: "B0".to_string(),
                    local_name: "B0".to_string(),
                    full_local_name: "/B0".to_string(),
                    vector_index: Some(0),
                    kind: ReducedBusMemberKind::Net,
                    members: Vec::new(),
                }))],
            })),
        ],
    };
    let search = LiveProjectBusMember {
        net_code: 0,
        name: "B0".to_string(),
        local_name: "B0".to_string(),
        full_local_name: "/B0".to_string(),
        vector_index: Some(0),
        kind: ReducedBusMemberKind::Net,
        members: Vec::new(),
    };

    let matched = group
        .find_member_live(&search)
        .expect("group member should match by local name");

    assert_eq!(matched.borrow().local_name, "B0");
}

#[test]
fn live_group_bus_connection_match_does_not_recurse_past_nested_vector_members() {
    let group = LiveProjectConnection {
        net_code: 0,
        connection_type: ReducedProjectConnectionType::BusGroup,
        name: "GROUP{A[0], B[0]}".to_string(),
        local_name: "GROUP".to_string(),
        full_local_name: "/GROUP".to_string(),
        sheet_instance_path: String::new(),
        members: vec![
            Rc::new(RefCell::new(LiveProjectBusMember {
                net_code: 0,
                name: "A[0]".to_string(),
                local_name: "A".to_string(),
                full_local_name: "/A".to_string(),
                vector_index: None,
                kind: ReducedBusMemberKind::Bus,
                members: vec![Rc::new(RefCell::new(LiveProjectBusMember {
                    net_code: 0,
                    name: "INNER[0]".to_string(),
                    local_name: "INNER".to_string(),
                    full_local_name: "/INNER".to_string(),
                    vector_index: None,
                    kind: ReducedBusMemberKind::Bus,
                    members: vec![Rc::new(RefCell::new(LiveProjectBusMember {
                        net_code: 0,
                        name: "B0".to_string(),
                        local_name: "B0".to_string(),
                        full_local_name: "/wrong/B0".to_string(),
                        vector_index: Some(0),
                        kind: ReducedBusMemberKind::Net,
                        members: Vec::new(),
                    }))],
                }))],
            })),
            Rc::new(RefCell::new(LiveProjectBusMember {
                net_code: 0,
                name: "B[0]".to_string(),
                local_name: "B".to_string(),
                full_local_name: "/B".to_string(),
                vector_index: None,
                kind: ReducedBusMemberKind::Bus,
                members: vec![Rc::new(RefCell::new(LiveProjectBusMember {
                    net_code: 0,
                    name: "B0".to_string(),
                    local_name: "B0".to_string(),
                    full_local_name: "/B0".to_string(),
                    vector_index: Some(0),
                    kind: ReducedBusMemberKind::Net,
                    members: Vec::new(),
                }))],
            })),
        ],
    };
    let search = LiveProjectConnection {
        net_code: 0,
        connection_type: ReducedProjectConnectionType::Net,
        name: "/B0".to_string(),
        local_name: "B0".to_string(),
        full_local_name: "/B0".to_string(),
        sheet_instance_path: String::new(),
        members: Vec::new(),
    };

    let matched = group
        .find_member_for_connection(&search)
        .expect("group member should match direct vector member by local name");

    assert_eq!(matched.borrow().full_local_name, "/B0");
}

#[test]
fn live_vector_bus_connection_match_uses_vector_index_not_local_name() {
    let bus = LiveProjectConnection {
        net_code: 0,
        connection_type: ReducedProjectConnectionType::Bus,
        name: "A[0..1]".to_string(),
        local_name: "A".to_string(),
        full_local_name: "/A".to_string(),
        sheet_instance_path: String::new(),
        members: vec![
            Rc::new(RefCell::new(LiveProjectBusMember {
                net_code: 0,
                name: "A0".to_string(),
                local_name: "A0".to_string(),
                full_local_name: "/A0".to_string(),
                vector_index: Some(0),
                kind: ReducedBusMemberKind::Net,
                members: Vec::new(),
            })),
            Rc::new(RefCell::new(LiveProjectBusMember {
                net_code: 0,
                name: "A1".to_string(),
                local_name: "A1".to_string(),
                full_local_name: "/A1".to_string(),
                vector_index: Some(1),
                kind: ReducedBusMemberKind::Net,
                members: Vec::new(),
            })),
        ],
    };
    let search = LiveProjectConnection {
        net_code: 0,
        connection_type: ReducedProjectConnectionType::Net,
        name: "/B0".to_string(),
        local_name: "B0".to_string(),
        full_local_name: "/B0".to_string(),
        sheet_instance_path: String::new(),
        members: Vec::new(),
    };

    let matched = bus
        .find_member_for_connection(&search)
        .expect("vector bus member should match by vector index");

    assert_eq!(matched.borrow().full_local_name, "/A0");
}

#[test]
fn live_vector_bus_connection_without_vector_index_does_not_match_by_local_name() {
    let bus = LiveProjectConnection {
        net_code: 0,
        connection_type: ReducedProjectConnectionType::Bus,
        name: "A[0..1]".to_string(),
        local_name: "A".to_string(),
        full_local_name: "/A".to_string(),
        sheet_instance_path: String::new(),
        members: vec![
            Rc::new(RefCell::new(LiveProjectBusMember {
                net_code: 0,
                name: "A0".to_string(),
                local_name: "A0".to_string(),
                full_local_name: "/A0".to_string(),
                vector_index: Some(0),
                kind: ReducedBusMemberKind::Net,
                members: Vec::new(),
            })),
            Rc::new(RefCell::new(LiveProjectBusMember {
                net_code: 0,
                name: "A1".to_string(),
                local_name: "A1".to_string(),
                full_local_name: "/A1".to_string(),
                vector_index: Some(1),
                kind: ReducedBusMemberKind::Net,
                members: Vec::new(),
            })),
        ],
    };
    let search = LiveProjectConnection {
        net_code: 0,
        connection_type: ReducedProjectConnectionType::Net,
        name: "/PLAIN".to_string(),
        local_name: "PLAIN".to_string(),
        full_local_name: "/PLAIN".to_string(),
        sheet_instance_path: String::new(),
        members: Vec::new(),
    };

    assert!(bus.find_member_for_connection(&search).is_none());
}

#[test]
fn live_vector_bus_member_without_vector_index_does_not_match_by_local_name() {
    let bus = LiveProjectConnection {
        net_code: 0,
        connection_type: ReducedProjectConnectionType::Bus,
        name: "A[0..1]".to_string(),
        local_name: "A".to_string(),
        full_local_name: "/A".to_string(),
        sheet_instance_path: String::new(),
        members: vec![
            Rc::new(RefCell::new(LiveProjectBusMember {
                net_code: 0,
                name: "A0".to_string(),
                local_name: "A0".to_string(),
                full_local_name: "/A0".to_string(),
                vector_index: Some(0),
                kind: ReducedBusMemberKind::Net,
                members: Vec::new(),
            })),
            Rc::new(RefCell::new(LiveProjectBusMember {
                net_code: 0,
                name: "A1".to_string(),
                local_name: "A1".to_string(),
                full_local_name: "/A1".to_string(),
                vector_index: Some(1),
                kind: ReducedBusMemberKind::Net,
                members: Vec::new(),
            })),
        ],
    };
    let search = LiveProjectBusMember {
        net_code: 0,
        name: "PLAIN".to_string(),
        local_name: "PLAIN".to_string(),
        full_local_name: "/PLAIN".to_string(),
        vector_index: None,
        kind: ReducedBusMemberKind::Net,
        members: Vec::new(),
    };

    assert!(bus.find_member_live(&search).is_none());
}

#[test]
fn reduced_live_bus_neighbor_recursion_refreshes_upgraded_member() {
    let member = test_bus_member("SIG1", "SIG1", "/SIG1");
    let sig_connection = test_net_connection("/SIG1", "SIG1", "/SIG1", "");
    let power_connection = test_net_connection("/PWR", "PWR", "/PWR", "/child");
    let mut graph = vec![
        test_net_subgraph(
            1,
            test_bus_connection("/BUS", "BUS", "/BUS", "", vec![member.clone()]),
            Vec::new(),
            "",
        ),
        test_net_subgraph(
            2,
            test_net_connection("/OLD", "OLD", "/OLD", ""),
            Vec::new(),
            "",
        ),
        test_net_subgraph(
            3,
            power_connection.clone(),
            vec![test_power_driver(power_connection.clone())],
            "/child",
        ),
    ];
    graph[0].bus_neighbor_links = vec![ReducedProjectBusNeighborLink {
        member: member.clone(),
        subgraph_index: 1,
    }];
    graph[1].bus_parent_links = vec![ReducedProjectBusNeighborLink {
        member,
        subgraph_index: 0,
    }];
    graph[1].bus_parent_indexes = vec![0];
    graph[1].hier_child_indexes = vec![2];
    graph[1].hier_sheet_pins = vec![ReducedHierSheetPinLink {
        schematic_path: std::path::PathBuf::from("root.kicad_sch"),
        at: PointKey(0, 0),
        child_sheet_uuid: Some("child".to_string()),
        connection: sig_connection.clone(),
    }];
    graph[2].hier_parent_index = Some(1);
    graph[2].hier_ports = vec![ReducedHierPortLink {
        schematic_path: std::path::PathBuf::from("child.kicad_sch"),
        at: PointKey(0, 0),
        connection: sig_connection,
    }];

    let live_subgraphs = build_live_reduced_subgraph_handles(&graph);
    let global_subgraphs =
        LiveReducedSubgraph::collect_global_subgraph_handles(&live_subgraphs);
    let mut visiting = std::collections::BTreeSet::new();
    let mut stale_members = Vec::new();
    LiveReducedSubgraph::propagate_neighbors_from_selected_start(
        &live_subgraphs[0],
        &live_subgraphs,
        &global_subgraphs,
        &crate::connectivity::LiveHierarchyParentMap::default(),
        false,
        &mut visiting,
        &mut stale_members,
        false,
    );
    apply_live_reduced_driver_connections_from_handles(&mut graph, &live_subgraphs);

    assert_eq!(graph[1].driver_connection.full_local_name, "/PWR");
    assert_eq!(
        graph[0].driver_connection.members[0].full_local_name,
        "/PWR"
    );
    assert_eq!(stale_members.len(), 1);
    assert_eq!(stale_members[0].borrow().full_local_name, "/PWR");
}

#[test]
fn reduced_live_bus_neighbors_skip_non_net_neighbor_driver() {
    let member = test_bus_member("SIG1", "SIG1", "/SIG1");
    let mut graph = vec![
        test_net_subgraph(
            1,
            test_bus_connection("/BUS", "BUS", "/BUS", "", vec![member.clone()]),
            Vec::new(),
            "",
        ),
        test_net_subgraph(
            2,
            test_bus_connection("/OTHER", "OTHER", "/OTHER", "", vec![member.clone()]),
            Vec::new(),
            "",
        ),
    ];
    graph[0].bus_neighbor_links = vec![ReducedProjectBusNeighborLink {
        member: member.clone(),
        subgraph_index: 1,
    }];
    graph[1].bus_parent_links = vec![ReducedProjectBusNeighborLink {
        member,
        subgraph_index: 0,
    }];
    graph[1].bus_parent_indexes = vec![0];

    let live_subgraphs = build_live_reduced_subgraph_handles(&graph);
    let component = live_subgraphs.iter().cloned().collect::<Vec<_>>();
    let mut stale_members = Vec::new();
    LiveReducedSubgraph::refresh_bus_neighbor_drivers(
        &live_subgraphs,
        &component,
        &mut stale_members,
    );
    apply_live_reduced_driver_connections_from_handles(&mut graph, &live_subgraphs);

    assert_eq!(
        graph[1].driver_connection.connection_type,
        ReducedProjectConnectionType::Bus
    );
    assert_eq!(graph[1].driver_connection.full_local_name, "/OTHER");
}

#[test]
fn reduced_live_bus_neighbors_sort_by_member_name() {
    let first_by_display = test_bus_member("A", "A", "/Z");
    let first_by_resolved = test_bus_member("Z", "Z", "/A");
    let mut graph = vec![
        test_net_subgraph(
            1,
            test_bus_connection(
                "/BUS",
                "BUS",
                "/BUS",
                "",
                vec![first_by_display.clone(), first_by_resolved.clone()],
            ),
            Vec::new(),
            "",
        ),
        test_net_subgraph(
            2,
            test_net_connection("/OLD", "OLD", "/OLD", ""),
            Vec::new(),
            "",
        ),
    ];
    graph[0].bus_neighbor_links = vec![
        ReducedProjectBusNeighborLink {
            member: first_by_display.clone(),
            subgraph_index: 1,
        },
        ReducedProjectBusNeighborLink {
            member: first_by_resolved.clone(),
            subgraph_index: 1,
        },
    ];
    graph[1].bus_parent_links = vec![
        ReducedProjectBusNeighborLink {
            member: first_by_display,
            subgraph_index: 0,
        },
        ReducedProjectBusNeighborLink {
            member: first_by_resolved,
            subgraph_index: 0,
        },
    ];
    graph[1].bus_parent_indexes = vec![0];

    let live_subgraphs = build_live_reduced_subgraph_handles(&graph);
    let component = live_subgraphs.iter().cloned().collect::<Vec<_>>();
    let mut stale_members = Vec::new();
    LiveReducedSubgraph::refresh_bus_neighbor_drivers(
        &live_subgraphs,
        &component,
        &mut stale_members,
    );
    apply_live_reduced_driver_connections_from_handles(&mut graph, &live_subgraphs);

    assert_eq!(graph[1].driver_connection.full_local_name, "/Z");
}

#[test]
fn reduced_live_bus_neighbors_preserve_same_parent_member_by_neighbor_name() {
    let member_a = test_bus_member("SIGA", "SIGA", "/SIGA");
    let member_b = test_bus_member("SIGB", "SIGB", "/SIGB");
    let mut graph = vec![
        test_net_subgraph(
            1,
            test_bus_connection(
                "/BUS",
                "BUS",
                "/BUS",
                "",
                vec![member_a.clone(), member_b.clone()],
            ),
            Vec::new(),
            "",
        ),
        test_net_subgraph(
            2,
            test_net_connection("/SIGA", "RENAMED", "/SIGA", ""),
            Vec::new(),
            "/child",
        ),
    ];
    graph[0].bus_neighbor_links = vec![ReducedProjectBusNeighborLink {
        member: member_b.clone(),
        subgraph_index: 1,
    }];
    graph[1].bus_parent_links = vec![ReducedProjectBusNeighborLink {
        member: member_b,
        subgraph_index: 0,
    }];
    graph[1].bus_parent_indexes = vec![0];

    let live_subgraphs = build_live_reduced_subgraph_handles(&graph);
    let component = live_subgraphs.iter().cloned().collect::<Vec<_>>();
    let mut stale_members = Vec::new();
    let recurse_targets = LiveReducedSubgraph::refresh_bus_neighbor_drivers(
        &live_subgraphs,
        &component,
        &mut stale_members,
    );
    apply_live_reduced_driver_connections_from_handles(&mut graph, &live_subgraphs);

    assert!(recurse_targets.is_empty());
    assert_eq!(graph[1].driver_connection.full_local_name, "/SIGA");
    assert_eq!(graph[1].driver_connection.local_name, "RENAMED");
}

#[test]
fn reduced_live_bus_neighbors_update_same_parent_member_after_bus_member_rename() {
    let member_b = test_bus_member("SIGB", "SIGB", "/SIGB");
    let mut graph = vec![
        test_net_subgraph(
            1,
            test_bus_connection("/BUS", "BUS", "/BUS", "", vec![member_b.clone()]),
            Vec::new(),
            "",
        ),
        test_net_subgraph(
            2,
            test_net_connection("/SIGA", "RENAMED", "/SIGA", ""),
            Vec::new(),
            "/child",
        ),
    ];
    graph[0].bus_neighbor_links = vec![ReducedProjectBusNeighborLink {
        member: member_b.clone(),
        subgraph_index: 1,
    }];
    graph[1].bus_parent_links = vec![ReducedProjectBusNeighborLink {
        member: member_b,
        subgraph_index: 0,
    }];
    graph[1].bus_parent_indexes = vec![0];

    let live_subgraphs = build_live_reduced_subgraph_handles(&graph);
    let component = live_subgraphs.iter().cloned().collect::<Vec<_>>();
    let mut stale_members = Vec::new();
    let recurse_targets = LiveReducedSubgraph::refresh_bus_neighbor_drivers(
        &live_subgraphs,
        &component,
        &mut stale_members,
    );
    apply_live_reduced_driver_connections_from_handles(&mut graph, &live_subgraphs);

    assert_eq!(recurse_targets.len(), 1);
    assert!(Rc::ptr_eq(&recurse_targets[0].0, &live_subgraphs[1]));
    assert_eq!(graph[1].driver_connection.full_local_name, "/SIGB");
    assert_eq!(graph[1].driver_connection.sheet_instance_path, "");
}

#[test]
fn reduced_live_bus_neighbors_skip_matching_member_name_with_different_full_local_name() {
    let mut member = test_bus_member("SIGA", "SIGA", "/parent/SIGA");
    member.vector_index = Some(1);
    let mut graph = vec![
        test_net_subgraph(
            1,
            test_bus_connection("/BUS", "BUS", "/BUS", "", vec![member.clone()]),
            Vec::new(),
            "",
        ),
        test_net_subgraph(
            2,
            ReducedProjectConnection {
                net_code: 0,
                connection_type: ReducedProjectConnectionType::Net,
                name: "SIGA".to_string(),
                local_name: "SIGA".to_string(),
                full_local_name: "/child/SIGA".to_string(),
                sheet_instance_path: "/child".to_string(),
                members: Vec::new(),
            },
            Vec::new(),
            "/child",
        ),
    ];
    graph[0].bus_neighbor_links = vec![ReducedProjectBusNeighborLink {
        member: member.clone(),
        subgraph_index: 1,
    }];
    graph[1].bus_parent_links = vec![ReducedProjectBusNeighborLink {
        member,
        subgraph_index: 0,
    }];
    graph[1].bus_parent_indexes = vec![0];

    let live_subgraphs = build_live_reduced_subgraph_handles(&graph);
    let component = live_subgraphs.iter().cloned().collect::<Vec<_>>();
    let mut stale_members = Vec::new();
    let recurse_targets = LiveReducedSubgraph::refresh_bus_neighbor_drivers(
        &live_subgraphs,
        &component,
        &mut stale_members,
    );
    apply_live_reduced_driver_connections_from_handles(&mut graph, &live_subgraphs);

    assert!(recurse_targets.is_empty());
    assert!(stale_members.is_empty());
    assert_eq!(graph[1].driver_connection.name, "SIGA");
    assert_eq!(graph[1].driver_connection.full_local_name, "/child/SIGA");
}

#[test]
fn reduced_live_bus_neighbors_promote_global_neighbor_into_bus_member() {
    let mut graph = vec![
        ReducedProjectSubgraphEntry {
            subgraph_code: 1,
            code: 1,
            name: "/BUS".to_string(),
            resolved_connection: ReducedProjectConnection {
                net_code: 0,
                connection_type: ReducedProjectConnectionType::Bus,
                name: "/BUS".to_string(),
                local_name: "BUS".to_string(),
                full_local_name: "/BUS".to_string(),
                sheet_instance_path: String::new(),
                members: vec![ReducedBusMember {
                    net_code: 0,
                    name: "SIG1".to_string(),
                    local_name: "SIG1".to_string(),
                    full_local_name: "/SIG1".to_string(),
                    vector_index: Some(1),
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
                    name: "SIG1".to_string(),
                    local_name: "SIG1".to_string(),
                    full_local_name: "/SIG1".to_string(),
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
            label_links: Vec::new(),
            no_connect_points: Vec::new(),
            hier_sheet_pins: Vec::new(),
            hier_ports: Vec::new(),
            bus_members: Vec::new(),
            bus_items: Vec::new(),
            wire_items: Vec::new(),
            bus_neighbor_links: vec![ReducedProjectBusNeighborLink {
                member: ReducedBusMember {
                    net_code: 0,
                    name: "SIG1".to_string(),
                    local_name: "SIG1".to_string(),
                    full_local_name: "/SIG1".to_string(),
                    vector_index: Some(1),
                    kind: ReducedBusMemberKind::Net,
                    members: Vec::new(),
                },
                subgraph_index: 1,
            }],
            bus_parent_links: Vec::new(),
            bus_parent_indexes: Vec::new(),
            hier_parent_index: None,
            hier_child_indexes: Vec::new(),
        },
        ReducedProjectSubgraphEntry {
            subgraph_code: 2,
            code: 2,
            name: "/PWR".to_string(),
            resolved_connection: ReducedProjectConnection {
                net_code: 0,
                connection_type: ReducedProjectConnectionType::Net,
                name: "/PWR".to_string(),
                local_name: "PWR".to_string(),
                full_local_name: "/PWR".to_string(),
                sheet_instance_path: String::new(),
                members: Vec::new(),
            },
            driver_connection: ReducedProjectConnection {
                net_code: 0,
                connection_type: ReducedProjectConnectionType::Net,
                name: "/PWR".to_string(),
                local_name: "PWR".to_string(),
                full_local_name: "/PWR".to_string(),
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
                    name: "/PWR".to_string(),
                    local_name: "PWR".to_string(),
                    full_local_name: "/PWR".to_string(),
                    sheet_instance_path: String::new(),
                    members: Vec::new(),
                },
                identity: None,
            }],
            class: String::new(),
            netclasses: Default::default(),
            source_items: BTreeMap::new(),
            has_no_connect: false,
            sheet_instance_path: String::new(),
            anchor: PointKey(1, 1),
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
            bus_parent_links: vec![ReducedProjectBusNeighborLink {
                member: ReducedBusMember {
                    net_code: 0,
                    name: "SIG1".to_string(),
                    local_name: "SIG1".to_string(),
                    full_local_name: "/SIG1".to_string(),
                    vector_index: Some(1),
                    kind: ReducedBusMemberKind::Net,
                    members: Vec::new(),
                },
                subgraph_index: 0,
            }],
            bus_parent_indexes: vec![0],
            hier_parent_index: None,
            hier_child_indexes: Vec::new(),
        },
    ];

    let live_subgraphs = build_live_reduced_subgraph_handles(&graph);
    let component = live_subgraphs.iter().cloned().collect::<Vec<_>>();
    let mut stale_members = Vec::new();
    LiveReducedSubgraph::refresh_bus_neighbor_drivers(
        &live_subgraphs,
        &component,
        &mut stale_members,
    );
    LiveReducedSubgraph::replay_stale_bus_members(
        &live_subgraphs,
        &component,
        &mut stale_members,
    );
    apply_live_reduced_driver_connections_from_handles(&mut graph, &live_subgraphs);

    assert_eq!(
        graph[0].resolved_connection.members[0].full_local_name,
        "/PWR"
    );
    assert_eq!(
        graph[0].driver_connection.members[0].full_local_name,
        "/PWR"
    );
}

#[test]
fn reduced_live_bus_neighbors_promote_global_neighbor_without_dirtying_parent_bus() {
    let graph = vec![
        ReducedProjectSubgraphEntry {
            subgraph_code: 1,
            code: 1,
            name: "/BUS".to_string(),
            resolved_connection: ReducedProjectConnection {
                net_code: 0,
                connection_type: ReducedProjectConnectionType::Bus,
                name: "/BUS".to_string(),
                local_name: "BUS".to_string(),
                full_local_name: "/BUS".to_string(),
                sheet_instance_path: String::new(),
                members: vec![ReducedBusMember {
                    net_code: 0,
                    name: "SIG1".to_string(),
                    local_name: "SIG1".to_string(),
                    full_local_name: "/SIG1".to_string(),
                    vector_index: Some(1),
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
                    name: "SIG1".to_string(),
                    local_name: "SIG1".to_string(),
                    full_local_name: "/SIG1".to_string(),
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
            label_links: Vec::new(),
            no_connect_points: Vec::new(),
            hier_sheet_pins: Vec::new(),
            hier_ports: Vec::new(),
            bus_members: Vec::new(),
            bus_items: Vec::new(),
            wire_items: Vec::new(),
            bus_neighbor_links: vec![ReducedProjectBusNeighborLink {
                member: ReducedBusMember {
                    net_code: 0,
                    name: "SIG1".to_string(),
                    local_name: "SIG1".to_string(),
                    full_local_name: "/SIG1".to_string(),
                    vector_index: Some(1),
                    kind: ReducedBusMemberKind::Net,
                    members: Vec::new(),
                },
                subgraph_index: 1,
            }],
            bus_parent_links: Vec::new(),
            bus_parent_indexes: Vec::new(),
            hier_parent_index: None,
            hier_child_indexes: Vec::new(),
        },
        ReducedProjectSubgraphEntry {
            subgraph_code: 2,
            code: 2,
            name: "/PWR".to_string(),
            resolved_connection: ReducedProjectConnection {
                net_code: 0,
                connection_type: ReducedProjectConnectionType::Net,
                name: "/PWR".to_string(),
                local_name: "PWR".to_string(),
                full_local_name: "/PWR".to_string(),
                sheet_instance_path: String::new(),
                members: Vec::new(),
            },
            driver_connection: ReducedProjectConnection {
                net_code: 0,
                connection_type: ReducedProjectConnectionType::Net,
                name: "/PWR".to_string(),
                local_name: "PWR".to_string(),
                full_local_name: "/PWR".to_string(),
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
                    name: "/PWR".to_string(),
                    local_name: "PWR".to_string(),
                    full_local_name: "/PWR".to_string(),
                    sheet_instance_path: String::new(),
                    members: Vec::new(),
                },
                identity: None,
            }],
            class: String::new(),
            netclasses: Default::default(),
            source_items: BTreeMap::new(),
            has_no_connect: false,
            sheet_instance_path: String::new(),
            anchor: PointKey(1, 1),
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
            bus_parent_links: vec![ReducedProjectBusNeighborLink {
                member: ReducedBusMember {
                    net_code: 0,
                    name: "SIG1".to_string(),
                    local_name: "SIG1".to_string(),
                    full_local_name: "/SIG1".to_string(),
                    vector_index: Some(1),
                    kind: ReducedBusMemberKind::Net,
                    members: Vec::new(),
                },
                subgraph_index: 0,
            }],
            bus_parent_indexes: vec![0],
            hier_parent_index: None,
            hier_child_indexes: Vec::new(),
        },
    ];

    let live_subgraphs = build_live_reduced_subgraph_handles(&graph);
    let component = live_subgraphs.iter().cloned().collect::<Vec<_>>();
    live_subgraphs[0].borrow_mut().dirty = false;
    let mut stale_members = Vec::new();
    LiveReducedSubgraph::refresh_bus_neighbor_drivers(
        &live_subgraphs,
        &component,
        &mut stale_members,
    );

    assert!(!live_subgraphs[0].borrow().dirty);
    assert_eq!(stale_members.len(), 1);
    assert_eq!(stale_members[0].borrow().full_local_name, "/PWR");
}

#[test]
fn replay_reduced_live_stale_bus_members_refreshes_neighbor_nets_immediately() {
    let graph = vec![
        ReducedProjectSubgraphEntry {
            subgraph_code: 1,
            code: 1,
            name: "/BUS".to_string(),
            resolved_connection: ReducedProjectConnection {
                net_code: 0,
                connection_type: ReducedProjectConnectionType::Bus,
                name: "/BUS".to_string(),
                local_name: "BUS".to_string(),
                full_local_name: "/BUS".to_string(),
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
                name: "/BUS".to_string(),
                local_name: "BUS".to_string(),
                full_local_name: "/BUS".to_string(),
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
            label_links: Vec::new(),
            no_connect_points: Vec::new(),
            hier_sheet_pins: Vec::new(),
            hier_ports: Vec::new(),
            bus_members: Vec::new(),
            bus_items: Vec::new(),
            wire_items: Vec::new(),
            bus_neighbor_links: vec![ReducedProjectBusNeighborLink {
                member: ReducedBusMember {
                    net_code: 0,
                    name: "OLD1".to_string(),
                    local_name: "OLD1".to_string(),
                    full_local_name: "/OLD1".to_string(),
                    vector_index: Some(1),
                    kind: ReducedBusMemberKind::Net,
                    members: Vec::new(),
                },
                subgraph_index: 1,
            }],
            bus_parent_links: Vec::new(),
            bus_parent_indexes: Vec::new(),
            hier_parent_index: None,
            hier_child_indexes: Vec::new(),
        },
        ReducedProjectSubgraphEntry {
            subgraph_code: 2,
            code: 2,
            name: "/OLD1".to_string(),
            resolved_connection: ReducedProjectConnection {
                net_code: 0,
                connection_type: ReducedProjectConnectionType::Net,
                name: "/OLD1".to_string(),
                local_name: "OLD1".to_string(),
                full_local_name: "/OLD1".to_string(),
                sheet_instance_path: String::new(),
                members: Vec::new(),
            },
            driver_connection: ReducedProjectConnection {
                net_code: 0,
                connection_type: ReducedProjectConnectionType::Net,
                name: "/OLD1".to_string(),
                local_name: "OLD1".to_string(),
                full_local_name: "/OLD1".to_string(),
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
            anchor: PointKey(1, 1),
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
            bus_parent_links: vec![ReducedProjectBusNeighborLink {
                member: ReducedBusMember {
                    net_code: 0,
                    name: "OLD1".to_string(),
                    local_name: "OLD1".to_string(),
                    full_local_name: "/OLD1".to_string(),
                    vector_index: Some(1),
                    kind: ReducedBusMemberKind::Net,
                    members: Vec::new(),
                },
                subgraph_index: 0,
            }],
            bus_parent_indexes: vec![0],
            hier_parent_index: None,
            hier_child_indexes: Vec::new(),
        },
    ];

    let live_subgraphs = build_live_reduced_subgraph_handles(&graph);
    let component = live_subgraphs.iter().cloned().collect::<Vec<_>>();
    let mut stale_members = vec![Rc::new(RefCell::new(crate::connectivity::LiveProjectBusMember::from(
        ReducedBusMember {
            net_code: 0,
            name: "PWR".to_string(),
            local_name: "PWR".to_string(),
            full_local_name: "/PWR".to_string(),
            vector_index: Some(1),
            kind: ReducedBusMemberKind::Net,
            members: Vec::new(),
        },
    )))];

    LiveReducedSubgraph::replay_stale_bus_members(
        &live_subgraphs,
        &component,
        &mut stale_members,
    );

    assert_eq!(
        live_subgraphs[1].borrow().driver_connection.borrow().name,
        "/PWR"
    );
    assert_eq!(
        live_subgraphs[1]
            .borrow()
            .driver_connection
            .borrow()
            .full_local_name,
        "/PWR"
    );
}

#[test]
fn replay_reduced_live_stale_bus_members_refreshes_same_member_neighbors() {
    let member = test_bus_member("PWR", "PWR", "/PWR");
    let mut graph = vec![
        test_net_subgraph(
            1,
            test_bus_connection("/BUS", "BUS", "/BUS", "", vec![member.clone()]),
            Vec::new(),
            "",
        ),
        test_net_subgraph(
            2,
            test_net_connection("/OLD", "OLD", "/OLD", ""),
            Vec::new(),
            "",
        ),
    ];
    graph[0].bus_neighbor_links = vec![ReducedProjectBusNeighborLink {
        member: member.clone(),
        subgraph_index: 1,
    }];
    graph[1].bus_parent_links = vec![ReducedProjectBusNeighborLink {
        member,
        subgraph_index: 0,
    }];
    graph[1].bus_parent_indexes = vec![0];

    let live_subgraphs = build_live_reduced_subgraph_handles(&graph);
    let component = live_subgraphs.iter().cloned().collect::<Vec<_>>();
    let stale_member = live_subgraphs[0]
        .borrow()
        .driver_connection
        .borrow()
        .members[0]
        .clone();
    let mut stale_members = vec![stale_member];

    LiveReducedSubgraph::replay_stale_bus_members(
        &live_subgraphs,
        &component,
        &mut stale_members,
    );
    apply_live_reduced_driver_connections_from_handles(&mut graph, &live_subgraphs);

    assert_eq!(graph[1].driver_connection.full_local_name, "/PWR");
}

#[test]
fn replay_reduced_live_stale_bus_members_match_by_vector_index_before_name() {
    let mut member0 = test_bus_member("SIG0", "SIG0", "/SIG0");
    member0.vector_index = Some(0);
    let mut member1 = test_bus_member("SIG1", "SIG1", "/SIG1");
    member1.vector_index = Some(1);
    let mut graph = vec![
        test_net_subgraph(
            1,
            test_bus_connection("/BUS", "BUS", "/BUS", "", vec![member0, member1.clone()]),
            Vec::new(),
            "",
        ),
        test_net_subgraph(
            2,
            test_net_connection("/OLD", "OLD", "/OLD", ""),
            Vec::new(),
            "",
        ),
    ];
    graph[0].bus_neighbor_links = vec![ReducedProjectBusNeighborLink {
        member: member1.clone(),
        subgraph_index: 1,
    }];
    graph[1].bus_parent_links = vec![ReducedProjectBusNeighborLink {
        member: member1,
        subgraph_index: 0,
    }];
    graph[1].bus_parent_indexes = vec![0];

    let live_subgraphs = build_live_reduced_subgraph_handles(&graph);
    let component = live_subgraphs.iter().cloned().collect::<Vec<_>>();
    let mut stale_members = vec![Rc::new(RefCell::new(crate::connectivity::LiveProjectBusMember::from(
        ReducedBusMember {
            net_code: 0,
            name: "RENAMED1".to_string(),
            local_name: "RENAMED1".to_string(),
            full_local_name: "/RENAMED1".to_string(),
            vector_index: Some(1),
            kind: ReducedBusMemberKind::Net,
            members: Vec::new(),
        },
    )))];

    LiveReducedSubgraph::replay_stale_bus_members(
        &live_subgraphs,
        &component,
        &mut stale_members,
    );
    apply_live_reduced_driver_connections_from_handles(&mut graph, &live_subgraphs);

    assert_eq!(
        graph[0].driver_connection.members[0].full_local_name,
        "/SIG0"
    );
    assert_eq!(
        graph[0].driver_connection.members[1].full_local_name,
        "/RENAMED1"
    );
    assert_eq!(graph[1].driver_connection.full_local_name, "/RENAMED1");
}

#[test]
fn replay_reduced_live_stale_net_member_without_vector_index_skips_bus_update() {
    let mut graph = vec![
        test_net_subgraph(
            1,
            test_bus_connection(
                "/BUS",
                "BUS",
                "/BUS",
                "",
                vec![
                    test_bus_member("SIG0", "SIG0", "/SIG0"),
                    test_bus_member("SIG1", "SIG1", "/SIG1"),
                ],
            ),
            Vec::new(),
            "",
        ),
        test_net_subgraph(
            2,
            test_net_connection("/OLD", "OLD", "/OLD", ""),
            Vec::new(),
            "",
        ),
    ];
    graph[0].bus_neighbor_links = vec![
        ReducedProjectBusNeighborLink {
            member: test_bus_member("SIG0", "SIG0", "/SIG0"),
            subgraph_index: 1,
        },
        ReducedProjectBusNeighborLink {
            member: test_bus_member("SIG1", "SIG1", "/SIG1"),
            subgraph_index: 1,
        },
    ];
    graph[1].bus_parent_links = vec![
        ReducedProjectBusNeighborLink {
            member: test_bus_member("SIG0", "SIG0", "/SIG0"),
            subgraph_index: 0,
        },
        ReducedProjectBusNeighborLink {
            member: test_bus_member("SIG1", "SIG1", "/SIG1"),
            subgraph_index: 0,
        },
    ];
    graph[1].bus_parent_indexes = vec![0];

    let live_subgraphs = build_live_reduced_subgraph_handles(&graph);
    let component = live_subgraphs.iter().cloned().collect::<Vec<_>>();
    let mut stale_members = vec![Rc::new(RefCell::new(crate::connectivity::LiveProjectBusMember::from(
        test_bus_member("RENAMED", "RENAMED", "/RENAMED"),
    )))];

    LiveReducedSubgraph::replay_stale_bus_members(
        &live_subgraphs,
        &component,
        &mut stale_members,
    );
    apply_live_reduced_driver_connections_from_handles(&mut graph, &live_subgraphs);

    assert_eq!(
        graph[0].driver_connection.members[0].full_local_name,
        "/SIG0"
    );
    assert_eq!(
        graph[0].driver_connection.members[1].full_local_name,
        "/SIG1"
    );
    assert_eq!(graph[1].driver_connection.full_local_name, "/OLD");
}

#[test]
fn replay_reduced_live_stale_plain_member_skips_unmatched_bus_member() {
    let mut graph = vec![
        test_net_subgraph(
            1,
            test_bus_connection(
                "/BUS",
                "BUS",
                "/BUS",
                "",
                vec![
                    test_bus_member("SIG0", "SIG0", "/SIG0"),
                    test_bus_member("SIG1", "SIG1", "/SIG1"),
                ],
            ),
            Vec::new(),
            "",
        ),
        test_net_subgraph(
            2,
            test_net_connection("/OLD", "OLD", "/OLD", ""),
            Vec::new(),
            "",
        ),
    ];
    graph[0].bus_neighbor_links = vec![
        ReducedProjectBusNeighborLink {
            member: test_bus_member("SIG0", "SIG0", "/SIG0"),
            subgraph_index: 1,
        },
        ReducedProjectBusNeighborLink {
            member: test_bus_member("SIG1", "SIG1", "/SIG1"),
            subgraph_index: 1,
        },
    ];
    graph[1].bus_parent_links = vec![
        ReducedProjectBusNeighborLink {
            member: test_bus_member("SIG0", "SIG0", "/SIG0"),
            subgraph_index: 0,
        },
        ReducedProjectBusNeighborLink {
            member: test_bus_member("SIG1", "SIG1", "/SIG1"),
            subgraph_index: 0,
        },
    ];
    graph[1].bus_parent_indexes = vec![0];

    let live_subgraphs = build_live_reduced_subgraph_handles(&graph);
    let component = live_subgraphs.iter().cloned().collect::<Vec<_>>();
    let mut stale_members = vec![Rc::new(RefCell::new(crate::connectivity::LiveProjectBusMember::from(
        test_bus_member("RENAMED", "RENAMED", "/RENAMED"),
    )))];

    LiveReducedSubgraph::replay_stale_bus_members(
        &live_subgraphs,
        &component,
        &mut stale_members,
    );
    apply_live_reduced_driver_connections_from_handles(&mut graph, &live_subgraphs);

    assert_eq!(
        graph[0].driver_connection.members[0].full_local_name,
        "/SIG0"
    );
    assert_eq!(
        graph[0].driver_connection.members[1].full_local_name,
        "/SIG1"
    );
    assert_eq!(graph[1].driver_connection.full_local_name, "/OLD");
}

#[test]
fn reduced_live_bus_parent_members_refresh_from_child_driver() {
    let mut graph = vec![
        ReducedProjectSubgraphEntry {
            subgraph_code: 1,
            code: 1,
            name: "/BUS".to_string(),
            resolved_connection: ReducedProjectConnection {
                net_code: 0,
                connection_type: ReducedProjectConnectionType::Bus,
                name: "/BUS".to_string(),
                local_name: "BUS".to_string(),
                full_local_name: "/BUS".to_string(),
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
                name: "/BUS".to_string(),
                local_name: "BUS".to_string(),
                full_local_name: "/BUS".to_string(),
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
            name: "/PWR".to_string(),
            resolved_connection: ReducedProjectConnection {
                net_code: 0,
                connection_type: ReducedProjectConnectionType::Net,
                name: "/PWR".to_string(),
                local_name: "PWR".to_string(),
                full_local_name: "/PWR".to_string(),
                sheet_instance_path: String::new(),
                members: Vec::new(),
            },
            driver_connection: ReducedProjectConnection {
                net_code: 0,
                connection_type: ReducedProjectConnectionType::Net,
                name: "/PWR".to_string(),
                local_name: "PWR".to_string(),
                full_local_name: "/PWR".to_string(),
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
            anchor: PointKey(1, 1),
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
            bus_parent_links: vec![ReducedProjectBusNeighborLink {
                member: ReducedBusMember {
                    net_code: 0,
                    name: "OLD1".to_string(),
                    local_name: "OLD1".to_string(),
                    full_local_name: "/OLD1".to_string(),
                    vector_index: Some(1),
                    kind: ReducedBusMemberKind::Net,
                    members: Vec::new(),
                },
                subgraph_index: 0,
            }],
            bus_parent_indexes: vec![0],
            hier_parent_index: None,
            hier_child_indexes: Vec::new(),
        },
    ];

    let live_subgraphs = build_live_reduced_subgraph_handles(&graph);
    live_subgraphs[0].borrow_mut().dirty = false;
    let component = live_subgraphs.iter().cloned().collect::<Vec<_>>();
    LiveReducedSubgraph::refresh_bus_parent_members(&live_subgraphs, &component);
    apply_live_reduced_driver_connections_from_handles(&mut graph, &live_subgraphs);

    assert_eq!(
        graph[0].resolved_connection.members[0].full_local_name,
        "/PWR"
    );
    assert_eq!(
        graph[0].driver_connection.members[0].full_local_name,
        "/PWR"
    );
    assert!(!live_subgraphs[0].borrow().dirty);
}

#[test]
fn reduced_live_bus_parent_members_use_ranked_primary_child_connection_when_chosen_missing() {
    let mut graph = vec![
        ReducedProjectSubgraphEntry {
            subgraph_code: 1,
            code: 1,
            name: "/BUS".to_string(),
            resolved_connection: ReducedProjectConnection {
                net_code: 0,
                connection_type: ReducedProjectConnectionType::Bus,
                name: "/BUS".to_string(),
                local_name: "BUS".to_string(),
                full_local_name: "/BUS".to_string(),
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
                name: "/BUS".to_string(),
                local_name: "BUS".to_string(),
                full_local_name: "/BUS".to_string(),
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
            chosen_driver_index: None,
            drivers: vec![ReducedProjectStrongDriver {
                kind: ReducedProjectDriverKind::Label,
                priority: crate::connectivity::reduced_hierarchical_label_driver_priority(),
                connection: ReducedProjectConnection {
                    net_code: 0,
                    connection_type: ReducedProjectConnectionType::Net,
                    name: "/PWR".to_string(),
                    local_name: "PWR".to_string(),
                    full_local_name: "/PWR".to_string(),
                    sheet_instance_path: String::new(),
                    members: Vec::new(),
                },
                identity: None,
            }],
            class: String::new(),
            netclasses: Default::default(),
            source_items: BTreeMap::new(),
            has_no_connect: false,
            sheet_instance_path: String::new(),
            anchor: PointKey(1, 1),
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
            bus_parent_links: vec![ReducedProjectBusNeighborLink {
                member: ReducedBusMember {
                    net_code: 0,
                    name: "OLD1".to_string(),
                    local_name: "OLD1".to_string(),
                    full_local_name: "/OLD1".to_string(),
                    vector_index: Some(1),
                    kind: ReducedBusMemberKind::Net,
                    members: Vec::new(),
                },
                subgraph_index: 0,
            }],
            bus_parent_indexes: vec![0],
            hier_parent_index: None,
            hier_child_indexes: Vec::new(),
        },
    ];

    let live_subgraphs = build_live_reduced_subgraph_handles(&graph);
    live_subgraphs[1].borrow_mut().chosen_driver = None;
    let component = live_subgraphs.iter().cloned().collect::<Vec<_>>();
    LiveReducedSubgraph::refresh_bus_parent_members(&live_subgraphs, &component);
    apply_live_reduced_driver_connections_from_handles(&mut graph, &live_subgraphs);

    assert_eq!(
        graph[0].driver_connection.members[0].full_local_name,
        "/PWR"
    );
}

#[test]
fn reduced_live_selected_clean_bus_root_still_propagates_neighbors() {
    let mut graph = vec![
        ReducedProjectSubgraphEntry {
            subgraph_code: 1,
            code: 1,
            name: "/BUS".to_string(),
            resolved_connection: ReducedProjectConnection {
                net_code: 0,
                connection_type: ReducedProjectConnectionType::Bus,
                name: "/BUS".to_string(),
                local_name: "BUS".to_string(),
                full_local_name: "/BUS".to_string(),
                sheet_instance_path: String::new(),
                members: vec![ReducedBusMember {
                    net_code: 0,
                    name: "SIG1".to_string(),
                    local_name: "SIG1".to_string(),
                    full_local_name: "/SIG1".to_string(),
                    vector_index: Some(1),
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
                    name: "SIG1".to_string(),
                    local_name: "SIG1".to_string(),
                    full_local_name: "/SIG1".to_string(),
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
            label_links: Vec::new(),
            no_connect_points: Vec::new(),
            hier_sheet_pins: Vec::new(),
            hier_ports: Vec::new(),
            bus_members: Vec::new(),
            bus_items: Vec::new(),
            wire_items: Vec::new(),
            bus_neighbor_links: vec![ReducedProjectBusNeighborLink {
                member: ReducedBusMember {
                    net_code: 0,
                    name: "SIG1".to_string(),
                    local_name: "SIG1".to_string(),
                    full_local_name: "/SIG1".to_string(),
                    vector_index: Some(1),
                    kind: ReducedBusMemberKind::Net,
                    members: Vec::new(),
                },
                subgraph_index: 1,
            }],
            bus_parent_links: Vec::new(),
            bus_parent_indexes: Vec::new(),
            hier_parent_index: None,
            hier_child_indexes: Vec::new(),
        },
        ReducedProjectSubgraphEntry {
            subgraph_code: 2,
            code: 2,
            name: "/OLD".to_string(),
            resolved_connection: ReducedProjectConnection {
                net_code: 0,
                connection_type: ReducedProjectConnectionType::Net,
                name: "/OLD".to_string(),
                local_name: "OLD".to_string(),
                full_local_name: "/OLD".to_string(),
                sheet_instance_path: String::new(),
                members: Vec::new(),
            },
            driver_connection: ReducedProjectConnection {
                net_code: 0,
                connection_type: ReducedProjectConnectionType::Net,
                name: "/OLD".to_string(),
                local_name: "OLD".to_string(),
                full_local_name: "/OLD".to_string(),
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
            anchor: PointKey(1, 1),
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
            bus_parent_links: vec![ReducedProjectBusNeighborLink {
                member: ReducedBusMember {
                    net_code: 0,
                    name: "SIG1".to_string(),
                    local_name: "SIG1".to_string(),
                    full_local_name: "/SIG1".to_string(),
                    vector_index: Some(1),
                    kind: ReducedBusMemberKind::Net,
                    members: Vec::new(),
                },
                subgraph_index: 0,
            }],
            bus_parent_indexes: vec![0],
            hier_parent_index: None,
            hier_child_indexes: Vec::new(),
        },
    ];

    let live_subgraphs = build_live_reduced_subgraph_handles(&graph);
    live_subgraphs[0].borrow_mut().dirty = false;
    live_subgraphs[1].borrow_mut().dirty = false;
    let global_subgraphs =
        LiveReducedSubgraph::collect_global_subgraph_handles(&live_subgraphs);

    let mut visiting = std::collections::BTreeSet::new();
    let mut stale_members = Vec::new();
    LiveReducedSubgraph::propagate_neighbors_from_selected_start(
        &live_subgraphs[0],
        &live_subgraphs,
        &global_subgraphs,
        &crate::connectivity::LiveHierarchyParentMap::default(),
        false,
        &mut visiting,
        &mut stale_members,
        true,
    );
    apply_live_reduced_driver_connections_from_handles(&mut graph, &live_subgraphs);

    assert_eq!(graph[1].name, "/SIG1");
    assert_eq!(graph[1].resolved_connection.full_local_name, "/SIG1");
    assert_eq!(graph[1].driver_connection.full_local_name, "/SIG1");
    assert!(!live_subgraphs[0].borrow().dirty);
    assert!(!live_subgraphs[1].borrow().dirty);
}

#[test]
fn reduced_live_bus_parent_members_preserve_other_sheet_override() {
    let mut graph = vec![
        ReducedProjectSubgraphEntry {
            subgraph_code: 1,
            code: 1,
            name: "/BUS".to_string(),
            resolved_connection: ReducedProjectConnection {
                net_code: 0,
                connection_type: ReducedProjectConnectionType::Bus,
                name: "/BUS".to_string(),
                local_name: "BUS".to_string(),
                full_local_name: "/BUS".to_string(),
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
                name: "/BUS".to_string(),
                local_name: "BUS".to_string(),
                full_local_name: "/BUS".to_string(),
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
            name: "/PWR".to_string(),
            resolved_connection: ReducedProjectConnection {
                net_code: 0,
                connection_type: ReducedProjectConnectionType::Net,
                name: "/PWR".to_string(),
                local_name: "PWR".to_string(),
                full_local_name: "/PWR".to_string(),
                sheet_instance_path: "different-sheet".to_string(),
                members: Vec::new(),
            },
            driver_connection: ReducedProjectConnection {
                net_code: 0,
                connection_type: ReducedProjectConnectionType::Net,
                name: "/PWR".to_string(),
                local_name: "PWR".to_string(),
                full_local_name: "/PWR".to_string(),
                sheet_instance_path: "different-sheet".to_string(),
                members: Vec::new(),
            },
            chosen_driver_index: None,
            drivers: Vec::new(),
            class: String::new(),
            netclasses: Default::default(),
            source_items: BTreeMap::new(),
            has_no_connect: false,
            sheet_instance_path: String::new(),
            anchor: PointKey(1, 1),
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
            bus_parent_links: vec![ReducedProjectBusNeighborLink {
                member: ReducedBusMember {
                    net_code: 0,
                    name: "OLD1".to_string(),
                    local_name: "OLD1".to_string(),
                    full_local_name: "/OLD1".to_string(),
                    vector_index: Some(1),
                    kind: ReducedBusMemberKind::Net,
                    members: Vec::new(),
                },
                subgraph_index: 0,
            }],
            bus_parent_indexes: vec![0],
            hier_parent_index: None,
            hier_child_indexes: Vec::new(),
        },
    ];

    let live_subgraphs = build_live_reduced_subgraph_handles(&graph);
    let component = live_subgraphs.iter().cloned().collect::<Vec<_>>();
    LiveReducedSubgraph::refresh_bus_parent_members(&live_subgraphs, &component);
    apply_live_reduced_driver_connections_from_handles(&mut graph, &live_subgraphs);

    assert_eq!(
        graph[0].resolved_connection.members[0].full_local_name,
        "/OLD1"
    );
    assert_eq!(
        graph[0].driver_connection.members[0].full_local_name,
        "/OLD1"
    );
}

#[test]
fn reduced_live_multiple_bus_parent_names_refresh_subgraph_names() {
    let connection = ReducedProjectConnection {
        net_code: 0,
        connection_type: ReducedProjectConnectionType::Net,
        name: "/RENAMED1".to_string(),
        local_name: "RENAMED1".to_string(),
        full_local_name: "/RENAMED1".to_string(),
        sheet_instance_path: String::new(),
        members: Vec::new(),
    };
    let mut graph = vec![
        ReducedProjectSubgraphEntry {
            subgraph_code: 1,
            code: 1,
            name: "/BUS_A".to_string(),
            resolved_connection: ReducedProjectConnection {
                net_code: 0,
                connection_type: ReducedProjectConnectionType::Bus,
                name: "/BUS_A".to_string(),
                local_name: "BUS_A".to_string(),
                full_local_name: "/BUS_A".to_string(),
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
                name: "/BUS_A".to_string(),
                local_name: "BUS_A".to_string(),
                full_local_name: "/BUS_A".to_string(),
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
            name: "/BUS_B".to_string(),
            resolved_connection: ReducedProjectConnection {
                net_code: 0,
                connection_type: ReducedProjectConnectionType::Bus,
                name: "/BUS_B".to_string(),
                local_name: "BUS_B".to_string(),
                full_local_name: "/BUS_B".to_string(),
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
                name: "/BUS_B".to_string(),
                local_name: "BUS_B".to_string(),
                full_local_name: "/BUS_B".to_string(),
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
            name: "/RENAMED1".to_string(),
            resolved_connection: connection.clone(),
            driver_connection: connection.clone(),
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
            bus_parent_links: vec![
                ReducedProjectBusNeighborLink {
                    member: ReducedBusMember {
                        net_code: 0,
                        name: "OLD1".to_string(),
                        local_name: "OLD1".to_string(),
                        full_local_name: "/OLD1".to_string(),
                        vector_index: Some(1),
                        kind: ReducedBusMemberKind::Net,
                        members: Vec::new(),
                    },
                    subgraph_index: 0,
                },
                ReducedProjectBusNeighborLink {
                    member: ReducedBusMember {
                        net_code: 0,
                        name: "OLD1".to_string(),
                        local_name: "OLD1".to_string(),
                        full_local_name: "/OLD1".to_string(),
                        vector_index: Some(1),
                        kind: ReducedBusMemberKind::Net,
                        members: Vec::new(),
                    },
                    subgraph_index: 1,
                },
            ],
            bus_parent_indexes: vec![0, 1],
            hier_parent_index: None,
            hier_child_indexes: Vec::new(),
        },
        ReducedProjectSubgraphEntry {
            subgraph_code: 4,
            code: 4,
            name: "/OLD1".to_string(),
            resolved_connection: ReducedProjectConnection {
                net_code: 0,
                connection_type: ReducedProjectConnectionType::Net,
                name: "/OLD1".to_string(),
                local_name: "OLD1".to_string(),
                full_local_name: "/OLD1".to_string(),
                sheet_instance_path: String::new(),
                members: Vec::new(),
            },
            driver_connection: ReducedProjectConnection {
                net_code: 0,
                connection_type: ReducedProjectConnectionType::Net,
                name: "/OLD1".to_string(),
                local_name: "OLD1".to_string(),
                full_local_name: "/OLD1".to_string(),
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
                    name: "/OLD1".to_string(),
                    local_name: "OLD1".to_string(),
                    full_local_name: "/OLD1".to_string(),
                    sheet_instance_path: String::new(),
                    members: Vec::new(),
                },
                driver_connection: ReducedProjectConnection {
                    net_code: 0,
                    connection_type: ReducedProjectConnectionType::Net,
                    name: "/OLD1".to_string(),
                    local_name: "OLD1".to_string(),
                    full_local_name: "/OLD1".to_string(),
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
                kind: LabelKind::Local,
                dangling: false,
                non_endpoint_wire_segment_count: 0,
                connection: ReducedProjectConnection {
                    net_code: 0,
                    connection_type: ReducedProjectConnectionType::Net,
                    name: "/OLD1".to_string(),
                    local_name: "OLD1".to_string(),
                    full_local_name: "/OLD1".to_string(),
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
        },
    ];

    let live_subgraphs = build_live_reduced_subgraph_handles(&graph);
    LiveReducedSubgraph::refresh_multiple_bus_parent_names(&live_subgraphs);
    for handle in &live_subgraphs {
        LiveReducedSubgraph::refresh_post_propagation_item_connections(handle);
    }
    apply_live_reduced_driver_connections_from_handles(&mut graph, &live_subgraphs);

    assert_eq!(
        graph[0].resolved_connection.members[0].full_local_name,
        "/RENAMED1"
    );
    assert_eq!(
        graph[1].resolved_connection.members[0].full_local_name,
        "/RENAMED1"
    );
    assert_eq!(graph[3].name, "/RENAMED1");
    assert_eq!(graph[3].resolved_connection.name, "/RENAMED1");
    assert_eq!(
        graph[3].label_links[0].connection.full_local_name,
        "/RENAMED1"
    );
    assert_eq!(
        graph[3].base_pins[0].connection.full_local_name,
        "/RENAMED1"
    );
}

#[test]
fn reduced_live_bus_link_rematch_preserves_unmatched_parent_for_multi_parent_rename() {
    let stale_member = test_bus_member("STALE", "STALE", "/STALE");
    let old_member = test_bus_member("OLD", "OLD", "/OLD");
    let mut graph = vec![
        test_net_subgraph(
            1,
            test_bus_connection(
                "/BUS_A",
                "BUS_A",
                "/BUS_A",
                "",
                vec![test_bus_member("UNRELATED", "UNRELATED", "/UNRELATED")],
            ),
            Vec::new(),
            "",
        ),
        test_net_subgraph(
            2,
            test_bus_connection("/BUS_B", "BUS_B", "/BUS_B", "", vec![old_member.clone()]),
            Vec::new(),
            "",
        ),
        test_net_subgraph(
            3,
            test_net_connection("/PWR", "PWR", "/PWR", ""),
            Vec::new(),
            "",
        ),
    ];
    graph[0].bus_neighbor_links = vec![ReducedProjectBusNeighborLink {
        member: stale_member.clone(),
        subgraph_index: 2,
    }];
    graph[1].bus_neighbor_links = vec![ReducedProjectBusNeighborLink {
        member: old_member.clone(),
        subgraph_index: 2,
    }];
    graph[2].bus_parent_links = vec![
        ReducedProjectBusNeighborLink {
            member: stale_member,
            subgraph_index: 0,
        },
        ReducedProjectBusNeighborLink {
            member: old_member,
            subgraph_index: 1,
        },
    ];
    graph[2].bus_parent_indexes = vec![0, 1];

    let live_subgraphs = build_live_reduced_subgraph_handles(&graph);
    let component = live_subgraphs.iter().cloned().collect::<Vec<_>>();
    LiveReducedSubgraph::refresh_bus_link_members(&live_subgraphs, &component);
    LiveReducedSubgraph::refresh_multiple_bus_parent_names(&live_subgraphs);
    apply_live_reduced_driver_connections_from_handles(&mut graph, &live_subgraphs);

    assert_eq!(graph[2].bus_parent_links.len(), 2);
    assert_eq!(
        graph[0].driver_connection.members[0].full_local_name,
        "/UNRELATED"
    );
    assert_eq!(
        graph[1].driver_connection.members[0].full_local_name,
        "/PWR"
    );
}

#[test]
fn reduced_live_multiple_bus_parent_names_skip_same_resolved_name_different_sheet_path() {
    let mut graph = vec![
        test_net_subgraph(
            1,
            test_bus_connection(
                "/BUS_A",
                "BUS_A",
                "/BUS_A",
                "",
                vec![test_bus_member("SIG", "SIG", "/SIG")],
            ),
            Vec::new(),
            "",
        ),
        test_net_subgraph(
            2,
            test_bus_connection(
                "/BUS_B",
                "BUS_B",
                "/BUS_B",
                "",
                vec![test_bus_member("SIG", "SIG", "/SIG")],
            ),
            Vec::new(),
            "",
        ),
        test_net_subgraph(
            3,
            test_net_connection("SIG", "SIG", "/child/SIG", "/child"),
            Vec::new(),
            "/child",
        ),
    ];
    graph[2].bus_parent_links = vec![
        ReducedProjectBusNeighborLink {
            member: test_bus_member("SIG", "SIG", "/SIG"),
            subgraph_index: 0,
        },
        ReducedProjectBusNeighborLink {
            member: test_bus_member("SIG", "SIG", "/SIG"),
            subgraph_index: 1,
        },
    ];
    graph[2].bus_parent_indexes = vec![0, 1];

    let live_subgraphs = build_live_reduced_subgraph_handles(&graph);
    LiveReducedSubgraph::refresh_multiple_bus_parent_names(&live_subgraphs);
    apply_live_reduced_driver_connections_from_handles(&mut graph, &live_subgraphs);

    assert_eq!(graph[0].driver_connection.members[0].name, "SIG");
    assert_eq!(
        graph[0].driver_connection.members[0].full_local_name,
        "/SIG"
    );
    assert_eq!(graph[1].driver_connection.members[0].name, "SIG");
    assert_eq!(
        graph[1].driver_connection.members[0].full_local_name,
        "/SIG"
    );
}

#[test]
fn reduced_live_multiple_bus_parent_names_recaches_local_name_bucket() {
    let member = test_bus_member("OLD", "OLD", "/same/OLD");
    let mut graph = vec![
        test_net_subgraph(
            1,
            test_bus_connection("/BUS_A", "BUS_A", "/BUS_A", "", vec![member.clone()]),
            Vec::new(),
            "",
        ),
        test_net_subgraph(
            2,
            test_bus_connection("/BUS_B", "BUS_B", "/BUS_B", "", vec![member.clone()]),
            Vec::new(),
            "",
        ),
        test_net_subgraph(
            3,
            test_net_connection("PWR_ALT", "PWR_ALT", "/same/PWR_ALT", "/same"),
            Vec::new(),
            "/same",
        ),
        test_net_subgraph(
            4,
            test_net_connection("OLD", "OLD", "/same/OLD", "/same"),
            Vec::new(),
            "/same",
        ),
    ];
    graph[2].bus_parent_links = vec![
        ReducedProjectBusNeighborLink {
            member: member.clone(),
            subgraph_index: 0,
        },
        ReducedProjectBusNeighborLink {
            member: member.clone(),
            subgraph_index: 1,
        },
    ];
    graph[2].bus_parent_indexes = vec![0, 1];

    let live_subgraphs = build_live_reduced_subgraph_handles(&graph);
    LiveReducedSubgraph::refresh_multiple_bus_parent_names(&live_subgraphs);
    assert_eq!(
        live_subgraphs[3].borrow().driver_connection.borrow().name,
        "PWR_ALT"
    );
    apply_live_reduced_driver_connections_from_handles(&mut graph, &live_subgraphs);

    assert_eq!(graph[3].name, "PWR_ALT");
    assert_eq!(graph[3].driver_connection.name, "PWR_ALT");
    assert_eq!(graph[3].driver_connection.full_local_name, "/same/PWR_ALT");
}

#[test]
fn reduced_live_multiple_bus_parent_names_recaches_ranked_primary_name_when_chosen_missing() {
    let member = test_bus_member("OLD", "OLD", "/same/OLD");
    let mut graph = vec![
        test_net_subgraph(
            1,
            test_bus_connection(
                "/BUS_A",
                "BUS_A",
                "/BUS_A",
                "",
                vec![test_bus_member("PWR_ALT", "PWR_ALT", "/same/PWR_ALT")],
            ),
            Vec::new(),
            "",
        ),
        test_net_subgraph(
            2,
            test_bus_connection("/BUS_B", "BUS_B", "/BUS_B", "", vec![member.clone()]),
            Vec::new(),
            "",
        ),
        test_net_subgraph(
            3,
            test_net_connection("/same/STALE", "STALE", "/same/STALE", "/same"),
            vec![ReducedProjectStrongDriver {
                kind: ReducedProjectDriverKind::Label,
                priority: crate::connectivity::reduced_hierarchical_label_driver_priority(),
                connection: test_net_connection("PWR_ALT", "PWR_ALT", "/same/PWR_ALT", "/same"),
                identity: None,
            }],
            "/same",
        ),
        test_net_subgraph(
            4,
            test_net_connection("OLD", "OLD", "/same/OLD", "/same"),
            Vec::new(),
            "/same",
        ),
    ];
    graph[2].bus_parent_links = vec![
        ReducedProjectBusNeighborLink {
            member: member.clone(),
            subgraph_index: 0,
        },
        ReducedProjectBusNeighborLink {
            member: member.clone(),
            subgraph_index: 1,
        },
    ];
    graph[2].bus_parent_indexes = vec![0, 1];

    let live_subgraphs = build_live_reduced_subgraph_handles(&graph);
    live_subgraphs[2].borrow_mut().chosen_driver = None;
    LiveReducedSubgraph::refresh_multiple_bus_parent_names(&live_subgraphs);
    apply_live_reduced_driver_connections_from_handles(&mut graph, &live_subgraphs);

    assert_eq!(graph[3].name, "PWR_ALT");
    assert_eq!(graph[3].driver_connection.name, "PWR_ALT");
    assert_eq!(graph[3].driver_connection.full_local_name, "/same/PWR_ALT");
}

#[test]
fn reduced_hierarchy_driver_chain_uses_best_driver() {
    let mut graph = vec![
        ReducedProjectSubgraphEntry {
            subgraph_code: 1,
            code: 1,
            name: "/ROOT_SIG".to_string(),
            resolved_connection: ReducedProjectConnection {
                net_code: 0,
                connection_type: ReducedProjectConnectionType::Net,
                name: "/ROOT_SIG".to_string(),
                local_name: "ROOT_SIG".to_string(),
                full_local_name: "/ROOT_SIG".to_string(),
                sheet_instance_path: String::new(),
                members: Vec::new(),
            },
            driver_connection: ReducedProjectConnection {
                net_code: 0,
                connection_type: ReducedProjectConnectionType::Net,
                name: "/ROOT_SIG".to_string(),
                local_name: "ROOT_SIG".to_string(),
                full_local_name: "/ROOT_SIG".to_string(),
                sheet_instance_path: String::new(),
                members: Vec::new(),
            },
            chosen_driver_index: None,
            drivers: vec![ReducedProjectStrongDriver {
                kind: ReducedProjectDriverKind::Label,
                priority: 4,
                connection: ReducedProjectConnection {
                    net_code: 0,
                    connection_type: ReducedProjectConnectionType::Net,
                    name: "/ROOT_SIG".to_string(),
                    local_name: "ROOT_SIG".to_string(),
                    full_local_name: "/ROOT_SIG".to_string(),
                    sheet_instance_path: String::new(),
                    members: Vec::new(),
                },
                identity: None,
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
            label_links: Vec::new(),
            no_connect_points: Vec::new(),
            hier_sheet_pins: vec![ReducedHierSheetPinLink {
                schematic_path: std::path::PathBuf::from("root.kicad_sch"),
                at: PointKey(0, 0),
                child_sheet_uuid: Some("child-sheet".to_string()),
                connection: ReducedProjectConnection {
                    net_code: 0,
                    connection_type: ReducedProjectConnectionType::Net,
                    name: "/ROOT_SIG".to_string(),
                    local_name: "ROOT_SIG".to_string(),
                    full_local_name: "/ROOT_SIG".to_string(),
                    sheet_instance_path: String::new(),
                    members: Vec::new(),
                },
            }],
            hier_ports: Vec::new(),
            bus_members: Vec::new(),
            bus_items: Vec::new(),
            wire_items: Vec::new(),
            bus_neighbor_links: Vec::new(),
            bus_parent_links: Vec::new(),
            bus_parent_indexes: Vec::new(),
            hier_parent_index: None,
            hier_child_indexes: vec![1],
        },
        ReducedProjectSubgraphEntry {
            subgraph_code: 2,
            code: 2,
            name: "/Child/GLOBAL_SIG".to_string(),
            resolved_connection: ReducedProjectConnection {
                net_code: 0,
                connection_type: ReducedProjectConnectionType::Net,
                name: "/Child/GLOBAL_SIG".to_string(),
                local_name: "GLOBAL_SIG".to_string(),
                full_local_name: "/Child/GLOBAL_SIG".to_string(),
                sheet_instance_path: "/child".to_string(),
                members: Vec::new(),
            },
            driver_connection: ReducedProjectConnection {
                net_code: 0,
                connection_type: ReducedProjectConnectionType::Net,
                name: "/Child/GLOBAL_SIG".to_string(),
                local_name: "GLOBAL_SIG".to_string(),
                full_local_name: "/Child/GLOBAL_SIG".to_string(),
                sheet_instance_path: "/child".to_string(),
                members: Vec::new(),
            },
            chosen_driver_index: None,
            drivers: vec![ReducedProjectStrongDriver {
                kind: ReducedProjectDriverKind::PowerPin,
                priority: 6,
                connection: ReducedProjectConnection {
                    net_code: 0,
                    connection_type: ReducedProjectConnectionType::Net,
                    name: "/Child/GLOBAL_SIG".to_string(),
                    local_name: "GLOBAL_SIG".to_string(),
                    full_local_name: "/Child/GLOBAL_SIG".to_string(),
                    sheet_instance_path: "/child".to_string(),
                    members: Vec::new(),
                },
                identity: None,
            }],
            class: String::new(),
            netclasses: Default::default(),
            source_items: BTreeMap::new(),
            has_no_connect: false,
            sheet_instance_path: "/child".to_string(),
            anchor: PointKey(0, 0),
            points: Vec::new(),
            nodes: Vec::new(),
            base_pins: Vec::new(),
            label_links: Vec::new(),
            no_connect_points: Vec::new(),
            hier_sheet_pins: Vec::new(),
            hier_ports: vec![ReducedHierPortLink {
                schematic_path: std::path::PathBuf::from("root.kicad_sch"),
                at: PointKey(0, 0),
                connection: ReducedProjectConnection {
                    net_code: 0,
                    connection_type: ReducedProjectConnectionType::Net,
                    name: "/Child/GLOBAL_SIG".to_string(),
                    local_name: "ROOT_SIG".to_string(),
                    full_local_name: "/Child/GLOBAL_SIG".to_string(),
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
            hier_parent_index: Some(0),
            hier_child_indexes: Vec::new(),
        },
    ];

    refresh_reduced_live_graph_propagation(&mut graph);

    assert_eq!(graph[0].name, "/Child/GLOBAL_SIG");
    assert_eq!(graph[1].name, "/Child/GLOBAL_SIG");
    assert_eq!(
        graph[0].driver_connection.full_local_name,
        "/Child/GLOBAL_SIG"
    );
}

#[test]
fn reduced_hierarchy_descent_skips_child_without_strong_driver() {
    let mut graph = vec![
        test_net_subgraph(
            1,
            test_net_connection("/ROOT_SIG", "ROOT_SIG", "/ROOT_SIG", ""),
            vec![ReducedProjectStrongDriver {
                kind: ReducedProjectDriverKind::Label,
                priority: crate::connectivity::reduced_local_label_driver_priority(),
                connection: test_net_connection("/ROOT_SIG", "ROOT_SIG", "/ROOT_SIG", ""),
                identity: None,
            }],
            "",
        ),
        test_net_subgraph(
            2,
            test_net_connection("/CHILD_SIG", "CHILD_SIG", "/child/CHILD_SIG", "/child"),
            Vec::new(),
            "/child",
        ),
    ];
    graph[0].hier_child_indexes = vec![1];
    graph[0].hier_sheet_pins = vec![ReducedHierSheetPinLink {
        schematic_path: std::path::PathBuf::from("root.kicad_sch"),
        at: PointKey(0, 0),
        child_sheet_uuid: Some("child-sheet".to_string()),
        connection: test_net_connection("/ROOT_SIG", "ROOT_SIG", "/ROOT_SIG", ""),
    }];
    graph[1].hier_parent_index = Some(0);
    graph[1].hier_ports = vec![ReducedHierPortLink {
        schematic_path: std::path::PathBuf::from("child.kicad_sch"),
        at: PointKey(0, 0),
        connection: test_net_connection(
            "/child/ROOT_SIG",
            "ROOT_SIG",
            "/child/ROOT_SIG",
            "/child",
        ),
    }];

    let handles = build_live_reduced_subgraph_handles(&graph);
    let mut component =
        LiveReducedSubgraph::collect_propagation_component_handles(&handles[0], &handles, &crate::connectivity::LiveHierarchyParentMap::default())
            .into_iter()
            .map(|handle| handle.borrow().source_index)
            .collect::<Vec<_>>();
    component.sort_unstable();

    assert_eq!(component, vec![0]);
}

#[test]
fn reduced_hierarchy_descent_requires_child_hier_ports() {
    let mut graph = vec![
        test_net_subgraph(
            1,
            test_net_connection("/ROOT_SIG", "ROOT_SIG", "/ROOT_SIG", ""),
            vec![ReducedProjectStrongDriver {
                kind: ReducedProjectDriverKind::Label,
                priority: crate::connectivity::reduced_local_label_driver_priority(),
                connection: test_net_connection("/ROOT_SIG", "ROOT_SIG", "/ROOT_SIG", ""),
                identity: None,
            }],
            "",
        ),
        test_net_subgraph(
            2,
            test_net_connection("/child/ROOT_SIG", "ROOT_SIG", "/child/ROOT_SIG", "/child"),
            vec![ReducedProjectStrongDriver {
                kind: ReducedProjectDriverKind::Label,
                priority: crate::connectivity::reduced_hierarchical_label_driver_priority(),
                connection: test_net_connection(
                    "/child/ROOT_SIG",
                    "ROOT_SIG",
                    "/child/ROOT_SIG",
                    "/child",
                ),
                identity: None,
            }],
            "/child",
        ),
    ];
    graph[0].hier_child_indexes = vec![1];
    graph[0].hier_sheet_pins = vec![ReducedHierSheetPinLink {
        schematic_path: std::path::PathBuf::from("root.kicad_sch"),
        at: PointKey(0, 0),
        child_sheet_uuid: Some("child-sheet".to_string()),
        connection: test_net_connection("/ROOT_SIG", "ROOT_SIG", "/ROOT_SIG", ""),
    }];
    graph[1].hier_parent_index = Some(0);

    let handles = build_live_reduced_subgraph_handles(&graph);
    let mut component =
        LiveReducedSubgraph::collect_propagation_component_handles(&handles[0], &handles, &crate::connectivity::LiveHierarchyParentMap::default())
            .into_iter()
            .map(|handle| handle.borrow().source_index)
            .collect::<Vec<_>>();
    component.sort_unstable();

    assert_eq!(component, vec![0]);
}

#[test]
fn reduced_hierarchy_descent_keeps_matching_child_even_when_driver_connection_type_differs() {
    let mut graph = vec![
        test_net_subgraph(
            1,
            test_net_connection("/ROOT_SIG", "ROOT_SIG", "/ROOT_SIG", ""),
            vec![ReducedProjectStrongDriver {
                kind: ReducedProjectDriverKind::Label,
                priority: crate::connectivity::reduced_local_label_driver_priority(),
                connection: test_net_connection("/ROOT_SIG", "ROOT_SIG", "/ROOT_SIG", ""),
                identity: None,
            }],
            "",
        ),
        test_net_subgraph(
            2,
            test_bus_connection(
                "/child/BUS",
                "BUS",
                "/child/BUS",
                "/child",
                vec![test_bus_member("ROOT_SIG", "ROOT_SIG", "/child/ROOT_SIG")],
            ),
            vec![ReducedProjectStrongDriver {
                kind: ReducedProjectDriverKind::Label,
                priority: crate::connectivity::reduced_hierarchical_label_driver_priority(),
                connection: test_bus_connection(
                    "/child/BUS",
                    "BUS",
                    "/child/BUS",
                    "/child",
                    vec![test_bus_member("ROOT_SIG", "ROOT_SIG", "/child/ROOT_SIG")],
                ),
                identity: None,
            }],
            "/child",
        ),
    ];
    graph[0].hier_child_indexes = vec![1];
    graph[0].hier_sheet_pins = vec![ReducedHierSheetPinLink {
        schematic_path: std::path::PathBuf::from("root.kicad_sch"),
        at: PointKey(0, 0),
        child_sheet_uuid: Some("child-sheet".to_string()),
        connection: test_net_connection("/ROOT_SIG", "ROOT_SIG", "/ROOT_SIG", ""),
    }];
    graph[1].hier_parent_index = Some(0);
    graph[1].hier_ports = vec![ReducedHierPortLink {
        schematic_path: std::path::PathBuf::from("child.kicad_sch"),
        at: PointKey(0, 0),
        connection: test_net_connection(
            "/child/ROOT_SIG",
            "ROOT_SIG",
            "/child/ROOT_SIG",
            "/child",
        ),
    }];

    let handles = build_live_reduced_subgraph_handles(&graph);
    let mut component =
        LiveReducedSubgraph::collect_propagation_component_handles(&handles[0], &handles, &crate::connectivity::LiveHierarchyParentMap::default())
            .into_iter()
            .map(|handle| handle.borrow().source_index)
            .collect::<Vec<_>>();
    component.sort_unstable();

    assert_eq!(component, vec![0, 1]);
}

#[test]
fn reduced_hierarchy_descent_uses_driver_name_even_when_port_item_type_differs() {
    let mut graph = vec![
        test_net_subgraph(
            1,
            test_net_connection("/ROOT_SIG", "ROOT_SIG", "/ROOT_SIG", ""),
            vec![ReducedProjectStrongDriver {
                kind: ReducedProjectDriverKind::Label,
                priority: crate::connectivity::reduced_local_label_driver_priority(),
                connection: test_net_connection("/ROOT_SIG", "ROOT_SIG", "/ROOT_SIG", ""),
                identity: None,
            }],
            "",
        ),
        test_net_subgraph(
            2,
            test_net_connection("/child/ROOT_SIG", "ROOT_SIG", "/child/ROOT_SIG", "/child"),
            vec![ReducedProjectStrongDriver {
                kind: ReducedProjectDriverKind::Label,
                priority: crate::connectivity::reduced_hierarchical_label_driver_priority(),
                connection: test_net_connection(
                    "/child/ROOT_SIG",
                    "ROOT_SIG",
                    "/child/ROOT_SIG",
                    "/child",
                ),
                identity: None,
            }],
            "/child",
        ),
    ];
    graph[0].hier_child_indexes = vec![1];
    graph[0].hier_sheet_pins = vec![ReducedHierSheetPinLink {
        schematic_path: std::path::PathBuf::from("root.kicad_sch"),
        at: PointKey(0, 0),
        child_sheet_uuid: Some("child-sheet".to_string()),
        connection: test_net_connection("/ROOT_SIG", "ROOT_SIG", "/ROOT_SIG", ""),
    }];
    graph[1].hier_parent_index = Some(0);
    graph[1].hier_ports = vec![ReducedHierPortLink {
        schematic_path: std::path::PathBuf::from("child.kicad_sch"),
        at: PointKey(0, 0),
        connection: test_bus_connection(
            "/child/BUS",
            "ROOT_SIG",
            "/child/BUS",
            "/child",
            vec![test_bus_member("ROOT_SIG", "ROOT_SIG", "/child/ROOT_SIG")],
        ),
    }];

    let handles = build_live_reduced_subgraph_handles(&graph);
    let mut component =
        LiveReducedSubgraph::collect_propagation_component_handles(&handles[0], &handles, &crate::connectivity::LiveHierarchyParentMap::default())
            .into_iter()
            .map(|handle| handle.borrow().source_index)
            .collect::<Vec<_>>();
    component.sort_unstable();

    assert_eq!(component, vec![0, 1]);
}

#[test]
fn reduced_hierarchy_visit_rechecks_current_driver_names() {
    let mut graph = vec![
        test_net_subgraph(
            1,
            test_net_connection("/ROOT_SIG", "ROOT_SIG", "/ROOT_SIG", ""),
            vec![ReducedProjectStrongDriver {
                kind: ReducedProjectDriverKind::Label,
                priority: crate::connectivity::reduced_local_label_driver_priority(),
                connection: test_net_connection("/ROOT_SIG", "ROOT_SIG", "/ROOT_SIG", ""),
                identity: None,
            }],
            "",
        ),
        test_net_subgraph(
            2,
            test_net_connection("/child/ROOT_SIG", "ROOT_SIG", "/child/ROOT_SIG", "/child"),
            vec![ReducedProjectStrongDriver {
                kind: ReducedProjectDriverKind::Label,
                priority: crate::connectivity::reduced_hierarchical_label_driver_priority(),
                connection: test_net_connection(
                    "/child/ROOT_SIG",
                    "ROOT_SIG",
                    "/child/ROOT_SIG",
                    "/child",
                ),
                identity: None,
            }],
            "/child",
        ),
    ];
    graph[0].hier_child_indexes = vec![1];
    graph[0].hier_sheet_pins = vec![ReducedHierSheetPinLink {
        schematic_path: std::path::PathBuf::from("root.kicad_sch"),
        at: PointKey(0, 0),
        child_sheet_uuid: Some("child-sheet".to_string()),
        connection: test_net_connection("/ROOT_SIG", "ROOT_SIG", "/ROOT_SIG", ""),
    }];
    graph[1].hier_parent_index = Some(0);
    graph[1].hier_ports = vec![ReducedHierPortLink {
        schematic_path: std::path::PathBuf::from("child.kicad_sch"),
        at: PointKey(0, 0),
        connection: test_net_connection(
            "/child/ROOT_SIG",
            "ROOT_SIG",
            "/child/ROOT_SIG",
            "/child",
        ),
    }];

    let handles = build_live_reduced_subgraph_handles(&graph);
    handles[1].borrow_mut().hier_ports[0]
        .borrow_mut()
        .shown_text_local_name = "OTHER".to_string();

    let parent_component =
        LiveReducedSubgraph::collect_propagation_component_handles(&handles[0], &handles, &crate::connectivity::LiveHierarchyParentMap::default())
            .into_iter()
            .map(|handle| handle.borrow().source_index)
            .collect::<Vec<_>>();
    let child_component =
        LiveReducedSubgraph::collect_propagation_component_handles(&handles[1], &handles, &crate::connectivity::LiveHierarchyParentMap::default())
            .into_iter()
            .map(|handle| handle.borrow().source_index)
            .collect::<Vec<_>>();

    assert_eq!(parent_component, vec![0]);
    assert_eq!(child_component, vec![1]);
}

#[test]
fn reduced_hierarchy_parent_visit_requires_matching_connection_type() {
    let mut graph = vec![
        test_net_subgraph(
            1,
            test_bus_connection(
                "/BUS",
                "BUS",
                "/BUS",
                "",
                vec![test_bus_member("SIG0", "SIG0", "/SIG0")],
            ),
            Vec::new(),
            "",
        ),
        test_net_subgraph(
            2,
            test_net_connection("/child/SIG0", "SIG0", "/child/SIG0", "/child"),
            vec![ReducedProjectStrongDriver {
                kind: ReducedProjectDriverKind::Label,
                priority: crate::connectivity::reduced_hierarchical_label_driver_priority(),
                connection: test_net_connection("/child/SIG0", "SIG0", "/child/SIG0", "/child"),
                identity: None,
            }],
            "/child",
        ),
    ];
    graph[0].hier_child_indexes = vec![1];
    graph[0].hier_sheet_pins = vec![ReducedHierSheetPinLink {
        schematic_path: std::path::PathBuf::from("root.kicad_sch"),
        at: PointKey(0, 0),
        child_sheet_uuid: Some("child-sheet".to_string()),
        connection: test_net_connection("/SIG0", "SIG0", "/SIG0", ""),
    }];
    graph[1].hier_parent_index = Some(0);
    graph[1].hier_ports = vec![ReducedHierPortLink {
        schematic_path: std::path::PathBuf::from("child.kicad_sch"),
        at: PointKey(0, 0),
        connection: test_net_connection("/child/SIG0", "SIG0", "/child/SIG0", "/child"),
    }];

    let handles = build_live_reduced_subgraph_handles(&graph);
    let mut component =
        LiveReducedSubgraph::collect_propagation_component_handles(&handles[1], &handles, &crate::connectivity::LiveHierarchyParentMap::default())
            .into_iter()
            .map(|handle| handle.borrow().source_index)
            .collect::<Vec<_>>();
    component.sort_unstable();

    assert_eq!(component, vec![1]);
}

#[test]
fn reduced_hierarchy_parent_visit_requires_parent_hier_pins() {
    let mut graph = vec![
        test_net_subgraph(
            1,
            test_net_connection("/ROOT_SIG", "ROOT_SIG", "/ROOT_SIG", ""),
            vec![ReducedProjectStrongDriver {
                kind: ReducedProjectDriverKind::Label,
                priority: crate::connectivity::reduced_local_label_driver_priority(),
                connection: test_net_connection("/ROOT_SIG", "ROOT_SIG", "/ROOT_SIG", ""),
                identity: None,
            }],
            "",
        ),
        test_net_subgraph(
            2,
            test_net_connection("/child/ROOT_SIG", "ROOT_SIG", "/child/ROOT_SIG", "/child"),
            vec![ReducedProjectStrongDriver {
                kind: ReducedProjectDriverKind::Label,
                priority: crate::connectivity::reduced_hierarchical_label_driver_priority(),
                connection: test_net_connection(
                    "/child/ROOT_SIG",
                    "ROOT_SIG",
                    "/child/ROOT_SIG",
                    "/child",
                ),
                identity: None,
            }],
            "/child",
        ),
    ];
    graph[0].hier_child_indexes = vec![1];
    graph[1].hier_parent_index = Some(0);
    graph[1].hier_ports = vec![ReducedHierPortLink {
        schematic_path: std::path::PathBuf::from("child.kicad_sch"),
        at: PointKey(0, 0),
        connection: test_net_connection(
            "/child/ROOT_SIG",
            "ROOT_SIG",
            "/child/ROOT_SIG",
            "/child",
        ),
    }];

    let handles = build_live_reduced_subgraph_handles(&graph);
    let mut component =
        LiveReducedSubgraph::collect_propagation_component_handles(&handles[1], &handles, &crate::connectivity::LiveHierarchyParentMap::default())
            .into_iter()
            .map(|handle| handle.borrow().source_index)
            .collect::<Vec<_>>();
    component.sort_unstable();

    assert_eq!(component, vec![1]);
}

#[test]
fn reduced_hierarchy_invalid_parent_does_not_skip_child_descent() {
    let mut graph = vec![
        test_net_subgraph(
            1,
            test_net_connection("/PARENT_SIG", "PARENT_SIG", "/PARENT_SIG", ""),
            vec![ReducedProjectStrongDriver {
                kind: ReducedProjectDriverKind::Label,
                priority: crate::connectivity::reduced_local_label_driver_priority(),
                connection: test_net_connection("/PARENT_SIG", "PARENT_SIG", "/PARENT_SIG", ""),
                identity: None,
            }],
            "",
        ),
        test_net_subgraph(
            2,
            test_net_connection("/mid/SIG", "SIG", "/mid/SIG", "/mid"),
            vec![ReducedProjectStrongDriver {
                kind: ReducedProjectDriverKind::Label,
                priority: crate::connectivity::reduced_hierarchical_label_driver_priority(),
                connection: test_net_connection("/mid/SIG", "SIG", "/mid/SIG", "/mid"),
                identity: None,
            }],
            "/mid",
        ),
        test_net_subgraph(
            3,
            test_net_connection("/mid/child/SIG", "SIG", "/mid/child/SIG", "/mid/child"),
            vec![ReducedProjectStrongDriver {
                kind: ReducedProjectDriverKind::Label,
                priority: crate::connectivity::reduced_hierarchical_label_driver_priority(),
                connection: test_net_connection(
                    "/mid/child/SIG",
                    "SIG",
                    "/mid/child/SIG",
                    "/mid/child",
                ),
                identity: None,
            }],
            "/mid/child",
        ),
    ];
    graph[1].hier_parent_index = Some(0);
    graph[1].hier_ports = vec![ReducedHierPortLink {
        schematic_path: std::path::PathBuf::from("mid.kicad_sch"),
        at: PointKey(0, 0),
        connection: test_net_connection(
            "/mid/PARENT_SIG",
            "PARENT_SIG",
            "/mid/PARENT_SIG",
            "/mid",
        ),
    }];
    graph[1].hier_child_indexes = vec![2];
    graph[1].hier_sheet_pins = vec![ReducedHierSheetPinLink {
        schematic_path: std::path::PathBuf::from("mid.kicad_sch"),
        at: PointKey(10, 0),
        child_sheet_uuid: Some("child-sheet".to_string()),
        connection: test_net_connection("/mid/SIG", "SIG", "/mid/SIG", "/mid"),
    }];
    graph[2].hier_parent_index = Some(1);
    graph[2].hier_ports = vec![ReducedHierPortLink {
        schematic_path: std::path::PathBuf::from("child.kicad_sch"),
        at: PointKey(0, 0),
        connection: test_net_connection(
            "/mid/child/SIG",
            "SIG",
            "/mid/child/SIG",
            "/mid/child",
        ),
    }];

    let handles = build_live_reduced_subgraph_handles(&graph);
    let mut component =
        LiveReducedSubgraph::collect_propagation_component_handles(&handles[1], &handles, &crate::connectivity::LiveHierarchyParentMap::default())
            .into_iter()
            .map(|handle| handle.borrow().source_index)
            .collect::<Vec<_>>();
    component.sort_unstable();

    assert_eq!(component, vec![1, 2]);
}

#[test]
fn dynamic_power_hierarchy_preserves_text_driver_names_after_propagation() {
    let root_path =
        crate::test_support::upstream_fixture("ERC_dynamic_power_symbol_test.kicad_sch");
    let loaded = load_schematic_tree(&root_path).expect("load tree");
    let project = SchematicProject::from_load_result(loaded);
    let graph = project.reduced_project_net_graph(false);
    let child_gnd_subgraphs = graph
        .subgraphs
        .iter()
        .filter(|subgraph| !subgraph.sheet_instance_path.is_empty() && subgraph.name == "GND")
        .collect::<Vec<_>>();

    assert_eq!(child_gnd_subgraphs.len(), 3);
    for subgraph in child_gnd_subgraphs {
        assert!(
            subgraph.drivers.iter().any(|driver| {
                driver.kind == ReducedProjectDriverKind::Label
                    && driver.connection.name == "GND"
                    && driver.connection.local_name == "REF_NODE"
            }),
            "hierarchical-label driver should keep shown text after GND propagation: {subgraph:?}"
        );
        assert!(
            !subgraph.drivers.iter().any(|driver| {
                driver.kind == ReducedProjectDriverKind::Label
                    && driver.connection.local_name == "GND"
            }),
            "text driver local name should not be overwritten by propagated net name: {subgraph:?}"
        );
    }
}

#[test]
fn dynamic_power_live_hierarchy_preserves_text_driver_names_after_propagation() {
    let root_path =
        crate::test_support::upstream_fixture("ERC_dynamic_power_symbol_test.kicad_sch");
    let loaded = load_schematic_tree(&root_path).expect("load tree");
    let project = SchematicProject::from_load_result(loaded);
    let graph = project.reduced_project_net_graph(false);
    let child_gnd_subgraphs = graph
        .live_subgraphs
        .iter()
        .filter(|subgraph| {
            let subgraph = subgraph.borrow();
            !subgraph.sheet_instance_path.is_empty()
                && subgraph.driver_connection.borrow().name == "GND"
        })
        .cloned()
        .collect::<Vec<_>>();

    assert_eq!(child_gnd_subgraphs.len(), 3);
    for subgraph in child_gnd_subgraphs {
        let subgraph = subgraph.borrow();
        assert!(
            subgraph.drivers.iter().any(|driver| {
                let driver = driver.borrow().snapshot();
                driver.kind == ReducedProjectDriverKind::Label
                    && driver.connection.name == "GND"
                    && driver.connection.local_name == "REF_NODE"
            }),
            "live hierarchical-label driver snapshot should keep shown text after GND propagation: {subgraph:?}"
        );
    }
}

#[test]
fn reduced_live_hierarchy_deferral_keeps_dirty_for_forced_pass() {
    let connection = test_net_connection("/SIG", "SIG", "/SIG", "");
    let mut graph = vec![test_net_subgraph(1, connection.clone(), Vec::new(), "")];
    graph[0].hier_sheet_pins = vec![ReducedHierSheetPinLink {
        schematic_path: std::path::PathBuf::from("root.kicad_sch"),
        at: PointKey(0, 0),
        child_sheet_uuid: Some("child".to_string()),
        connection: connection.clone(),
    }];
    graph[0].hier_ports = vec![ReducedHierPortLink {
        schematic_path: std::path::PathBuf::from("root.kicad_sch"),
        at: PointKey(1, 0),
        connection,
    }];

    let live_subgraphs = build_live_reduced_subgraph_handles(&graph);
    let mut stale_members = Vec::new();
    LiveReducedSubgraph::propagate_hierarchy_chain(
        &live_subgraphs[0],
        &live_subgraphs,
        &LiveReducedSubgraph::collect_global_subgraph_handles(&live_subgraphs),
        &crate::connectivity::LiveHierarchyParentMap::default(),
        false,
        &mut stale_members,
    );

    assert!(live_subgraphs[0].borrow().dirty);

    LiveReducedSubgraph::propagate_hierarchy_chain(
        &live_subgraphs[0],
        &live_subgraphs,
        &LiveReducedSubgraph::collect_global_subgraph_handles(&live_subgraphs),
        &crate::connectivity::LiveHierarchyParentMap::default(),
        true,
        &mut stale_members,
    );

    assert!(!live_subgraphs[0].borrow().dirty);
}

#[test]
fn reduced_live_hierarchy_chain_propagates_to_matching_child_despite_connection_type_mismatch()
{
    let mut graph = vec![
        test_net_subgraph(
            1,
            test_net_connection("/ROOT_SIG", "ROOT_SIG", "/ROOT_SIG", ""),
            vec![ReducedProjectStrongDriver {
                kind: ReducedProjectDriverKind::Label,
                priority: crate::connectivity::reduced_local_label_driver_priority(),
                connection: test_net_connection("/ROOT_SIG", "ROOT_SIG", "/ROOT_SIG", ""),
                identity: None,
            }],
            "",
        ),
        test_net_subgraph(
            2,
            test_bus_connection(
                "/child/BUS",
                "BUS",
                "/child/BUS",
                "/child",
                vec![test_bus_member("ROOT_SIG", "ROOT_SIG", "/child/ROOT_SIG")],
            ),
            vec![ReducedProjectStrongDriver {
                kind: ReducedProjectDriverKind::Label,
                priority: crate::connectivity::reduced_hierarchical_label_driver_priority(),
                connection: test_bus_connection(
                    "/child/BUS",
                    "BUS",
                    "/child/BUS",
                    "/child",
                    vec![test_bus_member("ROOT_SIG", "ROOT_SIG", "/child/ROOT_SIG")],
                ),
                identity: None,
            }],
            "/child",
        ),
    ];
    graph[0].hier_child_indexes = vec![1];
    graph[0].hier_sheet_pins = vec![ReducedHierSheetPinLink {
        schematic_path: std::path::PathBuf::from("root.kicad_sch"),
        at: PointKey(0, 0),
        child_sheet_uuid: Some("child-sheet".to_string()),
        connection: test_net_connection("/ROOT_SIG", "ROOT_SIG", "/ROOT_SIG", ""),
    }];
    graph[1].hier_parent_index = Some(0);
    graph[1].hier_ports = vec![ReducedHierPortLink {
        schematic_path: std::path::PathBuf::from("child.kicad_sch"),
        at: PointKey(0, 0),
        connection: test_net_connection(
            "/child/ROOT_SIG",
            "ROOT_SIG",
            "/child/ROOT_SIG",
            "/child",
        ),
    }];

    let live_subgraphs = build_live_reduced_subgraph_handles(&graph);
    let mut stale_members = Vec::new();
    LiveReducedSubgraph::propagate_hierarchy_chain(
        &live_subgraphs[0],
        &live_subgraphs,
        &LiveReducedSubgraph::collect_global_subgraph_handles(&live_subgraphs),
        &crate::connectivity::LiveHierarchyParentMap::default(),
        true,
        &mut stale_members,
    );
    apply_live_reduced_driver_connections_from_handles(&mut graph, &live_subgraphs);

    assert_eq!(graph[0].name, "/ROOT_SIG");
    assert_eq!(graph[1].name, "/ROOT_SIG");
    assert_eq!(graph[1].driver_connection.name, "/ROOT_SIG");
    assert_eq!(
        graph[1].driver_connection.connection_type,
        ReducedProjectConnectionType::Net
    );
}

#[test]
fn live_hierarchy_component_matching_uses_shown_text_names() {
    let mut graph = vec![
        test_net_subgraph(
            1,
            test_net_connection("PARENT_NET", "PARENT_NET", "PARENT_NET", ""),
            vec![ReducedProjectStrongDriver {
                kind: ReducedProjectDriverKind::SheetPin,
                priority: crate::connectivity::reduced_sheet_pin_driver_priority(),
                connection: test_net_connection("PARENT_NET", "PARENT_NET", "PARENT_NET", ""),
                identity: None,
            }],
            "",
        ),
        test_net_subgraph(
            2,
            test_net_connection(
                "/child/CHILD_NET",
                "CHILD_NET",
                "/child/CHILD_NET",
                "/child",
            ),
            vec![ReducedProjectStrongDriver {
                kind: ReducedProjectDriverKind::Label,
                priority: crate::connectivity::reduced_hierarchical_label_driver_priority(),
                connection: test_net_connection(
                    "/child/CHILD_NET",
                    "CHILD_NET",
                    "/child/CHILD_NET",
                    "/child",
                ),
                identity: None,
            }],
            "/child",
        ),
    ];
    graph[0].hier_child_indexes = vec![1];
    graph[0].hier_sheet_pins = vec![ReducedHierSheetPinLink {
        schematic_path: std::path::PathBuf::from("root.kicad_sch"),
        at: PointKey(0, 0),
        child_sheet_uuid: Some("child-sheet".to_string()),
        connection: test_net_connection("PARENT_NET", "PARENT_NET", "PARENT_NET", ""),
    }];
    graph[1].hier_parent_index = Some(0);
    graph[1].hier_ports = vec![ReducedHierPortLink {
        schematic_path: std::path::PathBuf::from("child.kicad_sch"),
        at: PointKey(0, 0),
        connection: test_net_connection(
            "/child/CHILD_NET",
            "CHILD_NET",
            "/child/CHILD_NET",
            "/child",
        ),
    }];

    let live_subgraphs = build_live_reduced_subgraph_handles(&graph);
    live_subgraphs[0].borrow_mut().hier_sheet_pins[0]
        .borrow_mut()
        .shown_text_local_name = "MATCH".to_string();
    live_subgraphs[1].borrow_mut().hier_ports[0]
        .borrow_mut()
        .shown_text_local_name = "MATCH".to_string();

    let mut component = LiveReducedSubgraph::collect_propagation_component_handles(
        &live_subgraphs[0],
        &live_subgraphs,
        &crate::connectivity::LiveHierarchyParentMap::default(),
    )
    .into_iter()
    .map(|handle| handle.borrow().source_index)
    .collect::<Vec<_>>();
    component.sort_unstable();

    assert_eq!(component, vec![0, 1]);
}

#[test]
fn reduced_hierarchy_component_collects_additional_parents_from_child_links() {
    let mut graph = vec![
        test_net_subgraph(
            1,
            test_net_connection("/LEFT_SIG", "SIG", "/LEFT_SIG", ""),
            vec![ReducedProjectStrongDriver {
                kind: ReducedProjectDriverKind::Label,
                priority: crate::connectivity::reduced_local_label_driver_priority(),
                connection: test_net_connection("/LEFT_SIG", "SIG", "/LEFT_SIG", ""),
                identity: None,
            }],
            "",
        ),
        test_net_subgraph(
            2,
            test_net_connection("/RIGHT_SIG", "SIG", "/RIGHT_SIG", ""),
            vec![ReducedProjectStrongDriver {
                kind: ReducedProjectDriverKind::Label,
                priority: crate::connectivity::reduced_local_label_driver_priority(),
                connection: test_net_connection("/RIGHT_SIG", "SIG", "/RIGHT_SIG", ""),
                identity: None,
            }],
            "",
        ),
        test_net_subgraph(
            3,
            test_net_connection("/child/SIG", "SIG", "/child/SIG", "/child"),
            vec![ReducedProjectStrongDriver {
                kind: ReducedProjectDriverKind::Label,
                priority: crate::connectivity::reduced_hierarchical_label_driver_priority(),
                connection: test_net_connection("/child/SIG", "SIG", "/child/SIG", "/child"),
                identity: None,
            }],
            "/child",
        ),
    ];
    graph[0].hier_child_indexes = vec![2];
    graph[0].hier_sheet_pins = vec![ReducedHierSheetPinLink {
        schematic_path: std::path::PathBuf::from("root.kicad_sch"),
        at: PointKey(0, 0),
        child_sheet_uuid: Some("child-sheet-a".to_string()),
        connection: test_net_connection("/LEFT_SIG", "SIG", "/LEFT_SIG", ""),
    }];
    graph[1].hier_child_indexes = vec![2];
    graph[1].hier_sheet_pins = vec![ReducedHierSheetPinLink {
        schematic_path: std::path::PathBuf::from("root.kicad_sch"),
        at: PointKey(10, 0),
        child_sheet_uuid: Some("child-sheet-b".to_string()),
        connection: test_net_connection("/RIGHT_SIG", "SIG", "/RIGHT_SIG", ""),
    }];
    graph[2].hier_parent_index = Some(0);
    graph[2].hier_ports = vec![ReducedHierPortLink {
        schematic_path: std::path::PathBuf::from("child.kicad_sch"),
        at: PointKey(0, 0),
        connection: test_net_connection("/child/SIG", "SIG", "/child/SIG", "/child"),
    }];

    let live_subgraphs = build_live_reduced_subgraph_handles(&graph);
    let mut component = LiveReducedSubgraph::collect_propagation_component_handles(
        &live_subgraphs[0],
        &live_subgraphs,
        &crate::connectivity::LiveHierarchyParentMap::default(),
    )
    .into_iter()
    .map(|handle| handle.borrow().source_index)
    .collect::<Vec<_>>();
    component.sort_unstable();

    assert_eq!(component, vec![0, 1, 2]);
}

#[test]
fn reduced_live_hierarchy_chain_reaches_higher_priority_additional_parent() {
    let mut graph = vec![
        test_net_subgraph(
            1,
            test_net_connection("/ROOT_GND", "GND", "/ROOT_GND", ""),
            vec![ReducedProjectStrongDriver {
                kind: ReducedProjectDriverKind::Label,
                priority: crate::connectivity::reduced_local_label_driver_priority(),
                connection: test_net_connection("/ROOT_GND", "GND", "/ROOT_GND", ""),
                identity: None,
            }],
            "",
        ),
        test_net_subgraph(
            2,
            test_net_connection("GND", "GND", "GND", ""),
            vec![test_power_driver(test_net_connection(
                "GND", "GND", "GND", "",
            ))],
            "",
        ),
        test_net_subgraph(
            3,
            test_net_connection("/child/GND", "GND", "/child/GND", "/child"),
            vec![ReducedProjectStrongDriver {
                kind: ReducedProjectDriverKind::Label,
                priority: crate::connectivity::reduced_hierarchical_label_driver_priority(),
                connection: test_net_connection("/child/GND", "GND", "/child/GND", "/child"),
                identity: None,
            }],
            "/child",
        ),
    ];
    graph[0].hier_child_indexes = vec![2];
    graph[0].hier_sheet_pins = vec![ReducedHierSheetPinLink {
        schematic_path: std::path::PathBuf::from("root.kicad_sch"),
        at: PointKey(0, 0),
        child_sheet_uuid: Some("child-sheet-a".to_string()),
        connection: test_net_connection("/ROOT_GND", "GND", "/ROOT_GND", ""),
    }];
    graph[1].hier_child_indexes = vec![2];
    graph[1].hier_sheet_pins = vec![ReducedHierSheetPinLink {
        schematic_path: std::path::PathBuf::from("root.kicad_sch"),
        at: PointKey(10, 0),
        child_sheet_uuid: Some("child-sheet-b".to_string()),
        connection: test_net_connection("GND", "GND", "GND", ""),
    }];
    graph[2].hier_parent_index = Some(0);
    graph[2].hier_ports = vec![ReducedHierPortLink {
        schematic_path: std::path::PathBuf::from("child.kicad_sch"),
        at: PointKey(0, 0),
        connection: test_net_connection("/child/GND", "GND", "/child/GND", "/child"),
    }];

    let live_subgraphs = build_live_reduced_subgraph_handles(&graph);
    let mut stale_members = Vec::new();
    LiveReducedSubgraph::propagate_hierarchy_chain(
        &live_subgraphs[0],
        &live_subgraphs,
        &LiveReducedSubgraph::collect_global_subgraph_handles(&live_subgraphs),
        &crate::connectivity::LiveHierarchyParentMap::default(),
        true,
        &mut stale_members,
    );
    apply_live_reduced_driver_connections_from_handles(&mut graph, &live_subgraphs);

    assert_eq!(graph[0].name, "GND");
    assert_eq!(graph[1].name, "GND");
    assert_eq!(graph[2].name, "GND");
}

#[test]
fn reduced_live_hierarchy_chain_prefers_shorter_path_for_equal_strong_priority() {
    let mut graph = vec![
        test_net_subgraph(
            1,
            test_net_connection("/mid/PARENT_NET", "PARENT_NET", "/mid/PARENT_NET", "/mid"),
            vec![ReducedProjectStrongDriver {
                kind: ReducedProjectDriverKind::Label,
                priority: crate::connectivity::reduced_hierarchical_label_driver_priority(),
                connection: test_net_connection(
                    "/mid/PARENT_NET",
                    "PARENT_NET",
                    "/mid/PARENT_NET",
                    "/mid",
                ),
                identity: None,
            }],
            "/mid",
        ),
        test_net_subgraph(
            2,
            test_net_connection(
                "/mid/child/CHILD_NET",
                "CHILD_NET",
                "/mid/child/CHILD_NET",
                "/mid/child",
            ),
            vec![ReducedProjectStrongDriver {
                kind: ReducedProjectDriverKind::Label,
                priority: crate::connectivity::reduced_hierarchical_label_driver_priority(),
                connection: test_net_connection(
                    "/mid/child/CHILD_NET",
                    "CHILD_NET",
                    "/mid/child/CHILD_NET",
                    "/mid/child",
                ),
                identity: None,
            }],
            "/mid/child",
        ),
    ];
    graph[0].hier_child_indexes = vec![1];
    graph[0].hier_sheet_pins = vec![ReducedHierSheetPinLink {
        schematic_path: std::path::PathBuf::from("mid.kicad_sch"),
        at: PointKey(0, 0),
        child_sheet_uuid: Some("child-sheet".to_string()),
        connection: test_net_connection("/mid/SHARED", "SHARED", "/mid/SHARED", "/mid"),
    }];
    graph[1].hier_parent_index = Some(0);
    graph[1].hier_ports = vec![ReducedHierPortLink {
        schematic_path: std::path::PathBuf::from("child.kicad_sch"),
        at: PointKey(0, 0),
        connection: test_net_connection(
            "/mid/child/SHARED",
            "SHARED",
            "/mid/child/SHARED",
            "/mid/child",
        ),
    }];

    let live_subgraphs = build_live_reduced_subgraph_handles(&graph);
    let mut stale_members = Vec::new();
    LiveReducedSubgraph::propagate_hierarchy_chain(
        &live_subgraphs[1],
        &live_subgraphs,
        &LiveReducedSubgraph::collect_global_subgraph_handles(&live_subgraphs),
        &crate::connectivity::LiveHierarchyParentMap::default(),
        true,
        &mut stale_members,
    );
    apply_live_reduced_driver_connections_from_handles(&mut graph, &live_subgraphs);

    assert_eq!(graph[0].name, "/mid/PARENT_NET");
    assert_eq!(graph[1].name, "/mid/PARENT_NET");
}

#[test]
fn reduced_live_hierarchy_chain_prefers_alphabetical_full_name_for_equal_depth_strong_children()
{
    let mut graph = vec![
        test_net_subgraph(
            1,
            test_net_connection("/ROOT_SIG", "ROOT_SIG", "/ROOT_SIG", ""),
            vec![ReducedProjectStrongDriver {
                kind: ReducedProjectDriverKind::SheetPin,
                priority: crate::connectivity::reduced_sheet_pin_driver_priority(),
                connection: test_net_connection("/ROOT_SIG", "ROOT_SIG", "/ROOT_SIG", ""),
                identity: None,
            }],
            "",
        ),
        test_net_subgraph(
            2,
            test_net_connection("/left/Z_NET", "Z_NET", "/left/Z_NET", "/left"),
            vec![ReducedProjectStrongDriver {
                kind: ReducedProjectDriverKind::Label,
                priority: crate::connectivity::reduced_hierarchical_label_driver_priority(),
                connection: test_net_connection("/left/Z_NET", "Z_NET", "/left/Z_NET", "/left"),
                identity: None,
            }],
            "/left",
        ),
        test_net_subgraph(
            3,
            test_net_connection("/right/A_NET", "A_NET", "/right/A_NET", "/right"),
            vec![ReducedProjectStrongDriver {
                kind: ReducedProjectDriverKind::Label,
                priority: crate::connectivity::reduced_hierarchical_label_driver_priority(),
                connection: test_net_connection(
                    "/right/A_NET",
                    "A_NET",
                    "/right/A_NET",
                    "/right",
                ),
                identity: None,
            }],
            "/right",
        ),
    ];
    graph[0].hier_child_indexes = vec![1, 2];
    graph[0].hier_sheet_pins = vec![
        ReducedHierSheetPinLink {
            schematic_path: std::path::PathBuf::from("root.kicad_sch"),
            at: PointKey(0, 0),
            child_sheet_uuid: Some("left-sheet".to_string()),
            connection: test_net_connection("/SHARED", "SHARED", "/SHARED", ""),
        },
        ReducedHierSheetPinLink {
            schematic_path: std::path::PathBuf::from("root.kicad_sch"),
            at: PointKey(10, 0),
            child_sheet_uuid: Some("right-sheet".to_string()),
            connection: test_net_connection("/SHARED", "SHARED", "/SHARED", ""),
        },
    ];
    graph[1].hier_parent_index = Some(0);
    graph[1].hier_ports = vec![ReducedHierPortLink {
        schematic_path: std::path::PathBuf::from("left.kicad_sch"),
        at: PointKey(0, 0),
        connection: test_net_connection("/left/SHARED", "SHARED", "/left/SHARED", "/left"),
    }];
    graph[2].hier_parent_index = Some(0);
    graph[2].hier_ports = vec![ReducedHierPortLink {
        schematic_path: std::path::PathBuf::from("right.kicad_sch"),
        at: PointKey(0, 0),
        connection: test_net_connection("/right/SHARED", "SHARED", "/right/SHARED", "/right"),
    }];

    let live_subgraphs = build_live_reduced_subgraph_handles(&graph);
    let mut stale_members = Vec::new();
    LiveReducedSubgraph::propagate_hierarchy_chain(
        &live_subgraphs[0],
        &live_subgraphs,
        &LiveReducedSubgraph::collect_global_subgraph_handles(&live_subgraphs),
        &crate::connectivity::LiveHierarchyParentMap::default(),
        true,
        &mut stale_members,
    );
    apply_live_reduced_driver_connections_from_handles(&mut graph, &live_subgraphs);

    assert_eq!(graph[0].name, "/left/Z_NET");
    assert_eq!(graph[1].name, "/left/Z_NET");
    assert_eq!(graph[2].name, "/left/Z_NET");
}

#[test]
fn reduced_live_hierarchy_chain_tiebreak_uses_ranked_primary_names_when_chosen_missing() {
    let mut graph = vec![
        test_net_subgraph(
            1,
            test_net_connection("/ROOT_SIG", "ROOT_SIG", "/ROOT_SIG", ""),
            vec![ReducedProjectStrongDriver {
                kind: ReducedProjectDriverKind::SheetPin,
                priority: crate::connectivity::reduced_sheet_pin_driver_priority(),
                connection: test_net_connection("/ROOT_SIG", "ROOT_SIG", "/ROOT_SIG", ""),
                identity: None,
            }],
            "",
        ),
        test_net_subgraph(
            2,
            test_net_connection("/left/Z_RAW", "Z_RAW", "/left/Z_RAW", "/left"),
            vec![
                ReducedProjectStrongDriver {
                    kind: ReducedProjectDriverKind::Label,
                    priority: crate::connectivity::reduced_hierarchical_label_driver_priority(),
                    connection: test_net_connection(
                        "/left/Z_RAW",
                        "Z_RAW",
                        "/left/Z_RAW",
                        "/left",
                    ),
                    identity: None,
                },
                ReducedProjectStrongDriver {
                    kind: ReducedProjectDriverKind::Label,
                    priority: crate::connectivity::reduced_hierarchical_label_driver_priority(),
                    connection: test_net_connection(
                        "/left/A_WIN",
                        "A_WIN",
                        "/left/A_WIN",
                        "/left",
                    ),
                    identity: None,
                },
            ],
            "/left",
        ),
        test_net_subgraph(
            3,
            test_net_connection("/right/Y_RAW", "Y_RAW", "/right/Y_RAW", "/right"),
            vec![
                ReducedProjectStrongDriver {
                    kind: ReducedProjectDriverKind::Label,
                    priority: crate::connectivity::reduced_hierarchical_label_driver_priority(),
                    connection: test_net_connection(
                        "/right/Y_RAW",
                        "Y_RAW",
                        "/right/Y_RAW",
                        "/right",
                    ),
                    identity: None,
                },
                ReducedProjectStrongDriver {
                    kind: ReducedProjectDriverKind::Label,
                    priority: crate::connectivity::reduced_hierarchical_label_driver_priority(),
                    connection: test_net_connection(
                        "/right/B_WIN",
                        "B_WIN",
                        "/right/B_WIN",
                        "/right",
                    ),
                    identity: None,
                },
            ],
            "/right",
        ),
    ];
    graph[0].hier_child_indexes = vec![1, 2];
    graph[0].hier_sheet_pins = vec![
        ReducedHierSheetPinLink {
            schematic_path: std::path::PathBuf::from("root.kicad_sch"),
            at: PointKey(0, 0),
            child_sheet_uuid: Some("left-sheet".to_string()),
            connection: test_net_connection("/SHARED", "SHARED", "/SHARED", ""),
        },
        ReducedHierSheetPinLink {
            schematic_path: std::path::PathBuf::from("root.kicad_sch"),
            at: PointKey(10, 0),
            child_sheet_uuid: Some("right-sheet".to_string()),
            connection: test_net_connection("/SHARED", "SHARED", "/SHARED", ""),
        },
    ];
    graph[1].hier_parent_index = Some(0);
    graph[1].hier_ports = vec![ReducedHierPortLink {
        schematic_path: std::path::PathBuf::from("left.kicad_sch"),
        at: PointKey(0, 0),
        connection: test_net_connection("/left/SHARED", "SHARED", "/left/SHARED", "/left"),
    }];
    graph[2].hier_parent_index = Some(0);
    graph[2].hier_ports = vec![ReducedHierPortLink {
        schematic_path: std::path::PathBuf::from("right.kicad_sch"),
        at: PointKey(0, 0),
        connection: test_net_connection("/right/SHARED", "SHARED", "/right/SHARED", "/right"),
    }];

    let live_subgraphs = build_live_reduced_subgraph_handles(&graph);
    live_subgraphs[1].borrow_mut().chosen_driver = None;
    live_subgraphs[2].borrow_mut().chosen_driver = None;

    let mut stale_members = Vec::new();
    LiveReducedSubgraph::propagate_hierarchy_chain(
        &live_subgraphs[0],
        &live_subgraphs,
        &LiveReducedSubgraph::collect_global_subgraph_handles(&live_subgraphs),
        &crate::connectivity::LiveHierarchyParentMap::default(),
        true,
        &mut stale_members,
    );
    apply_live_reduced_driver_connections_from_handles(&mut graph, &live_subgraphs);

    assert_eq!(graph[0].name, "/left/A_WIN");
    assert_eq!(graph[1].name, "/left/A_WIN");
    assert_eq!(graph[2].name, "/left/A_WIN");
}

#[test]
fn reduced_live_hierarchy_chain_uses_ranked_primary_connection_when_chosen_missing() {
    let mut graph = vec![
        test_net_subgraph(
            1,
            test_net_connection("/ROOT_NET", "ROOT_NET", "/ROOT_NET", ""),
            vec![ReducedProjectStrongDriver {
                kind: ReducedProjectDriverKind::Label,
                priority: crate::connectivity::reduced_hierarchical_label_driver_priority(),
                connection: test_net_connection("/ROOT_NET", "ROOT_NET", "/ROOT_NET", ""),
                identity: None,
            }],
            "",
        ),
        test_net_subgraph(
            2,
            test_net_connection("/child/VCC", "VCC", "/child/VCC", "/child"),
            vec![
                ReducedProjectStrongDriver {
                    kind: ReducedProjectDriverKind::PowerPin,
                    priority: crate::connectivity::reduced_local_power_pin_driver_priority(),
                    connection: test_net_connection(
                        "/child/VCC",
                        "VCC",
                        "/child/VCC",
                        "/child",
                    ),
                    identity: None,
                },
                ReducedProjectStrongDriver {
                    kind: ReducedProjectDriverKind::PowerPin,
                    priority: crate::connectivity::reduced_global_power_pin_driver_priority(),
                    connection: test_net_connection("GND", "GND", "GND", "/child"),
                    identity: None,
                },
            ],
            "/child",
        ),
    ];
    graph[0].hier_child_indexes = vec![1];
    graph[0].hier_sheet_pins = vec![ReducedHierSheetPinLink {
        schematic_path: std::path::PathBuf::from("root.kicad_sch"),
        at: PointKey(0, 0),
        child_sheet_uuid: Some("child-sheet".to_string()),
        connection: test_net_connection("/SHARED", "SHARED", "/SHARED", ""),
    }];
    graph[1].hier_parent_index = Some(0);
    graph[1].hier_ports = vec![ReducedHierPortLink {
        schematic_path: std::path::PathBuf::from("child.kicad_sch"),
        at: PointKey(0, 0),
        connection: test_net_connection("/child/SHARED", "SHARED", "/child/SHARED", "/child"),
    }];

    let live_subgraphs = build_live_reduced_subgraph_handles(&graph);
    live_subgraphs[1].borrow_mut().chosen_driver = None;

    let mut stale_members = Vec::new();
    LiveReducedSubgraph::propagate_hierarchy_chain(
        &live_subgraphs[0],
        &live_subgraphs,
        &LiveReducedSubgraph::collect_global_subgraph_handles(&live_subgraphs),
        &crate::connectivity::LiveHierarchyParentMap::default(),
        true,
        &mut stale_members,
    );
    apply_live_reduced_driver_connections_from_handles(&mut graph, &live_subgraphs);

    assert_eq!(graph[0].name, "GND");
    assert_eq!(graph[1].name, "GND");
}

#[test]
fn reduced_live_hierarchy_chain_uses_ranked_primary_connection_type_when_chosen_missing() {
    let mut graph = vec![
        test_net_subgraph(
            1,
            test_bus_connection(
                "/ROOT_BUS",
                "ROOT_BUS",
                "/ROOT_BUS",
                "",
                vec![test_bus_member("ROOT0", "ROOT0", "/ROOT0")],
            ),
            Vec::new(),
            "",
        ),
        test_net_subgraph(
            2,
            test_net_connection("/child/STALE", "STALE", "/child/STALE", "/child"),
            vec![ReducedProjectStrongDriver {
                kind: ReducedProjectDriverKind::Label,
                priority: crate::connectivity::reduced_hierarchical_label_driver_priority(),
                connection: test_bus_connection(
                    "/child/BUS_WIN",
                    "BUS_WIN",
                    "/child/BUS_WIN",
                    "/child",
                    vec![test_bus_member("BUS0", "BUS0", "/child/BUS0")],
                ),
                identity: None,
            }],
            "/child",
        ),
    ];
    graph[0].hier_child_indexes = vec![1];
    graph[0].hier_sheet_pins = vec![ReducedHierSheetPinLink {
        schematic_path: std::path::PathBuf::from("root.kicad_sch"),
        at: PointKey(0, 0),
        child_sheet_uuid: Some("child-sheet".to_string()),
        connection: test_net_connection("/SHARED", "SHARED", "/SHARED", ""),
    }];
    graph[1].hier_parent_index = Some(0);
    graph[1].hier_ports = vec![ReducedHierPortLink {
        schematic_path: std::path::PathBuf::from("child.kicad_sch"),
        at: PointKey(0, 0),
        connection: test_net_connection("/child/SHARED", "SHARED", "/child/SHARED", "/child"),
    }];

    let live_subgraphs = build_live_reduced_subgraph_handles(&graph);
    live_subgraphs[1].borrow_mut().chosen_driver = None;

    let mut stale_members = Vec::new();
    LiveReducedSubgraph::propagate_hierarchy_chain(
        &live_subgraphs[0],
        &live_subgraphs,
        &LiveReducedSubgraph::collect_global_subgraph_handles(&live_subgraphs),
        &crate::connectivity::LiveHierarchyParentMap::default(),
        true,
        &mut stale_members,
    );
    apply_live_reduced_driver_connections_from_handles(&mut graph, &live_subgraphs);

    assert_eq!(graph[0].name, "/child/BUS_WIN");
    assert_eq!(
        graph[0].driver_connection.connection_type,
        ReducedProjectConnectionType::Bus
    );
    assert_eq!(graph[1].name, "/child/BUS_WIN");
    assert_eq!(
        graph[1].driver_connection.connection_type,
        ReducedProjectConnectionType::Bus
    );
}

#[test]
fn reduced_live_hierarchy_chain_prefers_local_power_over_hierarchical_label() {
    let mut graph = vec![
        test_net_subgraph(
            1,
            test_net_connection("/mid/HIER_NET", "HIER_NET", "/mid/HIER_NET", "/mid"),
            vec![ReducedProjectStrongDriver {
                kind: ReducedProjectDriverKind::Label,
                priority: crate::connectivity::reduced_hierarchical_label_driver_priority(),
                connection: test_net_connection(
                    "/mid/HIER_NET",
                    "HIER_NET",
                    "/mid/HIER_NET",
                    "/mid",
                ),
                identity: None,
            }],
            "/mid",
        ),
        test_net_subgraph(
            2,
            test_net_connection("/mid/child/REF4", "REF4", "/mid/child/REF4", "/mid/child"),
            vec![ReducedProjectStrongDriver {
                kind: ReducedProjectDriverKind::PowerPin,
                priority: crate::connectivity::reduced_local_power_pin_driver_priority(),
                connection: test_net_connection(
                    "/mid/child/REF4",
                    "REF4",
                    "/mid/child/REF4",
                    "/mid/child",
                ),
                identity: None,
            }],
            "/mid/child",
        ),
    ];
    graph[0].hier_child_indexes = vec![1];
    graph[0].hier_sheet_pins = vec![ReducedHierSheetPinLink {
        schematic_path: std::path::PathBuf::from("mid.kicad_sch"),
        at: PointKey(0, 0),
        child_sheet_uuid: Some("child-sheet".to_string()),
        connection: test_net_connection("/mid/REF_NODE", "REF_NODE", "/mid/REF_NODE", "/mid"),
    }];
    graph[1].hier_parent_index = Some(0);
    graph[1].hier_ports = vec![ReducedHierPortLink {
        schematic_path: std::path::PathBuf::from("child.kicad_sch"),
        at: PointKey(0, 0),
        connection: test_net_connection(
            "/mid/child/REF_NODE",
            "REF_NODE",
            "/mid/child/REF_NODE",
            "/mid/child",
        ),
    }];

    let live_subgraphs = build_live_reduced_subgraph_handles(&graph);
    let mut stale_members = Vec::new();
    LiveReducedSubgraph::propagate_hierarchy_chain(
        &live_subgraphs[0],
        &live_subgraphs,
        &LiveReducedSubgraph::collect_global_subgraph_handles(&live_subgraphs),
        &crate::connectivity::LiveHierarchyParentMap::default(),
        true,
        &mut stale_members,
    );
    apply_live_reduced_driver_connections_from_handles(&mut graph, &live_subgraphs);

    assert_eq!(graph[0].name, "/mid/child/REF4");
    assert_eq!(graph[1].name, "/mid/child/REF4");
}

#[test]
fn reduced_live_hierarchy_chain_prefers_global_power_over_local_power() {
    let mut graph = vec![
        test_net_subgraph(
            1,
            test_net_connection("/mid/REF4", "REF4", "/mid/REF4", "/mid"),
            vec![ReducedProjectStrongDriver {
                kind: ReducedProjectDriverKind::PowerPin,
                priority: crate::connectivity::reduced_local_power_pin_driver_priority(),
                connection: test_net_connection("/mid/REF4", "REF4", "/mid/REF4", "/mid"),
                identity: None,
            }],
            "/mid",
        ),
        test_net_subgraph(
            2,
            test_net_connection("GND", "GND", "GND", "/mid/child"),
            vec![ReducedProjectStrongDriver {
                kind: ReducedProjectDriverKind::PowerPin,
                priority: crate::connectivity::reduced_global_power_pin_driver_priority(),
                connection: test_net_connection("GND", "GND", "GND", "/mid/child"),
                identity: None,
            }],
            "/mid/child",
        ),
    ];
    graph[0].hier_child_indexes = vec![1];
    graph[0].hier_sheet_pins = vec![ReducedHierSheetPinLink {
        schematic_path: std::path::PathBuf::from("mid.kicad_sch"),
        at: PointKey(0, 0),
        child_sheet_uuid: Some("child-sheet".to_string()),
        connection: test_net_connection("/mid/REF_NODE", "REF_NODE", "/mid/REF_NODE", "/mid"),
    }];
    graph[1].hier_parent_index = Some(0);
    graph[1].hier_ports = vec![ReducedHierPortLink {
        schematic_path: std::path::PathBuf::from("child.kicad_sch"),
        at: PointKey(0, 0),
        connection: test_net_connection(
            "/mid/child/REF_NODE",
            "REF_NODE",
            "/mid/child/REF_NODE",
            "/mid/child",
        ),
    }];

    let live_subgraphs = build_live_reduced_subgraph_handles(&graph);
    let mut stale_members = Vec::new();
    LiveReducedSubgraph::propagate_hierarchy_chain(
        &live_subgraphs[0],
        &live_subgraphs,
        &LiveReducedSubgraph::collect_global_subgraph_handles(&live_subgraphs),
        &crate::connectivity::LiveHierarchyParentMap::default(),
        true,
        &mut stale_members,
    );
    apply_live_reduced_driver_connections_from_handles(&mut graph, &live_subgraphs);

    assert_eq!(graph[0].name, "GND");
    assert_eq!(graph[1].name, "GND");
}

#[test]
fn reduced_live_selected_clean_hierarchy_root_stays_dirty_for_forced_pass() {
    let connection = test_net_connection("/SIG", "SIG", "/SIG", "");
    let mut graph = vec![test_net_subgraph(1, connection.clone(), Vec::new(), "")];
    graph[0].hier_sheet_pins = vec![ReducedHierSheetPinLink {
        schematic_path: std::path::PathBuf::from("root.kicad_sch"),
        at: PointKey(0, 0),
        child_sheet_uuid: Some("child".to_string()),
        connection: connection.clone(),
    }];
    graph[0].hier_ports = vec![ReducedHierPortLink {
        schematic_path: std::path::PathBuf::from("root.kicad_sch"),
        at: PointKey(1, 0),
        connection,
    }];

    let live_subgraphs = build_live_reduced_subgraph_handles(&graph);
    live_subgraphs[0].borrow_mut().dirty = false;
    let global_subgraphs =
        LiveReducedSubgraph::collect_global_subgraph_handles(&live_subgraphs);
    let mut visiting = BTreeSet::new();
    let mut stale_members = Vec::new();

    LiveReducedSubgraph::propagate_neighbors_from_selected_start(
        &live_subgraphs[0],
        &live_subgraphs,
        &global_subgraphs,
        &crate::connectivity::LiveHierarchyParentMap::default(),
        false,
        &mut visiting,
        &mut stale_members,
        true,
    );

    assert!(live_subgraphs[0].borrow().dirty);
}

#[test]
fn live_post_propagation_sheet_pin_bus_promotion_does_not_alias_wire_item_connection() {
    let mut graph = vec![
        ReducedProjectSubgraphEntry {
            subgraph_code: 1,
            code: 1,
            name: "/BUS".to_string(),
            resolved_connection: ReducedProjectConnection {
                net_code: 0,
                connection_type: ReducedProjectConnectionType::Net,
                name: "/BUS".to_string(),
                local_name: "BUS".to_string(),
                full_local_name: "/BUS".to_string(),
                sheet_instance_path: String::new(),
                members: Vec::new(),
            },
            driver_connection: ReducedProjectConnection {
                net_code: 0,
                connection_type: ReducedProjectConnectionType::Net,
                name: "/BUS".to_string(),
                local_name: "BUS".to_string(),
                full_local_name: "/BUS".to_string(),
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
            hier_sheet_pins: vec![ReducedHierSheetPinLink {
                schematic_path: std::path::PathBuf::from("root.kicad_sch"),
                at: PointKey(0, 0),
                child_sheet_uuid: Some("child-sheet".to_string()),
                connection: ReducedProjectConnection {
                    net_code: 0,
                    connection_type: ReducedProjectConnectionType::Net,
                    name: "/BUS".to_string(),
                    local_name: "BUS".to_string(),
                    full_local_name: "/BUS".to_string(),
                    sheet_instance_path: String::new(),
                    members: Vec::new(),
                },
            }],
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
            hier_child_indexes: vec![1],
        },
        ReducedProjectSubgraphEntry {
            subgraph_code: 2,
            code: 2,
            name: "/BUS".to_string(),
            resolved_connection: ReducedProjectConnection {
                net_code: 0,
                connection_type: ReducedProjectConnectionType::Bus,
                name: "/BUS".to_string(),
                local_name: "BUS".to_string(),
                full_local_name: "/BUS".to_string(),
                sheet_instance_path: "/child".to_string(),
                members: vec![ReducedBusMember {
                    net_code: 0,
                    name: "BUS0".to_string(),
                    local_name: "BUS0".to_string(),
                    full_local_name: "/child/BUS0".to_string(),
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
                sheet_instance_path: "/child".to_string(),
                members: vec![ReducedBusMember {
                    net_code: 0,
                    name: "BUS0".to_string(),
                    local_name: "BUS0".to_string(),
                    full_local_name: "/child/BUS0".to_string(),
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
            sheet_instance_path: "/child".to_string(),
            anchor: PointKey(0, 0),
            points: Vec::new(),
            nodes: Vec::new(),
            base_pins: Vec::new(),
            label_links: Vec::new(),
            no_connect_points: Vec::new(),
            hier_sheet_pins: Vec::new(),
            hier_ports: vec![ReducedHierPortLink {
                schematic_path: std::path::PathBuf::from("child.kicad_sch"),
                at: PointKey(0, 0),
                connection: ReducedProjectConnection {
                    net_code: 0,
                    connection_type: ReducedProjectConnectionType::Bus,
                    name: "/BUS".to_string(),
                    local_name: "BUS".to_string(),
                    full_local_name: "/BUS".to_string(),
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
            hier_parent_index: Some(0),
            hier_child_indexes: Vec::new(),
        },
    ];

    let live_subgraphs = build_live_reduced_subgraph_handles(&graph);
    let wire_item_connection = live_subgraphs[0].borrow().wire_items[0]
        .borrow()
        .connection
        .clone();
    assert!(!Rc::ptr_eq(
        &wire_item_connection,
        &live_subgraphs[0].borrow().driver_connection
    ));

    for handle in &live_subgraphs {
        LiveReducedSubgraph::refresh_post_propagation_item_connections(handle);
    }
    apply_live_reduced_driver_connections_from_handles(&mut graph, &live_subgraphs);

    assert_eq!(
        live_subgraphs[0]
            .borrow()
            .driver_connection
            .borrow()
            .connection_type,
        ReducedProjectConnectionType::Bus
    );
    assert_eq!(
        wire_item_connection.borrow().connection_type,
        ReducedProjectConnectionType::Net
    );
    assert!(wire_item_connection.borrow().members.is_empty());
    assert_eq!(
        graph[0].driver_connection.connection_type,
        ReducedProjectConnectionType::Bus
    );
}

#[test]
fn live_post_propagation_sheet_pin_bus_promotion_uses_shown_text_names() {
    let graph = vec![
        ReducedProjectSubgraphEntry {
            subgraph_code: 1,
            code: 1,
            name: "/BUS".to_string(),
            resolved_connection: ReducedProjectConnection {
                net_code: 0,
                connection_type: ReducedProjectConnectionType::Net,
                name: "/BUS".to_string(),
                local_name: "RENAMED_PIN".to_string(),
                full_local_name: "/BUS".to_string(),
                sheet_instance_path: String::new(),
                members: Vec::new(),
            },
            driver_connection: ReducedProjectConnection {
                net_code: 0,
                connection_type: ReducedProjectConnectionType::Net,
                name: "/BUS".to_string(),
                local_name: "RENAMED_PIN".to_string(),
                full_local_name: "/BUS".to_string(),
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
            hier_sheet_pins: vec![ReducedHierSheetPinLink {
                schematic_path: std::path::PathBuf::from("root.kicad_sch"),
                at: PointKey(0, 0),
                child_sheet_uuid: Some("child-sheet".to_string()),
                connection: ReducedProjectConnection {
                    net_code: 0,
                    connection_type: ReducedProjectConnectionType::Net,
                    name: "/BUS".to_string(),
                    local_name: "MATCH".to_string(),
                    full_local_name: "/BUS".to_string(),
                    sheet_instance_path: String::new(),
                    members: Vec::new(),
                },
            }],
            hier_ports: Vec::new(),
            bus_members: Vec::new(),
            bus_items: Vec::new(),
            wire_items: Vec::new(),
            bus_neighbor_links: Vec::new(),
            bus_parent_links: Vec::new(),
            bus_parent_indexes: Vec::new(),
            hier_parent_index: None,
            hier_child_indexes: vec![1],
        },
        ReducedProjectSubgraphEntry {
            subgraph_code: 2,
            code: 2,
            name: "/BUS".to_string(),
            resolved_connection: ReducedProjectConnection {
                net_code: 0,
                connection_type: ReducedProjectConnectionType::Bus,
                name: "/BUS".to_string(),
                local_name: "RENAMED_PORT".to_string(),
                full_local_name: "/BUS".to_string(),
                sheet_instance_path: "/child".to_string(),
                members: vec![ReducedBusMember {
                    net_code: 0,
                    name: "BUS0".to_string(),
                    local_name: "BUS0".to_string(),
                    full_local_name: "/child/BUS0".to_string(),
                    vector_index: Some(0),
                    kind: ReducedBusMemberKind::Net,
                    members: Vec::new(),
                }],
            },
            driver_connection: ReducedProjectConnection {
                net_code: 0,
                connection_type: ReducedProjectConnectionType::Bus,
                name: "/BUS".to_string(),
                local_name: "RENAMED_PORT".to_string(),
                full_local_name: "/BUS".to_string(),
                sheet_instance_path: "/child".to_string(),
                members: vec![ReducedBusMember {
                    net_code: 0,
                    name: "BUS0".to_string(),
                    local_name: "BUS0".to_string(),
                    full_local_name: "/child/BUS0".to_string(),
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
            sheet_instance_path: "/child".to_string(),
            anchor: PointKey(0, 0),
            points: Vec::new(),
            nodes: Vec::new(),
            base_pins: Vec::new(),
            label_links: Vec::new(),
            no_connect_points: Vec::new(),
            hier_sheet_pins: Vec::new(),
            hier_ports: vec![ReducedHierPortLink {
                schematic_path: std::path::PathBuf::from("child.kicad_sch"),
                at: PointKey(0, 0),
                connection: ReducedProjectConnection {
                    net_code: 0,
                    connection_type: ReducedProjectConnectionType::Bus,
                    name: "/BUS".to_string(),
                    local_name: "PORT_SHOWN".to_string(),
                    full_local_name: "/BUS".to_string(),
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
            hier_parent_index: Some(0),
            hier_child_indexes: Vec::new(),
        },
    ];

    let live_subgraphs = build_live_reduced_subgraph_handles(&graph);
    {
        let parent = live_subgraphs[0].borrow();
        parent.hier_sheet_pins[0].borrow_mut().shown_text_local_name = "MATCH".to_string();
        parent.hier_sheet_pins[0]
            .borrow()
            .connection
            .borrow_mut()
            .local_name = "RENAMED_PIN".to_string();
    }
    {
        let child = live_subgraphs[1].borrow();
        child.hier_ports[0].borrow_mut().shown_text_local_name = "MATCH".to_string();
        child.hier_ports[0]
            .borrow()
            .connection
            .borrow_mut()
            .local_name = "RENAMED_PORT".to_string();
    }

    LiveReducedSubgraph::refresh_post_propagation_item_connections(&live_subgraphs[0]);

    assert_eq!(
        live_subgraphs[0]
            .borrow()
            .driver_connection
            .borrow()
            .connection_type,
        ReducedProjectConnectionType::Bus
    );
}

#[test]
fn live_post_propagation_sheet_pin_bus_promotion_uses_ranked_child_bus_when_chosen_missing() {
    let graph = vec![
        ReducedProjectSubgraphEntry {
            subgraph_code: 1,
            code: 1,
            name: "/BUS".to_string(),
            resolved_connection: ReducedProjectConnection {
                net_code: 0,
                connection_type: ReducedProjectConnectionType::Net,
                name: "/BUS".to_string(),
                local_name: "PIN_SHOWN".to_string(),
                full_local_name: "/BUS".to_string(),
                sheet_instance_path: String::new(),
                members: Vec::new(),
            },
            driver_connection: ReducedProjectConnection {
                net_code: 0,
                connection_type: ReducedProjectConnectionType::Net,
                name: "/BUS".to_string(),
                local_name: "PIN_SHOWN".to_string(),
                full_local_name: "/BUS".to_string(),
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
            hier_sheet_pins: vec![ReducedHierSheetPinLink {
                schematic_path: std::path::PathBuf::from("root.kicad_sch"),
                at: PointKey(0, 0),
                child_sheet_uuid: Some("child-sheet".to_string()),
                connection: ReducedProjectConnection {
                    net_code: 0,
                    connection_type: ReducedProjectConnectionType::Net,
                    name: "/BUS".to_string(),
                    local_name: "MATCH".to_string(),
                    full_local_name: "/BUS".to_string(),
                    sheet_instance_path: String::new(),
                    members: Vec::new(),
                },
            }],
            hier_ports: Vec::new(),
            bus_members: Vec::new(),
            bus_items: Vec::new(),
            wire_items: Vec::new(),
            bus_neighbor_links: Vec::new(),
            bus_parent_links: Vec::new(),
            bus_parent_indexes: Vec::new(),
            hier_parent_index: None,
            hier_child_indexes: vec![1],
        },
        ReducedProjectSubgraphEntry {
            subgraph_code: 2,
            code: 2,
            name: "/BUS".to_string(),
            resolved_connection: ReducedProjectConnection {
                net_code: 0,
                connection_type: ReducedProjectConnectionType::Net,
                name: "/BUS".to_string(),
                local_name: "STALE_NET".to_string(),
                full_local_name: "/BUS".to_string(),
                sheet_instance_path: "/child".to_string(),
                members: Vec::new(),
            },
            driver_connection: ReducedProjectConnection {
                net_code: 0,
                connection_type: ReducedProjectConnectionType::Net,
                name: "/BUS".to_string(),
                local_name: "STALE_NET".to_string(),
                full_local_name: "/BUS".to_string(),
                sheet_instance_path: "/child".to_string(),
                members: Vec::new(),
            },
            chosen_driver_index: Some(0),
            drivers: vec![ReducedProjectStrongDriver {
                kind: ReducedProjectDriverKind::Label,
                priority: crate::connectivity::reduced_local_label_driver_priority(),
                connection: ReducedProjectConnection {
                    net_code: 0,
                    connection_type: ReducedProjectConnectionType::Bus,
                    name: "/BUS".to_string(),
                    local_name: "RANKED_BUS".to_string(),
                    full_local_name: "/BUS".to_string(),
                    sheet_instance_path: "/child".to_string(),
                    members: vec![ReducedBusMember {
                        net_code: 0,
                        name: "BUS0".to_string(),
                        local_name: "BUS0".to_string(),
                        full_local_name: "/child/BUS0".to_string(),
                        vector_index: Some(0),
                        kind: ReducedBusMemberKind::Net,
                        members: Vec::new(),
                    }],
                },
                identity: None,
            }],
            class: String::new(),
            netclasses: Default::default(),
            source_items: BTreeMap::new(),
            has_no_connect: false,
            sheet_instance_path: "/child".to_string(),
            anchor: PointKey(0, 0),
            points: Vec::new(),
            nodes: Vec::new(),
            base_pins: Vec::new(),
            label_links: Vec::new(),
            no_connect_points: Vec::new(),
            hier_sheet_pins: Vec::new(),
            hier_ports: vec![ReducedHierPortLink {
                schematic_path: std::path::PathBuf::from("child.kicad_sch"),
                at: PointKey(0, 0),
                connection: ReducedProjectConnection {
                    net_code: 0,
                    connection_type: ReducedProjectConnectionType::Net,
                    name: "/BUS".to_string(),
                    local_name: "MATCH".to_string(),
                    full_local_name: "/BUS".to_string(),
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
            hier_parent_index: Some(0),
            hier_child_indexes: Vec::new(),
        },
    ];

    let live_subgraphs = build_live_reduced_subgraph_handles(&graph);
    live_subgraphs[1].borrow_mut().chosen_driver = None;

    LiveReducedSubgraph::refresh_post_propagation_item_connections(&live_subgraphs[0]);

    assert_eq!(
        live_subgraphs[0]
            .borrow()
            .driver_connection
            .borrow()
            .connection_type,
        ReducedProjectConnectionType::Bus
    );
}

#[test]
fn live_post_propagation_sheet_pin_bus_promotion_uses_effective_child_bus_when_raw_child_connection_is_stale()
 {
    let graph = vec![
        ReducedProjectSubgraphEntry {
            subgraph_code: 1,
            code: 1,
            name: "/BUS".to_string(),
            resolved_connection: ReducedProjectConnection {
                net_code: 0,
                connection_type: ReducedProjectConnectionType::Net,
                name: "/BUS".to_string(),
                local_name: "PIN_SHOWN".to_string(),
                full_local_name: "/BUS".to_string(),
                sheet_instance_path: String::new(),
                members: Vec::new(),
            },
            driver_connection: ReducedProjectConnection {
                net_code: 0,
                connection_type: ReducedProjectConnectionType::Net,
                name: "/BUS".to_string(),
                local_name: "PIN_SHOWN".to_string(),
                full_local_name: "/BUS".to_string(),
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
            hier_sheet_pins: vec![ReducedHierSheetPinLink {
                schematic_path: std::path::PathBuf::from("root.kicad_sch"),
                at: PointKey(0, 0),
                child_sheet_uuid: Some("child-sheet".to_string()),
                connection: ReducedProjectConnection {
                    net_code: 0,
                    connection_type: ReducedProjectConnectionType::Net,
                    name: "/BUS".to_string(),
                    local_name: "MATCH".to_string(),
                    full_local_name: "/BUS".to_string(),
                    sheet_instance_path: String::new(),
                    members: Vec::new(),
                },
            }],
            hier_ports: Vec::new(),
            bus_members: Vec::new(),
            bus_items: Vec::new(),
            wire_items: Vec::new(),
            bus_neighbor_links: Vec::new(),
            bus_parent_links: Vec::new(),
            bus_parent_indexes: Vec::new(),
            hier_parent_index: None,
            hier_child_indexes: vec![1],
        },
        ReducedProjectSubgraphEntry {
            subgraph_code: 2,
            code: 2,
            name: "/BUS".to_string(),
            resolved_connection: ReducedProjectConnection {
                net_code: 0,
                connection_type: ReducedProjectConnectionType::Net,
                name: "/BUS".to_string(),
                local_name: "STALE_NET".to_string(),
                full_local_name: "/BUS".to_string(),
                sheet_instance_path: "/child".to_string(),
                members: Vec::new(),
            },
            driver_connection: ReducedProjectConnection {
                net_code: 0,
                connection_type: ReducedProjectConnectionType::Net,
                name: "/BUS".to_string(),
                local_name: "STALE_NET".to_string(),
                full_local_name: "/BUS".to_string(),
                sheet_instance_path: "/child".to_string(),
                members: Vec::new(),
            },
            chosen_driver_index: Some(0),
            drivers: vec![ReducedProjectStrongDriver {
                kind: ReducedProjectDriverKind::Label,
                priority: crate::connectivity::reduced_local_label_driver_priority(),
                connection: ReducedProjectConnection {
                    net_code: 0,
                    connection_type: ReducedProjectConnectionType::Bus,
                    name: "/BUS".to_string(),
                    local_name: "RANKED_BUS".to_string(),
                    full_local_name: "/BUS".to_string(),
                    sheet_instance_path: "/child".to_string(),
                    members: vec![ReducedBusMember {
                        net_code: 0,
                        name: "BUS0".to_string(),
                        local_name: "BUS0".to_string(),
                        full_local_name: "/child/BUS0".to_string(),
                        vector_index: Some(0),
                        kind: ReducedBusMemberKind::Net,
                        members: Vec::new(),
                    }],
                },
                identity: None,
            }],
            class: String::new(),
            netclasses: Default::default(),
            source_items: BTreeMap::new(),
            has_no_connect: false,
            sheet_instance_path: "/child".to_string(),
            anchor: PointKey(0, 0),
            points: Vec::new(),
            nodes: Vec::new(),
            base_pins: Vec::new(),
            label_links: Vec::new(),
            no_connect_points: Vec::new(),
            hier_sheet_pins: Vec::new(),
            hier_ports: vec![ReducedHierPortLink {
                schematic_path: std::path::PathBuf::from("child.kicad_sch"),
                at: PointKey(0, 0),
                connection: ReducedProjectConnection {
                    net_code: 0,
                    connection_type: ReducedProjectConnectionType::Net,
                    name: "/BUS".to_string(),
                    local_name: "MATCH".to_string(),
                    full_local_name: "/BUS".to_string(),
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
            hier_parent_index: Some(0),
            hier_child_indexes: Vec::new(),
        },
    ];

    let live_subgraphs = build_live_reduced_subgraph_handles(&graph);
    assert_eq!(
        crate::connectivity::live_reduced_subgraph_effective_driver_connection(&live_subgraphs[1].borrow())
            .borrow()
            .connection_type,
        ReducedProjectConnectionType::Bus
    );
    assert_eq!(
        live_subgraphs[1]
            .borrow()
            .driver_connection
            .borrow()
            .connection_type,
        ReducedProjectConnectionType::Bus
    );
    live_subgraphs[1].borrow_mut().driver_connection = Rc::new(RefCell::new(
        ReducedProjectConnection {
            net_code: 0,
            connection_type: ReducedProjectConnectionType::Net,
            name: "/BUS".to_string(),
            local_name: "STALE_NET".to_string(),
            full_local_name: "/BUS".to_string(),
            sheet_instance_path: "/child".to_string(),
            members: Vec::new(),
        }
        .into(),
    ));
    assert_eq!(
        crate::connectivity::live_reduced_subgraph_effective_driver_connection(&live_subgraphs[1].borrow())
            .borrow()
            .connection_type,
        ReducedProjectConnectionType::Bus
    );
    assert_eq!(
        live_subgraphs[1]
            .borrow()
            .driver_connection
            .borrow()
            .connection_type,
        ReducedProjectConnectionType::Net
    );

    LiveReducedSubgraph::refresh_post_propagation_item_connections(&live_subgraphs[0]);

    assert_eq!(
        live_subgraphs[0]
            .borrow()
            .driver_connection
            .borrow()
            .connection_type,
        ReducedProjectConnectionType::Bus
    );
}

#[test]
fn live_post_propagation_does_not_promote_child_hier_port_only_net_to_bus() {
    let graph = vec![
        ReducedProjectSubgraphEntry {
            subgraph_code: 1,
            code: 1,
            name: "/BUS".to_string(),
            resolved_connection: ReducedProjectConnection {
                net_code: 0,
                connection_type: ReducedProjectConnectionType::Net,
                name: "/BUS".to_string(),
                local_name: "BUS".to_string(),
                full_local_name: "/BUS".to_string(),
                sheet_instance_path: String::new(),
                members: Vec::new(),
            },
            driver_connection: ReducedProjectConnection {
                net_code: 0,
                connection_type: ReducedProjectConnectionType::Net,
                name: "/BUS".to_string(),
                local_name: "BUS".to_string(),
                full_local_name: "/BUS".to_string(),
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
            hier_child_indexes: vec![1],
        },
        ReducedProjectSubgraphEntry {
            subgraph_code: 2,
            code: 2,
            name: "/BUS".to_string(),
            resolved_connection: ReducedProjectConnection {
                net_code: 0,
                connection_type: ReducedProjectConnectionType::Net,
                name: "/BUS".to_string(),
                local_name: "BUS".to_string(),
                full_local_name: "/BUS".to_string(),
                sheet_instance_path: "/child".to_string(),
                members: Vec::new(),
            },
            driver_connection: ReducedProjectConnection {
                net_code: 0,
                connection_type: ReducedProjectConnectionType::Net,
                name: "/BUS".to_string(),
                local_name: "BUS".to_string(),
                full_local_name: "/BUS".to_string(),
                sheet_instance_path: "/child".to_string(),
                members: Vec::new(),
            },
            chosen_driver_index: None,
            drivers: Vec::new(),
            class: String::new(),
            netclasses: Default::default(),
            source_items: BTreeMap::new(),
            has_no_connect: false,
            sheet_instance_path: "/child".to_string(),
            anchor: PointKey(0, 0),
            points: Vec::new(),
            nodes: Vec::new(),
            base_pins: Vec::new(),
            label_links: Vec::new(),
            no_connect_points: Vec::new(),
            hier_sheet_pins: Vec::new(),
            hier_ports: vec![ReducedHierPortLink {
                schematic_path: std::path::PathBuf::from("child.kicad_sch"),
                at: PointKey(0, 0),
                connection: ReducedProjectConnection {
                    net_code: 0,
                    connection_type: ReducedProjectConnectionType::Bus,
                    name: "/BUS".to_string(),
                    local_name: "BUS".to_string(),
                    full_local_name: "/BUS".to_string(),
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
            hier_parent_index: Some(0),
            hier_child_indexes: Vec::new(),
        },
    ];

    let live_subgraphs = build_live_reduced_subgraph_handles(&graph);
    LiveReducedSubgraph::refresh_post_propagation_item_connections(&live_subgraphs[1]);

    assert_eq!(
        live_subgraphs[1]
            .borrow()
            .driver_connection
            .borrow()
            .connection_type,
        ReducedProjectConnectionType::Net
    );
}

#[test]
fn live_item_connection_refresh_skips_bus_net_type_mismatches() {
    let reduced = vec![ReducedProjectSubgraphEntry {
        subgraph_code: 1,
        code: 1,
        name: "BUS".to_string(),
        resolved_connection: ReducedProjectConnection {
            net_code: 1,
            connection_type: ReducedProjectConnectionType::Bus,
            name: "BUS".to_string(),
            local_name: "BUS".to_string(),
            full_local_name: "BUS".to_string(),
            sheet_instance_path: String::new(),
            members: vec![ReducedBusMember {
                net_code: 2,
                name: "BUS0".to_string(),
                local_name: "BUS0".to_string(),
                full_local_name: "BUS0".to_string(),
                vector_index: Some(0),
                kind: ReducedBusMemberKind::Net,
                members: Vec::new(),
            }],
        },
        driver_connection: ReducedProjectConnection {
            net_code: 1,
            connection_type: ReducedProjectConnectionType::Bus,
            name: "BUS".to_string(),
            local_name: "BUS".to_string(),
            full_local_name: "BUS".to_string(),
            sheet_instance_path: String::new(),
            members: vec![ReducedBusMember {
                net_code: 2,
                name: "BUS0".to_string(),
                local_name: "BUS0".to_string(),
                full_local_name: "BUS0".to_string(),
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
                net_code: 3,
                connection_type: ReducedProjectConnectionType::Net,
                name: "SIG".to_string(),
                local_name: "SIG".to_string(),
                full_local_name: "SIG".to_string(),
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
    assert_eq!(connection.borrow().name, "SIG");
}

#[test]
fn live_item_connection_refresh_skips_ranked_primary_sheet_pin_when_chosen_missing() {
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
            kind: ReducedProjectDriverKind::SheetPin,
            priority: crate::connectivity::reduced_sheet_pin_driver_priority(),
            connection: ReducedProjectConnection {
                net_code: 1,
                connection_type: ReducedProjectConnectionType::Net,
                name: "/SIG".to_string(),
                local_name: "SIG".to_string(),
                full_local_name: "/SIG".to_string(),
                sheet_instance_path: String::new(),
                members: Vec::new(),
            },
            identity: Some(crate::connectivity::ReducedProjectDriverIdentity::SheetPin {
                schematic_path: std::path::PathBuf::from("root.kicad_sch"),
                at: PointKey(0, 0),
                child_sheet_uuid: Some("child-sheet".to_string()),
                sheet_pin_rank: 0,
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
        label_links: Vec::new(),
        no_connect_points: Vec::new(),
        hier_sheet_pins: vec![ReducedHierSheetPinLink {
            schematic_path: std::path::PathBuf::from("root.kicad_sch"),
            at: PointKey(0, 0),
            child_sheet_uuid: Some("child-sheet".to_string()),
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

    let connection = handles[0].borrow().hier_sheet_pins[0]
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
fn live_primary_driver_fallback_prefers_output_sheet_pin_for_equal_priority() {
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
    handles[0].borrow_mut().chosen_driver = None;

    let primary = crate::connectivity::live_reduced_subgraph_primary_driver(&handles[0].borrow())
        .expect("ranked primary driver");
    let snapshot = primary.borrow().snapshot();

    assert_eq!(snapshot.connection.local_name, "ZZZ");
    assert_eq!(snapshot.connection.name, "/ZZZ");
    assert!(matches!(
        snapshot.identity,
        Some(crate::connectivity::ReducedProjectDriverIdentity::SheetPin {
            sheet_pin_rank,
            ..
        }) if sheet_pin_rank == crate::connectivity::reduced_sheet_pin_driver_rank(SheetPinShape::Output)
    ));
}

#[test]
fn reduced_live_post_propagation_promotes_sheet_pin_nets_to_bus() {
    let mut graph = vec![
        ReducedProjectSubgraphEntry {
            subgraph_code: 1,
            code: 1,
            name: "/BUS".to_string(),
            resolved_connection: ReducedProjectConnection {
                net_code: 0,
                connection_type: ReducedProjectConnectionType::Net,
                name: "/BUS".to_string(),
                local_name: "BUS".to_string(),
                full_local_name: "/BUS".to_string(),
                sheet_instance_path: String::new(),
                members: Vec::new(),
            },
            driver_connection: ReducedProjectConnection {
                net_code: 0,
                connection_type: ReducedProjectConnectionType::Net,
                name: "/BUS".to_string(),
                local_name: "BUS".to_string(),
                full_local_name: "/BUS".to_string(),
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
            hier_sheet_pins: vec![ReducedHierSheetPinLink {
                schematic_path: std::path::PathBuf::from("root.kicad_sch"),
                at: PointKey(0, 0),
                child_sheet_uuid: Some("child-sheet".to_string()),
                connection: ReducedProjectConnection {
                    net_code: 0,
                    connection_type: ReducedProjectConnectionType::Net,
                    name: "/BUS".to_string(),
                    local_name: "BUS".to_string(),
                    full_local_name: "/BUS".to_string(),
                    sheet_instance_path: String::new(),
                    members: Vec::new(),
                },
            }],
            hier_ports: Vec::new(),
            bus_members: Vec::new(),
            bus_items: Vec::new(),
            wire_items: Vec::new(),
            bus_neighbor_links: Vec::new(),
            bus_parent_links: Vec::new(),
            bus_parent_indexes: Vec::new(),
            hier_parent_index: None,
            hier_child_indexes: vec![1],
        },
        ReducedProjectSubgraphEntry {
            subgraph_code: 2,
            code: 2,
            name: "/BUS".to_string(),
            resolved_connection: ReducedProjectConnection {
                net_code: 0,
                connection_type: ReducedProjectConnectionType::Bus,
                name: "/BUS".to_string(),
                local_name: "BUS".to_string(),
                full_local_name: "/BUS".to_string(),
                sheet_instance_path: "/child".to_string(),
                members: vec![ReducedBusMember {
                    net_code: 0,
                    name: "BUS0".to_string(),
                    local_name: "BUS0".to_string(),
                    full_local_name: "/child/BUS0".to_string(),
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
                sheet_instance_path: "/child".to_string(),
                members: vec![ReducedBusMember {
                    net_code: 0,
                    name: "BUS0".to_string(),
                    local_name: "BUS0".to_string(),
                    full_local_name: "/child/BUS0".to_string(),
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
            sheet_instance_path: "/child".to_string(),
            anchor: PointKey(0, 0),
            points: Vec::new(),
            nodes: Vec::new(),
            base_pins: Vec::new(),
            label_links: Vec::new(),
            no_connect_points: Vec::new(),
            hier_sheet_pins: Vec::new(),
            hier_ports: vec![ReducedHierPortLink {
                schematic_path: std::path::PathBuf::from("child.kicad_sch"),
                at: PointKey(0, 0),
                connection: ReducedProjectConnection {
                    net_code: 0,
                    connection_type: ReducedProjectConnectionType::Bus,
                    name: "/BUS".to_string(),
                    local_name: "BUS".to_string(),
                    full_local_name: "/BUS".to_string(),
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
            hier_parent_index: Some(0),
            hier_child_indexes: Vec::new(),
        },
    ];

    let live_subgraphs = build_live_reduced_subgraph_handles(&graph);
    for handle in &live_subgraphs {
        LiveReducedSubgraph::refresh_post_propagation_item_connections(handle);
        assert!(!handle.borrow().dirty);
    }
    apply_live_reduced_driver_connections_from_handles(&mut graph, &live_subgraphs);

    assert_eq!(
        graph[0].driver_connection.connection_type,
        ReducedProjectConnectionType::Bus
    );
    assert!(graph[0].driver_connection.members.is_empty());
}

#[test]
fn reduced_live_post_propagation_promotes_sheet_pin_group_bus_only_to_bus_type() {
    let mut graph = vec![
        ReducedProjectSubgraphEntry {
            subgraph_code: 1,
            code: 1,
            name: "/BUS".to_string(),
            resolved_connection: ReducedProjectConnection {
                net_code: 0,
                connection_type: ReducedProjectConnectionType::Net,
                name: "/BUS".to_string(),
                local_name: "BUS".to_string(),
                full_local_name: "/BUS".to_string(),
                sheet_instance_path: String::new(),
                members: Vec::new(),
            },
            driver_connection: ReducedProjectConnection {
                net_code: 0,
                connection_type: ReducedProjectConnectionType::Net,
                name: "/BUS".to_string(),
                local_name: "BUS".to_string(),
                full_local_name: "/BUS".to_string(),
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
            hier_sheet_pins: vec![ReducedHierSheetPinLink {
                schematic_path: std::path::PathBuf::from("root.kicad_sch"),
                at: PointKey(0, 0),
                child_sheet_uuid: Some("child-sheet".to_string()),
                connection: ReducedProjectConnection {
                    net_code: 0,
                    connection_type: ReducedProjectConnectionType::Net,
                    name: "/BUS".to_string(),
                    local_name: "BUS".to_string(),
                    full_local_name: "/BUS".to_string(),
                    sheet_instance_path: String::new(),
                    members: Vec::new(),
                },
            }],
            hier_ports: Vec::new(),
            bus_members: Vec::new(),
            bus_items: Vec::new(),
            wire_items: Vec::new(),
            bus_neighbor_links: Vec::new(),
            bus_parent_links: Vec::new(),
            bus_parent_indexes: Vec::new(),
            hier_parent_index: None,
            hier_child_indexes: vec![1],
        },
        ReducedProjectSubgraphEntry {
            subgraph_code: 2,
            code: 2,
            name: "/BUS".to_string(),
            resolved_connection: ReducedProjectConnection {
                net_code: 0,
                connection_type: ReducedProjectConnectionType::BusGroup,
                name: "/BUS".to_string(),
                local_name: "BUS".to_string(),
                full_local_name: "/BUS".to_string(),
                sheet_instance_path: "/child".to_string(),
                members: vec![ReducedBusMember {
                    net_code: 0,
                    name: "GRP".to_string(),
                    local_name: "GRP".to_string(),
                    full_local_name: "/child/GRP".to_string(),
                    vector_index: None,
                    kind: ReducedBusMemberKind::Bus,
                    members: vec![ReducedBusMember {
                        net_code: 0,
                        name: "GRP0".to_string(),
                        local_name: "GRP0".to_string(),
                        full_local_name: "/child/GRP0".to_string(),
                        vector_index: Some(0),
                        kind: ReducedBusMemberKind::Net,
                        members: Vec::new(),
                    }],
                }],
            },
            driver_connection: ReducedProjectConnection {
                net_code: 0,
                connection_type: ReducedProjectConnectionType::BusGroup,
                name: "/BUS".to_string(),
                local_name: "BUS".to_string(),
                full_local_name: "/BUS".to_string(),
                sheet_instance_path: "/child".to_string(),
                members: vec![ReducedBusMember {
                    net_code: 0,
                    name: "GRP".to_string(),
                    local_name: "GRP".to_string(),
                    full_local_name: "/child/GRP".to_string(),
                    vector_index: None,
                    kind: ReducedBusMemberKind::Bus,
                    members: vec![ReducedBusMember {
                        net_code: 0,
                        name: "GRP0".to_string(),
                        local_name: "GRP0".to_string(),
                        full_local_name: "/child/GRP0".to_string(),
                        vector_index: Some(0),
                        kind: ReducedBusMemberKind::Net,
                        members: Vec::new(),
                    }],
                }],
            },
            chosen_driver_index: None,
            drivers: Vec::new(),
            class: String::new(),
            netclasses: Default::default(),
            source_items: BTreeMap::new(),
            has_no_connect: false,
            sheet_instance_path: "/child".to_string(),
            anchor: PointKey(0, 0),
            points: Vec::new(),
            nodes: Vec::new(),
            base_pins: Vec::new(),
            label_links: Vec::new(),
            no_connect_points: Vec::new(),
            hier_sheet_pins: Vec::new(),
            hier_ports: vec![ReducedHierPortLink {
                schematic_path: std::path::PathBuf::from("child.kicad_sch"),
                at: PointKey(0, 0),
                connection: ReducedProjectConnection {
                    net_code: 0,
                    connection_type: ReducedProjectConnectionType::BusGroup,
                    name: "/BUS".to_string(),
                    local_name: "BUS".to_string(),
                    full_local_name: "/BUS".to_string(),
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
            hier_parent_index: Some(0),
            hier_child_indexes: Vec::new(),
        },
    ];

    let live_subgraphs = build_live_reduced_subgraph_handles(&graph);
    for handle in &live_subgraphs {
        LiveReducedSubgraph::refresh_post_propagation_item_connections(handle);
        assert!(!handle.borrow().dirty);
    }
    apply_live_reduced_driver_connections_from_handles(&mut graph, &live_subgraphs);

    assert_eq!(
        graph[0].driver_connection.connection_type,
        ReducedProjectConnectionType::Bus
    );
    assert!(graph[0].driver_connection.members.is_empty());
}

#[test]
fn reduced_process_subgraphs_strong_driver_gate_promotes_unique_sheet_pin_only() {
    let sheet_pin_driver = ReducedProjectStrongDriver {
        kind: ReducedProjectDriverKind::SheetPin,
        priority: crate::connectivity::reduced_sheet_pin_driver_priority(),
        connection: test_net_connection("/SIG", "SIG", "/SIG", ""),
        identity: None,
    };
    let pin_driver = ReducedProjectStrongDriver {
        kind: ReducedProjectDriverKind::Pin,
        priority: crate::connectivity::reduced_pin_driver_priority(),
        connection: test_net_connection("/SIG", "SIG", "/SIG", ""),
        identity: None,
    };
    let label_driver = ReducedProjectStrongDriver {
        kind: ReducedProjectDriverKind::Label,
        priority: crate::connectivity::reduced_local_label_driver_priority(),
        connection: test_net_connection("/SIG", "SIG", "/SIG", ""),
        identity: None,
    };

    let mut subgraphs = vec![
        test_net_subgraph(
            1,
            test_bus_connection(
                "/BUS",
                "BUS",
                "/BUS",
                "",
                vec![test_bus_member("SIG", "SIG", "/SIG")],
            ),
            Vec::new(),
            "",
        ),
        test_net_subgraph(
            2,
            test_net_connection("/SIG", "SIG", "/SIG", ""),
            vec![pin_driver],
            "",
        ),
        test_net_subgraph(
            3,
            test_net_connection("/SIG", "SIG", "/SIG", ""),
            vec![sheet_pin_driver],
            "",
        ),
        test_net_subgraph(
            4,
            test_net_connection("/SIG", "SIG", "/SIG", ""),
            vec![label_driver],
            "",
        ),
    ];
    subgraphs[2].chosen_driver_index = Some(0);
    subgraphs[3].chosen_driver_index = Some(0);

    let unique_sheet_pin_map = BTreeMap::from([(
        "".to_string(),
        BTreeMap::from([("/SIG".to_string(), vec![2])]),
    )]);
    assert!(!crate::connectivity::reduced_project_subgraph_has_process_strong_driver(
        &subgraphs,
        &unique_sheet_pin_map,
        0
    ));
    assert!(!crate::connectivity::reduced_project_subgraph_has_process_strong_driver(
        &subgraphs,
        &unique_sheet_pin_map,
        1
    ));
    assert!(crate::connectivity::reduced_project_subgraph_has_process_strong_driver(
        &subgraphs,
        &unique_sheet_pin_map,
        2
    ));
    assert!(crate::connectivity::reduced_project_subgraph_has_process_strong_driver(
        &subgraphs,
        &unique_sheet_pin_map,
        3
    ));

    let conflicting_sheet_pin_map = BTreeMap::from([(
        "".to_string(),
        BTreeMap::from([("/SIG".to_string(), vec![2, 3])]),
    )]);
    assert!(!crate::connectivity::reduced_project_subgraph_has_process_strong_driver(
        &subgraphs,
        &conflicting_sheet_pin_map,
        2
    ));
}

#[test]
fn reduced_process_subgraphs_renames_prefixless_weak_bus_groups_with_bus_prefix() {
    let bus_group_driver = ReducedProjectStrongDriver {
        kind: ReducedProjectDriverKind::Pin,
        priority: crate::connectivity::reduced_pin_driver_priority(),
        connection: ReducedProjectConnection {
            net_code: 0,
            connection_type: ReducedProjectConnectionType::BusGroup,
            name: "{A B}".to_string(),
            local_name: "{A B}".to_string(),
            full_local_name: "{A B}".to_string(),
            sheet_instance_path: String::new(),
            members: Vec::new(),
        },
        identity: None,
    };
    let mut subgraphs = vec![
        test_net_subgraph(
            1,
            ReducedProjectConnection {
                net_code: 0,
                connection_type: ReducedProjectConnectionType::BusGroup,
                name: "{A B}".to_string(),
                local_name: "{A B}".to_string(),
                full_local_name: "{A B}".to_string(),
                sheet_instance_path: String::new(),
                members: Vec::new(),
            },
            vec![bus_group_driver.clone()],
            "",
        ),
        test_net_subgraph(
            2,
            ReducedProjectConnection {
                net_code: 0,
                connection_type: ReducedProjectConnectionType::BusGroup,
                name: "{A B}".to_string(),
                local_name: "{A B}".to_string(),
                full_local_name: "{A B}".to_string(),
                sheet_instance_path: String::new(),
                members: Vec::new(),
            },
            vec![bus_group_driver],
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

    assert_eq!(subgraphs[0].driver_connection.name, "BUS_1{A B}");
    assert_eq!(subgraphs[0].driver_connection.local_name, "BUS_1{A B}");
    assert_eq!(subgraphs[0].driver_connection.full_local_name, "BUS_1{A B}");
    assert_eq!(subgraphs[1].driver_connection.name, "{A B}");
    assert_eq!(by_name.get("BUS_1{A B}"), Some(&vec![0]));
    assert_eq!(by_name.get("{A B}"), Some(&vec![1]));
}

#[test]
fn reduced_live_net_connection_from_label_name_preserves_bus_kind_syntax() {
    let net = crate::connectivity::reduced_live_net_connection_from_label_name("/SIG", "");
    let bus = crate::connectivity::reduced_live_net_connection_from_label_name("BUS[0..3]", "");
    let group = crate::connectivity::reduced_live_net_connection_from_label_name("BUS{A B}", "");

    assert_eq!(net.connection_type, ReducedProjectConnectionType::Net);
    assert_eq!(bus.connection_type, ReducedProjectConnectionType::Bus);
    assert_eq!(bus.members.len(), 4);
    assert_eq!(bus.members[0].borrow().name, "BUS0");
    assert_eq!(bus.members[0].borrow().vector_index, Some(0));
    assert_eq!(
        group.connection_type,
        ReducedProjectConnectionType::BusGroup
    );
    assert_eq!(group.members.len(), 2);
    assert_eq!(group.members[0].borrow().local_name, "BUS.A");
    assert_eq!(group.members[1].borrow().local_name, "BUS.B");
}

#[test]
fn reduced_live_net_connection_from_label_name_preserves_nested_group_leaf_names() {
    let group = crate::connectivity::reduced_live_net_connection_from_label_name("USB{PAIR{DP DM} AUX}", "");

    assert_eq!(
        group.connection_type,
        ReducedProjectConnectionType::BusGroup
    );
    let member_names = group
        .members
        .iter()
        .map(|member| member.borrow().local_name.clone())
        .collect::<Vec<_>>();
    assert!(member_names.iter().any(|name| name == "USB.PAIR.DP"));
    assert!(member_names.iter().any(|name| name == "USB.PAIR.DM"));
    assert!(member_names.iter().any(|name| name == "USB.AUX"));
}

#[test]
fn dynamic_power_fixture_child_hier_labels_resolve_param_per_instance() {
    let root_path =
        crate::test_support::upstream_fixture("ERC_dynamic_power_symbol_test.kicad_sch");
    let loaded = load_schematic_tree(&root_path).expect("load tree");
    let child_paths = loaded
        .sheet_paths
        .iter()
        .filter(|sheet_path| {
            sheet_path
                .schematic_path
                .ends_with("erc_test_dynamic_power_symbol_subsheet.kicad_sch")
        })
        .cloned()
        .collect::<Vec<_>>();
    let child_schematic = loaded
        .schematics
        .iter()
        .find(|schematic| {
            schematic
                .path
                .ends_with("erc_test_dynamic_power_symbol_subsheet.kicad_sch")
        })
        .expect("child schematic");
    let param_label = child_schematic
        .screen
        .items
        .iter()
        .find_map(|item| match item {
            SchItem::Label(label) if label.text == "${param}" => Some(label),
            _ => None,
        })
        .expect("param hier label");

    let mut shown = child_paths
        .iter()
        .map(|sheet_path| {
            crate::loader::shown_label_text_without_connectivity(
                &loaded.schematics,
                &loaded.sheet_paths,
                sheet_path,
                loaded.project.as_ref(),
                None,
                param_label,
            )
        })
        .collect::<Vec<_>>();
    shown.sort();

    assert_eq!(
        shown,
        vec![
            "param_subsheet".to_string(),
            "param_subsheet_1".to_string(),
            "param_subsheet_2".to_string(),
        ]
    );
}

#[test]
fn dynamic_power_fixture_child_local_power_value_uses_sheet_number_text() {
    let root_path =
        crate::test_support::upstream_fixture("ERC_dynamic_power_symbol_test.kicad_sch");
    let loaded = load_schematic_tree(&root_path).expect("load tree");
    let child_paths = loaded
        .sheet_paths
        .iter()
        .filter(|sheet_path| {
            sheet_path
                .schematic_path
                .ends_with("erc_test_dynamic_power_symbol_subsheet.kicad_sch")
        })
        .cloned()
        .collect::<Vec<_>>();
    let child_schematic = loaded
        .schematics
        .iter()
        .find(|schematic| {
            schematic
                .path
                .ends_with("erc_test_dynamic_power_symbol_subsheet.kicad_sch")
        })
        .expect("child schematic");
    let local_power = child_schematic
        .screen
        .items
        .iter()
        .find_map(|item| match item {
            SchItem::Symbol(symbol) if symbol.lib_id == ".Project_Library:REF${#}" => {
                Some(symbol)
            }
            _ => None,
        })
        .expect("local power symbol");

    let mut shown = child_paths
        .iter()
        .map(|sheet_path| {
            crate::loader::resolved_symbol_text_property_value(
                &loaded.schematics,
                &loaded.sheet_paths,
                sheet_path,
                loaded.project.as_ref(),
                None,
                local_power,
                "Value",
            )
            .expect("resolved local power value")
        })
        .collect::<Vec<_>>();
    shown.sort();

    assert_eq!(
        shown,
        vec!["REF2".to_string(), "REF3".to_string(), "REF4".to_string()]
    );
}

