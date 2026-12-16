use std::cell::RefCell;
use std::cmp::Ordering;
use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::rc::{Rc, Weak};

use crate::core::SchematicProject;
use crate::loader::{
    LoadedProjectSettings, LoadedSheetPath, collect_wire_segments, points_equal,
    reduced_net_name_sheet_path_prefix, reduced_shown_sheet_pin_text, resolve_schematic_text_var,
    resolve_sheet_text_var, resolve_text_variables, resolved_symbol_text_property_value,
    shown_label_text_without_connectivity, shown_sheet_pin_text,
};
use crate::model::{
    Label, LabelKind, MirrorAxis, SchItem, Schematic, ShapeKind, SheetPinShape, Symbol,
};


mod connection_graph;
mod connection_subgraph;
mod reduced;
mod sch_connection;
#[cfg(test)]
mod tests;
#[cfg(test)]
mod upstream_connectivity_algo_tests;

#[allow(unused_imports)]
pub(crate) use connection_graph::{
    ReducedProjectBusEntryConflict, ReducedProjectBusEntryConflictCandidate, ReducedProjectBusToBusConflict, ReducedProjectBusToNetConflict, ReducedProjectBusToNetConflictEvent, ReducedProjectDanglingWireEndpoint, ReducedProjectDriverConflict, ReducedProjectFloatingWire, ReducedProjectHierarchicalSheetEvent, ReducedProjectLabelConnectivityDiagnostic, ReducedProjectLabelConnectivityDiagnosticKind, ReducedProjectLabelConnectivitySubgraph, ReducedProjectLabelMultipleWires, ReducedProjectLabelNameCaches, ReducedProjectNamedLabelEntry, ReducedProjectNoConnectEvent, ReducedProjectNoConnectMarkerOutcome, ReducedProjectPinNotConnectedCandidate, ReducedProjectSameLocalGlobalLabelConflict, ReducedProjectSingleGlobalLabel, collect_reduced_project_net_graph, collect_reduced_project_net_map, collect_reduced_project_symbol_pin_inventories_in_sheet, collect_reduced_project_symbol_pins, connected_wire_segment_indices, reduced_connected_wire_label_full_names_at, reduced_export_node_owner, reduced_project_bus_entry_conflicts, reduced_project_bus_to_bus_conflicts, reduced_project_bus_to_net_conflicts, reduced_project_connected_bus_subgraph_index_for_wire_item, reduced_project_dangling_directive_label_links, reduced_project_dangling_wire_endpoint_events, reduced_project_driver_conflicts, reduced_project_floating_wire_events, reduced_project_hier_port_entries_in_sheet, reduced_project_hier_port_names_in_sheet, reduced_project_hierarchical_sheet_events, reduced_project_label_connectivity_diagnostics, reduced_project_label_connectivity_subgraphs, reduced_project_label_multiple_wire_events, reduced_project_label_name_caches, reduced_project_named_label_entries, reduced_project_nc_pin_connected_points, reduced_project_no_connect_events, reduced_project_no_connect_marker_outcomes, reduced_project_no_connect_pin_has_connected_owner, reduced_project_pin_not_connected_candidates, reduced_project_same_local_global_label_conflicts, reduced_project_sheet_pin_is_dangling, reduced_project_sheet_pin_names, reduced_project_single_global_labels, reduced_project_subgraph_bus_entry_conflict_candidate, reduced_project_subgraph_bus_to_bus_conflict, reduced_project_subgraph_bus_to_net_conflict, reduced_project_subgraph_dangling_wire_endpoints, reduced_project_subgraph_driver_conflict, reduced_project_subgraph_floating_wire, reduced_project_subgraph_has_local_hierarchy_via_bus_parents, reduced_project_subgraph_has_no_connect_via_parent_chain, reduced_project_subgraph_has_non_bus_entry_owner, reduced_project_symbol_pin_inventories, reduced_project_symbol_pin_inventory, reduced_project_symbol_pin_net_name, reduced_project_wire_endpoint_has_graph_owner, reduced_project_wire_item_endpoint_has_connected_bus_owner, resolve_reduced_project_driver_name_at, resolve_reduced_project_driver_name_for_label, resolve_reduced_project_driver_name_for_sheet_pin, resolve_reduced_project_driver_name_for_symbol_pin, resolve_reduced_project_net_at, resolve_reduced_project_net_connection_name_for_symbol_pin, resolve_reduced_project_net_for_label, resolve_reduced_project_net_for_sheet_pin, resolve_reduced_project_net_for_symbol_pin,
};
#[allow(unused_imports)]
use connection_graph::*;
#[allow(unused_imports)]
pub(crate) use connection_subgraph::{
    BuiltItemSubgraph, MergeConnection, MergeSubgraph, build_item_subgraphs, merge_inputs_from_cache, merge_subgraphs,
};
#[allow(unused_imports)]
use connection_subgraph::*;
#[allow(unused_imports)]
pub(crate) use reduced::{
    ReducedProjectGraphInputs, ReducedRuleAreaExcludeFlag, bus_entry_end_point, point_key, collect_connection_points_for_sheet, collect_reduced_net_map, collect_reduced_project_net_graph_from_inputs, project_symbol_pin_at, reduced_bus_member_full_local_names, reduced_project_netclass_assignments, reduced_symbol_in_excluded_rule_area, reduced_text_is_bus, resolve_reduced_net_name_at, resolve_reduced_net_name_for_symbol_pin, resolve_reduced_netclass_at,
};
#[cfg(test)]
pub(crate) use tests::dsu_oracle::{
    collect_connection_components, collect_connection_components_with_options,
    collect_reduced_graph_connection_components,
};
#[allow(unused_imports)]
use reduced::*;
#[allow(unused_imports)]
pub(crate) use sch_connection::{
    projected_symbol_pin_info, projected_symbol_pin_info_for_sheet, reduced_bus_members,
    schematic_subreference, schematic_subreference_with_separator,
};
#[allow(unused_imports)]
use sch_connection::*;

pub(in crate::connectivity) const IU_PER_MM: f64 = 10_000.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) struct PointKey(pub(crate) u64, pub(crate) u64);

pub(super) fn point_key_matches(key: PointKey, at: [f64; 2]) -> bool {
    points_equal([f64::from_bits(key.0), f64::from_bits(key.1)], at)
}

