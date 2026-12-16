#![allow(unused_imports)]
pub(super) use super::{
    ConnectedItemsCache, LiveProjectBusMember, LiveProjectConnection, LiveReducedSubgraph,
    LiveReducedSubgraphHandle, PointKey, ReducedBusMember, ReducedBusMemberKind,
    ReducedHierPortLink, ReducedHierSheetPinLink, ReducedLabelLink, ReducedNetBasePinKey,
    ReducedNoConnectPoint, ReducedProjectBasePin, ReducedProjectBusNeighborLink,
    ReducedProjectConnection, ReducedProjectConnectionType, ReducedProjectDriverKind,
    ReducedProjectGraphInputs, ReducedProjectLabelConnectivityDiagnosticKind,
    ReducedProjectLabelNameCaches, ReducedProjectNetGraph, ReducedProjectNetIdentity,
    ReducedProjectStrongDriver, ReducedProjectSubgraphEntry, ReducedProjectSymbolPin,
    ReducedSubgraphWireItem, apply_live_reduced_driver_connections_from_handles,
    build_live_reduced_name_caches_from_handles, build_live_reduced_subgraph_handles,
    clone_reduced_connection_into_live_connection_owner,
    rebuild_reduced_project_graph_name_caches, recache_live_reduced_subgraph_name_from_handles,
    recache_live_reduced_subgraph_name_handle_cache_from_handles, reduced_bus_member_objects,
    reduced_project_label_connectivity_diagnostics,
    reduced_project_label_connectivity_subgraphs, reduced_project_netclass_assignments,
    reduced_project_pin_not_connected_candidates, refresh_reduced_live_graph_propagation,
    resolve_reduced_net_name_at, resolve_reduced_project_driver_name_for_label,
    resolve_reduced_project_net_at, resolve_reduced_project_net_for_label,
};
pub(super) use crate::connectivity::{
    ReducedProjectDriverIdentity, reduced_global_label_driver_priority,
    reduced_sheet_pin_driver_priority,
};
pub(super) use crate::core::SchematicProject;
pub(super) use crate::loader::load_schematic_tree;
pub(super) use crate::model::{LabelKind, SchItem, Schematic, Screen, SheetPinShape};
pub(super) use crate::parser::parse_schematic_file;
pub(super) use std::cell::RefCell;
pub(super) use std::collections::{BTreeMap, BTreeSet};
pub(super) use std::env;
pub(super) use std::fs;
pub(super) use std::rc::{Rc, Weak};
pub(super) use std::time::{SystemTime, UNIX_EPOCH};



pub(super) fn test_net_connection(
    name: &str,
    local_name: &str,
    full_local_name: &str,
    sheet_instance_path: &str,
) -> ReducedProjectConnection {
    ReducedProjectConnection {
        net_code: 0,
        connection_type: ReducedProjectConnectionType::Net,
        name: name.to_string(),
        local_name: local_name.to_string(),
        full_local_name: full_local_name.to_string(),
        sheet_instance_path: sheet_instance_path.to_string(),
        members: Vec::new(),
    }
}

pub(super) fn test_bus_member(name: &str, local_name: &str, full_local_name: &str) -> ReducedBusMember {
    ReducedBusMember {
        net_code: 0,
        name: name.to_string(),
        local_name: local_name.to_string(),
        full_local_name: full_local_name.to_string(),
        vector_index: None,
        kind: ReducedBusMemberKind::Net,
        members: Vec::new(),
    }
}

pub(super) fn test_bus_connection(
    name: &str,
    local_name: &str,
    full_local_name: &str,
    sheet_instance_path: &str,
    members: Vec<ReducedBusMember>,
) -> ReducedProjectConnection {
    ReducedProjectConnection {
        net_code: 0,
        connection_type: ReducedProjectConnectionType::Bus,
        name: name.to_string(),
        local_name: local_name.to_string(),
        full_local_name: full_local_name.to_string(),
        sheet_instance_path: sheet_instance_path.to_string(),
        members,
    }
}

pub(super) fn test_net_subgraph(
    subgraph_code: usize,
    driver_connection: ReducedProjectConnection,
    drivers: Vec<ReducedProjectStrongDriver>,
    sheet_instance_path: &str,
) -> ReducedProjectSubgraphEntry {
    ReducedProjectSubgraphEntry {
        subgraph_code,
        code: subgraph_code,
        name: driver_connection.name.clone(),
        resolved_connection: driver_connection.clone(),
        driver_connection,
        chosen_driver_index: None,
        drivers,
        class: String::new(),
        netclasses: Default::default(),
        source_items: BTreeMap::new(),
        has_no_connect: false,
        sheet_instance_path: sheet_instance_path.to_string(),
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
    }
}

pub(super) fn test_power_driver(connection: ReducedProjectConnection) -> ReducedProjectStrongDriver {
    ReducedProjectStrongDriver {
        kind: ReducedProjectDriverKind::PowerPin,
        priority: 6,
        connection,
        identity: None,
    }
}