pub(super) fn point_key_set_contains(points: &BTreeSet<PointKey>, at: [f64; 2]) -> bool {
    points.iter().copied().any(|key| point_key_matches(key, at))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum ConnectionMemberKind {
    SymbolPin,
    SheetPin,
    Wire,
    Bus,
    GraphicLine,
    BusEntry,
    Label,
    Junction,
    NoConnectMarker,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum ConnectionItemIdentity {
    ScreenItem {
        screen_item_index: usize,
    },
    SymbolPin {
        screen_item_index: usize,
        pin_index: usize,
    },
    SheetPin {
        screen_item_index: usize,
        pin_index: usize,
    },
}

impl ConnectionItemIdentity {
    pub(in crate::connectivity) fn screen_item_index(self) -> usize {
        match self {
            Self::ScreenItem { screen_item_index }
            | Self::SymbolPin {
                screen_item_index, ..
            }
            | Self::SheetPin {
                screen_item_index, ..
            } => screen_item_index,
        }
    }
}

#[derive(Clone, Debug)]
pub(crate) struct ConnectionMember {
    pub(crate) kind: ConnectionMemberKind,
    // Distinguishes child SCH_PIN/SCH_SHEET_PIN owners from their parent screen item.
    pub(in crate::connectivity) source_item: ConnectionItemIdentity,
    pub(crate) at: [f64; 2],
    pub(crate) symbol_uuid: Option<String>,
    pub(crate) pin_number: Option<String>,
    pub(crate) electrical_type: Option<String>,
    pub(in crate::connectivity) is_bus_label: bool,
    pub(crate) visible: bool,
}

#[derive(Clone, Debug)]
pub(crate) struct ConnectionPointSnapshot {
    pub(crate) at: [f64; 2],
    pub(crate) members: Vec<ConnectionMember>,
    pub(crate) source_items: BTreeMap<usize, BTreeSet<ConnectionMemberKind>>,
}

#[derive(Clone, Debug)]
pub(crate) struct ConnectionComponent {
    pub(crate) anchor: [f64; 2],
    pub(crate) members: Vec<ConnectionMember>,
    pub(crate) source_items: BTreeMap<usize, BTreeSet<ConnectionMemberKind>>,
}

#[derive(Clone, Debug)]
pub(crate) struct ProjectedSymbolPin {
    pub(crate) pin_index: usize,
    pub(crate) at: [f64; 2],
    pub(crate) base_name: Option<String>,
    pub(crate) name: Option<String>,
    pub(crate) number: Option<String>,
    pub(crate) electrical_type: Option<String>,
    pub(crate) visible: bool,
}

// Projected pins carry a unique pin_index from the constructor's
// enumerate over placed library pins, so the common position hit is
// O(1); hand-built vecs without that shape keep the linear scan.
pub(in crate::connectivity) fn projected_pin_by_index(
    pins: &[ProjectedSymbolPin],
    pin_index: usize,
) -> Option<&ProjectedSymbolPin> {
    pins.get(pin_index)
        .filter(|pin| pin.pin_index == pin_index)
        .or_else(|| pins.iter().find(|pin| pin.pin_index == pin_index))
}

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) struct ReducedNetNode {
    pub(crate) reference: String,
    pub(crate) pin: String,
    pub(crate) pinfunction: Option<String>,
    pub(crate) pintype: String,
}

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) struct ReducedNetBasePinKey {
    pub(crate) sheet_instance_path: String,
    pub(crate) symbol_uuid: Option<String>,
    pub(crate) at: PointKey,
    pub(crate) name: Option<String>,
    pub(crate) number: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) struct ReducedProjectBasePin {
    pub(crate) schematic_path: std::path::PathBuf,
    pub(crate) key: ReducedNetBasePinKey,
    pub(crate) reference: Option<String>,
    pub(crate) number: Option<String>,
    pub(crate) electrical_type: Option<String>,
    pub(crate) visible: bool,
    pub(crate) is_power_symbol: bool,
    pub(crate) connection: ReducedProjectConnection,
    pub(crate) driver_connection: ReducedProjectConnection,
    pub(crate) preserve_local_name_on_refresh: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct ReducedNetSubgraph {
    pub(in crate::connectivity) component_index: usize,
    pub(crate) anchor: [f64; 2],
    pub(crate) has_no_connect: bool,
    pub(crate) points: Vec<PointKey>,
    pub(crate) nodes: Vec<ReducedNetNode>,
    pub(crate) base_pins: Vec<ReducedProjectBasePin>,
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct ReducedNetMapEntry {
    pub(crate) name: String,
    pub(crate) subgraphs: Vec<ReducedNetSubgraph>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct ReducedProjectNetEntry {
    pub(crate) code: usize,
    pub(crate) name: String,
    pub(crate) class: String,
    pub(crate) has_no_connect: bool,
    pub(crate) nodes: Vec<ReducedNetNode>,
    pub(crate) base_pins: Vec<ReducedProjectBasePin>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct ReducedProjectNetIdentity {
    pub(crate) code: usize,
    pub(crate) name: String,
    pub(crate) class: String,
    pub(crate) has_no_connect: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum ReducedBusMemberKind {
    Net,
    Bus,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum ReducedProjectConnectionType {
    None,
    Net,
    Bus,
    BusGroup,
}

pub(super) fn reduced_connection_is_bus(connection_type: ReducedProjectConnectionType) -> bool {
    matches!(
        connection_type,
        ReducedProjectConnectionType::Bus | ReducedProjectConnectionType::BusGroup
    )
}

pub(super) fn reduced_connection_is_net(connection_type: ReducedProjectConnectionType) -> bool {
    matches!(connection_type, ReducedProjectConnectionType::Net)
}

pub(super) fn reduced_connection_kind_mismatch(
    driver_connection: ReducedProjectConnectionType,
    item_connection: ReducedProjectConnectionType,
) -> bool {
    (reduced_connection_is_bus(driver_connection) && reduced_connection_is_net(item_connection))
        || (reduced_connection_is_net(driver_connection)
            && reduced_connection_is_bus(item_connection))
}

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) struct ReducedBusMember {
    pub(crate) net_code: usize,
    pub(crate) name: String,
    pub(crate) local_name: String,
    pub(crate) full_local_name: String,
    pub(crate) vector_index: Option<usize>,
    pub(crate) kind: ReducedBusMemberKind,
    pub(crate) members: Vec<ReducedBusMember>,
}

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) struct ReducedProjectConnection {
    pub(crate) net_code: usize,
    pub(crate) connection_type: ReducedProjectConnectionType,
    pub(crate) name: String,
    pub(crate) local_name: String,
    pub(crate) full_local_name: String,
    pub(crate) sheet_instance_path: String,
    pub(crate) members: Vec<ReducedBusMember>,
}

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) struct ReducedProjectBusNeighborLink {
    pub(crate) member: ReducedBusMember,
    pub(crate) subgraph_index: usize,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct ReducedLabelLink {
    pub(crate) schematic_path: std::path::PathBuf,
    pub(crate) source_item_index: usize,
    pub(crate) label_uuid: Option<String>,
    pub(crate) at: PointKey,
    pub(crate) kind: LabelKind,
    pub(crate) dangling: bool,
    pub(crate) non_endpoint_wire_segment_count: usize,
    pub(crate) connection: ReducedProjectConnection,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct ReducedDirectiveLabelLink {
    pub(crate) schematic_path: std::path::PathBuf,
    pub(crate) at: PointKey,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(in crate::connectivity) struct ReducedJunctionEndpoint {
    pub(in crate::connectivity) schematic_path: std::path::PathBuf,
    pub(in crate::connectivity) at: PointKey,
}

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) struct ReducedNoConnectPoint {
    pub(crate) schematic_path: std::path::PathBuf,
    pub(crate) at: PointKey,
}

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) struct ReducedHierSheetPinLink {
    pub(crate) schematic_path: std::path::PathBuf,
    pub(crate) at: PointKey,
    pub(crate) child_sheet_uuid: Option<String>,
    pub(crate) connection: ReducedProjectConnection,
}

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) struct ReducedHierPortLink {
    pub(crate) schematic_path: std::path::PathBuf,
    pub(crate) at: PointKey,
    pub(crate) connection: ReducedProjectConnection,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct ReducedProjectSubgraphEntry {
    pub(crate) subgraph_code: usize,
    pub(crate) code: usize,
    pub(crate) name: String,
    pub(crate) resolved_connection: ReducedProjectConnection,
    pub(crate) driver_connection: ReducedProjectConnection,
    pub(crate) chosen_driver_index: Option<usize>,
    pub(crate) drivers: Vec<ReducedProjectStrongDriver>,
    pub(crate) class: String,
    // Every netclass found on this subgraph's items (CONNECTION_SUBGRAPH::GetNetclassesForDriver
    // over m_items), consumed by the checkNetclassDrivers label-assignment pass.
    pub(crate) netclasses: BTreeSet<String>,
    pub(crate) source_items: BTreeMap<usize, BTreeSet<ConnectionMemberKind>>,
    pub(crate) has_no_connect: bool,
    pub(crate) sheet_instance_path: String,
    pub(crate) anchor: PointKey,
    pub(crate) points: Vec<PointKey>,
    pub(crate) nodes: Vec<ReducedNetNode>,
    pub(crate) base_pins: Vec<ReducedProjectBasePin>,
    pub(crate) label_links: Vec<ReducedLabelLink>,
    pub(crate) no_connect_points: Vec<ReducedNoConnectPoint>,
    pub(crate) hier_sheet_pins: Vec<ReducedHierSheetPinLink>,
    pub(crate) hier_ports: Vec<ReducedHierPortLink>,
    pub(crate) bus_members: Vec<ReducedBusMember>,
    pub(crate) bus_items: Vec<ReducedSubgraphWireItem>,
    pub(crate) wire_items: Vec<ReducedSubgraphWireItem>,
    pub(crate) bus_neighbor_links: Vec<ReducedProjectBusNeighborLink>,
    pub(crate) bus_parent_links: Vec<ReducedProjectBusNeighborLink>,
    pub(crate) bus_parent_indexes: Vec<usize>,
    pub(crate) hier_parent_index: Option<usize>,
    pub(crate) hier_child_indexes: Vec<usize>,
}

impl ReducedProjectSubgraphEntry {
    // Upstream parity: reduced graph-boundary analogue for mirroring outward subgraph name and
    // resolved connection state from the owning reduced driver connection. This still keeps both
    // reduced boundary carriers because caller-facing reduced queries read them directly, but it
    // centralizes that boundary sync on the reduced subgraph owner instead of leaving final graph
    // assembly and cache rebuild to assign parallel boundary fields independently.
    pub(in crate::connectivity) fn sync_boundary_state_from_driver_owner(&mut self) {
        let owner_name = self.driver_connection.name.clone();
        self.name = owner_name.clone();
        self.resolved_connection = self.driver_connection.clone();
        self.resolved_connection.name = owner_name;
    }
}

// Upstream parity: reduced predicate for the `CONNECTION_GRAPH::processSubGraphs()` branch that
// skips merge and bus-neighbor candidates without `CONNECTION_SUBGRAPH::m_strong_driver`. This is
// still local-only-transitional because the Rust graph lacks the real mutable `m_strong_driver`
// bit; it mirrors the exercised decision from reduced drivers and KiCad's unique sheet-pin
// promotion branch until a fuller live `CONNECTION_SUBGRAPH` owner stores that state directly.
pub(in crate::connectivity) fn reduced_project_subgraph_has_process_strong_driver(
    subgraphs: &[ReducedProjectSubgraphEntry],
    subgraphs_by_sheet_and_name: &BTreeMap<String, BTreeMap<String, Vec<usize>>>,
    subgraph_index: usize,
) -> bool {
    let Some(subgraph) = subgraphs.get(subgraph_index) else {
        return false;
    };

    if subgraph
        .drivers
        .iter()
        .any(|driver| driver.priority >= reduced_hierarchical_label_driver_priority())
    {
        return true;
    }

    let chosen_driver =
        reduced_project_chosen_driver_index(subgraph).and_then(|index| subgraph.drivers.get(index));

    if !matches!(
        chosen_driver.map(|driver| driver.kind),
        Some(ReducedProjectDriverKind::SheetPin)
    ) {
        return false;
    }

    let driver_connection = reduced_project_effective_driver_connection(subgraph);

    let driver_name = if !driver_connection.full_local_name.is_empty() {
        &driver_connection.full_local_name
    } else {
        &driver_connection.name
    };

    if subgraphs_by_sheet_and_name
        .get(subgraph.sheet_instance_path.as_str())
        .and_then(|by_name| by_name.get(driver_name))
        .is_some_and(|same_sheet| same_sheet.iter().any(|index| *index != subgraph_index))
    {
        return false;
    }

    let driver_global_name = if !driver_connection.local_name.is_empty() {
        driver_connection.local_name.as_str()
    } else {
        driver_connection.name.as_str()
    };

    !subgraphs.iter().enumerate().any(|(index, candidate)| {
        let candidate_driver_connection = reduced_project_effective_driver_connection(candidate);
        index != subgraph_index
            && candidate.sheet_instance_path == subgraph.sheet_instance_path
            && candidate
                .drivers
                .iter()
                .any(|driver| driver.priority >= reduced_global_power_pin_driver_priority())
            && {
                let candidate_global_name = if !candidate_driver_connection.local_name.is_empty() {
                    candidate_driver_connection.local_name.as_str()
                } else {
                    candidate_driver_connection.name.as_str()
                };
                candidate_global_name == driver_global_name
            }
    })
}

// Upstream parity: reduced cache rebuild for the name maps `processSubGraphs()` consults while it
// mutates weak duplicate names. This is transitional because the final owner should update the live
// `CONNECTION_GRAPH` maps through `recacheSubgraphName()`.
pub(in crate::connectivity) fn reduced_project_rebuild_process_name_indexes(
    subgraphs: &[ReducedProjectSubgraphEntry],
) -> (
    BTreeMap<String, Vec<usize>>,
    BTreeMap<String, BTreeMap<String, Vec<usize>>>,
) {
    let mut subgraphs_by_name = BTreeMap::<String, Vec<usize>>::new();
    let mut subgraphs_by_sheet_and_name = BTreeMap::<String, BTreeMap<String, Vec<usize>>>::new();

    for (index, subgraph) in subgraphs.iter().enumerate() {
        let owner_name = reduced_project_effective_driver_connection(subgraph)
            .name
            .clone();
        if !subgraphs_by_name.contains_key(owner_name.as_str()) {
            subgraphs_by_name.insert(owner_name.clone(), Vec::new());
        }
        subgraphs_by_name
            .get_mut(owner_name.as_str())
            .expect("name bucket just ensured")
            .push(index);

        if owner_name.contains('[') {
            let prefix_only = format!("{}[]", owner_name.split('[').next().unwrap_or(""));
            subgraphs_by_name
                .entry(prefix_only)
                .or_default()
                .push(index);
        }

        if !subgraphs_by_sheet_and_name
            .get(subgraph.sheet_instance_path.as_str())
            .is_some_and(|by_name| by_name.contains_key(owner_name.as_str()))
        {
            subgraphs_by_sheet_and_name
                .entry(subgraph.sheet_instance_path.clone())
                .or_default()
                .insert(owner_name.clone(), Vec::new());
        }
        subgraphs_by_sheet_and_name
            .get_mut(subgraph.sheet_instance_path.as_str())
            .and_then(|by_name| by_name.get_mut(owner_name.as_str()))
            .expect("sheet/name bucket just ensured")
            .push(index);
    }

    (subgraphs_by_name, subgraphs_by_sheet_and_name)
}

// upstream: CONNECTION_SUBGRAPH::ResolveDrivers chosen-driver fallback or none
// parity_status: partial
// local_kind: local-only-transitional
// divergence: still ranks reduced strong-driver snapshots instead of reading final live `m_driver`
// directly, but now uses the same highest-ranked fallback when the reduced chosen-driver slot is
// absent instead of taking driver index 0 positionally
// local_only_reason: reduced graph readers still need one shared chosen-driver query while the
// fuller live `CONNECTION_SUBGRAPH` owner remains incomplete
// replaced_by: fuller live `CONNECTION_SUBGRAPH` owner with stored final `m_driver`
// remove_when: reduced chosen-driver queries are retired in favor of live owner reads
pub(in crate::connectivity) fn reduced_project_chosen_driver_index(subgraph: &ReducedProjectSubgraphEntry) -> Option<usize> {
    subgraph.chosen_driver_index.or_else(|| {
        subgraph
            .drivers
            .iter()
            .enumerate()
            .max_by(|(_lhs_index, lhs), (_rhs_index, rhs)| {
                reduced_project_absorbed_driver_cmp(lhs, rhs)
            })
            .map(|(index, _driver)| index)
    })
}

// upstream: CONNECTION_SUBGRAPH::m_driver_connection after ResolveDrivers or none
// parity_status: partial
// local_kind: local-only-transitional
// divergence: still projects the effective chosen connection from reduced strong-driver snapshots
// instead of a final live `m_driver_connection`, but it centralizes the ranked-primary fallback so
// reduced processSubGraphs branches stop reading stale raw `driver_connection` when the explicit
// chosen index is absent
// local_only_reason: reduced same-name absorption still runs before the fuller live
// `CONNECTION_SUBGRAPH` owner is authoritative
// replaced_by: fuller live `CONNECTION_SUBGRAPH` owner with final chosen-driver connection state
// remove_when: reduced processSubGraphs matching is replaced by live subgraph ownership
pub(in crate::connectivity) fn reduced_project_effective_driver_connection(
    subgraph: &ReducedProjectSubgraphEntry,
) -> &ReducedProjectConnection {
    reduced_project_chosen_driver_index(subgraph)
        .and_then(|index| subgraph.drivers.get(index))
        .map(|driver| &driver.connection)
        .unwrap_or(&subgraph.driver_connection)
}

// upstream: CONNECTION_SUBGRAPH::m_driver_connection mutation target after ResolveDrivers or none
// parity_status: partial
// local_kind: local-only-transitional
// divergence: still returns a reduced connection payload instead of a live mutable
// `SCH_CONNECTION`, but it centralizes writes onto the same chosen-driver/ranked-primary owner
// that reduced read paths already treat as authoritative
// local_only_reason: reduced processSubGraphs and graph assembly still mutate reduced connection
// snapshots while the fuller live `CONNECTION_SUBGRAPH` owner is in flight
// replaced_by: fuller live `CONNECTION_SUBGRAPH` owner with mutable `m_driver_connection`
// remove_when: reduced mutation helpers are retired in favor of live subgraph ownership
pub(in crate::connectivity) fn reduced_project_effective_driver_connection_mut(
    subgraph: &mut ReducedProjectSubgraphEntry,
) -> &mut ReducedProjectConnection {
    if let Some(index) = reduced_project_chosen_driver_index(subgraph)
        && let Some(driver) = subgraph.drivers.get_mut(index)
    {
        return &mut driver.connection;
    }

    &mut subgraph.driver_connection
}

// Upstream parity: reduced helper for `processSubGraphs()` weak-name suffix generation. This is a
// reduced stand-in for `create_new_name()` until the local graph owns mutable `SCH_CONNECTION`
// objects with real `SetSuffix()` / `ConfigureFromLabel()` behavior.
pub(in crate::connectivity) fn reduced_project_weak_conflict_new_name(
    connection: &ReducedProjectConnection,
    suffix: usize,
) -> String {
    if connection.connection_type == ReducedProjectConnectionType::BusGroup {
        let prefix = connection
            .local_name
            .split_once('{')
            .map(|(prefix, _)| prefix)
            .filter(|prefix| !prefix.is_empty())
            .unwrap_or("BUS");
        let old_name = connection
            .name
            .split_once('{')
            .map(|(_, inner)| inner)
            .unwrap_or(connection.name.as_str());

        return format!("{prefix}_{suffix}{{{old_name}");
    }

    format!("{}_{suffix}", connection.name)
}

// Upstream parity: reduced helper for applying the weak-name suffix mutation that upstream applies
// to `SCH_CONNECTION`. This remains partial because reduced connections store projected name fields
// instead of one authoritative live connection object.
pub(in crate::connectivity) fn reduced_project_apply_weak_conflict_name(
    connection: &mut ReducedProjectConnection,
    new_name: String,
) {
    if connection.connection_type == ReducedProjectConnectionType::BusGroup {
        connection.name = new_name.clone();
        connection.local_name = reduced_short_net_name(&new_name);
        connection.full_local_name = new_name;
        return;
    }

    let suffix = new_name
        .strip_prefix(&connection.name)
        .unwrap_or_default()
        .to_string();
    connection.name = new_name.clone();
    connection.local_name.push_str(&suffix);
    connection.full_local_name = if connection.full_local_name.is_empty() {
        new_name
    } else {
        format!("{}{}", connection.full_local_name, suffix)
    };
}

// Upstream parity: reduced local analogue for the weak-driver duplicate rename branch in
// `CONNECTION_GRAPH::processSubGraphs()`. This mutates the reduced `driver_connection` before
// hierarchy/bus-neighbor construction so weak duplicate default names cannot merge like strong
// labels. Remaining divergence is that suffix application is modeled on reduced connection names
// rather than `SCH_CONNECTION::SetSuffix()` / `ConfigureFromLabel()` on a live object.
pub(in crate::connectivity) fn reduced_project_rename_weak_conflict_subgraphs(
    subgraphs: &mut [ReducedProjectSubgraphEntry],
    subgraphs_by_name: &mut BTreeMap<String, Vec<usize>>,
    subgraphs_by_sheet_and_name: &mut BTreeMap<String, BTreeMap<String, Vec<usize>>>,
    skip_sheets: &BTreeSet<String>,
) {
    for index in 0..subgraphs.len() {
        if skip_sheets.contains(&subgraphs[index].sheet_instance_path) {
            continue;
        }
        if subgraphs[index]
            .drivers
            .iter()
            .any(|driver| driver.priority >= reduced_hierarchical_label_driver_priority())
        {
            continue;
        }

        let driver_connection =
            reduced_project_effective_driver_connection(&subgraphs[index]).clone();
        subgraphs[index].driver_connection = driver_connection.clone();
        subgraphs[index].sync_boundary_state_from_driver_owner();

        let name = driver_connection.name.clone();
        if name.is_empty() {
            continue;
        }

        let mut conflict_key = name.clone();
        let mut conflict_count = subgraphs_by_name
            .get(&conflict_key)
            .map(|indexes| indexes.len())
            .unwrap_or_default();

        if conflict_count <= 1
            && driver_connection.connection_type == ReducedProjectConnectionType::Bus
        {
            let prefix_only = format!("{}[]", name.split('[').next().unwrap_or(""));

            if let Some(indexes) = subgraphs_by_name.get(&prefix_only) {
                conflict_key = prefix_only;
                conflict_count = indexes.len();
            }
        }

        if conflict_count <= 1 {
            continue;
        }

        let mut suffix = 1;
        let new_name = loop {
            let candidate = reduced_project_weak_conflict_new_name(&driver_connection, suffix);
            suffix += 1;

            if !subgraphs_by_name.contains_key(&candidate) {
                break candidate;
            }
        };

        if let Some(indexes) = subgraphs_by_name.get_mut(&conflict_key) {
            indexes.retain(|candidate| *candidate != index);
        }
        if conflict_key != name
            && let Some(indexes) = subgraphs_by_name.get_mut(&name)
        {
            indexes.retain(|candidate| *candidate != index);
        }

        reduced_project_apply_weak_conflict_name(
            reduced_project_effective_driver_connection_mut(&mut subgraphs[index]),
            new_name.clone(),
        );
        let subgraph = &mut subgraphs[index];
        if let Some(driver) = reduced_project_chosen_driver_index(subgraph)
            .and_then(|index| subgraph.drivers.get(index))
        {
            seed_project_pin_driver(&mut subgraph.base_pins, driver);
        }
        subgraphs[index].driver_connection =
            reduced_project_effective_driver_connection(&subgraphs[index]).clone();
        subgraphs[index].sync_boundary_state_from_driver_owner();
        if !subgraphs_by_name.contains_key(subgraphs[index].name.as_str()) {
            subgraphs_by_name.insert(subgraphs[index].name.clone(), Vec::new());
        }
        subgraphs_by_name
            .get_mut(subgraphs[index].name.as_str())
            .expect("name bucket just ensured")
            .push(index);
    }

    let (rebuilt_by_name, rebuilt_by_sheet_and_name) =
        reduced_project_rebuild_process_name_indexes(subgraphs);
    *subgraphs_by_name = rebuilt_by_name;
    *subgraphs_by_sheet_and_name = rebuilt_by_sheet_and_name;
}

// Keep the selected pin connection on its owner before the live graph binds the driver.
pub(in crate::connectivity) fn seed_project_pin_driver(
    base_pins: &mut [ReducedProjectBasePin],
    driver: &ReducedProjectStrongDriver,
) {
    let Some(ReducedProjectDriverIdentity::SymbolPin {
        sheet_instance_path,
        symbol_uuid,
        at,
        pin_number,
        ..
    }) = driver.identity.as_ref()
    else {
        return;
    };
    if let Some(pin) = base_pins.iter_mut().find(|pin| {
        &pin.key.sheet_instance_path == sheet_instance_path
            && &pin.key.symbol_uuid == symbol_uuid
            && &pin.key.at == at
            && &pin.key.number == pin_number
    }) {
        pin.driver_connection = driver.connection.clone();
        pin.connection = driver.connection.clone();
    }
}

pub(in crate::connectivity) fn push_unique<T: PartialEq>(target: &mut Vec<T>, value: T) {
    if !target.contains(&value) {
        target.push(value);
    }
}

pub(in crate::connectivity) fn append_unique<T: PartialEq>(target: &mut Vec<T>, values: Vec<T>) {
    for value in values {
        push_unique(target, value);
    }
}

pub(in crate::connectivity) fn reduced_project_absorbed_driver_cmp(
    lhs: &ReducedProjectStrongDriver,
    rhs: &ReducedProjectStrongDriver,
) -> Ordering {
    let lhs_name = reduced_project_strong_driver_name(lhs);
    let rhs_name = reduced_project_strong_driver_name(rhs);
    let lhs_sheet_pin_rank = reduced_project_sheet_pin_driver_rank(lhs);
    let rhs_sheet_pin_rank = reduced_project_sheet_pin_driver_rank(rhs);
    let lhs_low_quality_name = lhs_name.contains("-Pad");
    let rhs_low_quality_name = rhs_name.contains("-Pad");

    lhs.priority
        .cmp(&rhs.priority)
        .then_with(|| reduced_connection_bus_subset_cmp(&lhs.connection, &rhs.connection))
        .then_with(|| lhs_sheet_pin_rank.cmp(&rhs_sheet_pin_rank))
        .then_with(|| rhs_low_quality_name.cmp(&lhs_low_quality_name))
        .then_with(|| rhs_name.cmp(lhs_name))
        .then_with(|| {
            reduced_project_strong_driver_full_name(rhs)
                .cmp(reduced_project_strong_driver_full_name(lhs))
        })
}

pub(in crate::connectivity) fn reduced_project_sheet_pin_driver_rank(driver: &ReducedProjectStrongDriver) -> i32 {
    match driver.identity.as_ref() {
        Some(ReducedProjectDriverIdentity::SheetPin { sheet_pin_rank, .. }) => *sheet_pin_rank,
        _ => 0,
    }
}

pub(in crate::connectivity) fn reduced_connection_bus_subset_cmp(
    lhs: &ReducedProjectConnection,
    rhs: &ReducedProjectConnection,
) -> Ordering {
    if !matches!(
        lhs.connection_type,
        ReducedProjectConnectionType::Bus | ReducedProjectConnectionType::BusGroup
    ) || !matches!(
        rhs.connection_type,
        ReducedProjectConnectionType::Bus | ReducedProjectConnectionType::BusGroup
    ) {
        return Ordering::Equal;
    }

    let lhs_member_names = reduced_bus_member_leaf_objects(&lhs.members)
        .into_iter()
        .map(|member| member.full_local_name)
        .collect::<Vec<_>>();
    let rhs_member_names = reduced_bus_member_leaf_objects(&rhs.members)
        .into_iter()
        .map(|member| member.full_local_name)
        .collect::<Vec<_>>();

    if lhs_member_names.is_empty() || rhs_member_names.is_empty() {
        return Ordering::Equal;
    }

    let lhs_is_subset = lhs_member_names
        .iter()
        .all(|member| rhs_member_names.contains(member));
    let rhs_is_subset = rhs_member_names
        .iter()
        .all(|member| lhs_member_names.contains(member));

    match (lhs_is_subset, rhs_is_subset) {
        (true, false) => Ordering::Less,
        (false, true) => Ordering::Greater,
        _ => Ordering::Equal,
    }
}

// Upstream parity: CONNECTION_GRAPH::processSubGraphs invalidated-subgraph ResolveDrivers tail
// parity_status: partial
// local_kind: local-only-transitional
// divergence: reranks reduced strong-driver snapshots instead of invoking live
// `CONNECTION_SUBGRAPH::ResolveDrivers()` on pointer-owned items after `Absorb()`
// local_only_reason: the reduced graph still stores absorbed item/driver data in snapshot vectors
// replaced_by: fuller live `CONNECTION_SUBGRAPH` owner with real `m_drivers` / `m_driver`
// remove_when: absorbed subgraph mutation and driver resolution run on live subgraph objects
pub(in crate::connectivity) fn reduced_project_resolve_absorbed_driver(subgraph: &mut ReducedProjectSubgraphEntry) {
    if subgraph
        .drivers
        .iter()
        .any(|driver| driver.priority >= reduced_hierarchical_label_driver_priority())
    {
        subgraph
            .drivers
            .retain(|driver| driver.priority >= reduced_hierarchical_label_driver_priority());
    }

    let Some((index, driver)) =
        subgraph
            .drivers
            .iter()
            .enumerate()
            .max_by(|(_lhs_index, lhs), (_rhs_index, rhs)| {
                reduced_project_absorbed_driver_cmp(lhs, rhs)
            })
    else {
        subgraph.chosen_driver_index = None;
        return;
    };

    subgraph.chosen_driver_index = Some(index);
    subgraph.driver_connection = driver.connection.clone();
    subgraph.sync_boundary_state_from_driver_owner();
}

// Upstream parity: CONNECTION_GRAPH::processSubGraphs candidate driver name comparison
// parity_status: partial
// local_kind: local-only-transitional
// divergence: compares reduced projected `name` strings instead of live
// `SCH_CONNECTION::Name( true )`
// local_only_reason: reduced connections are not yet live `SCH_CONNECTION` objects
// replaced_by: fuller live `SCH_CONNECTION` analogue with `Name(true)` semantics
// remove_when: processSubGraphs candidate matching uses live connection objects
pub(in crate::connectivity) fn reduced_project_driver_match_name(connection: &ReducedProjectConnection, name: &str) -> bool {
    connection.name == name
}

// Upstream parity: CONNECTION_GRAPH::processSubGraphs candidate primary/secondary-driver match branch
// parity_status: partial
// local_kind: local-only-transitional
// divergence: evaluates reduced label/power driver records instead of live `SCH_ITEM*` default
// connections, and still lacks absorbed-pointer traversal, but now keeps the upstream
// `m_multiple_drivers` gate before consulting secondary driver names
// local_only_reason: same-type reduced absorption needs a graph-owned match predicate before the
// fuller live subgraph owner exists
// replaced_by: fuller `CONNECTION_SUBGRAPH` candidate loop using `getDefaultConnection()`
// remove_when: processSubGraphs matching runs on live `CONNECTION_SUBGRAPH` item sets
pub(in crate::connectivity) fn reduced_project_absorb_candidate_matches_name(
    candidate: &ReducedProjectSubgraphEntry,
    name: &str,
) -> bool {
    let driver_connection = reduced_project_effective_driver_connection(candidate);

    if reduced_project_driver_match_name(driver_connection, name) {
        return true;
    }

    if !reduced_project_subgraph_has_multiple_drivers(candidate) {
        return false;
    }

    let chosen_driver_index = reduced_project_chosen_driver_index(candidate);
    candidate.drivers.iter().enumerate().any(|(index, driver)| {
        Some(index) != chosen_driver_index
            && matches!(
                driver.kind,
                ReducedProjectDriverKind::Label | ReducedProjectDriverKind::PowerPin
            )
            && reduced_project_driver_match_name(&driver.connection, name)
    })
}

// upstream: CONNECTION_GRAPH::processSubGraphs `add_connections_to_check()` slice
// parity_status: partial
// local_kind: local-only-transitional
// divergence: derives secondary default names from reduced strong-driver snapshots instead of
// iterating live `m_items` through `getDefaultConnection()` before `Absorb()`, and still omits
// fuller live item/default-connection ownership beyond label/power/sheet-pin cases
// local_only_reason: reduced same-name absorption still runs before a fuller live
// `CONNECTION_SUBGRAPH` owns item/default-connection traversal
// replaced_by: fuller processSubGraphs loop over live subgraph items and default connections
// remove_when: reduced same-name absorption is replaced by live `CONNECTION_SUBGRAPH::Absorb()`
pub(in crate::connectivity) fn reduced_project_absorb_push_secondary_test_names(
    _subgraphs: &[ReducedProjectSubgraphEntry],
    _subgraph_index: usize,
    subgraph: &ReducedProjectSubgraphEntry,
    test_names: &mut Vec<String>,
) {
    let driver_connection = reduced_project_effective_driver_connection(subgraph);
    let parent_type = driver_connection.connection_type;

    for (index, driver) in subgraph.drivers.iter().enumerate() {
        if Some(index) == reduced_project_chosen_driver_index(subgraph)
            || driver.connection.connection_type != parent_type
            || !matches!(
                driver.kind,
                ReducedProjectDriverKind::Label
                    | ReducedProjectDriverKind::PowerPin
                    | ReducedProjectDriverKind::SheetPin
            )
            || reduced_project_driver_match_name(&driver.connection, &driver_connection.name)
        {
            continue;
        }

        push_unique(test_names, driver.connection.name.clone());
        if !driver.connection.full_local_name.is_empty() {
            push_unique(test_names, driver.connection.full_local_name.clone());
        }

        if matches!(
            driver.connection.connection_type,
            ReducedProjectConnectionType::Bus | ReducedProjectConnectionType::BusGroup
        ) {
            for member in reduced_bus_member_leaf_objects(&driver.connection.members) {
                push_unique(test_names, member.full_local_name);
            }
        }
    }
}

// Upstream parity: reduced local analogue for the same-sheet/same-type primary-driver slice of
// `CONNECTION_SUBGRAPH::Absorb()` as called from `CONNECTION_GRAPH::processSubGraphs()`. This is
// still partial because the Rust graph lacks `m_absorbed_by`, live item pointers, bus-entry
// connected-bus ownership, and the full secondary-driver traversal before `ResolveDrivers()`, but
// it now moves items from exact matching net/bus candidate subgraphs onto one reduced owner before
// hierarchy, bus-link, ERC, or export lookups observe them. Bus-entry carriers are deliberately
// skipped until the fuller live subgraph can preserve their connected-bus item topology while
// absorbing. Same-sheet net subgraphs whose name is also a bus member are absorbed like any other
// same-name net, as upstream does.
pub(in crate::connectivity) fn reduced_project_absorb_primary_same_name_subgraphs(
    subgraphs: &mut Vec<ReducedProjectSubgraphEntry>,
    skip_sheets: &BTreeSet<String>,
) {
    let mut absorbed = vec![false; subgraphs.len()];
    let subgraphs_by_sheet_and_name = reduced_project_rebuild_process_name_indexes(subgraphs).1;

    for parent_index in 0..subgraphs.len() {
        let parent_driver_connection =
            reduced_project_effective_driver_connection(&subgraphs[parent_index]);
        let parent_type = parent_driver_connection.connection_type;
        if absorbed[parent_index]
            || skip_sheets.contains(&subgraphs[parent_index].sheet_instance_path)
            || !matches!(
                parent_type,
                ReducedProjectConnectionType::Net
                    | ReducedProjectConnectionType::Bus
                    | ReducedProjectConnectionType::BusGroup
            )
            || subgraphs[parent_index]
                .bus_items
                .iter()
                .any(|item| item.is_bus_entry)
            || !reduced_project_subgraph_has_process_strong_driver(
                subgraphs,
                &subgraphs_by_sheet_and_name,
                parent_index,
            )
        {
            continue;
        }

        let parent_sheet = subgraphs[parent_index].sheet_instance_path.clone();
        let parent_name = parent_driver_connection.name.clone();
        let mut parent_test_names = vec![parent_name.clone()];
        if matches!(
            parent_type,
            ReducedProjectConnectionType::Bus | ReducedProjectConnectionType::BusGroup
        ) {
            for member in reduced_bus_member_leaf_objects(&subgraphs[parent_index].bus_members) {
                push_unique(&mut parent_test_names, member.full_local_name);
            }
        }
        reduced_project_absorb_push_secondary_test_names(
            subgraphs,
            parent_index,
            &subgraphs[parent_index],
            &mut parent_test_names,
        );
        let mut candidate_index = parent_index + 1;
        while candidate_index < subgraphs.len() {
            if absorbed[candidate_index]
                || subgraphs[candidate_index].sheet_instance_path != parent_sheet
                || reduced_project_effective_driver_connection(&subgraphs[candidate_index])
                    .connection_type
                    != parent_type
                || !parent_test_names.iter().any(|test_name| {
                    reduced_project_absorb_candidate_matches_name(
                        &subgraphs[candidate_index],
                        test_name,
                    )
                })
                || subgraphs[candidate_index]
                    .bus_items
                    .iter()
                    .any(|item| item.is_bus_entry)
                || !reduced_project_subgraph_has_process_strong_driver(
                    subgraphs,
                    &subgraphs_by_sheet_and_name,
                    candidate_index,
                )
            {
                candidate_index += 1;
                continue;
            }

            let candidate = subgraphs[candidate_index].clone();
            reduced_project_absorb_push_secondary_test_names(
                subgraphs,
                candidate_index,
                &candidate,
                &mut parent_test_names,
            );
            let parent = &mut subgraphs[parent_index];
            append_unique(&mut parent.points, candidate.points);
            append_unique(&mut parent.nodes, candidate.nodes);
            append_unique(&mut parent.base_pins, candidate.base_pins);
            append_unique(&mut parent.label_links, candidate.label_links);
            append_unique(&mut parent.no_connect_points, candidate.no_connect_points);
            append_unique(&mut parent.hier_sheet_pins, candidate.hier_sheet_pins);
            append_unique(&mut parent.hier_ports, candidate.hier_ports);
            append_unique(&mut parent.bus_members, candidate.bus_members);
            append_unique(&mut parent.bus_items, candidate.bus_items);
            append_unique(&mut parent.wire_items, candidate.wire_items);
            append_unique(&mut parent.drivers, candidate.drivers);
            parent.netclasses.extend(candidate.netclasses);
            parent.has_no_connect |= candidate.has_no_connect;
            if parent.class.is_empty() {
                parent.class = candidate.class;
            }
            reduced_project_resolve_absorbed_driver(parent);
            absorbed[candidate_index] = true;
            candidate_index += 1;
        }
    }

    let mut next_code = 1;
    subgraphs.retain_mut(|subgraph| {
        let keep = !absorbed
            .get(subgraph.subgraph_code.saturating_sub(1))
            .copied()
            .unwrap_or(false);
        if keep {
            subgraph.subgraph_code = next_code;
            next_code += 1;
        }
        keep
    });
}

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum ReducedProjectDriverIdentity {
    Label {
        schematic_path: std::path::PathBuf,
        at: PointKey,
        kind: u8,
    },
    LabelOccurrence {
        schematic_path: std::path::PathBuf,
        sheet_instance_path: String,
        at: PointKey,
        kind: u8,
    },
    SheetPin {
        schematic_path: std::path::PathBuf,
        at: PointKey,
        child_sheet_uuid: Option<String>,
        sheet_pin_rank: i32,
    },
    SymbolPin {
        schematic_path: std::path::PathBuf,
        sheet_instance_path: String,
        symbol_uuid: Option<String>,
        at: PointKey,
        pin_number: Option<String>,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum ReducedProjectDriverKind {
    Label,
    SheetPin,
    Pin,
    PowerPin,
    ImplicitBusMember,
}

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) struct ReducedProjectStrongDriver {
    pub(crate) kind: ReducedProjectDriverKind,
    pub(crate) priority: i32,
    pub(crate) connection: ReducedProjectConnection,
    pub(crate) identity: Option<ReducedProjectDriverIdentity>,
}

pub(in crate::connectivity) type LiveProjectStrongDriverHandle = Rc<RefCell<LiveProjectStrongDriverOwner>>;

#[derive(Clone, Debug)]
pub(in crate::connectivity) enum LiveProjectStrongDriverOwner {
    Floating {
        identity: Option<ReducedProjectDriverIdentity>,
        connection: LiveProjectConnectionHandle,
        kind: ReducedProjectDriverKind,
        priority: i32,
    },
    Label {
        owner: Weak<RefCell<LiveReducedLabelLink>>,
        sheet_instance_path: String,
        kind: ReducedProjectDriverKind,
        priority: i32,
    },
    SheetPin {
        owner: Weak<RefCell<LiveReducedHierSheetPinLink>>,
        kind: ReducedProjectDriverKind,
        priority: i32,
        sheet_pin_rank: i32,
    },
    HierPort {
        owner: Weak<RefCell<LiveReducedHierPortLink>>,
        sheet_instance_path: String,
        kind: ReducedProjectDriverKind,
        priority: i32,
    },
    SymbolPin {
        owner: Weak<RefCell<LiveReducedBasePin>>,
        kind: ReducedProjectDriverKind,
        priority: i32,
    },
}

impl From<ReducedProjectStrongDriver> for LiveProjectStrongDriverOwner {
    fn from(driver: ReducedProjectStrongDriver) -> Self {
        LiveProjectStrongDriverOwner::Floating {
            identity: driver.identity,
            connection: Rc::new(RefCell::new(driver.connection.into())),
            kind: driver.kind,
            priority: driver.priority,
        }
    }
}

pub(in crate::connectivity) fn unattached_live_strong_driver_owner(
    identity: Option<ReducedProjectDriverIdentity>,
    connection: &LiveProjectConnectionHandle,
    kind: ReducedProjectDriverKind,
    priority: i32,
) -> LiveProjectStrongDriverOwner {
    #[cfg(test)]
    {
        return LiveProjectStrongDriverOwner::Floating {
            identity,
            connection: connection.clone(),
            kind,
            priority,
        };
    }

    #[cfg(not(test))]
    {
        if matches!(
            kind,
            ReducedProjectDriverKind::PowerPin | ReducedProjectDriverKind::ImplicitBusMember
        ) {
            return LiveProjectStrongDriverOwner::Floating {
                identity,
                connection: connection.clone(),
                kind,
                priority,
            };
        }

        let _ = identity;
        let _ = connection;
        let _ = priority;
        panic!("production live strong drivers must bind to concrete item owners");
    }
}

impl LiveProjectStrongDriverOwner {
    // Upstream parity: local owner-side analogue for the exercised strong-driver metadata/identity
    // reads KiCad gets from the chosen live driver item and its attached `SCH_CONNECTION`. This
    // still runs on reduced live owners instead of the fuller live driver-item object graph, but
    // it moves active driver reads onto the shared owner itself instead of routing them through
    // parallel free helper accessors.
    pub(in crate::connectivity) fn kind(&self) -> ReducedProjectDriverKind {
        match self {
            LiveProjectStrongDriverOwner::Floating { kind, .. }
            | LiveProjectStrongDriverOwner::Label { kind, .. }
            | LiveProjectStrongDriverOwner::SheetPin { kind, .. }
            | LiveProjectStrongDriverOwner::HierPort { kind, .. }
            | LiveProjectStrongDriverOwner::SymbolPin { kind, .. } => *kind,
        }
    }

    pub(in crate::connectivity) fn priority(&self) -> i32 {
        match self {
            LiveProjectStrongDriverOwner::Floating { priority, .. }
            | LiveProjectStrongDriverOwner::Label { priority, .. }
            | LiveProjectStrongDriverOwner::SheetPin { priority, .. }
            | LiveProjectStrongDriverOwner::HierPort { priority, .. }
            | LiveProjectStrongDriverOwner::SymbolPin { priority, .. } => *priority,
        }
    }

    pub(in crate::connectivity) fn identity(&self) -> Option<ReducedProjectDriverIdentity> {
        match self {
            LiveProjectStrongDriverOwner::Floating { identity, .. } => identity.clone(),
            LiveProjectStrongDriverOwner::Label {
                owner,
                sheet_instance_path,
                ..
            } => owner.upgrade().map(|owner| {
                let owner = owner.borrow();
                ReducedProjectDriverIdentity::LabelOccurrence {
                    schematic_path: owner.schematic_path.clone(),
                    sheet_instance_path: sheet_instance_path.clone(),
                    at: owner.at,
                    kind: reduced_label_kind_sort_key(owner.kind),
                }
            }),
            LiveProjectStrongDriverOwner::SheetPin {
                owner,
                sheet_pin_rank,
                ..
            } => owner.upgrade().map(|owner| {
                let owner = owner.borrow();
                ReducedProjectDriverIdentity::SheetPin {
                    schematic_path: owner.schematic_path.clone(),
                    at: owner.at,
                    child_sheet_uuid: owner.child_sheet_uuid.clone(),
                    sheet_pin_rank: *sheet_pin_rank,
                }
            }),
            LiveProjectStrongDriverOwner::HierPort {
                owner,
                sheet_instance_path,
                ..
            } => owner.upgrade().map(|owner| {
                let owner = owner.borrow();
                ReducedProjectDriverIdentity::LabelOccurrence {
                    schematic_path: owner.schematic_path.clone(),
                    sheet_instance_path: sheet_instance_path.clone(),
                    at: owner.at,
                    kind: reduced_label_kind_sort_key(LabelKind::Hierarchical),
                }
            }),
            LiveProjectStrongDriverOwner::SymbolPin { owner, .. } => {
                owner.upgrade().and_then(|owner| {
                    let owner = owner.borrow();
                    owner.pin.key.symbol_uuid.as_ref().map(|symbol_uuid| {
                        ReducedProjectDriverIdentity::SymbolPin {
                            schematic_path: owner.pin.schematic_path.clone(),
                            sheet_instance_path: owner.pin.key.sheet_instance_path.clone(),
                            symbol_uuid: Some(symbol_uuid.clone()),
                            at: owner.pin.key.at,
                            pin_number: owner.pin.number.clone(),
                        }
                    })
                })
            }
        }
    }

    pub(in crate::connectivity) fn connection_handle(&self) -> LiveProjectConnectionHandle {
        match self {
            LiveProjectStrongDriverOwner::Floating { connection, .. } => Some(connection.clone()),
            LiveProjectStrongDriverOwner::Label { owner, .. } => owner
                .upgrade()
                .map(|owner| owner.borrow().driver_connection.clone()),
            LiveProjectStrongDriverOwner::SheetPin { owner, .. } => owner
                .upgrade()
                .map(|owner| owner.borrow().driver_connection.clone()),
            LiveProjectStrongDriverOwner::HierPort { owner, .. } => owner
                .upgrade()
                .map(|owner| owner.borrow().driver_connection.clone()),
            LiveProjectStrongDriverOwner::SymbolPin { owner, .. } => owner
                .upgrade()
                .map(|owner| owner.borrow().driver_connection.clone()),
        }
        .expect("live strong driver owner requires an attached connection owner")
    }
}

impl LiveProjectStrongDriverOwner {
    // Snapshot-equivalent local name without projecting the whole
    // connection (shown-text override for label/sheet-pin/hier-port
    // owners, mirroring project_driver_connection_onto_reduced).
    pub(in crate::connectivity) fn snapshot_local_name(&self) -> String {
        match self {
            LiveProjectStrongDriverOwner::Floating { connection, .. } => {
                connection.borrow().local_name.clone()
            }
            LiveProjectStrongDriverOwner::Label { owner, .. } => {
                let owner = owner
                    .upgrade()
                    .expect("live label driver requires an attached owner");
                let owner = owner.borrow();
                if !owner.shown_text_local_name.is_empty() {
                    owner.shown_text_local_name.clone()
                } else {
                    owner.driver_connection.borrow().local_name.clone()
                }
            }
            LiveProjectStrongDriverOwner::SheetPin { owner, .. } => {
                let owner = owner
                    .upgrade()
                    .expect("live sheet-pin driver requires an attached owner");
                let owner = owner.borrow();
                if !owner.shown_text_local_name.is_empty() {
                    owner.shown_text_local_name.clone()
                } else {
                    owner.driver_connection.borrow().local_name.clone()
                }
            }
            LiveProjectStrongDriverOwner::HierPort { owner, .. } => {
                let owner = owner
                    .upgrade()
                    .expect("live hierarchical-port driver requires an attached owner");
                let owner = owner.borrow();
                if !owner.shown_text_local_name.is_empty() {
                    owner.shown_text_local_name.clone()
                } else {
                    owner.driver_connection.borrow().local_name.clone()
                }
            }
            LiveProjectStrongDriverOwner::SymbolPin { owner, .. } => {
                let owner = owner
                    .upgrade()
                    .expect("live symbol-pin driver requires an attached owner");
                owner.borrow().driver_connection.borrow().local_name.clone()
            }
        }
    }

    // Upstream parity: local live-driver analogue for `CONNECTION_SUBGRAPH::GetNameForDriver()`
    // comparisons. It intentionally reads shown/local driver text instead of the resolved
    // connection name so secondary-driver promotion follows KiCad's driver-name matching branch.
    pub(in crate::connectivity) fn driver_name(&self) -> String {
        let connection = self.connection_handle();
        let connection = connection.borrow();
        if connection.local_name.is_empty() {
            connection.name.clone()
        } else {
            connection.local_name.clone()
        }
    }

    // Upstream parity: local live-driver analogue for reduced projection at the graph boundary.
    // Consumers still read reduced strong-driver records, but the shared live driver owner now
    // projects itself onto that boundary instead of leaving driver snapshot assembly in free
    // helper functions outside the owner graph.
    pub(in crate::connectivity) fn project_onto_reduced(&self, target: &mut ReducedProjectStrongDriver) {
        target.kind = self.kind();
        target.priority = self.priority();
        match self {
            LiveProjectStrongDriverOwner::Floating { connection, .. } => {
                connection
                    .borrow()
                    .project_onto_reduced(&mut target.connection);
            }
            LiveProjectStrongDriverOwner::Label { owner, .. } => {
                owner
                    .upgrade()
                    .expect("live label driver requires an attached owner")
                    .borrow()
                    .project_driver_connection_onto_reduced(&mut target.connection);
            }
            LiveProjectStrongDriverOwner::SheetPin { owner, .. } => {
                owner
                    .upgrade()
                    .expect("live sheet-pin driver requires an attached owner")
                    .borrow()
                    .project_driver_connection_onto_reduced(&mut target.connection);
            }
            LiveProjectStrongDriverOwner::HierPort { owner, .. } => {
                owner
                    .upgrade()
                    .expect("live hierarchical-port driver requires an attached owner")
                    .borrow()
                    .project_driver_connection_onto_reduced(&mut target.connection);
            }
            LiveProjectStrongDriverOwner::SymbolPin { owner, .. } => {
                owner
                    .upgrade()
                    .expect("live symbol-pin driver requires an attached owner")
                    .borrow()
                    .driver_connection
                    .borrow()
                    .project_onto_reduced(&mut target.connection);
            }
        }
        target.identity = self.identity();
    }

    pub(in crate::connectivity) fn snapshot(&self) -> ReducedProjectStrongDriver {
        let mut target = ReducedProjectStrongDriver {
            kind: self.kind(),
            priority: self.priority(),
            connection: ReducedProjectConnection {
                net_code: 0,
                connection_type: ReducedProjectConnectionType::None,
                name: String::new(),
                local_name: String::new(),
                full_local_name: String::new(),
                sheet_instance_path: String::new(),
                members: Vec::new(),
            },
            identity: None,
        };
        self.project_onto_reduced(&mut target);
        target
    }
}

pub(crate) fn reduced_project_strong_driver_name(driver: &ReducedProjectStrongDriver) -> &str {
    &driver.connection.local_name
}

pub(crate) fn reduced_project_strong_driver_full_name(driver: &ReducedProjectStrongDriver) -> &str {
    &driver.connection.name
}

// upstream: CONNECTION_SUBGRAPH chosen-driver identity after `ResolveDrivers()` or none
// parity_status: partial
// local_kind: local-only-transitional
// divergence: still reads reduced driver snapshots instead of final live driver item pointers, but
// now falls back to the same ranked chosen-driver selection when the explicit chosen-driver slot
// is absent
// local_only_reason: reduced graph/query consumers still need chosen-driver identity before the
// fuller live `CONNECTION_SUBGRAPH` owner is authoritative everywhere
// replaced_by: direct live chosen-driver identity on the fuller `CONNECTION_SUBGRAPH` owner
// remove_when: reduced subgraph driver identity queries are retired in favor of live owners
pub(crate) fn reduced_project_subgraph_driver_identity(
    subgraph: &ReducedProjectSubgraphEntry,
) -> Option<&ReducedProjectDriverIdentity> {
    reduced_project_chosen_driver_index(subgraph)
        .and_then(|index| subgraph.drivers.get(index))
        .and_then(|driver| driver.identity.as_ref())
}

// upstream: CONNECTION_GRAPH::ercCheckBusToBusEntryConflicts chosen-driver suppression branch or none
// parity_status: partial
// local_kind: local-only-transitional
// divergence: still reads reduced chosen-driver snapshots instead of final driver item pointers,
// but now keys suppression only from the chosen driver like upstream instead of falling back to
// other non-bus drivers on the subgraph
// local_only_reason: keeps bus-entry conflict suppression on the shared reduced graph owner while
// final driver item ownership is still reduced
// replaced_by: fuller live `CONNECTION_SUBGRAPH` driver owner graph
// remove_when: ERC can query final live chosen-driver priority directly from subgraph drivers
pub(crate) fn reduced_project_subgraph_non_bus_driver_priority(
    subgraph: &ReducedProjectSubgraphEntry,
) -> Option<i32> {
    reduced_project_chosen_driver_index(subgraph)
        .and_then(|index| subgraph.drivers.get(index))
        .and_then(|driver| {
            (!matches!(
                driver.connection.connection_type,
                ReducedProjectConnectionType::Bus | ReducedProjectConnectionType::BusGroup
            ))
            .then_some(driver.priority)
        })
}

pub(in crate::connectivity) fn reduced_strong_drivers_into_live_handles(
    drivers: Vec<ReducedProjectStrongDriver>,
) -> Vec<LiveProjectStrongDriverHandle> {
    drivers
        .into_iter()
        .map(|driver| Rc::new(RefCell::new(driver.into())))
        .collect()
}

pub(in crate::connectivity) fn live_strong_driver_handles_to_snapshots(
    drivers: &[LiveProjectStrongDriverHandle],
) -> Vec<ReducedProjectStrongDriver> {
    drivers
        .iter()
        .map(|driver| driver.borrow().snapshot())
        .collect()
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct ReducedProjectSymbolPin {
    pub(crate) schematic_path: std::path::PathBuf,
    pub(crate) sheet_instance_path: String,
    pub(crate) symbol_uuid: Option<String>,
    pub(crate) at: PointKey,
    pub(crate) name: Option<String>,
    pub(crate) number: Option<String>,
    pub(crate) electrical_type: Option<String>,
    pub(crate) visible: bool,
    pub(crate) reference: Option<String>,
    pub(crate) is_power_symbol: bool,
    pub(crate) subgraph_index: Option<usize>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct ReducedProjectSymbolPinInventory {
    pub(crate) unit: Option<i32>,
    pub(crate) unit_count: usize,
    pub(crate) duplicate_pin_numbers_are_jumpers: bool,
    pub(crate) pins: Vec<ReducedProjectSymbolPin>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct ReducedSubgraphWireItem {
    pub(crate) schematic_path: std::path::PathBuf,
    pub(crate) start: PointKey,
    pub(crate) end: PointKey,
    pub(crate) is_bus_entry: bool,
    pub(crate) start_is_wire_side: bool,
    pub(crate) connected_bus_subgraph_index: Option<usize>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(in crate::connectivity) struct LiveSymbolPinIdentities {
    pub(in crate::connectivity) strict: BTreeMap<
        String,
        BTreeMap<
            Option<String>,
            BTreeMap<
                PointKey,
                BTreeMap<
                    Option<String>,
                    BTreeMap<
                        Option<String>,
                        BTreeMap<Option<String>, BTreeMap<Option<String>, (usize, usize)>>,
                    >,
                >,
            >,
        >,
    >,
    pub(in crate::connectivity) loose:
        BTreeMap<String, BTreeMap<Option<String>, BTreeMap<PointKey, BTreeMap<Option<String>, (usize, usize)>>>>,
    pub(in crate::connectivity) by_name: BTreeMap<
        String,
        BTreeMap<
            Option<String>,
            BTreeMap<PointKey, BTreeMap<Option<String>, BTreeMap<Option<String>, usize>>>,
        >,
    >,
    pub(in crate::connectivity) by_number:
        BTreeMap<String, BTreeMap<Option<String>, BTreeMap<PointKey, BTreeMap<Option<String>, usize>>>>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(in crate::connectivity) struct LiveBusEntryIdentities {
    pub(in crate::connectivity) wire_owner: BTreeMap<
        String,
        BTreeMap<
            std::path::PathBuf,
            BTreeMap<(PointKey, PointKey, bool), (usize, usize, usize)>,
        >,
    >,
    pub(in crate::connectivity) bus_connection_owner: BTreeMap<String, BTreeMap<usize, (usize, usize)>>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct ReducedProjectNetGraph {
    pub(in crate::connectivity) subgraphs: Vec<ReducedProjectSubgraphEntry>,
    pub(in crate::connectivity) live_subgraphs: Vec<LiveReducedSubgraphHandle>,
    pub(in crate::connectivity) dangling_directive_label_links: Vec<ReducedDirectiveLabelLink>,
    pub(in crate::connectivity) junction_endpoints: BTreeMap<std::path::PathBuf, std::collections::BTreeSet<PointKey>>,
    pub(in crate::connectivity) nc_pin_connected_points: BTreeMap<String, std::collections::BTreeSet<PointKey>>,
    pub(in crate::connectivity) named_label_entries: Vec<ReducedProjectNamedLabelEntry>,
    pub(in crate::connectivity) live_wire_items_by_path: BTreeMap<std::path::PathBuf, Vec<(PointKey, PointKey)>>,
    pub(in crate::connectivity) live_bus_items_by_path: BTreeMap<std::path::PathBuf, Vec<(PointKey, PointKey)>>,
    pub(in crate::connectivity) label_name_caches: ReducedProjectLabelNameCaches,
    pub(in crate::connectivity) live_point_subgraph_identities: BTreeMap<String, BTreeMap<PointKey, usize>>,
    pub(in crate::connectivity) live_sheet_pin_subgraph_identities:
        BTreeMap<String, BTreeMap<PointKey, BTreeMap<Option<String>, usize>>>,
    pub(in crate::connectivity) live_item_subgraph_identities: BTreeMap<String, BTreeMap<usize, usize>>,
    pub(in crate::connectivity) live_handle_positions: BTreeMap<usize, usize>,
    pub(in crate::connectivity) live_label_subgraph_identities:
        BTreeMap<String, BTreeMap<String, Vec<(usize, u8, PointKey)>>>,
    pub(in crate::connectivity) live_no_connect_subgraph_identities: BTreeMap<String, BTreeMap<PointKey, usize>>,
    pub(in crate::connectivity) live_symbol_pin_identities: LiveSymbolPinIdentities,
    pub(in crate::connectivity) live_bus_entry_identities: LiveBusEntryIdentities,
    pub(in crate::connectivity) live_bus_connection_owners_by_ptr: BTreeMap<usize, (usize, usize)>,
    pub(in crate::connectivity) live_base_pin_points: BTreeMap<std::path::PathBuf, std::collections::BTreeSet<PointKey>>,
    pub(in crate::connectivity) reduced_base_pin_points: BTreeMap<std::path::PathBuf, std::collections::BTreeSet<PointKey>>,
    pub(in crate::connectivity) live_hierarchy_parents: LiveHierarchyParentMap,
    pub(in crate::connectivity) reduced_hier_child_index_map: BTreeMap<usize, Vec<usize>>,
    pub(in crate::connectivity) live_subgraphs_by_name: BTreeMap<String, Vec<LiveReducedSubgraphHandle>>,
    // Nested by sheet instance path, then name, so lookups borrow
    // both keys instead of cloning them into a tuple key.
    pub(in crate::connectivity) live_subgraphs_by_sheet_and_name:
        BTreeMap<String, BTreeMap<String, Vec<LiveReducedSubgraphHandle>>>,
    pub(in crate::connectivity) live_run_erc_handles: Vec<LiveReducedSubgraphHandle>,
    pub(in crate::connectivity) live_creation_ranks: BTreeMap<usize, usize>,
    pub(in crate::connectivity) live_handles_by_instance: BTreeMap<String, Vec<LiveReducedSubgraphHandle>>,
    pub(in crate::connectivity) subgraphs_by_name: BTreeMap<String, Vec<usize>>,
    pub(in crate::connectivity) subgraphs_by_sheet_and_name: BTreeMap<String, BTreeMap<String, Vec<usize>>>,
    pub(in crate::connectivity) symbol_pins_by_symbol:
        BTreeMap<String, BTreeMap<Option<String>, ReducedProjectSymbolPinInventory>>,
    pub(in crate::connectivity) projected_symbol_pin_inventories: Vec<ReducedProjectSymbolPinInventory>,
    pub(in crate::connectivity) pin_subgraph_identities: BTreeMap<String, BTreeMap<Option<String>, BTreeMap<PointKey, BTreeMap<Option<String>, BTreeMap<Option<String>, usize>>>>>,
    pub(in crate::connectivity) pin_subgraph_identities_by_location:
        BTreeMap<String, BTreeMap<Option<String>, BTreeMap<PointKey, BTreeMap<Option<String>, usize>>>>,
    pub(in crate::connectivity) point_subgraph_identities: BTreeMap<String, BTreeMap<PointKey, usize>>,
    pub(in crate::connectivity) label_subgraph_identities: BTreeMap<String, BTreeMap<PointKey, BTreeMap<u8, usize>>>,
    pub(in crate::connectivity) no_connect_subgraph_identities: BTreeMap<String, BTreeMap<PointKey, usize>>,
    pub(in crate::connectivity) sheet_pin_subgraph_identities:
        BTreeMap<String, BTreeMap<PointKey, BTreeMap<Option<String>, usize>>>,
    pub(in crate::connectivity) connected_items: ConnectedItemsCache,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(in crate::connectivity) struct ConnectedItemsCache {
    // `SCH_ITEM::ConnectedItems(sheet)` stores a distinct vector for each sheet path even when
    // the same screen and item pointers are reused in multiple hierarchy occurrences.
    pub(in crate::connectivity) by_occurrence: BTreeMap<String, ConnectedItemsForOccurrence>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct ConnectedItemsForOccurrence {
    // Follows `CONNECTION_GRAPH::m_items` insertion order.
    pub(in crate::connectivity) item_order: Vec<ConnectionItemIdentity>,
    // Native pointer order is unavailable in this projection; entries are source-identity ordered.
    pub(in crate::connectivity) by_item: BTreeMap<ConnectionItemIdentity, Vec<ConnectionItemIdentity>>,
    pub(in crate::connectivity) connection_types: BTreeMap<ConnectionItemIdentity, ReducedProjectConnectionType>,
    pub(in crate::connectivity) default_net_names: BTreeMap<ConnectionItemIdentity, Option<String>>,
    pub(in crate::connectivity) connection_names: BTreeMap<ConnectionItemIdentity, String>,
    pub(in crate::connectivity) global_power_pins: BTreeSet<ConnectionItemIdentity>,
    pub(in crate::connectivity) connected_bus_items: BTreeMap<ConnectionItemIdentity, ConnectionItemIdentity>,
    pub(in crate::connectivity) bus_junctions: BTreeSet<ConnectionItemIdentity>,
}

// KiCad stores SCH_ITEM pointers in ConnectedItems vectors. Their native ordering depends on
// pointer order; this projection uses stable source identities as a deterministic placeholder.
// This preserves distinct native object identities but is not native adjacency-order proof.
pub(in crate::connectivity) fn add_connected_item(
    cache: &mut ConnectedItemsForOccurrence,
    owner: ConnectionItemIdentity,
    candidate: ConnectionItemIdentity,
) {
    let neighbors = cache.by_item.entry(owner).or_default();
    let insertion_index = neighbors.partition_point(|neighbor| *neighbor < candidate);
    if neighbors.get(insertion_index) == Some(&candidate) {
        return;
    }
    neighbors.insert(insertion_index, candidate);
}