pub(super) fn test_base_pin(
    sheet_instance_path: &str,
    symbol_uuid: &str,
    at: PointKey,
    number: &str,
    electrical_type: &str,
    connection: ReducedProjectConnection,
) -> ReducedProjectBasePin {
    ReducedProjectBasePin {
        schematic_path: std::path::PathBuf::from("root.kicad_sch"),
        key: ReducedNetBasePinKey {
            sheet_instance_path: sheet_instance_path.to_string(),
            symbol_uuid: Some(symbol_uuid.to_string()),
            at,
            name: Some(number.to_string()),
            number: Some(number.to_string()),
        },
        reference: None,
        number: Some(number.to_string()),
        electrical_type: Some(electrical_type.to_string()),
        visible: true,
        is_power_symbol: false,
        driver_connection: connection.clone(),
        connection,
        preserve_local_name_on_refresh: false,
    }
}

pub(super) fn test_graph_with_live_subgraphs(
    mut subgraphs: Vec<ReducedProjectSubgraphEntry>,
) -> ReducedProjectNetGraph {
    let live_subgraphs = build_live_reduced_subgraph_handles(&subgraphs);
    let (subgraphs_by_name, subgraphs_by_sheet_and_name) =
        rebuild_reduced_project_graph_name_caches(&mut subgraphs);

    ReducedProjectNetGraph {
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
    }
}

pub(super) fn test_projected_subgraph_at(
    graph: &ReducedProjectNetGraph,
    sheet_path: &crate::loader::LoadedSheetPath,
    at: [f64; 2],
) -> Option<ReducedProjectSubgraphEntry> {
    crate::connectivity::resolve_reduced_project_subgraph_index_at(graph, sheet_path, at)
        .and_then(|index| test_projected_subgraph_by_index(graph, index))
}

pub(super) fn test_projected_subgraph_by_index(
    graph: &ReducedProjectNetGraph,
    index: usize,
) -> Option<ReducedProjectSubgraphEntry> {
    let mut subgraph = graph.subgraphs.get(index)?.clone();

    if let Some(live) =
        crate::connectivity::live_subgraph_handle_by_projection_index(graph, index)
    {
        live.borrow()
            .project_onto_reduced(&mut subgraph, &live, &graph.live_subgraphs, &std::collections::BTreeMap::new(), &std::collections::BTreeMap::new());
    } else {
        subgraph.driver_connection =
            crate::connectivity::reduced_project_effective_driver_connection(&subgraph).clone();
        subgraph.sync_boundary_state_from_driver_owner();
    }

    Some(subgraph)
}

pub(super) fn test_projected_net_identity_by_index(
    graph: &ReducedProjectNetGraph,
    index: usize,
) -> Option<ReducedProjectNetIdentity> {
    if let Some(handle) =
        crate::connectivity::live_subgraph_handle_by_projection_index(graph, index)
    {
        let live = handle.borrow();
        let driver_connection = crate::connectivity::live_reduced_subgraph_effective_driver_connection(&live);
        let driver_connection = driver_connection.borrow();
        return Some(ReducedProjectNetIdentity {
            code: live.code,
            name: driver_connection.name.clone(),
            class: live.class.clone(),
            has_no_connect: live.has_no_connect,
        });
    }

    graph.subgraphs.get(index).map(|subgraph| {
        let driver_connection = crate::connectivity::reduced_project_effective_driver_connection(subgraph);
        ReducedProjectNetIdentity {
            code: subgraph.code,
            name: driver_connection.name.clone(),
            class: subgraph.class.clone(),
            has_no_connect: subgraph.has_no_connect,
        }
    })
}

pub(super) fn test_projected_driver_local_name_by_index(
    graph: &ReducedProjectNetGraph,
    index: usize,
) -> Option<String> {
    if let Some(handle) =
        crate::connectivity::live_subgraph_handle_by_projection_index(graph, index)
    {
        let live = handle.borrow();
        return Some(
            crate::connectivity::live_reduced_subgraph_effective_driver_connection(&live)
                .borrow()
                .local_name
                .clone(),
        );
    }

    graph.subgraphs.get(index).map(|subgraph| {
        crate::connectivity::reduced_project_effective_driver_connection(subgraph)
            .local_name
            .clone()
    })
}

pub(super) fn test_projected_subgraph_for_label(
    graph: &ReducedProjectNetGraph,
    sheet_path: &crate::loader::LoadedSheetPath,
    label: &crate::model::Label,
) -> Option<ReducedProjectSubgraphEntry> {
    crate::connectivity::resolve_reduced_project_subgraph_index_for_label(graph, sheet_path, label)
        .and_then(|index| test_projected_subgraph_by_index(graph, index))
}

pub(super) fn test_projected_subgraph_for_no_connect(
    graph: &ReducedProjectNetGraph,
    sheet_path: &crate::loader::LoadedSheetPath,
    at: [f64; 2],
) -> Option<ReducedProjectSubgraphEntry> {
    crate::connectivity::live_reduced_project_subgraph_index_for_no_connect(graph, sheet_path, at)
        .or_else(|| {
            graph
                .no_connect_subgraph_identities
                .get(sheet_path.instance_path.as_str())
                .and_then(|by_point| by_point.get(&crate::connectivity::point_key(at)))
                .copied()
        })
        .or_else(|| {
            graph
                .live_subgraphs
                .is_empty()
                .then(|| {
                    graph
                        .no_connect_subgraph_identities
                        .get(sheet_path.instance_path.as_str())
                        .into_iter()
                        .flat_map(|by_point| {
                            by_point.range(
                                crate::connectivity::PointKey(0, 0)..=crate::connectivity::PointKey(u64::MAX, u64::MAX),
                            )
                        })
                        .find_map(|(point, index)| {
                            crate::connectivity::point_key_matches(*point, at).then_some(*index)
                        })
                })
                .flatten()
        })
        .and_then(|index| test_projected_subgraph_by_index(graph, index))
}

pub(super) fn test_projected_subgraph_for_sheet_pin(
    graph: &ReducedProjectNetGraph,
    sheet_path: &crate::loader::LoadedSheetPath,
    at: [f64; 2],
    child_sheet_uuid: Option<&str>,
) -> Option<ReducedProjectSubgraphEntry> {
    crate::connectivity::resolve_reduced_project_subgraph_index_for_sheet_pin(
        graph,
        sheet_path,
        at,
        child_sheet_uuid,
    )
    .and_then(|index| test_projected_subgraph_by_index(graph, index))
}

pub(super) fn test_projected_subgraph_for_symbol_pin(
    graph: &ReducedProjectNetGraph,
    sheet_path: &crate::loader::LoadedSheetPath,
    symbol: &crate::model::Symbol,
    at: [f64; 2],
    pin_name: Option<&str>,
    pin_number: Option<&str>,
) -> Option<ReducedProjectSubgraphEntry> {
    crate::connectivity::resolve_reduced_project_subgraph_index_for_symbol_pin(
        graph, sheet_path, symbol, at, pin_name, pin_number,
    )
    .and_then(|index| test_projected_subgraph_by_index(graph, index))
}

pub(super) fn test_collect_projected_subgraphs_by_name(
    graph: &ReducedProjectNetGraph,
    net_name: &str,
) -> Vec<ReducedProjectSubgraphEntry> {
    if !graph.live_subgraphs.is_empty() {
        return crate::connectivity::live_reduced_subgraphs_by_name(graph)
            .get(net_name)
            .into_iter()
            .flat_map(|handles| handles.iter())
            .filter_map(|handle| {
                test_projected_subgraph_by_index(
                    graph,
                    crate::connectivity::live_subgraph_projection_index(&graph.live_subgraphs, handle),
                )
            })
            .collect();
    }

    graph
        .subgraphs_by_name
        .get(net_name)
        .into_iter()
        .flat_map(|indexes| indexes.iter())
        .filter_map(|index| test_projected_subgraph_by_index(graph, *index))
        .collect()
}

pub(super) fn test_find_first_projected_subgraph_by_name(
    graph: &ReducedProjectNetGraph,
    net_name: &str,
) -> Option<ReducedProjectSubgraphEntry> {
    if !graph.live_subgraphs.is_empty() {
        return crate::connectivity::live_reduced_subgraphs_by_name(graph)
            .get(net_name)
            .and_then(|handles| handles.first())
            .and_then(|handle| {
                test_projected_subgraph_by_index(
                    graph,
                    crate::connectivity::live_subgraph_projection_index(&graph.live_subgraphs, handle),
                )
            });
    }

    graph
        .subgraphs_by_name
        .get(net_name)
        .and_then(|indexes| indexes.first())
        .and_then(|index| test_projected_subgraph_by_index(graph, *index))
}

pub(super) fn test_find_projected_subgraph_by_name(
    graph: &ReducedProjectNetGraph,
    net_name: &str,
    sheet_path: &crate::loader::LoadedSheetPath,
) -> Option<ReducedProjectSubgraphEntry> {
    if !graph.live_subgraphs.is_empty() {
        return crate::connectivity::live_reduced_subgraphs_by_sheet_and_name(graph)
            .get(sheet_path.instance_path.as_str())
            .and_then(|by_name| by_name.get(net_name))
            .into_iter()
            .flat_map(|handles| handles.iter())
            .find_map(|handle| {
                test_projected_subgraph_by_index(
                    graph,
                    crate::connectivity::live_subgraph_projection_index(&graph.live_subgraphs, handle),
                )
            })
            .filter(|subgraph| {
                crate::connectivity::reduced_project_effective_driver_connection(subgraph).name == net_name
            });
    }

    graph
        .subgraphs_by_sheet_and_name
        .get(sheet_path.instance_path.as_str())
        .and_then(|by_name| by_name.get(net_name))
        .and_then(|indexes| indexes.first())
        .and_then(|index| test_projected_subgraph_by_index(graph, *index))
}


mod bus_and_hierarchy;
mod cache_and_components;
mod erc_and_netclass;
mod subgraphs_and_drivers;
