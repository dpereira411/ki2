// Upstream analogue: eeschema/connection_graph.cpp

#[allow(unused_imports)]
use super::*;

// Upstream parity: reduced local analogue for the project-facing `CONNECTION_GRAPH` cache boundary
// that later callers reach through `GetNetMap()` and related queries. This wrapper exists because
// `SchematicProject` is currently the main cached graph owner, but the underlying reduced graph
// construction now accepts raw loaded inputs so loader-side hierarchy passes can reuse the same
// owner path instead of rebuilding connectivity via per-label current-sheet scans. Remaining
// divergence is the still-missing full subgraph object model and broader `Recalculate()` lifecycle
// behind both callers.
pub(crate) fn collect_reduced_project_net_graph(
    schematics: &[Schematic],
    sheet_paths: &[LoadedSheetPath],
    project: Option<&LoadedProjectSettings>,
    current_variant: Option<&str>,
    for_board: bool,
) -> ReducedProjectNetGraph {
    collect_reduced_project_net_graph_from_inputs(
        ReducedProjectGraphInputs {
            schematics,
            sheet_paths,
            project,
            current_variant,
        },
        for_board,
    )
}

// Upstream parity: reduced local analogue for the project-wide `CONNECTION_GRAPH::GetNetMap()`
// consumer path used by KiCad's net exporters. This is not a 1:1 graph owner because the Rust
// tree still lacks real `CONNECTION_SUBGRAPH` objects, graph-owned item identity, and the exact
// exporter-facing container shape, but it now derives whole-net entries from the shared reduced
// subgraph owner instead of storing a second flattened net vector beside it. Remaining divergence
// is the missing full subgraph object model and graph-owned resolved-name caches beyond this
// reduced project net map. It now also preserves the shared graph's reduced net codes for
// non-export callers instead of renumbering them a second time at the flattened whole-net layer,
// and whole-net grouping now reads net names from the required reduced `driver_connection` owner
// instead of a parallel reduced subgraph `name` field. Whole-net base pins now also stay on shared
// reduced base-pin owners instead of collapsing to keys, so ERC/export callers can keep graph-owned
// per-pin context at the whole-net boundary, including node-less one-pin nets that still need ERC
// driver checks. Write-time exporters still do their own emitted-code assignment like KiCad
// `makeListOfNets()`.
pub(crate) fn collect_reduced_project_net_map(
    project: &SchematicProject,
    for_board: bool,
) -> Vec<ReducedProjectNetEntry> {
    if let Some(cached) = project.cached_reduced_project_net_map(for_board) {
        return (*cached).clone();
    }
    let graph = project.reduced_project_net_graph(for_board);
    let net_settings = project
        .project
        .as_ref()
        .map(|settings| crate::net_settings::NetSettings::from_project_json(&settings.json))
        .unwrap_or_default();
    let label_assignments = reduced_project_netclass_label_assignments(&graph.subgraphs);
    let mut entries = if graph.live_subgraphs.is_empty() {
        collect_reduced_project_net_map_from_subgraphs(&graph)
    } else {
        live_reduced_project_net_map_entries(&graph)
    };

    // makeListOfNets(): the net record class is the driver's effective netclass name.
    // The sequential netclass sweep (refresh_..._classes_from_inputs)
    // already resolved each subgraph's `class` through the sweep-state
    // effective-class cache, so entries reuse it verbatim; nets whose
    // subgraphs carry no class fall back to the final assignments.
    let mut subgraph_class_by_name: BTreeMap<String, String> = BTreeMap::new();
    for subgraph in &graph.subgraphs {
        if subgraph.class.is_empty() {
            continue;
        }
        let name = reduced_project_effective_driver_connection(subgraph)
            .name
            .clone();
        subgraph_class_by_name.entry(name).or_insert_with(|| subgraph.class.clone());
    }
    // upstream: NETLIST_EXPORTER_XML::makeNets takes the class from the
    //   first driver-bearing subgraph's driver item through
    //   SCH_ITEM::GetEffectiveNetClass() with no sheet argument, which
    //   resolves Connection() on the current sheet (the root during CLI
    //   export). A first driver on a child sheet therefore misses and
    //   the record keeps only the default netclass name, even though
    //   the sweep assignments (and pin NET_CLASS reads resolved with
    //   their own sheet path) carry the real classes. Verified against
    //   kicad-cli on child directive-field and root+child global probes.
    let mut first_driver_sheet_by_name: BTreeMap<String, String> = BTreeMap::new();
    for subgraph in &graph.subgraphs {
        if reduced_project_chosen_driver_index(subgraph).is_none() {
            continue;
        }
        let name = reduced_project_effective_driver_connection(subgraph)
            .name
            .clone();
        first_driver_sheet_by_name
            .entry(name)
            .or_insert_with(|| subgraph.sheet_instance_path.clone());
    }
    for entry in &mut entries {
        // Implicit bus-member subgraphs have no driver item, so upstream leaves m_Class empty.
        if entry.name.is_empty() {
            entry.class.clear();
            continue;
        }

        entry.class = if first_driver_sheet_by_name
            .get(&entry.name)
            .is_some_and(|sheet_path| !sheet_path.is_empty())
        {
            net_settings.default_netclass.name.clone()
        } else if let Some(sweep_class) = subgraph_class_by_name.get(&entry.name) {
            sweep_class.clone()
        } else {
            net_settings
                .get_effective_net_class(&entry.name, &label_assignments)
                .name()
        };
    }

    let cached = std::rc::Rc::new(entries);
    project.store_reduced_project_net_map(for_board, cached.clone());
    (*cached).clone()
}

// upstream: CONNECTION_GRAPH::Recalculate checkNetclassDrivers pass
//   (NET_SETTINGS::AppendNetclassLabelAssignment over all subgraphs of a
//   net, incl. bus members and nested bus members)
// parity_status: partial
// local_kind: upstream-native
// divergence: assignments are rebuilt from the sweep's per-subgraph
//   netclass sets on each call instead of persistent NET_SETTINGS storage
//   with dirty-subgraph change tracking
// local_only_reason: none
// replaced_by: none
// remove_when: none
pub(super) fn reduced_project_netclass_label_assignments(
    subgraphs: &[ReducedProjectSubgraphEntry],
) -> BTreeMap<String, BTreeSet<String>> {
    let mut by_net_name =
        BTreeMap::<String, Vec<(&ReducedProjectSubgraphEntry, &ReducedProjectConnection)>>::new();

    for subgraph in subgraphs {
        let driver_connection = reduced_project_effective_driver_connection(subgraph);
        by_net_name
            .entry(driver_connection.name.clone())
            .or_default()
            .push((subgraph, driver_connection));
    }

    let mut assignments = BTreeMap::<String, BTreeSet<String>>::new();

    for (net_name, subgraphs) in by_net_name {
        let netclasses = subgraphs
            .iter()
            .flat_map(|(subgraph, _driver_connection)| subgraph.netclasses.iter().cloned())
            .collect::<BTreeSet<_>>();

        if netclasses.is_empty() {
            continue;
        }

        for (_subgraph, driver_connection) in &subgraphs {
            if !reduced_connection_is_bus(driver_connection.connection_type) {
                continue;
            }

            for member in &driver_connection.members {
                // Vector buses nested in a group contribute their own members (issue 16545).
                let names = if member.kind == ReducedBusMemberKind::Bus {
                    member
                        .members
                        .iter()
                        .map(|nested| nested.full_local_name.clone())
                        .collect::<Vec<_>>()
                } else {
                    vec![member.full_local_name.clone()]
                };

                for name in names {
                    assignments
                        .entry(name)
                        .or_default()
                        .extend(netclasses.iter().cloned());
                }
            }
        }

        assignments.entry(net_name).or_default().extend(netclasses);
    }

    assignments
}

pub(super) fn collect_reduced_project_net_map_from_subgraphs(
    graph: &ReducedProjectNetGraph,
) -> Vec<ReducedProjectNetEntry> {
    // Nested by code, then name (same lexicographic order as the
    // former tuple key).
    let mut grouped = BTreeMap::<
        usize,
        BTreeMap<
            String,
            (
                String,
                bool,
                BTreeMap<String, BTreeMap<String, ReducedNetNode>>,
                Vec<ReducedProjectBasePin>,
            ),
        >,
    >::new();
    // Nested by reference, pin number, then occurrence key: same
    // lexicographic order as the former tuple key, with borrowed
    // probe lookups instead of per-node key clones.
    let mut candidates = BTreeMap::<
        String,
        BTreeMap<
            String,
            BTreeMap<
                Option<(String, String)>,
                (
                    usize,
                    String,
                    String,
                    bool,
                    ReducedNetNode,
                    Option<ReducedProjectBasePin>,
                ),
            >,
        >,
    >::new();

    let mut grouped_base_pin_keys =
        BTreeMap::<usize, BTreeMap<String, BTreeSet<ReducedNetBasePinKey>>>::new();

    // GetNetMap() is rebuilt from every driver subgraph, so a net with a strong driver but no
    // pins (a bus or a label-only net) still owns an entry.
    // Nested by code, then name, so drain membership checks
    // borrow the name instead of cloning a tuple key.
    let mut driven = BTreeMap::<usize, BTreeSet<String>>::new();

    for subgraph in &graph.subgraphs {
        if !reduced_subgraph_is_net_map_driver(&subgraph) {
            continue;
        }

        let net_map_name = reduced_subgraph_net_map_name(&subgraph);
        if reduced_project_chosen_driver_index(&subgraph).is_some() {
            if !driven
                .get(&subgraph.code)
                .is_some_and(|names| names.contains(net_map_name.as_str()))
            {
                driven.entry(subgraph.code).or_default().insert(net_map_name.clone());
            }
        }
        if grouped
            .get(&subgraph.code)
            .and_then(|by_name| by_name.get(net_map_name.as_str()))
            .is_none()
        {
            grouped.entry(subgraph.code).or_default().insert(
                net_map_name.clone(),
                (
                    subgraph.class.clone(),
                    false,
                    BTreeMap::new(),
                    Vec::<ReducedProjectBasePin>::new(),
                ),
            );
        }
        let entry = grouped
            .get_mut(&subgraph.code)
            .and_then(|by_name| by_name.get_mut(net_map_name.as_str()))
            .expect("grouped entry just ensured");

        if entry.0.is_empty() && !subgraph.class.is_empty() {
            entry.0 = subgraph.class.clone();
        }

        entry.1 |= subgraph.has_no_connect;

        let export_nodes = reduced_subgraph_exports_nodes(&subgraph, &net_map_name);
        for node in subgraph.nodes.iter().filter(|_| export_nodes).cloned() {
            let owner = reduced_export_node_owner(&node, &subgraph.base_pins);
            let occurrence_key = reduced_export_node_occurrence_key(owner);
            let candidate = (
                subgraph.code,
                net_map_name.clone(),
                subgraph.class.clone(),
                subgraph.has_no_connect,
                node,
                owner.cloned(),
            );

            let (existing_present, existing_auto_generated) = candidates
                .get(candidate.4.reference.as_str())
                .and_then(|by_pin| by_pin.get(candidate.4.pin.as_str()))
                .and_then(|by_occurrence| by_occurrence.get(&occurrence_key))
                .map(|existing| (true, is_auto_generated_net_name(&existing.1)))
                .unwrap_or((false, false));
            if !existing_present
                || (existing_auto_generated && !is_auto_generated_net_name(&candidate.1))
            {
                candidates
                    .entry(candidate.4.reference.clone())
                    .or_default()
                    .entry(candidate.4.pin.clone())
                    .or_default()
                    .insert(occurrence_key, candidate);
            }
        }

        {
            if grouped_base_pin_keys
                .get(&subgraph.code)
                .and_then(|by_name| by_name.get(net_map_name.as_str()))
                .is_none()
            {
                grouped_base_pin_keys
                    .entry(subgraph.code)
                    .or_default()
                    .insert(net_map_name.clone(), BTreeSet::new());
            }
            let seen_keys = grouped_base_pin_keys
                .get_mut(&subgraph.code)
                .and_then(|by_name| by_name.get_mut(net_map_name.as_str()))
                .expect("grouped base-pin key set just ensured");
            for base_pin in &subgraph.base_pins {
                if seen_keys.insert(base_pin.key.clone()) {
                    entry.3.push(base_pin.clone());
                }
            }
        }
    }

    for (code, name, class, has_no_connect, node, base_pin_key) in candidates
        .into_values()
        .flat_map(|by_pin| {
            by_pin
                .into_values()
                .flat_map(|by_occurrence| by_occurrence.into_values())
        })
    {
        if grouped
            .get(&code)
            .and_then(|by_name| by_name.get(name.as_str()))
            .is_none()
        {
            grouped.entry(code).or_default().insert(
                name.clone(),
                (class.clone(), has_no_connect, BTreeMap::new(), Vec::new()),
            );
        }
        let entry = grouped
            .get_mut(&code)
            .and_then(|by_name| by_name.get_mut(name.as_str()))
            .expect("grouped entry just ensured");

        if entry.0.is_empty() && !class.is_empty() {
            entry.0 = class;
        }

        entry.1 |= has_no_connect;
        entry
            .2
            .entry(node.reference.clone())
            .or_default()
            .insert(node.pin.clone(), node);
        if let Some(base_pin) = base_pin_key {
            let seen_keys = grouped_base_pin_keys
                .entry(code)
                .or_default()
                .entry(name)
                .or_default();
            if seen_keys.insert(base_pin.key.clone()) {
                entry.3.push(base_pin);
            }
        }
    }

    grouped
        .into_iter()
        .flat_map(|(code, by_name)| {
            by_name
                .into_iter()
                .map(move |(name, entry)| ((code, name), entry))
        })
        .filter_map(
            |((code, name), (class, has_no_connect, nodes, base_pins))| {
                let nodes = nodes
                    .into_values()
                    .flat_map(|by_pin| by_pin.into_values())
                    .collect::<Vec<_>>();
                ((!nodes.is_empty())
                    || !base_pins.is_empty()
                    || driven.get(&code).is_some_and(|names| names.contains(name.as_str())))
                .then_some((code, name, class, has_no_connect, nodes, base_pins))
            },
        )
        .map(
            |(code, name, class, has_no_connect, nodes, base_pins)| ReducedProjectNetEntry {
                code,
                name,
                class,
                has_no_connect,
                nodes,
                base_pins,
            },
        )
        .collect()
}

// A duplicate pin number on the same placed symbol can compete for one export
// node. Separate occurrences can legitimately share the reference and pad text.
// upstream: CONNECTION_SUBGRAPH item ownership underlying makeListOfNets() pin
//   collection (each expanded node belongs to one owning SCH_PIN)
// parity_status: partial
// local_kind: upstream-native
// divergence: owner is matched by reference + pin number text instead of a live
//   SCH_PIN pointer kept beside each expanded node
// local_only_reason: none
// replaced_by: none
// remove_when: none
pub(crate) fn reduced_export_node_owner<'a>(
    node: &ReducedNetNode,
    base_pins: &'a [ReducedProjectBasePin],
) -> Option<&'a ReducedProjectBasePin> {
    base_pins.iter().find(|pin| {
        pin.reference.as_deref() == Some(node.reference.as_str())
            && pin.number.as_deref().is_some_and(|number| {
                number == node.pin
                    || (number.starts_with('[')
                        && crate::string_utils::stacked_pin_notation_contains(
                            number,
                            &node.pin,
                        ))
            })
    })
}

// upstream: CONNECTION_GRAPH::updateDirtySubgraphs non-driven subgraph discard +
//   SCH_CONNECTION::IsDriver annotated-pin branch
// parity_status: partial
// local_kind: upstream-native
// divergence: reads reduced driver snapshots and pin nodes instead of calling live
//   `SCH_CONNECTION::IsDriver()` on the parent symbol; a pin whose only nodes belong to
//   unannotated symbols is treated as a non-driver, so its subgraph never enters the net map.
// local_only_reason: none
pub(super) fn reduced_subgraph_is_net_map_driver(subgraph: &ReducedProjectSubgraphEntry) -> bool {
    // KiCad's updateDirtySubgraphs() discards subgraphs without an `m_driver`:
    // GetNetMap() only contains driver subgraphs. m_driver exists iff
    // ResolveDrivers() had candidates, i.e. m_drivers (SCH_CONNECTION::
    // IsDriver()-eligible items — regular pins only when instance-annotated
    // for the sheet path, gated at driver collection) is non-empty. The pins
    // themselves remain in the graph for ERC and occurrence queries.
    !subgraph.drivers.is_empty()
}

// upstream: CONNECTION_GRAPH::updateDirtySubgraphs net-map driver eligibility
// parity_status: partial
// local_kind: local-only-transitional
// divergence: annotated-pin eligibility still uses reduced reference text instead of the
//   parent symbol's live annotation state and `SCH_CONNECTION::IsDriver()` result
// local_only_reason: keeps the live exporter query on graph-owned driver and pin owners
// replaced_by: direct live `SCH_CONNECTION::IsDriver()` state on the final subgraph owner
// remove_when: the live connection owner stores upstream driver eligibility directly
pub(super) fn live_reduced_subgraph_is_net_map_driver(subgraph: &LiveReducedSubgraph) -> bool {
    // upstream: CONNECTION_GRAPH::updateDirtySubgraphs discards subgraphs
    // without an m_driver; see reduced_subgraph_is_net_map_driver.
    !subgraph.drivers.is_empty()
}

// upstream: CONNECTION_SUBGRAPH::GetNetName
// parity_status: partial
// local_kind: upstream-native
// divergence: reads the reduced implicit-bus-member driver kind instead of testing the live
//   `m_driver` pointer; a `generateBusAliasMembers()` implicit subgraph has no driver item, so
//   upstream returns an empty net name and the entry sorts/keys as "" in `GetNetMap()`.
// local_only_reason: none
pub(super) fn reduced_subgraph_is_implicit_bus_member(subgraph: &ReducedProjectSubgraphEntry) -> bool {
    reduced_project_chosen_driver_index(subgraph)
        .and_then(|index| subgraph.drivers.get(index))
        .is_some_and(|driver| driver.kind == ReducedProjectDriverKind::ImplicitBusMember)
}

// upstream: CONNECTION_SUBGRAPH::GetNetName implicit bus-member no-driver branch
// parity_status: partial
// local_kind: local-only-transitional
// divergence: the live driver owner is still a reduced `CONNECTION_SUBGRAPH` analogue
// local_only_reason: keeps the live net-map name decision on the active driver owner
// replaced_by: final live `CONNECTION_SUBGRAPH::m_driver` ownership
// remove_when: the final subgraph owner exposes its chosen driver directly
pub(super) fn live_reduced_subgraph_is_implicit_bus_member(subgraph: &LiveReducedSubgraph) -> bool {
    live_reduced_subgraph_primary_driver(subgraph)
        .is_some_and(|driver| driver.borrow().kind() == ReducedProjectDriverKind::ImplicitBusMember)
}

pub(super) fn reduced_subgraph_net_map_name(subgraph: &ReducedProjectSubgraphEntry) -> String {
    if reduced_subgraph_is_implicit_bus_member(subgraph) {
        String::new()
    } else {
        reduced_project_effective_driver_connection(subgraph)
            .name
            .clone()
    }
}

// KiCad XML omits pin-driven nets containing only unannotated symbols.
// The pins themselves remain in the graph for ERC and occurrence queries.
pub(super) fn reduced_subgraph_exports_nodes(subgraph: &ReducedProjectSubgraphEntry, name: &str) -> bool {
    !(is_auto_generated_net_name(name)
        && subgraph
            .drivers
            .iter()
            .all(|driver| driver.kind == ReducedProjectDriverKind::Pin)
        && subgraph
            .nodes
            .iter()
            .all(|node| node.reference.ends_with('?')))
}

// upstream: NETLIST_EXPORTER_XML::makeListOfNets unannotated-net node filter
// parity_status: partial
// local_kind: local-only-transitional
// divergence: uses reduced reference text because parent symbol annotation state is not a live
//   connection fact yet
// local_only_reason: keeps node filtering on the live pin inventory used by net-map collection
// replaced_by: live symbol annotation state plus `SCH_CONNECTION::IsDriver()`
// remove_when: live pin owners expose KiCad driver eligibility directly
pub(super) fn live_reduced_subgraph_exports_nodes(subgraph: &LiveReducedSubgraph, name: &str) -> bool {
    !(is_auto_generated_net_name(name)
        && subgraph
            .drivers
            .iter()
            .all(|driver| driver.borrow().kind() == ReducedProjectDriverKind::Pin)
        && subgraph.base_pins.iter().all(|pin| {
            pin.borrow()
                .pin
                .reference
                .as_deref()
                .is_none_or(|reference| reference.ends_with('?'))
        }))
}

pub(super) fn reduced_export_node_occurrence_key(
    owner: Option<&ReducedProjectBasePin>,
) -> Option<(String, String)> {
    owner.and_then(|pin| {
        pin.key
            .symbol_uuid
            .as_ref()
            .map(|uuid| (pin.key.sheet_instance_path.clone(), uuid.clone()))
    })
}

// upstream: CONNECTION_GRAPH::GetNetMap or none
// parity_status: partial
// local_kind: local-only-transitional
// divergence: still returns reduced whole-net entries instead of live `CONNECTION_SUBGRAPH*`, but
// the live path now reads net identity and base-pin ownership from the shared live owner instead
// of first projecting every subgraph back into a cloned reduced vector
// local_only_reason: keeps exporter/ERC whole-net consumers on one shared graph owner while the
// fuller live net-map container is still being ported
// live node iteration now follows pin owners; their node records are seeded from reduced symbols
// until graph construction can attach final `SCH_PIN` / parent `SCH_SYMBOL` objects directly
// replaced_by: fuller live `CONNECTION_GRAPH::GetNetMap()` analogue with live `CONNECTION_SUBGRAPH`
// storage behind the exported whole-net view
// remove_when: production whole-net consumers can iterate final live net-map storage directly
pub(super) fn live_reduced_project_net_map_entries(
    graph: &ReducedProjectNetGraph,
) -> Vec<ReducedProjectNetEntry> {
    // Nested by code, then name (same lexicographic order as the
    // former tuple key).
    let mut grouped = BTreeMap::<
        usize,
        BTreeMap<
            String,
            (
                String,
                bool,
                BTreeMap<String, BTreeMap<String, ReducedNetNode>>,
                Vec<ReducedProjectBasePin>,
            ),
        >,
    >::new();
    // Keys already present in each grouped entry's base_pins, so
    // snapshots are only projected for pins actually inserted.
    let mut grouped_base_pin_keys =
        BTreeMap::<usize, BTreeMap<String, BTreeSet<ReducedNetBasePinKey>>>::new();
    // Nested by reference, pin number, then occurrence key: same
    // lexicographic order as the former tuple key, with borrowed
    // probe lookups instead of per-node key clones.
    let mut candidates = BTreeMap::<
        String,
        BTreeMap<
            String,
            BTreeMap<
                Option<(String, String)>,
                (
                    usize,
                    String,
                    String,
                    bool,
                    ReducedNetNode,
                    Option<ReducedProjectBasePin>,
                ),
            >,
        >,
    >::new();

    // GetNetMap() is rebuilt from every driver subgraph, so a net with a strong driver but no
    // pins (a bus or a label-only net) still owns an entry.
    // Nested by code, then name, so drain membership checks
    // borrow the name instead of cloning a tuple key.
    let mut driven = BTreeMap::<usize, BTreeSet<String>>::new();

    for (index, subgraph) in graph.subgraphs.iter().enumerate() {
        let live_handle = live_subgraph_handle_by_projection_index(graph, index);
        let live_subgraph = live_handle.as_ref().map(|handle| handle.borrow());
        let is_net_map_driver = live_subgraph
            .as_ref()
            .map(|live| live_reduced_subgraph_is_net_map_driver(live))
            .unwrap_or_else(|| reduced_subgraph_is_net_map_driver(subgraph));
        if !is_net_map_driver {
            continue;
        }

        let is_implicit_bus_member = live_subgraph
            .as_ref()
            .map(|live| live_reduced_subgraph_is_implicit_bus_member(live))
            .unwrap_or_else(|| reduced_subgraph_is_implicit_bus_member(subgraph));
        let Some(mut net_identity) = live_handle
            .as_ref()
            .map(|_| {
                let live = live_subgraph.as_ref().expect("live handle was borrowed");
                let driver_connection = live_reduced_subgraph_effective_driver_connection(live);
                let driver_connection = driver_connection.borrow();
                ReducedProjectNetIdentity {
                    code: live.code,
                    name: driver_connection.name.clone(),
                    class: live.class.clone(),
                    has_no_connect: live.has_no_connect,
                }
            })
            .or_else(|| {
                let driver_connection = reduced_project_effective_driver_connection(subgraph);
                Some(ReducedProjectNetIdentity {
                    code: subgraph.code,
                    name: driver_connection.name.clone(),
                    class: subgraph.class.clone(),
                    has_no_connect: subgraph.has_no_connect,
                })
            })
        else {
            continue;
        };
        // CONNECTION_SUBGRAPH::GetNetName() returns an empty string when the subgraph has no
        // driver item (implicit bus members from generateBusAliasMembers()).
        if is_implicit_bus_member {
            net_identity.name.clear();
        }
        // Reduced fallback vec, only built on the reduced path (the
        // live path snapshots pins lazily at insertion below).
        let base_pins = if live_subgraph.is_none() {
            subgraph.base_pins.clone()
        } else {
            Vec::new()
        };
        let has_driver = live_subgraph
            .as_ref()
            .map(|live| live_reduced_subgraph_primary_driver(live).is_some())
            .unwrap_or_else(|| reduced_project_chosen_driver_index(subgraph).is_some());
        if has_driver {
            if !driven
                .get(&net_identity.code)
                .is_some_and(|names| names.contains(net_identity.name.as_str()))
            {
                driven.entry(net_identity.code).or_default().insert(net_identity.name.clone());
            }
        }
        if grouped
            .get(&net_identity.code)
            .and_then(|by_name| by_name.get(net_identity.name.as_str()))
            .is_none()
        {
            grouped.entry(net_identity.code).or_default().insert(
                net_identity.name.clone(),
                (
                    net_identity.class.clone(),
                    false,
                    BTreeMap::new(),
                    Vec::<ReducedProjectBasePin>::new(),
                ),
            );
        }
        let entry = grouped
            .get_mut(&net_identity.code)
            .and_then(|by_name| by_name.get_mut(net_identity.name.as_str()))
            .expect("grouped entry just ensured");

        if entry.0.is_empty() && !net_identity.class.is_empty() {
            entry.0 = net_identity.class.clone();
        }

        entry.1 |= net_identity.has_no_connect;

        let export_nodes = live_subgraph
            .as_ref()
            .map(|live| live_reduced_subgraph_exports_nodes(live, &net_identity.name))
            .unwrap_or_else(|| reduced_subgraph_exports_nodes(subgraph, &net_identity.name));
        // Node records are filtered out wholesale below when the net
        // exports no nodes; skip snapshotting pins/nodes then.
        let node_records: Vec<(ReducedNetNode, Option<ReducedProjectBasePin>)> =
            if export_nodes {
                live_subgraph
                    .as_ref()
                    .map(|live| live_subgraph_export_nodes(live))
                    .unwrap_or_else(|| {
                        subgraph
                            .nodes
                            .iter()
                            .cloned()
                            .map(|node| {
                                let owner =
                                    reduced_export_node_owner(&node, &base_pins).cloned();
                                (node, owner)
                            })
                            .collect()
                    })
            } else {
                Vec::new()
            };
        for (node, owner) in node_records.into_iter().filter(|_| export_nodes) {
            let occurrence_key = reduced_export_node_occurrence_key(owner.as_ref());
            let candidate = (
                net_identity.code,
                net_identity.name.clone(),
                net_identity.class.clone(),
                net_identity.has_no_connect,
                node,
                owner,
            );

            let (existing_present, existing_auto_generated) = candidates
                .get(candidate.4.reference.as_str())
                .and_then(|by_pin| by_pin.get(candidate.4.pin.as_str()))
                .and_then(|by_occurrence| by_occurrence.get(&occurrence_key))
                .map(|existing| (true, is_auto_generated_net_name(&existing.1)))
                .unwrap_or((false, false));
            if !existing_present
                || (existing_auto_generated && !is_auto_generated_net_name(&candidate.1))
            {
                candidates
                    .entry(candidate.4.reference.clone())
                    .or_default()
                    .entry(candidate.4.pin.clone())
                    .or_default()
                    .insert(occurrence_key, candidate);
            }
        }

        {
            if grouped_base_pin_keys
                .get(&net_identity.code)
                .and_then(|by_name| by_name.get(net_identity.name.as_str()))
                .is_none()
            {
                grouped_base_pin_keys
                    .entry(net_identity.code)
                    .or_default()
                    .insert(net_identity.name.clone(), BTreeSet::new());
            }
            let seen_keys = grouped_base_pin_keys
                .get_mut(&net_identity.code)
                .and_then(|by_name| by_name.get_mut(net_identity.name.as_str()))
                .expect("grouped base-pin key set just ensured");
            if let Some(live) = live_subgraph.as_ref() {
                for handle in &live.base_pins {
                    let key = handle.borrow().pin.key.clone();
                    if seen_keys.insert(key) {
                        entry.3.push(live_base_pin_handle_snapshot(handle));
                    }
                }
            } else {
                for base_pin in base_pins {
                    if seen_keys.insert(base_pin.key.clone()) {
                        entry.3.push(base_pin);
                    }
                }
            }
        }
    }

    for (code, name, class, has_no_connect, node, base_pin_key) in candidates
        .into_values()
        .flat_map(|by_pin| {
            by_pin
                .into_values()
                .flat_map(|by_occurrence| by_occurrence.into_values())
        })
    {
        if grouped
            .get(&code)
            .and_then(|by_name| by_name.get(name.as_str()))
            .is_none()
        {
            grouped.entry(code).or_default().insert(
                name.clone(),
                (class.clone(), has_no_connect, BTreeMap::new(), Vec::new()),
            );
        }
        let entry = grouped
            .get_mut(&code)
            .and_then(|by_name| by_name.get_mut(name.as_str()))
            .expect("grouped entry just ensured");

        if entry.0.is_empty() && !class.is_empty() {
            entry.0 = class;
        }

        entry.1 |= has_no_connect;
        entry
            .2
            .entry(node.reference.clone())
            .or_default()
            .insert(node.pin.clone(), node);
        if let Some(base_pin) = base_pin_key {
            let seen_keys = grouped_base_pin_keys
                .entry(code)
                .or_default()
                .entry(name)
                .or_default();
            if seen_keys.insert(base_pin.key.clone()) {
                entry.3.push(base_pin);
            }
        }
    }

    grouped
        .into_iter()
        .flat_map(|(code, by_name)| {
            by_name
                .into_iter()
                .map(move |(name, entry)| ((code, name), entry))
        })
        .filter_map(
            |((code, name), (class, has_no_connect, nodes, base_pins))| {
                let nodes = nodes
                    .into_values()
                    .flat_map(|by_pin| by_pin.into_values())
                    .collect::<Vec<_>>();
                ((!nodes.is_empty())
                    || !base_pins.is_empty()
                    || driven.get(&code).is_some_and(|names| names.contains(name.as_str())))
                .then_some((code, name, class, has_no_connect, nodes, base_pins))
            },
        )
        .map(
            |(code, name, class, has_no_connect, nodes, base_pins)| ReducedProjectNetEntry {
                code,
                name,
                class,
                has_no_connect,
                nodes,
                base_pins,
            },
        )
        .collect()
}

// upstream: CONNECTION_GRAPH::RunERC top-level subgraph iteration or none
// parity_status: partial
// local_kind: local-only-transitional
// divergence: still returns reduced subgraph indexes instead of live `CONNECTION_SUBGRAPH*`
// storage and absorbed-subgraph state
// local_only_reason: centralizes the exercised `seenDriverInstances`/reused-screen traversal policy
// on the shared reduced graph owner so production ERC fallbacks can stop cloning whole subgraphs
// replaced_by: fuller live `CONNECTION_SUBGRAPH` owner graph
// remove_when: reduced fallback ERC traversal is removed in favor of live graph-owned iteration
pub(super) fn reduced_project_run_erc_subgraph_indexes(graph: &ReducedProjectNetGraph) -> Vec<usize> {
    let mut seen_driver_identities = std::collections::BTreeSet::new();
    let mut indexes = graph
        .subgraphs
        .iter()
        .enumerate()
        .rev()
        .filter_map(|(index, subgraph)| {
            reduced_project_subgraph_driver_identity(subgraph)
                .is_none_or(|identity| seen_driver_identities.insert(identity.clone()))
                .then_some(index)
        })
        .collect::<Vec<_>>();

    indexes.reverse();
    indexes
}

// upstream: CONNECTION_GRAPH::RunERC live subgraph iteration or none
// parity_status: partial
// local_kind: local-only-transitional
// divergence: still iterates reduced live handles instead of full `CONNECTION_SUBGRAPH*` storage
// local_only_reason: starts moving ERC traversal onto the active live graph owner while reduced
// snapshot callers are retired incrementally
// replaced_by: fuller live `CONNECTION_SUBGRAPH` owner graph
// remove_when: ERC runs directly over final live graph-owned subgraph storage
// upstream: CONNECTION_GRAPH::buildItemSubGraphs() creation order — a
// subgraph is created when its first item is encountered while walking
// m_items (screen traversal with symbol pins expanded, i.e. the
// ConnectedItems cache item_order for the occurrence).
pub(super) fn live_subgraph_creation_rank(
    graph: &ReducedProjectNetGraph,
    handle: &LiveReducedSubgraphHandle,
) -> usize {
    let subgraph = handle.borrow();
    if let Some(rank) = graph.live_creation_ranks.get(&subgraph.source_index) {
        return *rank;
    }
    let Some(cache) = graph
        .connected_items
        .by_occurrence
        .get(&subgraph.sheet_instance_path)
    else {
        return usize::MAX;
    };
    // NOTE: exact member-identity positions (resolving each pin to its
    // own SymbolPin cache entry) were measured 2026-12-14 and regressed
    // test_multiunit_reannotate_5 (58 vs 56): the filter's simulated
    // tree shape is sensitive to insert order beyond the rank basis
    // itself. The screen-index minimum below is the measured-best
    // basis across fixtures; do not refine blind.
    cache
        .item_order
        .iter()
        .position(|identity| subgraph.source_items.contains_key(&identity.screen_item_index()))
        .unwrap_or(usize::MAX)
}

pub(super) fn live_reduced_project_run_erc_subgraph_handles(
    graph: &ReducedProjectNetGraph,
) -> std::borrow::Cow<'_, [LiveReducedSubgraphHandle]> {
    if graph.live_run_erc_handles.is_empty() && !graph.live_subgraphs.is_empty() {
        std::borrow::Cow::Owned(build_live_reduced_project_run_erc_handles(
            &graph.live_subgraphs,
        ))
    } else {
        std::borrow::Cow::Borrowed(&graph.live_run_erc_handles)
    }
}

pub(super) fn build_live_reduced_project_run_erc_handles(
    live_subgraphs: &[LiveReducedSubgraphHandle],
) -> Vec<LiveReducedSubgraphHandle> {
    let mut seen_driver_identities = BTreeSet::new();
    let mut subgraphs = live_subgraphs
        .iter()
        .rev()
        .filter(|handle| {
            let subgraph = handle.borrow();
            let identity = live_reduced_subgraph_driver_identity(&subgraph).map(|identity| {
                match identity {
                    // RunERC's reused-screen pass deduplicates the same screen item across its
                    // sheet occurrences. Keep that traversal key distinct from the fuller live
                    // driver identity, which retains occurrence for graph-owned lookups.
                    ReducedProjectDriverIdentity::LabelOccurrence {
                        schematic_path,
                        at,
                        kind,
                        ..
                    } => ReducedProjectDriverIdentity::Label {
                        schematic_path,
                        at,
                        kind,
                    },
                    // RunERC deduplicates by the driver SCH_ITEM* pointer, which is
                    // the same pin item across reused-screen occurrences.
                    ReducedProjectDriverIdentity::SymbolPin {
                        schematic_path,
                        symbol_uuid,
                        at,
                        pin_number,
                        ..
                    } => ReducedProjectDriverIdentity::SymbolPin {
                        schematic_path,
                        sheet_instance_path: String::new(),
                        symbol_uuid,
                        at,
                        pin_number,
                    },
                    other => other,
                }
            });
            identity.is_none_or(|identity| seen_driver_identities.insert(identity))
        })
        .cloned()
        .collect::<Vec<_>>();

    subgraphs.reverse();
    subgraphs
}

#[cfg_attr(not(test), allow(dead_code))]
// Upstream parity: reduced local analogue for the directive-label `SCH_TEXT::IsDangling()` slice
// consumed by `CONNECTION_GRAPH::ercCheckDirectiveLabels()`. This is not a 1:1 text-item owner
// because the Rust tree still stores reduced point/path snapshots instead of live `SCH_TEXT*`, but
// it keeps directive-label dangling state on the shared graph owner instead of making ERC rescan
// each schematic.
pub(crate) fn reduced_project_dangling_directive_label_links(
    graph: &ReducedProjectNetGraph,
) -> &[ReducedDirectiveLabelLink] {
    &graph.dangling_directive_label_links
}

// upstream: ERC_TESTER::TestNoConnectPins() qualified points (NC pin
// sharing its point with any other connectable item), computed by the
// graph builder over final components.
pub(crate) fn reduced_project_nc_pin_connected_points(
    graph: &ReducedProjectNetGraph,
) -> &BTreeMap<String, BTreeSet<PointKey>> {
    &graph.nc_pin_connected_points
}

// upstream: CONNECTION_GRAPH::GetSubgraphForItem() exercised live point-owner lookup or none
// parity_status: partial
// local_kind: local-only-transitional
// divergence: still matches reduced stored connection points on live subgraph handles instead of
// final live item pointers / `CONNECTION_SUBGRAPH` point owners
// local_only_reason: keeps generic point lookups on the active live graph owner before the fuller
// live item-owner graph exists
// replaced_by: fuller live `CONNECTION_SUBGRAPH` / point-owner graph
// remove_when: point queries resolve directly from final live item owners
pub(super) fn live_reduced_project_subgraph_index_at(
    graph: &ReducedProjectNetGraph,
    sheet_path: &LoadedSheetPath,
    at: [f64; 2],
) -> Option<usize> {
    if let Some(index) = graph
        .live_point_subgraph_identities
        .get(sheet_path.instance_path.as_str())
        .and_then(|by_point| by_point.get(&point_key(at)))
    {
        return Some(*index);
    }
    if graph.live_handle_positions.is_empty() {
        // Hand-built graphs without the cached indexes: scan.
        return graph.live_subgraphs.iter().find_map(|subgraph| {
            let subgraph = subgraph.borrow();
            (subgraph.sheet_instance_path == sheet_path.instance_path
                && subgraph
                    .points
                    .iter()
                    .copied()
                    .any(|point| point_key_matches(point, at)))
            .then_some(subgraph.source_index)
        });
    }
    // The point index holds every live subgraph point by
    // (instance, point); among epsilon matches in this instance's
    // range, the scan's winner is the earliest handle position.
    graph
        .live_point_subgraph_identities
        .get(sheet_path.instance_path.as_str())
        .into_iter()
        .flat_map(|by_point| by_point.range(PointKey(0, 0)..=PointKey(u64::MAX, u64::MAX)))
        .filter(|(point, _index)| point_key_matches(**point, at))
        .filter_map(|(_key, index)| {
            graph
                .live_handle_positions
                .get(index)
                .map(|position| (*position, *index))
        })
        .min_by_key(|(position, _index)| *position)
        .map(|(_position, index)| index)
}

// upstream: CONNECTION_GRAPH::GetSubgraphForItem() point branch or none
// parity_status: partial
// local_kind: local-only-transitional
// divergence: still keys points by reduced `(sheet path, point)` identity instead of final live
// `SCH_ITEM*` owners, but live-backed graphs now stop after exact reduced-key fallback instead of
// broad approximate rescans
// local_only_reason: keeps point ownership on the shared graph while the Rust port still stores
// reduced point identity tables for non-live callers
// replaced_by: fuller live `SCH_CONNECTION` / `CONNECTION_SUBGRAPH` item-owner graph
// remove_when: point queries resolve directly from final live item owners without reduced-key
// fallback
pub(super) fn resolve_reduced_project_subgraph_index_at(
    graph: &ReducedProjectNetGraph,
    sheet_path: &LoadedSheetPath,
    at: [f64; 2],
) -> Option<usize> {
    live_reduced_project_subgraph_index_at(graph, sheet_path, at)
        .or_else(|| {
            graph
                .point_subgraph_identities
                .get(sheet_path.instance_path.as_str())
                .and_then(|by_point| by_point.get(&point_key(at)))
                .copied()
        })
        .or_else(|| {
            graph.live_subgraphs.is_empty().then(|| {
                // Per-instance range of the reduced point index: the
                // same BTreeMap-order subset the former full scan
                // filtered, without visiting other instances' keys.
                graph
                    .point_subgraph_identities
                    .get(sheet_path.instance_path.as_str())
                    .into_iter()
                    .flat_map(|by_point| {
                        by_point.range(PointKey(0, 0)..=PointKey(u64::MAX, u64::MAX))
                    })
                    .find_map(|(point, index)| {
                        point_key_matches(*point, at).then_some(*index)
                    })
            })
            .flatten()
        })
}

// upstream: CONNECTION_GRAPH::GetSubgraphForItem() exercised live label-owner lookup or none
// parity_status: partial
// local_kind: local-only-transitional
// divergence: resolves UUID-bearing labels through reduced source-item identity rather than final
// `SCH_LABEL_BASE*` item pointers on `CONNECTION_SUBGRAPH`; UUID-less labels require a unique
// geometry key within the occurrence
// local_only_reason: keeps label-item lookup on the active live graph owner before fuller label
// item ownership lands
// replaced_by: fuller live `SCH_LABEL_BASE` / `CONNECTION_SUBGRAPH` owner graph
// remove_when: label queries resolve directly from final live label owners
pub(super) fn live_reduced_project_subgraph_index_for_label(
    graph: &ReducedProjectNetGraph,
    sheet_path: &LoadedSheetPath,
    label: &Label,
) -> Option<usize> {
    // UUID-bearing labels resolve through the live label index
    // (identical candidate set: matching requires the same UUID);
    // UUID-less labels keep the geometric scan below.
    let indexed_matching = match &label.uuid {
        Some(uuid) => graph
            .live_label_subgraph_identities
            .get(sheet_path.instance_path.as_str())
            .and_then(|by_uuid| by_uuid.get(uuid.as_str()))
            .map(|candidates| {
                candidates
                    .iter()
                    .filter_map(|(item_index, kind_sort, at)| {
                        (*kind_sort == reduced_label_kind_sort_key(label.kind)
                            && point_key_matches(*at, label.at))
                        .then_some(*item_index)
                    })
                    .collect::<Vec<_>>()
            }),
        None => None,
    };
    let matching_item_indexes = indexed_matching.unwrap_or_else(|| {
        // Only uniqueness (exactly one match) is observable below, so
        // the geometric scan stops after the second match.
        graph
            .live_subgraphs
            .iter()
            .flat_map(|subgraph| {
                let subgraph = subgraph.borrow();
                if subgraph.sheet_instance_path != sheet_path.instance_path {
                    return Vec::new();
                }

                subgraph
                    .label_links
                    .iter()
                    .filter_map(|candidate| {
                        let candidate = candidate.borrow();
                        let same_identity = match &label.uuid {
                            Some(uuid) => candidate.label_uuid.as_ref() == Some(uuid),
                            None => {
                                candidate.label_uuid.is_none()
                                    && candidate.kind == label.kind
                                    && point_key_matches(candidate.at, label.at)
                            }
                        };
                        (same_identity
                            && candidate.kind == label.kind
                            && point_key_matches(candidate.at, label.at))
                        .then_some(candidate.source_item_index)
                    })
                    .collect::<Vec<_>>()
            })
            .take(2)
            .collect::<Vec<_>>()
    });

    // KiCad receives the label item itself. UUID-less local labels can only use geometry when
    // that key is unique in the sheet occurrence; otherwise pointer identity is unavailable.
    (matching_item_indexes.len() == 1).then(|| {
        graph
            .live_item_subgraph_identities
            .get(sheet_path.instance_path.as_str())
            .and_then(|by_item| by_item.get(&matching_item_indexes[0]))
            .copied()
            .or_else(|| {
                // The item index is populated per source_items key at
                // graph construction with exactly the scan's
                // condition, so a miss on a built index is final;
                // hand-built graphs with an empty index keep the scan.
                if !graph.live_item_subgraph_identities.is_empty() {
                    return None;
                }
                live_reduced_project_subgraph_index_for_item(
                    &graph.live_subgraphs,
                    &sheet_path.instance_path,
                    matching_item_indexes[0],
                )
            })
    })?
}

// upstream: CONNECTION_GRAPH::GetSubgraphForItem() label branch or none
// parity_status: partial
// local_kind: local-only-transitional
// divergence: live lookup uses label UUID and source-item index in reduced carriers rather than
// final `SCH_LABEL_BASE*` pointers; UUID-less fallback requires a unique point/kind match, while
// non-live graphs retain the reduced identity map
// local_only_reason: keeps label ownership on the shared graph while the Rust port still stores
// reduced label identity tables for non-live callers
// replaced_by: fuller live `SCH_LABEL_BASE` / `CONNECTION_SUBGRAPH` owner graph
// remove_when: label queries resolve directly from final live item owners without reduced-key
// fallback
pub(super) fn resolve_reduced_project_subgraph_index_for_label(
    graph: &ReducedProjectNetGraph,
    sheet_path: &LoadedSheetPath,
    label: &Label,
) -> Option<usize> {
    live_reduced_project_subgraph_index_for_label(graph, sheet_path, label)
        .or_else(|| {
            graph
                .label_subgraph_identities
                .get(sheet_path.instance_path.as_str())
                .and_then(|by_point| by_point.get(&point_key(label.at)))
                .and_then(|by_kind| by_kind.get(&reduced_label_kind_sort_key(label.kind)))
                .copied()
        })
        .or_else(|| {
            graph.live_subgraphs.is_empty().then(|| {
                // Per-instance range of the reduced label index: the
                // same BTreeMap-order subset the former full scan
                // filtered.
                graph
                    .label_subgraph_identities
                    .get(sheet_path.instance_path.as_str())
                    .into_iter()
                    .flat_map(|by_point| by_point.range(PointKey(0, 0)..))
                    .filter(|(point, _by_kind)| point_key_matches(**point, label.at))
                    .flat_map(|(_point, by_kind)| by_kind.iter())
                    .find_map(|(kind, index)| {
                        (*kind == reduced_label_kind_sort_key(label.kind)).then_some(*index)
                    })
            })
            .flatten()
        })
}

// upstream: CONNECTION_GRAPH::GetNetFromItem label branch or none
// parity_status: partial
// local_kind: local-only-transitional
// divergence: still returns a reduced net summary instead of a live `CONNECTION_SUBGRAPH`
// local_only_reason: label net queries still consume reduced `ReducedProjectNetIdentity` payloads
// replaced_by: live `SCH_CONNECTION` / `CONNECTION_SUBGRAPH` label-owner lookup
// remove_when: label net queries can consume live connection/subgraph owners directly
pub(crate) fn resolve_reduced_project_net_for_label(
    graph: &ReducedProjectNetGraph,
    sheet_path: &LoadedSheetPath,
    label: &Label,
) -> Option<ReducedProjectNetIdentity> {
    let index = resolve_reduced_project_subgraph_index_for_label(graph, sheet_path, label)?;
    reduced_project_net_identity_by_index(graph, index)
}

// Upstream parity: reduced local analogue for the label `Name(true)` path via
// `CONNECTION_GRAPH::GetSubgraphForItem()`. This is not a 1:1 KiCad connection object because the
// Rust tree still lacks live `SCH_CONNECTION` instances, but it now reads the label's local driver
// name from the required label identity owner instead of generic point lookup.
// Remaining divergence is fuller live connection-object caching and item ownership.
pub(crate) fn resolve_reduced_project_driver_name_for_label(
    graph: &ReducedProjectNetGraph,
    sheet_path: &LoadedSheetPath,
    label: &Label,
) -> Option<String> {
    let index = resolve_reduced_project_subgraph_index_for_label(graph, sheet_path, label)?;
    reduced_project_driver_local_name_by_index(graph, index)
}

#[cfg_attr(not(test), allow(dead_code))]
// upstream: CONNECTION_GRAPH::GetSubgraphForItem() exercised live no-connect lookup or none
// parity_status: partial
// local_kind: local-only-transitional
// divergence: still matches reduced no-connect point carriers instead of final live
// `SCH_NO_CONNECT*` owners on `CONNECTION_SUBGRAPH`
// local_only_reason: keeps marker lookup on the active live graph owner before fuller no-connect
// item ownership lands
// replaced_by: fuller live `SCH_NO_CONNECT` / `CONNECTION_SUBGRAPH` owner graph
// remove_when: no-connect queries resolve directly from final live marker owners
pub(super) fn live_reduced_project_subgraph_index_for_no_connect(
    graph: &ReducedProjectNetGraph,
    sheet_path: &LoadedSheetPath,
    at: [f64; 2],
) -> Option<usize> {
    if let Some(index) = graph
        .live_no_connect_subgraph_identities
        .get(sheet_path.instance_path.as_str())
        .and_then(|by_point| by_point.get(&point_key(at)))
    {
        return Some(*index);
    }
    if graph.live_handle_positions.is_empty() {
        // Hand-built graphs without the cached indexes: scan.
        return graph.live_subgraphs.iter().find_map(|subgraph| {
            let subgraph = subgraph.borrow();
            (subgraph.sheet_instance_path == sheet_path.instance_path
                && subgraph
                    .no_connect_points
                    .iter()
                    .any(|point| point_key_matches(point.at, at)))
            .then_some(subgraph.source_index)
        });
    }
    // The no-connect index holds every live no-connect point by
    // (instance, point); among epsilon matches in this instance's
    // range, the scan's winner is the earliest handle position.
    graph
        .live_no_connect_subgraph_identities
        .get(sheet_path.instance_path.as_str())
        .into_iter()
        .flat_map(|by_point| by_point.range(PointKey(0, 0)..=PointKey(u64::MAX, u64::MAX)))
        .filter(|(point, _index)| point_key_matches(**point, at))
        .filter_map(|(_key, index)| {
            graph
                .live_handle_positions
                .get(index)
                .map(|position| (*position, *index))
        })
        .min_by_key(|(position, _index)| *position)
        .map(|(_position, index)| index)
}

// Upstream parity: reduced local analogue for the no-connect pin connectivity branch in
// `ERC_TESTER::TestNoConnectPins()`. This is not a 1:1 connectable-item query because the Rust
// graph still projects symbol pins and wire/label owners into reduced subgraph snapshots, but it
// keeps the "no_connect pin has another owner at the same point" test on the shared graph owner
// instead of rebuilding it from ERC-local connection-point snapshots. Remaining divergence is
// fuller live `SCH_PIN` / item ownership and marker attachment.
pub(super) fn reduced_project_no_connect_pin_has_point_owner(
    subgraph: &ReducedProjectSubgraphEntry,
    pin: &ReducedProjectSymbolPin,
) -> bool {
    subgraph.base_pins.iter().any(|base_pin| {
        base_pin.key.at == pin.at && base_pin.electrical_type.as_deref() != Some("no_connect")
    }) || subgraph
        .wire_items
        .iter()
        .any(|item| item.start == pin.at || item.end == pin.at)
        || subgraph
            .bus_items
            .iter()
            .any(|item| item.start == pin.at || item.end == pin.at)
        || subgraph.label_links.iter().any(|label| label.at == pin.at)
        || subgraph
            .hier_sheet_pins
            .iter()
            .any(|sheet_pin| sheet_pin.at == pin.at)
        || subgraph.hier_ports.iter().any(|port| port.at == pin.at)
}

// upstream: ERC_TESTER::TestNoConnectPins point-owner query or none
// parity_status: partial
// local_kind: local-only-transitional
// divergence: still approximates connected-item ownership from reduced live subgraph payload
// instead of final live `SCH_PIN` / `CONNECTION_SUBGRAPH` item links
// local_only_reason: moves the exercised no-connect pin point-owner check onto the active live
// subgraph owner while final pin item ownership is still reduced
// replaced_by: fuller live `SCH_PIN` / `CONNECTION_SUBGRAPH` owner graph
// remove_when: no-connect pin checks can query live connected-item state directly
pub(super) fn live_reduced_no_connect_pin_has_point_owner(
    subgraph: &LiveReducedSubgraph,
    pin: &ReducedProjectSymbolPin,
) -> bool {
    subgraph.base_pins.iter().any(|base_pin| {
        let base_pin = base_pin.borrow();
        base_pin.pin.key.at == pin.at
            && base_pin.pin.electrical_type.as_deref() != Some("no_connect")
    }) || subgraph.wire_items.iter().any(|item| {
        let item = item.borrow();
        item.start == pin.at || item.end == pin.at
    }) || subgraph.bus_items.iter().any(|item| {
        let item = item.borrow();
        item.start == pin.at || item.end == pin.at
    }) || subgraph
        .label_links
        .iter()
        .any(|label| label.borrow().at == pin.at)
        || subgraph
            .hier_sheet_pins
            .iter()
            .any(|sheet_pin| sheet_pin.borrow().at == pin.at)
        || subgraph
            .hier_ports
            .iter()
            .any(|port| port.borrow().at == pin.at)
}

#[cfg_attr(not(test), allow(dead_code))]
// Upstream parity: reduced local analogue for the no-connect pin connectivity branch in
// `ERC_TESTER::TestNoConnectPins()`. This is not a 1:1 connectable-item query because the Rust
// graph still projects symbol pins and wire/label owners into reduced subgraph snapshots, but it
// now prefers the active live subgraph owner for exercised point-owner checks instead of reading
// only the reduced clone. Remaining divergence is fuller live `SCH_PIN` / item ownership and
// marker attachment.
pub(crate) fn reduced_project_no_connect_pin_has_connected_owner(
    graph: &ReducedProjectNetGraph,
    pin: &ReducedProjectSymbolPin,
) -> bool {
    if pin.electrical_type.as_deref() != Some("no_connect") {
        return false;
    }

    let Some(index) = live_reduced_project_subgraph_index_for_symbol_pin_snapshot(graph, pin)
        .or(pin.subgraph_index)
    else {
        return false;
    };

    reduced_project_no_connect_point_owner_by_index(graph, index, pin)
}

// upstream: CONNECTION_GRAPH::GetSubgraphForItem() exercised live sheet-pin lookup or none
// parity_status: partial
// local_kind: local-only-transitional
// divergence: still matches reduced live sheet-pin carriers instead of final `SCH_SHEET_PIN*`
// owners on `CONNECTION_SUBGRAPH`
// local_only_reason: keeps sheet-pin item lookup on the active live graph owner before fuller
// sheet-pin ownership lands
// replaced_by: fuller live `SCH_SHEET_PIN` / `CONNECTION_SUBGRAPH` owner graph
// remove_when: sheet-pin queries resolve directly from final live item owners
pub(super) fn live_reduced_project_subgraph_index_for_sheet_pin(
    graph: &ReducedProjectNetGraph,
    sheet_path: &LoadedSheetPath,
    at: [f64; 2],
    child_sheet_uuid: Option<&str>,
) -> Option<usize> {
    if let Some(index) = graph
        .live_sheet_pin_subgraph_identities
        .get(sheet_path.instance_path.as_str())
        .and_then(|by_point| by_point.get(&point_key(at)))
        .and_then(|by_uuid| {
            by_uuid
                .iter()
                .find(|(uuid, _)| uuid.as_deref() == child_sheet_uuid)
                .map(|(_uuid, index)| index)
        })
    {
        return Some(*index);
    }
    if graph.live_handle_positions.is_empty() {
        // Hand-built graphs without the cached indexes: scan.
        return graph.live_subgraphs.iter().find_map(|subgraph| {
            let subgraph = subgraph.borrow();
            (subgraph.sheet_instance_path == sheet_path.instance_path
                && subgraph.hier_sheet_pins.iter().any(|candidate| {
                    let candidate = candidate.borrow();
                    candidate.child_sheet_uuid.as_deref() == child_sheet_uuid
                        && point_key_matches(candidate.at, at)
                }))
            .then_some(subgraph.source_index)
        });
    }
    // The sheet-pin index holds every live sheet pin by
    // (instance, point, child uuid); among epsilon matches for this
    // child in the instance's range, the scan's winner is the
    // earliest handle position.
    graph
        .live_sheet_pin_subgraph_identities
        .get(sheet_path.instance_path.as_str())
        .into_iter()
        .flat_map(|by_point| by_point.range(PointKey(0, 0)..))
        .filter(|(point, _by_uuid)| point_key_matches(**point, at))
        .flat_map(|(_point, by_uuid)| by_uuid.iter())
        .filter(|(uuid, _index)| uuid.as_deref() == child_sheet_uuid)
        .filter_map(|(_key, index)| {
            graph
                .live_handle_positions
                .get(index)
                .map(|position| (*position, *index))
        })
        .min_by_key(|(position, _index)| *position)
        .map(|(_position, index)| index)
}

// upstream: CONNECTION_GRAPH::GetSubgraphForItem() sheet-pin branch or none
// parity_status: partial
// local_kind: local-only-transitional
// divergence: still keys sheet pins by reduced `(sheet path, point, child-sheet uuid)` identity
// instead of final live `SCH_SHEET_PIN*` owners, but live-backed graphs now stop after exact
// reduced-key fallback instead of broad approximate rescans
// local_only_reason: keeps sheet-pin ownership on the shared graph while the Rust port still
// stores reduced sheet-pin identity tables for non-live callers
// replaced_by: fuller live `SCH_SHEET_PIN` / `CONNECTION_SUBGRAPH` owner graph
// remove_when: sheet-pin queries resolve directly from final live item owners without reduced-key
// fallback
pub(super) fn resolve_reduced_project_subgraph_index_for_sheet_pin(
    graph: &ReducedProjectNetGraph,
    sheet_path: &LoadedSheetPath,
    at: [f64; 2],
    child_sheet_uuid: Option<&str>,
) -> Option<usize> {
    live_reduced_project_subgraph_index_for_sheet_pin(graph, sheet_path, at, child_sheet_uuid)
        .or_else(|| {
            graph
                .sheet_pin_subgraph_identities
                .get(sheet_path.instance_path.as_str())
                .and_then(|by_point| by_point.get(&point_key(at)))
                .and_then(|by_uuid| {
                    by_uuid
                        .iter()
                        .find(|(uuid, _)| uuid.as_deref() == child_sheet_uuid)
                        .map(|(_uuid, index)| index)
                })
                .copied()
        })
        .or_else(|| {
            graph.live_subgraphs.is_empty().then(|| {
                // Per-instance range of the reduced sheet-pin index:
                // the same BTreeMap-order subset the former full scan
                // filtered, without visiting other instances' keys.
                graph
                    .sheet_pin_subgraph_identities
                    .get(sheet_path.instance_path.as_str())
                    .into_iter()
                    .flat_map(|by_point| by_point.range(PointKey(0, 0)..))
                    .filter(|(point, _by_uuid)| point_key_matches(**point, at))
                    .flat_map(|(_point, by_uuid)| by_uuid.iter())
                    .find_map(|(uuid, index)| {
                        (uuid.as_deref() == child_sheet_uuid).then_some(*index)
                    })
            })
            .flatten()
        })
}

// upstream: CONNECTION_GRAPH::GetNetFromItem sheet-pin branch or none
// parity_status: partial
// local_kind: local-only-transitional
// divergence: still returns a reduced net summary instead of a live `CONNECTION_SUBGRAPH`
// local_only_reason: sheet-pin net queries still consume reduced `ReducedProjectNetIdentity` payloads
// replaced_by: live `SCH_CONNECTION` / `CONNECTION_SUBGRAPH` sheet-pin-owner lookup
// remove_when: sheet-pin net queries can consume live connection/subgraph owners directly
pub(crate) fn resolve_reduced_project_net_for_sheet_pin(
    graph: &ReducedProjectNetGraph,
    sheet_path: &LoadedSheetPath,
    at: [f64; 2],
    child_sheet_uuid: Option<&str>,
) -> Option<ReducedProjectNetIdentity> {
    let index = resolve_reduced_project_subgraph_index_for_sheet_pin(
        graph,
        sheet_path,
        at,
        child_sheet_uuid,
    )?;
    reduced_project_net_identity_by_index(graph, index)
}

// Upstream parity: reduced local analogue for the sheet-pin `Name(true)` path via
// `CONNECTION_GRAPH::GetSubgraphForItem()`. This is not a 1:1 KiCad connection object because the
// Rust tree still lacks live `SCH_CONNECTION` instances, but it now reads the sheet pin's local
// driver name from the required sheet-pin identity owner instead of generic point lookup.
// Remaining divergence is fuller live connection-object caching and item ownership.
pub(crate) fn resolve_reduced_project_driver_name_for_sheet_pin(
    graph: &ReducedProjectNetGraph,
    sheet_path: &LoadedSheetPath,
    at: [f64; 2],
    child_sheet_uuid: Option<&str>,
) -> Option<String> {
    let index = resolve_reduced_project_subgraph_index_for_sheet_pin(
        graph,
        sheet_path,
        at,
        child_sheet_uuid,
    )?;
    reduced_project_driver_local_name_by_index(graph, index)
}

#[cfg_attr(not(test), allow(dead_code))]
// upstream: CONNECTION_GRAPH::ercCheckHierSheets parent-sheet-pin connectivity branch or none
// parity_status: partial
// local_kind: local-only-transitional
// divergence: still answers from reduced project-subgraph membership instead of live
// `CONNECTION_SUBGRAPH` / `SCH_SHEET_PIN*` ownership
// local_only_reason: keeps the exercised sheet-pin dangling query on one shared graph-owned helper
// instead of duplicating the same reduced subgraph-membership test inside ERC
// replaced_by: fuller live `CONNECTION_SUBGRAPH` owner graph
// remove_when: ERC can query dangling state directly from live sheet-pin / subgraph owners
pub(crate) fn reduced_project_sheet_pin_is_dangling(
    graph: &ReducedProjectNetGraph,
    sheet_path: &LoadedSheetPath,
    at: [f64; 2],
    child_sheet_uuid: Option<&str>,
) -> bool {
    let Some(index) = resolve_reduced_project_subgraph_index_for_sheet_pin(
        graph,
        sheet_path,
        at,
        child_sheet_uuid,
    ) else {
        return true;
    };

    reduced_project_sheet_pin_dangling_by_index(graph, index, point_key(at))
}

#[cfg_attr(not(test), allow(dead_code))]
// upstream: CONNECTION_GRAPH::ercCheckLabels local-hierarchy bus-parent branch or none
// parity_status: partial
// local_kind: local-only-transitional
// divergence: still walks reduced bus-parent links and reduced hierarchy members instead of live
// `CONNECTION_SUBGRAPH` parent links
// local_only_reason: keeps the exercised local-hierarchy query on one graph-owned helper instead
// of duplicating parent-link traversal policy inside ERC
// replaced_by: fuller live `CONNECTION_SUBGRAPH` owner graph
// remove_when: ERC can query local hierarchy state directly from live subgraph owners
pub(crate) fn reduced_project_subgraph_has_local_hierarchy_via_bus_parents(
    graph: &ReducedProjectNetGraph,
    subgraph_index: usize,
) -> bool {
    if let Some(subgraph) =
        live_subgraph_handle_by_projection_index(graph, subgraph_index)
    {
        return live_reduced_subgraph_has_local_hierarchy_via_bus_parents(&subgraph);
    }

    let Some(subgraph) = graph.subgraphs.get(subgraph_index) else {
        return false;
    };

    subgraph.bus_parent_links.iter().any(|parent_link| {
        let Some(parent) = graph.subgraphs.get(parent_link.subgraph_index) else {
            return false;
        };

        parent.sheet_instance_path == subgraph.sheet_instance_path
            && (!parent.hier_sheet_pins.is_empty() || !parent.hier_ports.is_empty())
    })
}

#[cfg_attr(not(test), allow(dead_code))]
// upstream: CONNECTION_GRAPH::ercCheckLabels no-connect bus-parent chain branch or none
// parity_status: partial
// local_kind: local-only-transitional
// divergence: still walks reduced parent indexes and reduced no-connect flags instead of live
// `CONNECTION_SUBGRAPH` hierarchy/parent ownership
// local_only_reason: keeps the exercised no-connect parent-chain query on one graph-owned helper
// instead of duplicating parent traversal policy inside ERC
// replaced_by: fuller live `CONNECTION_SUBGRAPH` owner graph
// remove_when: ERC can query inherited no-connect state directly from live subgraph owners
pub(crate) fn reduced_project_subgraph_has_no_connect_via_parent_chain(
    graph: &ReducedProjectNetGraph,
    subgraph_index: usize,
) -> bool {
    if let Some(subgraph) =
        live_subgraph_handle_by_projection_index(graph, subgraph_index)
    {
        return live_reduced_subgraph_has_no_connect_via_parent_chain(graph, &subgraph);
    }

    let Some(subgraph) = graph.subgraphs.get(subgraph_index) else {
        return false;
    };
    let mut pending = subgraph
        .bus_parent_links
        .iter()
        .map(|link| link.subgraph_index)
        .collect::<Vec<_>>();
    let mut seen = std::collections::BTreeSet::new();

    while let Some(parent_index) = pending.pop() {
        if !seen.insert(parent_index) {
            continue;
        }

        let Some(parent) = graph.subgraphs.get(parent_index) else {
            continue;
        };

        if parent.has_no_connect {
            return true;
        }

        for index in reduced_project_parent_indexes_by_child(graph, parent_index) {
            if !seen.insert(index) {
                continue;
            }

            let Some(hier_parent) = graph.subgraphs.get(index) else {
                continue;
            };

            if hier_parent.has_no_connect {
                return true;
            }
            pending.push(index);
        }
    }

    false
}

// upstream: CONNECTION_GRAPH::propagateToNeighbors hierarchy parent discovery or none
// parity_status: partial
// local_kind: local-only-transitional
// divergence: still projects live hierarchy parent handles back to reduced indexes instead of
// traversing final `CONNECTION_SUBGRAPH*` parents directly, but now prefers the shared live parent
// handle graph over stale reduced `hier_parent_index` / `hier_child_indexes`
// local_only_reason: reduced hierarchy consumers still need parent indexes while the active live
// graph remains transitional
// replaced_by: fuller live `CONNECTION_SUBGRAPH` hierarchy parent traversal
// remove_when: hierarchy queries consume live parent handles directly instead of reduced indexes
pub(super) fn reduced_project_parent_indexes_by_child(
    graph: &ReducedProjectNetGraph,
    child_index: usize,
) -> Vec<usize> {
    let mut parent_indexes = Vec::new();
    let mut seen = BTreeSet::new();

    if let Some(child_handle) =
        live_subgraph_handle_by_projection_index(graph, child_index)
    {
        for parent_handle in live_subgraph_parent_handles_from_handle(
            &graph.live_subgraphs,
            &child_handle,
            Some(&graph.live_hierarchy_parents),
        )
        {
            let parent_index =
                live_subgraph_projection_index(&graph.live_subgraphs, &parent_handle);
            if seen.insert(parent_index) {
                parent_indexes.push(parent_index);
            }
        }
    }

    if let Some(parent_index) = graph
        .subgraphs
        .get(child_index)
        .and_then(|subgraph| subgraph.hier_parent_index)
    {
        if seen.insert(parent_index) {
            parent_indexes.push(parent_index);
        }
    }

    if graph.reduced_hier_child_index_map.is_empty() && !graph.subgraphs.is_empty() {
        // Hand-built graphs without the cached index: scan.
        for (candidate_index, candidate) in graph.subgraphs.iter().enumerate() {
            if seen.contains(&candidate_index) {
                continue;
            }

            if candidate.hier_child_indexes.contains(&child_index) {
                seen.insert(candidate_index);
                parent_indexes.push(candidate_index);
            }
        }
    } else if let Some(candidates) = graph.reduced_hier_child_index_map.get(&child_index) {
        for candidate_index in candidates {
            if seen.insert(*candidate_index) {
                parent_indexes.push(*candidate_index);
            }
        }
    }

    parent_indexes
}

pub(super) fn live_reduced_project_sheet_pin_names(
    graph: &ReducedProjectNetGraph,
    sheet_instance_path: &str,
    child_sheet_uuid: Option<&str>,
) -> std::collections::BTreeSet<String> {
    live_reduced_project_subgraph_handles_in_sheet(graph, sheet_instance_path)
        .into_iter()
        .flat_map(|subgraph| {
            let subgraph = subgraph.borrow();
            subgraph
                .hier_sheet_pins
                .iter()
                .filter_map(|pin| {
                    let pin = pin.borrow();
                    (pin.child_sheet_uuid.as_deref() == child_sheet_uuid).then(|| {
                        live_hierarchy_link_shown_text_local_name(
                            &pin.shown_text_local_name,
                            &pin.connection,
                        )
                    })
                })
                .collect::<Vec<_>>()
        })
        .collect()
}

pub(super) fn live_reduced_project_subgraph_handles_in_sheet<'a>(
    graph: &'a ReducedProjectNetGraph,
    sheet_instance_path: &str,
) -> std::borrow::Cow<'a, [LiveReducedSubgraphHandle]> {
    if graph.live_handles_by_instance.is_empty() && !graph.live_subgraphs.is_empty() {
        // Manually built graphs without the cached index: scan.
        return std::borrow::Cow::Owned(
            graph
                .live_subgraphs
                .iter()
                .filter(|subgraph| subgraph.borrow().sheet_instance_path == sheet_instance_path)
                .cloned()
                .collect(),
        );
    }
    match graph.live_handles_by_instance.get(sheet_instance_path) {
        Some(handles) => std::borrow::Cow::Borrowed(handles),
        None => std::borrow::Cow::Borrowed(&[]),
    }
}

#[cfg_attr(not(test), allow(dead_code))]
// upstream: CONNECTION_GRAPH::ercCheckHierSheets parent sheet-pin name matching branch or none
// parity_status: partial
// local_kind: local-only-transitional
// divergence: still falls back to reduced hierarchy-link snapshots for hand-built test graphs and
// still lacks final live `SCH_SHEET_PIN*` item identity
// local_only_reason: keeps exercised parent sheet-pin name ownership on the shared graph instead
// of recomputing shown text by rescanning sheet items inside ERC
// replaced_by: fuller live `SCH_SHEET_PIN` / `CONNECTION_SUBGRAPH` owner graph
// remove_when: ERC can iterate live sheet-pin owners directly with shown-text state attached
pub(crate) fn reduced_project_sheet_pin_names(
    graph: &ReducedProjectNetGraph,
    sheet_instance_path: &str,
    child_sheet_uuid: Option<&str>,
) -> std::collections::BTreeSet<String> {
    if !graph.live_subgraphs.is_empty() {
        return live_reduced_project_sheet_pin_names(graph, sheet_instance_path, child_sheet_uuid);
    }

    reduced_project_sheet_pin_names_in_reduced_graph(graph, sheet_instance_path, child_sheet_uuid)
}

pub(super) fn reduced_project_sheet_pin_names_in_reduced_graph(
    graph: &ReducedProjectNetGraph,
    sheet_instance_path: &str,
    child_sheet_uuid: Option<&str>,
) -> std::collections::BTreeSet<String> {
    graph
        .subgraphs
        .iter()
        .filter(|subgraph| subgraph.sheet_instance_path == sheet_instance_path)
        .flat_map(|subgraph| subgraph.hier_sheet_pins.iter())
        .filter(|pin| pin.child_sheet_uuid.as_deref() == child_sheet_uuid)
        .map(|pin| pin.connection.local_name.clone())
        .collect()
}

pub(super) fn live_reduced_project_hier_port_entries_in_sheet(
    graph: &ReducedProjectNetGraph,
    sheet_instance_path: &str,
) -> Vec<(String, std::path::PathBuf, PointKey)> {
    live_reduced_project_subgraph_handles_in_sheet(graph, sheet_instance_path)
        .into_iter()
        .flat_map(|subgraph| {
            let subgraph = subgraph.borrow();
            subgraph
                .hier_ports
                .iter()
                .map(|port| {
                    let port = port.borrow();
                    (
                        live_hierarchy_link_shown_text_local_name(
                            &port.shown_text_local_name,
                            &port.connection,
                        ),
                        port.schematic_path.clone(),
                        port.at,
                    )
                })
                .collect::<Vec<_>>()
        })
        .collect()
}

#[cfg_attr(not(test), allow(dead_code))]
// upstream: CONNECTION_GRAPH::ercCheckHierSheets child hierarchical-label name matching branch or
// none
// parity_status: partial
// local_kind: local-only-transitional
// divergence: still falls back to reduced hierarchy-port snapshots for hand-built test graphs and
// still lacks final live `SCH_HIERLABEL*` item identity
// local_only_reason: keeps exercised child hierarchical-label name ownership on the shared graph
// instead of recomputing shown text by rescanning child schematics inside ERC
// replaced_by: fuller live `SCH_HIERLABEL` / `CONNECTION_SUBGRAPH` owner graph
// remove_when: ERC can iterate live hierarchical-label owners directly with shown-text state
// attached
pub(crate) fn reduced_project_hier_port_names_in_sheet(
    graph: &ReducedProjectNetGraph,
    sheet_instance_path: &str,
) -> std::collections::BTreeSet<String> {
    reduced_project_hier_port_entries_in_sheet(graph, sheet_instance_path)
        .into_iter()
        .map(|(name, _, _)| name)
        .collect()
}

#[cfg_attr(not(test), allow(dead_code))]
// upstream: CONNECTION_GRAPH::ercCheckHierSheets root hierarchical-label branch or none
// parity_status: partial
// local_kind: local-only-transitional
// divergence: still enumerates reduced hierarchy-port links and reduced shown-text payload instead
// of live `SCH_HIERLABEL*` owners
// local_only_reason: keeps root hierarchical-label diagnostics on graph-owned hierarchy-port
// payload instead of rescanning schematic labels inside ERC
// replaced_by: fuller live `SCH_HIERLABEL` / `CONNECTION_SUBGRAPH` owner graph
// remove_when: ERC can iterate live hierarchical-label owners directly with shown-text state
// attached
pub(crate) fn reduced_project_hier_port_entries_in_sheet(
    graph: &ReducedProjectNetGraph,
    sheet_instance_path: &str,
) -> Vec<(String, std::path::PathBuf, PointKey)> {
    if !graph.live_subgraphs.is_empty() {
        return live_reduced_project_hier_port_entries_in_sheet(graph, sheet_instance_path);
    }

    reduced_project_hier_port_entries_in_reduced_graph(graph, sheet_instance_path)
}

pub(super) fn reduced_project_hier_port_entries_in_reduced_graph(
    graph: &ReducedProjectNetGraph,
    sheet_instance_path: &str,
) -> Vec<(String, std::path::PathBuf, PointKey)> {
    graph
        .subgraphs
        .iter()
        .filter(|subgraph| subgraph.sheet_instance_path == sheet_instance_path)
        .flat_map(|subgraph| subgraph.hier_ports.iter())
        .map(|port| {
            (
                port.connection.local_name.clone(),
                port.schematic_path.clone(),
                port.at,
            )
        })
        .collect()
}

// Upstream parity: reduced local analogue for the connection-point `Name(true)` path via
// `CONNECTION_GRAPH::GetSubgraphForItem()`. This is not a 1:1 KiCad connection object because the
// Rust tree still lacks live `SCH_CONNECTION` instances, but it now reads the shared reduced
// driver connection owner instead of storing a separate short-name cache on the subgraph.
// Remaining divergence is fuller live connection-object caching and item ownership.
pub(crate) fn resolve_reduced_project_driver_name_at(
    graph: &ReducedProjectNetGraph,
    sheet_path: &LoadedSheetPath,
    at: [f64; 2],
) -> Option<String> {
    let index = resolve_reduced_project_subgraph_index_at(graph, sheet_path, at)?;
    reduced_project_driver_local_name_by_index(graph, index)
}

// upstream: CONNECTION_GRAPH::buildConnectionGraph / ERC_TESTER symbol-pin enumeration helpers or
// none
// parity_status: partial
// local_kind: local-only-transitional
// divergence: still builds reduced graph-owned symbol-pin inventories instead of exposing live
// `SCH_SYMBOL` / `SCH_PIN` owners with direct `SCH_CONNECTION` state
// local_only_reason: centralizes per-symbol pin inventory, placed-unit membership, and connected
// subgraph ownership on one graph-owned pass so ERC/net-name callers stop re-walking symbols
// ad hoc
// replaced_by: fuller live `SCH_SYMBOL` / `SCH_PIN` owner graph
// remove_when: production callers can iterate live symbol/pin owners directly
pub(super) fn build_reduced_project_symbol_pin_inventory(
    inputs: &ReducedProjectGraphInputs<'_>,
    pin_subgraph_identities_by_location: &BTreeMap<
        String,
        BTreeMap<Option<String>, BTreeMap<PointKey, BTreeMap<Option<String>, usize>>>,
    >,
) -> BTreeMap<String, BTreeMap<Option<String>, ReducedProjectSymbolPinInventory>> {
    let mut symbol_pins_by_symbol =
        BTreeMap::<String, BTreeMap<Option<String>, ReducedProjectSymbolPinInventory>>::new();
    // First-match schematic index for the per-occurrence lookup
    // below (or_insert keeps the find() first match on duplicates).
    let mut schematic_index_by_path: BTreeMap<std::path::PathBuf, usize> = BTreeMap::new();
    for (index, schematic) in inputs.schematics.iter().enumerate() {
        schematic_index_by_path
            .entry(schematic.path.clone())
            .or_insert(index);
    }

    for sheet_path in inputs.sheet_paths {
        let Some(&schematic_index) = schematic_index_by_path.get(&sheet_path.schematic_path)
        else {
            continue;
        };
        let schematic = &inputs.schematics[schematic_index];

        for item in &schematic.screen.items {
            let SchItem::Symbol(symbol) = item else {
                continue;
            };

            let reference = resolved_symbol_text_property_value(
                inputs.schematics,
                inputs.sheet_paths,
                sheet_path,
                inputs.project,
                inputs.current_variant,
                symbol,
                "Reference",
            );
            let is_power_symbol = symbol
                .lib_symbol
                .as_ref()
                .is_some_and(|lib_symbol| lib_symbol.power);
            let unit_count = symbol
                .lib_symbol
                .as_ref()
                .map(|lib_symbol| {
                    lib_symbol
                        .units
                        .iter()
                        .map(|unit| unit.unit_number)
                        .collect::<BTreeSet<_>>()
                        .len()
                })
                .unwrap_or(0);
            let duplicate_pin_numbers_are_jumpers = symbol
                .lib_symbol
                .as_ref()
                .is_some_and(|lib_symbol| lib_symbol.duplicate_pin_numbers_are_jumpers);

            // upstream: SCH_SYMBOL::GetPins( &sheet ) per occurrence.
            let projected_pins = projected_symbol_pin_info_for_sheet(symbol, sheet_path)
                .into_iter()
                .map(|pin| ReducedProjectSymbolPin {
                    schematic_path: schematic.path.clone(),
                    sheet_instance_path: sheet_path.instance_path.clone(),
                    symbol_uuid: symbol.uuid.clone(),
                    at: point_key(pin.at),
                    name: pin.name.clone(),
                    number: pin.number.clone(),
                    electrical_type: pin.electrical_type.clone(),
                    visible: pin.visible,
                    reference: reference.clone(),
                    is_power_symbol,
                    subgraph_index: pin_subgraph_identities_by_location
                        .get(sheet_path.instance_path.as_str())
                        .and_then(|by_uuid| by_uuid.get(&symbol.uuid))
                        .and_then(|by_point| by_point.get(&point_key(pin.at)))
                        .and_then(|by_number| {
                            by_number
                                .iter()
                                .find(|(number, _)| number.as_deref() == pin.number.as_deref())
                                .map(|(_number, index)| index)
                        })
                        .copied(),
                })
                .collect::<Vec<_>>();

            symbol_pins_by_symbol
                .entry(sheet_path.instance_path.clone())
                .or_default()
                .entry(symbol.uuid.clone())
                .and_modify(|inventory| {
                    inventory.unit = inventory.unit.or(symbol.unit);
                    inventory.unit_count = inventory.unit_count.max(unit_count);
                    inventory.duplicate_pin_numbers_are_jumpers |=
                        duplicate_pin_numbers_are_jumpers;
                    inventory.pins.extend(projected_pins.clone());
                })
                .or_insert(ReducedProjectSymbolPinInventory {
                    unit: symbol.unit,
                    unit_count,
                    duplicate_pin_numbers_are_jumpers,
                    pins: projected_pins,
                });
        }
    }

    symbol_pins_by_symbol
}

// Upstream parity: local helper for deterministic reduced subgraph snapshot ordering. KiCad keeps
// live item sets on `CONNECTION_SUBGRAPH`, so it does not need this tuple-sort helper. The Rust
// reduced graph still stores cloned label-point snapshots, and this helper keeps that carrier
// stable without broadening `LabelKind` itself just for ordering.
pub(super) fn reduced_label_kind_sort_key(kind: LabelKind) -> u8 {
    match kind {
        LabelKind::Local => 0,
        LabelKind::Global => 1,
        LabelKind::Hierarchical => 2,
        LabelKind::Directive => 3,
    }
}

// Upstream parity: local helper for the reduced per-subgraph item membership KiCad keeps directly
// on `CONNECTION_SUBGRAPH`. This is not a 1:1 upstream routine because the Rust tree still starts
// from the merge subgraph's item identities plus schematic/line-candidate scans, but it exists so
// project-graph ERC paths can share one reduced local
// label/sheet-pin/no-connect/wire-item membership snapshot instead of rebuilding those facts
// differently per rule.
// Upstream parity: reduced local helper for the label/no-connect/wire membership KiCad keeps on
// `CONNECTION_SUBGRAPH`. This is not a 1:1 item-owner cache because the Rust tree still stores
// reduced snapshots instead of live `SCH_ITEM*`, but it now attaches reduced connection ownership
// directly to label links instead of splitting label point state from bus/net text state, and the
// reduced label payload keeps schematic path, source screen-item index, and UUID so the live query
// can preserve label identity even when labels share coordinates. Remaining divergence is fuller
// live item identity plus in-place connection updates.
// Per-occurrence wire/bus/bus-entry candidates (screen index, start,
// end) for subgraph local membership, computed once by the graph
// builder instead of per-component screen scans.
pub(super) struct ReducedSubgraphLineCandidates<'a> {
    pub(super) wires: &'a [(usize, [f64; 2], [f64; 2])],
    pub(super) buses: &'a [(usize, [f64; 2], [f64; 2])],
    pub(super) bus_entries: Vec<(usize, [f64; 2], [f64; 2])>,
}

// upstream: CONNECTION_SUBGRAPH local membership + ConfigureFromLabel bus branch
// parity_status: partial
// local_kind: local-only-transitional
// divergence: label links and wire/bus membership still ride reduced snapshots
//   (line-candidate scans and identity-filtered snapshot points) instead of
//   live SCH_ITEM*/SCH_CONNECTION owners on CONNECTION_SUBGRAPH
// local_only_reason: none
// replaced_by: none
// remove_when: none
pub(super) fn collect_reduced_subgraph_local_membership(
    bus_aliases: &[crate::model::BusAlias],
    schematics: &[Schematic],
    sheet_paths: &[LoadedSheetPath],
    sheet_path: &LoadedSheetPath,
    schematic: &Schematic,
    project: Option<&LoadedProjectSettings>,
    current_variant: Option<&str>,
    point_snapshot: &BTreeMap<PointKey, ConnectionPointSnapshot>,
    merge_subgraph: &MergeSubgraph,
    split_bus_wires: bool,
    line_candidates: &ReducedSubgraphLineCandidates,
    wire_segments: &[[[f64; 2]; 2]],
    line_overlap_segments: &[[[f64; 2]; 2]],
    sheet_path_prefix: &str,
) -> (
    Vec<ReducedLabelLink>,
    Vec<ReducedNoConnectPoint>,
    Vec<ReducedSubgraphWireItem>,
    Vec<ReducedSubgraphWireItem>,
) {
    // upstream: subgraph label links derive from the subgraph's own
    // m_items label identities, not a member scan matched back by point.
    let mut label_indexes: Vec<usize> = merge_subgraph
        .items
        .iter()
        .filter_map(|identity| match identity {
            ConnectionItemIdentity::ScreenItem {
                screen_item_index,
            } if matches!(
                schematic.screen.items.get(*screen_item_index),
                Some(SchItem::Label(_))
            ) =>
            {
                Some(*screen_item_index)
            }
            _ => None,
        })
        .collect();
    label_indexes.sort_unstable();
    label_indexes.dedup();

    // upstream: ConfigureFromLabel alias branch requires a bus item among
    //   the subgraph's m_items, not a connected-component member scan
    let subgraph_has_bus = merge_subgraph.items.iter().any(|identity| {
        matches!(
            identity,
            ConnectionItemIdentity::ScreenItem {
                screen_item_index,
            } if matches!(
                schematic.screen.items.get(*screen_item_index),
                Some(SchItem::Bus(_))
            )
        )
    });

    let mut label_links = Vec::new();
    for source_item_index in label_indexes {
        let Some(SchItem::Label(label)) = schematic.screen.items.get(source_item_index) else {
            continue;
        };
        let shown = crate::string_utils::escape_string_netname(
            &shown_label_text_without_connectivity(
                schematics,
                sheet_paths,
                sheet_path,
                project,
                current_variant,
                label,
            ),
        );
        let source = match label.kind {
            LabelKind::Global => ReducedNetNameSource::GlobalLabel,
            LabelKind::Local => ReducedNetNameSource::LocalLabel,
            LabelKind::Hierarchical => ReducedNetNameSource::HierarchicalLabel,
            LabelKind::Directive => continue,
        };
        let full_name = reduced_driver_full_name(&shown, source, sheet_path_prefix);
        // KiCad unescapes before ConfigureFromLabel decides if text is a bus.
        let bus_text = crate::string_utils::unescape_string_netname(&shown);
        let text_is_bus = reduced_text_has_bus_syntax(&bus_text)
            || (schematic
                .screen
                .bus_aliases
                .iter()
                .any(|alias| alias.name.eq_ignore_ascii_case(&bus_text))
                && subgraph_has_bus);
        let members = if text_is_bus {
            let member_sheet_prefix = if label.kind == LabelKind::Global {
                ""
            } else {
                sheet_path_prefix
            };
            collect_reduced_bus_member_objects_with_aliases(
                bus_aliases,
                &bus_text,
                "",
                member_sheet_prefix,
                &mut BTreeSet::new(),
            )
        } else {
            Vec::new()
        };

        // upstream: SCH_TEXT dangling state from the subgraph's own items
        //   at the label point (snapshot members owned by this subgraph)
        let snapshot_members = point_snapshot.get(&point_key(label.at));
        let overlapping_label_count_exceeds_one = snapshot_members.is_some_and(|point| {
            point
                .members
                .iter()
                .filter(|member| {
                    member.kind == ConnectionMemberKind::Label
                        && merge_subgraph.items.contains(&member.source_item)
                })
                .nth(1)
                .is_some()
        });
        let has_pin_or_marker_at_label = snapshot_members.is_some_and(|point| {
            point.members.iter().any(|member| {
                merge_subgraph.items.contains(&member.source_item)
                    && matches!(
                        member.kind,
                        ConnectionMemberKind::SymbolPin
                            | ConnectionMemberKind::SheetPin
                            | ConnectionMemberKind::NoConnectMarker
                    )
            })
        });
        let dangling = !(has_pin_or_marker_at_label || overlapping_label_count_exceeds_one)
            && !wire_segments
                .iter()
                .any(|segment| point_on_kicad_segment(label.at, segment[0], segment[1]))
            && !line_overlap_segments
                .iter()
                .any(|segment| point_on_kicad_segment(label.at, segment[0], segment[1]));

        label_links.push(ReducedLabelLink {
            schematic_path: schematic.path.clone(),
            source_item_index,
            label_uuid: label.uuid.clone(),
            at: point_key(label.at),
            kind: label.kind,
            dangling,
            non_endpoint_wire_segment_count: label_non_endpoint_wire_segment_count(
                &wire_segments,
                label.at,
            ),
            connection: ReducedProjectConnection {
                net_code: 0,
                connection_type: reduced_project_connection_type_from_text(&shown, text_is_bus),
                name: full_name.clone(),
                local_name: shown,
                full_local_name: full_name,
                sheet_instance_path: sheet_path.instance_path.clone(),
                members,
            },
        });
    }
    // upstream: pointer-ordered m_items set iteration (allocation order =
    // screen order for sequentially parsed items), as for wire/bus items.
    label_links.sort_by_key(|link| link.source_item_index);
    label_links.dedup();

    let mut no_connect_points_with_index: Vec<(usize, ReducedNoConnectPoint)> =
        merge_subgraph
            .items
            .iter()
            .filter_map(|identity| match identity {
                ConnectionItemIdentity::ScreenItem {
                    screen_item_index,
                } => match schematic.screen.items.get(*screen_item_index) {
                    Some(SchItem::NoConnect(no_connect)) => Some((
                        *screen_item_index,
                        ReducedNoConnectPoint {
                            schematic_path: schematic.path.clone(),
                            at: point_key(no_connect.at),
                        },
                    )),
                    _ => None,
                },
                _ => None,
            })
            .collect::<Vec<_>>();
    // upstream: pointer-ordered m_items set iteration (allocation order =
    // screen order for sequentially parsed items), as for wire/bus/label items.
    no_connect_points_with_index.sort_by_key(|(index, _)| *index);
    let mut seen_no_connect_points = std::collections::BTreeSet::new();
    let no_connect_points: Vec<ReducedNoConnectPoint> = no_connect_points_with_index
        .into_iter()
        .map(|(_, point)| point)
        .filter(|point| seen_no_connect_points.insert((point.schematic_path.clone(), point.at)))
        .collect();

    // upstream: subgraph point ownership from m_items members in the
    //   occurrence point snapshot (identity-owned snapshot points)
    let component_points: BTreeSet<PointKey> = point_snapshot
        .values()
        .filter(|point| {
            point
                .members
                .iter()
                .any(|member| merge_subgraph.items.contains(&member.source_item))
        })
        .map(|point| point_key(point.at))
        .collect();
    let owns_endpoint = |kind: ConnectionMemberKind, at| {
        if split_bus_wires {
            point_snapshot.get(&point_key(at)).is_some_and(|point| {
                point.members.iter().any(|member| {
                    member.kind == kind && merge_subgraph.items.contains(&member.source_item)
                })
            })
        } else {
            point_key_set_contains(&component_points, at)
        }
    };
    let mut bus_items_with_index: Vec<(usize, ReducedSubgraphWireItem)> = line_candidates
        .buses
        .iter()
        .filter_map(|(index, start, end)| {
            (owns_endpoint(ConnectionMemberKind::Bus, *start)
                || owns_endpoint(ConnectionMemberKind::Bus, *end))
            .then_some((
                *index,
                ReducedSubgraphWireItem {
                    schematic_path: schematic.path.clone(),
                    start: point_key(*start),
                    end: point_key(*end),
                    is_bus_entry: false,
                    start_is_wire_side: false,
                    connected_bus_subgraph_index: None,
                },
            ))
        })
        .collect::<Vec<_>>();
    // upstream: pointer-ordered m_items set iteration (allocation order =
    // screen order for sequentially parsed items), as for wire_items.
    bus_items_with_index.sort_by_key(|(index, _)| *index);
    let mut bus_items: Vec<ReducedSubgraphWireItem> = bus_items_with_index
        .into_iter()
        .map(|(_, item)| item)
        .collect();
    bus_items.dedup();

    let mut wire_items_with_index: Vec<(usize, ReducedSubgraphWireItem)> = line_candidates
        .wires
        .iter()
        .filter_map(|(index, start, end)| {
            (owns_endpoint(ConnectionMemberKind::Wire, *start)
                || owns_endpoint(ConnectionMemberKind::Wire, *end))
            .then_some((
                *index,
                ReducedSubgraphWireItem {
                    schematic_path: schematic.path.clone(),
                    start: point_key(*start),
                    end: point_key(*end),
                    is_bus_entry: false,
                    start_is_wire_side: false,
                    connected_bus_subgraph_index: None,
                },
            ))
        })
        .collect::<Vec<_>>();
    wire_items_with_index.extend(
        line_candidates
            .bus_entries
            .iter()
            .filter_map(|(index, wire_side, bus_side)| {
                owns_endpoint(ConnectionMemberKind::BusEntry, *wire_side).then_some((
                    *index,
                    ReducedSubgraphWireItem {
                        schematic_path: schematic.path.clone(),
                        start: point_key(*wire_side),
                        end: point_key(*bus_side),
                        is_bus_entry: true,
                        start_is_wire_side: true,
                        connected_bus_subgraph_index: None,
                    },
                ))
            }),
    );
    // upstream: subgraph m_items is a pointer-ordered set; for wires parsed
    // sequentially, allocation order is screen (file) order. Keep wire
    // items in screen-index order instead of geometry order so
    // wires[0] (floating-marker anchor) follows allocation order.
    wire_items_with_index.sort_by_key(|(index, _)| *index);
    let mut wire_items: Vec<ReducedSubgraphWireItem> = wire_items_with_index
        .into_iter()
        .map(|(_, item)| item)
        .collect();
    wire_items.dedup();

    (label_links, no_connect_points, bus_items, wire_items)
}

pub(super) fn child_sheet_path_cached<'a>(
    cache: &std::cell::RefCell<BTreeMap<String, BTreeMap<Option<String>, Option<usize>>>>,
    sheet_paths: &'a [LoadedSheetPath],
    parent_path: &LoadedSheetPath,
    sheet: &crate::model::Sheet,
) -> Option<&'a LoadedSheetPath> {
    let cached = cache
        .borrow()
        .get(parent_path.instance_path.as_str())
        .and_then(|by_uuid| by_uuid.get(&sheet.uuid))
        .copied();
    let index = match cached {
        Some(index) => index,
        None => {
            let index = child_sheet_path_for_sheet(sheet_paths, parent_path, sheet)
                .and_then(|found| sheet_paths.iter().position(|c| std::ptr::eq(c, found)));
            cache
                .borrow_mut()
                .entry(parent_path.instance_path.clone())
                .or_default()
                .insert(sheet.uuid.clone(), index);
            index
        }
    };
    index.and_then(|index| sheet_paths.get(index))
}

pub(super) fn child_sheet_path_for_sheet<'a>(
    sheet_paths: &'a [LoadedSheetPath],
    parent_path: &LoadedSheetPath,
    sheet: &crate::model::Sheet,
) -> Option<&'a LoadedSheetPath> {
    sheet_paths
        .iter()
        .filter(|candidate| {
            candidate
                .instance_path
                .starts_with(&parent_path.instance_path)
                && candidate.instance_path != parent_path.instance_path
        })
        .find(|candidate| candidate.sheet_uuid == sheet.uuid)
}

// Upstream parity: reduced local helper for the bus-member state KiCad keeps on
// `SCH_CONNECTION` / `CONNECTION_SUBGRAPH`. This is not a 1:1 upstream routine because the Rust
// tree still derives member objects from shown text plus aliases instead of live cloned
// `SCH_CONNECTION` trees, but it now preserves reduced member kind plus local/full-local naming on
// the shared subgraph owner instead of collapsing immediately to flat member strings. Remaining
// divergence is fuller resolved member-object ownership beyond this reduced tree.
// Upstream parity: reduced local helper for the hierarchical pin/port membership caches KiCad
// keeps on `CONNECTION_SUBGRAPH`. This is not a 1:1 item-owner cache because the Rust tree still
// stores reduced shown-text snapshots instead of live `SCH_SHEET_PIN*` / `SCH_HIERLABEL*`, but it
// now attaches reduced connection ownership directly to those hierarchy links so parent-child
// matching and ERC do not need separate raw name/type caches, and the reduced sheet-pin payload
// now also keeps schematic-path identity so live driver owners can derive sheet-pin identity from
// the owner itself. Remaining divergence is fuller item-pointer identity and live connection-type
// ownership.
pub(super) fn collect_reduced_subgraph_hierarchy_membership(
    bus_aliases: &[crate::model::BusAlias],
    schematics: &[Schematic],
    sheet_paths: &[LoadedSheetPath],
    parent_sheet_path: &LoadedSheetPath,
    schematic: &Schematic,
    project: Option<&LoadedProjectSettings>,
    current_variant: Option<&str>,
    merge_subgraph: &MergeSubgraph,
    sheet_path_prefix: &str,
) -> (Vec<ReducedHierSheetPinLink>, Vec<ReducedHierPortLink>) {
    let mut hier_sheet_pins = Vec::<ReducedHierSheetPinLink>::new();
    let mut hier_ports = Vec::<ReducedHierPortLink>::new();

    // upstream: subgraph hierarchy links derive from the subgraph's own
    // m_items sheet-pin / hierarchical-label identities, not a member
    // scan matched back by point. Order = screen order, then pin order.
    let mut sheet_pin_identities: Vec<(usize, usize)> = merge_subgraph
        .items
        .iter()
        .filter_map(|identity| match identity {
            ConnectionItemIdentity::SheetPin {
                screen_item_index,
                pin_index,
            } => Some((*screen_item_index, *pin_index)),
            _ => None,
        })
        .collect();
    sheet_pin_identities.sort_unstable();
    sheet_pin_identities.dedup();

    let mut child_sheet_path_cache: BTreeMap<usize, Option<usize>> = BTreeMap::new();
    for (sheet_index, pin_index) in sheet_pin_identities {
        let Some(SchItem::Sheet(sheet)) = schematic.screen.items.get(sheet_index) else {
            continue;
        };
        let Some(pin) = sheet.pins.get(pin_index) else {
            continue;
        };
        let child_sheet_path = {
            // Position-indexed cache (as in child_sheet_path_cached):
            // the found LoadedSheetPath's index, resolved with get()
            // instead of a linear find by instance path per member.
            let cached = child_sheet_path_cache.entry(sheet_index).or_insert_with(|| {
                child_sheet_path_for_sheet(sheet_paths, parent_sheet_path, sheet)
                    .and_then(|found| sheet_paths.iter().position(|c| std::ptr::eq(c, found)))
            });
            cached.and_then(|index| sheet_paths.get(index))
        };
        let Some(child_sheet_path) = child_sheet_path else {
            continue;
        };

                    let shown = shown_sheet_pin_text(
                        schematics,
                        sheet_paths,
                        parent_sheet_path,
                        child_sheet_path,
                        project,
                        current_variant,
                        None,
                        pin,
                    );
                    let full_name = reduced_driver_full_name(
                        &shown,
                        ReducedNetNameSource::SheetPin,
                        sheet_path_prefix,
                    );

                    hier_sheet_pins.push(ReducedHierSheetPinLink {
                        schematic_path: schematic.path.clone(),
                        at: point_key(pin.at),
                        child_sheet_uuid: sheet.uuid.clone(),
                        connection: build_reduced_project_connection(
                            schematic,
                            parent_sheet_path.instance_path.clone(),
                            full_name.clone(),
                            shown.clone(),
                            full_name,
                            if reduced_text_is_bus(schematic, &shown) {
                                collect_reduced_bus_member_objects_with_aliases(
                                    bus_aliases,
                                    &shown,
                                    "",
                                    sheet_path_prefix,
                                    &mut BTreeSet::new(),
                                )
                            } else {
                                Vec::new()
                            },
                        ),
                    });
    }

    let mut hier_label_indexes: Vec<usize> = merge_subgraph
        .items
        .iter()
        .filter_map(|identity| match identity {
            ConnectionItemIdentity::ScreenItem {
                screen_item_index,
            } if matches!(
                schematic.screen.items.get(*screen_item_index),
                Some(SchItem::Label(_))
            ) =>
            {
                Some(*screen_item_index)
            }
            _ => None,
        })
        .collect();
    hier_label_indexes.sort_unstable();
    hier_label_indexes.dedup();

    for label_index in hier_label_indexes {
        let Some(SchItem::Label(label)) = schematic.screen.items.get(label_index) else {
            continue;
        };
        if label.kind != LabelKind::Hierarchical {
            continue;
        }
        let shown = shown_label_text_without_connectivity(
            schematics,
            sheet_paths,
            parent_sheet_path,
            project,
            current_variant,
            label,
        );
        let full_name = reduced_driver_full_name(
            &shown,
            ReducedNetNameSource::HierarchicalLabel,
            &sheet_path_prefix,
        );

        hier_ports.push(ReducedHierPortLink {
            schematic_path: schematic.path.clone(),
            at: point_key(label.at),
            connection: build_reduced_project_connection(
                schematic,
                parent_sheet_path.instance_path.clone(),
                full_name.clone(),
                shown.clone(),
                full_name,
                if reduced_text_is_bus(schematic, &shown) {
                    collect_reduced_bus_member_objects_with_aliases(
                        bus_aliases,
                        &shown,
                        "",
                        &sheet_path_prefix,
                        &mut BTreeSet::new(),
                    )
                } else {
                    Vec::new()
                },
            ),
        });
    }

    // upstream: pointer-ordered m_items set iteration (allocation order =
    // screen order for sequentially parsed items, pins in sheet-pin order),
    // as for wire/bus/label/no-connect items. Dedup by first occurrence
    // preserves the previous exact-duplicate removal without geometry sorting.
    let mut seen_hier_sheet_pins = std::collections::BTreeSet::new();
    hier_sheet_pins.retain(|link| seen_hier_sheet_pins.insert(link.clone()));
    let mut seen_hier_ports = std::collections::BTreeSet::new();
    hier_ports.retain(|link| seen_hier_ports.insert(link.clone()));

    (hier_sheet_pins, hier_ports)
}

// Upstream parity: reduced local key for the symbol-pin branch of
// `CONNECTION_GRAPH::GetSubgraphForItem()`. This is not a 1:1 KiCad item key because the Rust
// tree still has no live `SCH_PIN*`, but it now includes projected pin number so stacked same-name
// pins can stay distinct at the reduced project-graph lookup boundary. Remaining divergence is the
// still-missing full live pin item owner.
pub(super) fn reduced_project_base_pin_key(
    sheet_path: &LoadedSheetPath,
    symbol: &Symbol,
    at: [f64; 2],
    pin_name: &str,
    pin_number: Option<&str>,
) -> ReducedNetBasePinKey {
    ReducedNetBasePinKey {
        sheet_instance_path: sheet_path.instance_path.clone(),
        symbol_uuid: symbol.uuid.clone(),
        at: point_key(at),
        name: Some(pin_name.to_string()),
        number: pin_number.map(str::to_string),
    }
}

// Upstream parity: reduced local analogue for the symbol-pin item half of
// `CONNECTION_GRAPH::GetSubgraphForItem()` on the project graph path. This is not a 1:1 KiCad
// item map because the Rust tree still uses `(sheet instance path, symbol uuid, projected pin
// point)` instead of a live `SCH_PIN*`, but it now derives shared net identity through the stored
// pin-to-subgraph owner instead of keeping a second pin-to-net side map. Remaining divergence is
// fuller item identity for non-pin items and the still-missing `CONNECTION_SUBGRAPH` object.
// Upstream parity: reduced local analogue for the symbol-pin half of
// upstream: CONNECTION_GRAPH::GetNetFromItem symbol-pin branch or none
// parity_status: partial
// local_kind: local-only-transitional
// divergence: still returns a reduced net summary instead of a live `CONNECTION_SUBGRAPH`
// local_only_reason: symbol-pin net queries still consume reduced `ReducedProjectNetIdentity` payloads
// replaced_by: live `SCH_CONNECTION` / `CONNECTION_SUBGRAPH` symbol-pin-owner lookup
// remove_when: symbol-pin net queries can consume live connection/subgraph owners directly
pub(crate) fn resolve_reduced_project_net_for_symbol_pin(
    graph: &ReducedProjectNetGraph,
    sheet_path: &LoadedSheetPath,
    symbol: &Symbol,
    at: [f64; 2],
    pin_name: Option<&str>,
    pin_number: Option<&str>,
) -> Option<ReducedProjectNetIdentity> {
    let index = resolve_reduced_project_subgraph_index_for_symbol_pin(
        graph, sheet_path, symbol, at, pin_name, pin_number,
    )?;
    if let Some(handle) = live_subgraph_handle_by_projection_index(graph, index) {
        let live = handle.borrow();
        let driver_connection = live_reduced_subgraph_effective_driver_connection(&live);
        let driver_connection = driver_connection.borrow();
        return Some(ReducedProjectNetIdentity {
            code: live.code,
            name: driver_connection.name.clone(),
            class: live.class.clone(),
            has_no_connect: live.has_no_connect,
        });
    }

    graph.subgraphs.get(index).map(|subgraph| {
        let driver_connection = reduced_project_effective_driver_connection(subgraph);
        ReducedProjectNetIdentity {
            code: subgraph.code,
            name: driver_connection.name.clone(),
            class: subgraph.class.clone(),
            has_no_connect: subgraph.has_no_connect,
        }
    })
}

// upstream: SCH_CONNECTION::Name() / LocalName() as read through a pin's
//   connection for SCH_SYMBOL::ResolveTextVar pin functions — recacheName
//   prepends the sheet path except for global-label, normal-pin, and
//   global-power-pin drivers; driverless connections cache "<NO NET>"
//   with an empty local name (callers prepend the sheet path for Name())
// parity_status: partial
// local_kind: upstream-native
// divergence: local-power detection reads the driver connection's
//   full_local_name path prefix instead of lib-symbol power flavor
// local_only_reason: none
// replaced_by: none
// remove_when: none
pub(crate) fn resolve_reduced_project_net_connection_name_for_symbol_pin(
    graph: &ReducedProjectNetGraph,
    sheet_path: &LoadedSheetPath,
    symbol: &Symbol,
    at: [f64; 2],
    pin_name: Option<&str>,
    pin_number: Option<&str>,
) -> Option<(String, String, bool)> {
    let index = resolve_reduced_project_subgraph_index_for_symbol_pin(
        graph, sheet_path, symbol, at, pin_name, pin_number,
    )?;
    if let Some(handle) = live_subgraph_handle_by_projection_index(graph, index) {
        let live = handle.borrow();
        let Some(primary) = live_reduced_subgraph_primary_driver(&live) else {
            return Some(("<NO NET>".to_string(), String::new(), false));
        };
        let conn = live_reduced_subgraph_effective_driver_connection(&live);
        let conn = conn.borrow();
        let primary = primary.borrow();
        let is_global_label = matches!(
            primary.identity(),
            Some(
                ReducedProjectDriverIdentity::Label { kind: 1, .. }
                    | ReducedProjectDriverIdentity::LabelOccurrence { kind: 1, .. }
            )
        );
        // upstream: recacheName prepends the sheet path for local-power
        //   pin drivers only (IsLocalPower); global-power and normal pin
        //   drivers return the bare connection name. Local-power driver
        //   connections carry the path prefix in full_local_name.
        let is_local_power = primary.kind() == ReducedProjectDriverKind::PowerPin
            && conn.full_local_name != conn.local_name;
        let prepend = !is_global_label
            && primary.kind() != ReducedProjectDriverKind::Pin
            && (primary.kind() != ReducedProjectDriverKind::PowerPin || is_local_power);
        return Some((
            if prepend {
                conn.name.clone()
            } else if conn.local_name.is_empty() {
                "<NO NET>".to_string()
            } else {
                conn.local_name.clone()
            },
            conn.local_name.clone(),
            true,
        ));
    }

    let subgraph = graph.subgraphs.get(index)?;
    let Some(driver) = subgraph
        .chosen_driver_index
        .and_then(|driver_index| subgraph.drivers.get(driver_index))
        .or_else(|| subgraph.drivers.first())
    else {
        return Some(("<NO NET>".to_string(), String::new(), false));
    };
    let conn = reduced_project_effective_driver_connection(subgraph);
    let is_global_label = matches!(
        driver.identity.as_ref(),
        Some(
            ReducedProjectDriverIdentity::Label { kind: 1, .. }
                | ReducedProjectDriverIdentity::LabelOccurrence { kind: 1, .. }
        )
    );
    let is_local_power = driver.kind == ReducedProjectDriverKind::PowerPin
        && conn.full_local_name != conn.local_name;
    let prepend = !is_global_label
        && driver.kind != ReducedProjectDriverKind::Pin
        && (driver.kind != ReducedProjectDriverKind::PowerPin || is_local_power);
    Some((
        if prepend {
            conn.name.clone()
        } else if conn.local_name.is_empty() {
            "<NO NET>".to_string()
        } else {
            conn.local_name.clone()
        },
        conn.local_name.clone(),
        true,
    ))
}

#[cfg_attr(not(test), allow(dead_code))]
// upstream: CONNECTION_GRAPH::GetNetFromItem() for graph-owned symbol-pin inventory payload or
// none
// parity_status: partial
// local_kind: local-only-transitional
// divergence: still starts from reduced pin-inventory records for unconnected pins instead of live
// `SCH_PIN*` owners, but connected-pin net names now re-resolve through the live base-pin owner
// before falling back to the stored reduced subgraph index
// local_only_reason: keeps graph-owned pin-inventory callers from reimplementing subgraph-index
// dereferencing in ERC
// replaced_by: fuller live `SCH_PIN` / `CONNECTION_SUBGRAPH` owner graph
// remove_when: production callers can query live pin connection names directly
pub(crate) fn reduced_project_symbol_pin_net_name(
    graph: &ReducedProjectNetGraph,
    pin: &ReducedProjectSymbolPin,
) -> String {
    live_reduced_project_subgraph_index_for_symbol_pin_snapshot(graph, pin)
        .or(pin.subgraph_index)
        .and_then(|index| reduced_project_net_identity_by_index(graph, index))
        .map(|net| net.name)
        .unwrap_or_default()
}

// upstream: CONNECTION_GRAPH::GetSubgraphForItem() exercised live symbol-pin lookup or none
// parity_status: partial
// local_kind: local-only-transitional
// divergence: still matches reduced live base-pin payload instead of final live `SCH_PIN*`
// item-owner links
// local_only_reason: keeps pin-inventory net-name queries on the active live graph owner when the
// stored reduced subgraph index is stale
// replaced_by: fuller live `SCH_PIN` / `CONNECTION_SUBGRAPH` owner graph
// remove_when: symbol-pin inventory queries can resolve directly from final live pin owners
pub(super) fn live_reduced_project_subgraph_index_for_symbol_pin_snapshot(
    graph: &ReducedProjectNetGraph,
    pin: &ReducedProjectSymbolPin,
) -> Option<usize> {
    // Index resolution replicates the scan's per-subgraph
    // strict-then-loose precedence by handle position.
    let strict_hit = graph
        .live_symbol_pin_identities
        .strict
        .get(pin.sheet_instance_path.as_str())
        .and_then(|by_uuid| by_uuid.get(&pin.symbol_uuid))
        .and_then(|by_point| by_point.get(&pin.at))
        .and_then(|by_number| by_number.get(&pin.number))
        .and_then(|by_name| by_name.get(&pin.name))
        .and_then(|by_reference| by_reference.get(&pin.reference))
        .and_then(|by_electrical| by_electrical.get(&pin.electrical_type));
    let loose_hit = graph
        .live_symbol_pin_identities
        .loose
        .get(pin.sheet_instance_path.as_str())
        .and_then(|by_uuid| by_uuid.get(&pin.symbol_uuid))
        .and_then(|by_point| by_point.get(&pin.at))
        .and_then(|by_number| by_number.get(&pin.number));
    match (strict_hit, loose_hit) {
        (Some((strict_pos, strict_index)), Some((loose_pos, loose_index))) => {
            return Some(if strict_pos <= loose_pos {
                *strict_index
            } else {
                *loose_index
            });
        }
        (Some((_, strict_index)), None) => return Some(*strict_index),
        (None, Some((_, loose_index))) => return Some(*loose_index),
        (None, None) => {}
    }
    if !(graph.live_symbol_pin_identities.strict.is_empty()
        && graph.live_symbol_pin_identities.loose.is_empty())
    {
        // Both indexes are populated unconditionally per live base pin
        // at graph construction, and the scan below matches on exactly
        // the strict/loose key fields, so a double miss is final.
        return None;
    }
    // Hand-built graphs without the cached indexes: scan.
    graph.live_subgraphs.iter().find_map(|subgraph| {
        let subgraph = subgraph.borrow();
        subgraph
            .base_pins
            .iter()
            .any(|candidate| {
                let candidate = candidate.borrow();
                candidate.pin.key.sheet_instance_path == pin.sheet_instance_path
                    && candidate.pin.key.symbol_uuid == pin.symbol_uuid
                    && candidate.pin.key.at == pin.at
                    && candidate.pin.key.number == pin.number
                    && candidate.pin.key.name == pin.name
                    && candidate.pin.reference == pin.reference
                    && candidate.pin.electrical_type == pin.electrical_type
            })
            .then_some(subgraph.source_index)
            .or_else(|| {
                subgraph
                    .base_pins
                    .iter()
                    .any(|candidate| {
                        let candidate = candidate.borrow();
                        candidate.pin.key.sheet_instance_path == pin.sheet_instance_path
                            && candidate.pin.key.symbol_uuid == pin.symbol_uuid
                            && candidate.pin.key.at == pin.at
                            && candidate.pin.key.number == pin.number
                    })
                    .then_some(subgraph.source_index)
            })
    })
}

pub(super) fn live_reduced_project_subgraph_index_for_symbol_pin(
    graph: &ReducedProjectNetGraph,
    sheet_path: &LoadedSheetPath,
    symbol: &Symbol,
    at: [f64; 2],
    pin_name: Option<&str>,
    pin_number: Option<&str>,
) -> Option<usize> {
    let at_key = point_key(at);
    let indexed_hit = match pin_name {
        Some(pin_name) => graph
            .live_symbol_pin_identities
            .by_name
            .get(sheet_path.instance_path.as_str())
            .and_then(|by_uuid| by_uuid.get(&symbol.uuid))
            .and_then(|by_point| by_point.get(&at_key))
            .and_then(|by_number| {
                by_number
                    .iter()
                    .find(|(number, _)| number.as_deref() == pin_number)
            })
            .and_then(|(_number, by_name_inner)| {
                by_name_inner
                    .iter()
                    .find(|(name, _)| name.as_deref() == Some(pin_name))
                    .map(|(_name, index)| index)
            }),
        None => graph
            .live_symbol_pin_identities
            .by_number
            .get(sheet_path.instance_path.as_str())
            .and_then(|by_uuid| by_uuid.get(&symbol.uuid))
            .and_then(|by_point| by_point.get(&at_key))
            .and_then(|by_number| {
                by_number
                    .iter()
                    .find(|(number, _)| number.as_deref() == pin_number)
                    .map(|(_number, index)| index)
            }),
    };
    if let Some(index) = indexed_hit {
        return Some(*index);
    }
    if graph.live_handle_positions.is_empty() {
        // Hand-built graphs without the cached indexes: scan.
        return graph.live_subgraphs.iter().find_map(|subgraph| {
            subgraph
                .borrow()
                .base_pins
                .iter()
                .any(|candidate| {
                    let candidate = candidate.borrow();
                    candidate.pin.key.sheet_instance_path == sheet_path.instance_path
                        && candidate.pin.key.symbol_uuid == symbol.uuid
                        && point_key_matches(candidate.pin.key.at, at)
                        && candidate.pin.key.number.as_deref() == pin_number
                        && pin_name.is_none_or(|pin_name| {
                            candidate.pin.key.name.as_deref() == Some(pin_name)
                        })
                })
                .then_some(subgraph.borrow().source_index)
        });
    }
    // The by_name/by_number indexes hold every live base pin by
    // (instance, symbol uuid, point, number[, name]); among epsilon
    // matches in this symbol's range, the scan's winner is the
    // earliest handle position.
    let earliest_in_range = |position_index: usize| {
        graph
            .live_handle_positions
            .get(&position_index)
            .copied()
            .map(|position| (position, position_index))
    };
    match pin_name {
        Some(pin_name) => graph
            .live_symbol_pin_identities
            .by_name
            .get(sheet_path.instance_path.as_str())
            .and_then(|by_uuid| by_uuid.get(&symbol.uuid))
            .into_iter()
            .flat_map(|by_point| by_point.range(PointKey(0, 0)..))
            .filter(|(point, _by_number)| point_key_matches(**point, at))
            .flat_map(|(_point, by_number)| by_number.iter())
            .filter(|(number, _by_name)| number.as_deref() == pin_number)
            .flat_map(|(_number, by_name_inner)| by_name_inner.iter())
            .filter(|(name, _index)| name.as_deref() == Some(pin_name))
            .filter_map(|(_key, index)| earliest_in_range(*index))
            .min_by_key(|(position, _index)| *position)
            .map(|(_position, index)| index),
        None => graph
            .live_symbol_pin_identities
            .by_number
            .get(sheet_path.instance_path.as_str())
            .and_then(|by_uuid| by_uuid.get(&symbol.uuid))
            .into_iter()
            .flat_map(|by_point| by_point.range(PointKey(0, 0)..))
            .filter(|(point, _by_number)| point_key_matches(**point, at))
            .flat_map(|(_point, by_number)| by_number.iter())
            .filter(|(number, _index)| number.as_deref() == pin_number)
            .filter_map(|(_key, index)| earliest_in_range(*index))
            .min_by_key(|(position, _index)| *position)
            .map(|(_position, index)| index),
    }
}

// upstream: CONNECTION_GRAPH::GetSubgraphForItem() for symbol pins or none
// parity_status: partial
// local_kind: local-only-transitional
// divergence: still falls back to reduced pin-identity maps when no live base-pin owner graph is
// available, live-backed graphs now stop after exact reduced-key fallback instead of broad
// approximate rescans, and symbol-pin identity is still reduced key matching instead of live
// `SCH_PIN*`
// local_only_reason: keeps symbol-pin item lookup on the shared graph while the Rust port still
// uses reduced pin identity keys instead of true `SCH_PIN*` ownership
// replaced_by: fuller live `SCH_PIN` / `CONNECTION_SUBGRAPH` item-owner graph
// remove_when: symbol-pin queries can resolve directly from live `SCH_PIN*` items without reduced
// key fallback
pub(super) fn resolve_reduced_project_subgraph_index_for_symbol_pin(
    graph: &ReducedProjectNetGraph,
    sheet_path: &LoadedSheetPath,
    symbol: &Symbol,
    at: [f64; 2],
    pin_name: Option<&str>,
    pin_number: Option<&str>,
) -> Option<usize> {
    live_reduced_project_subgraph_index_for_symbol_pin(
        graph, sheet_path, symbol, at, pin_name, pin_number,
    )
    .or_else(|| {
        pin_name.and_then(|pin_name| {
            graph
                .pin_subgraph_identities
                .get(sheet_path.instance_path.as_str())
                .and_then(|by_uuid| by_uuid.get(&symbol.uuid))
                .and_then(|by_point| by_point.get(&point_key(at)))
                .and_then(|by_name| {
                    by_name
                        .iter()
                        .find(|(name, _)| name.as_deref() == Some(pin_name))
                        .map(|(_name, by_number)| by_number)
                })
                .and_then(|by_number| {
                    by_number
                        .iter()
                        .find(|(number, _)| number.as_deref() == pin_number)
                        .map(|(_number, index)| index)
                })
                .copied()
        })
    })
    .or_else(|| {
        graph
            .pin_subgraph_identities_by_location
            .get(sheet_path.instance_path.as_str())
            .and_then(|by_uuid| by_uuid.get(&symbol.uuid))
            .and_then(|by_point| by_point.get(&point_key(at)))
            .and_then(|by_number| {
                by_number
                    .iter()
                    .find(|(number, _)| number.as_deref() == pin_number)
                    .map(|(_number, index)| index)
            })
            .copied()
    })
    .or_else(|| {
        graph.live_subgraphs.is_empty().then(|| {
            pin_name.and_then(|pin_name| {
                // Per-(instance, symbol) range of the reduced base-pin
                // index: the same BTreeMap-order subset the former
                // full scan filtered.
                graph
                    .pin_subgraph_identities
                    .get(sheet_path.instance_path.as_str())
                    .and_then(|by_uuid| by_uuid.get(&symbol.uuid))
                    .into_iter()
                    .flat_map(|by_point| by_point.range(PointKey(0, 0)..))
                    .filter(|(point, _by_name)| point_key_matches(**point, at))
                    .flat_map(|(_point, by_name)| by_name.iter())
                    .filter(|(name, _by_number)| name.as_deref() == Some(pin_name))
                    .flat_map(|(_name, by_number)| by_number.iter())
                    .find_map(|(number, index)| {
                        (number.as_deref() == pin_number).then_some(*index)
                    })
            })
        })
        .flatten()
    })
    .or_else(|| {
        graph.live_subgraphs.is_empty().then(|| {
            // Per-(instance, symbol) range of the reduced pin-location
            // index: the same BTreeMap-order subset as the former scan.
            graph
                .pin_subgraph_identities_by_location
                .get(sheet_path.instance_path.as_str())
                .and_then(|by_uuid| by_uuid.get(&symbol.uuid))
                .into_iter()
                .flat_map(|by_point| by_point.range(PointKey(0, 0)..))
                .filter(|(point, _by_number)| point_key_matches(**point, at))
                .flat_map(|(_point, by_number)| by_number.iter())
                .find_map(|(number, index)| {
                    (number.as_deref() == pin_number).then_some(*index)
                })
        })
        .flatten()
    })
}

// upstream: CONNECTION_GRAPH::GetSubgraphForItem() reduced symbol-pin fallback or none
// parity_status: partial
// local_kind: local-only-transitional
// divergence: matches reduced base-pin keys instead of querying a live `SCH_PIN*` owner
// local_only_reason: reduced fallback still exists for callers before full live pin ownership is
// universal across the project graph
// replaced_by: fuller live `SCH_PIN` / `CONNECTION_SUBGRAPH` owner graph
// remove_when: symbol-pin queries stop falling back to reduced subgraph/base-pin carriers
pub(super) fn reduced_project_base_pin_for_symbol_pin<'a>(
    subgraph: &'a ReducedProjectSubgraphEntry,
    sheet_path: &LoadedSheetPath,
    symbol: &Symbol,
    at: [f64; 2],
    pin_name: Option<&str>,
    pin_number: Option<&str>,
) -> Option<&'a ReducedProjectBasePin> {
    pin_name
        .and_then(|pin_name| {
            subgraph.base_pins.iter().find(|base_pin| {
                base_pin.key
                    == reduced_project_base_pin_key(sheet_path, symbol, at, pin_name, pin_number)
            })
        })
        .or_else(|| {
            subgraph.base_pins.iter().find(|base_pin| {
                base_pin.key.sheet_instance_path == sheet_path.instance_path
                    && base_pin.key.symbol_uuid == symbol.uuid
                    && point_key_matches(base_pin.key.at, at)
                    && (pin_number.is_none() || base_pin.key.number.as_deref() == pin_number)
            })
        })
}

// upstream: CONNECTION_GRAPH::GetSubgraphForItem / CONNECTION_SUBGRAPH::GetItems or none
// parity_status: partial
// local_kind: local-only-transitional
// divergence: live owner refresh still rebinds through reduced pin snapshots instead of native
// live `SCH_PIN*` item ownership, but now matches symbol UUID as well as location and number so
// shared pin coordinates do not cross-bind symbol inventories
// local_only_reason: the reduced graph still stores symbol pin inventories as projected snapshots
// rather than upstream live item pointers
// replaced_by: live `CONNECTION_SUBGRAPH` / `SCH_CONNECTION` ownership once symbol inventories are
// queried directly from the live graph
// remove_when: symbol pin inventory queries stop depending on reduced projected pin snapshots
pub(super) fn live_reduced_project_symbol_pin_snapshot(
    live_subgraphs: &[LiveReducedSubgraphHandle],
    live_handle_positions: &BTreeMap<usize, usize>,
    by_number: &BTreeMap<
        String,
        BTreeMap<Option<String>, BTreeMap<PointKey, BTreeMap<Option<String>, usize>>>,
    >,
    symbol_uuid: &Option<String>,
    pin: &ReducedProjectSymbolPin,
) -> Option<ReducedProjectSymbolPin> {
    let subgraph_index = by_number
        .get(pin.sheet_instance_path.as_str())
        .and_then(|by_uuid| by_uuid.get(symbol_uuid))
        .and_then(|by_point| by_point.get(&pin.at))
        .and_then(|by_number| {
            by_number
                .iter()
                .find(|(number, _)| number.as_deref() == pin.number.as_deref())
                .map(|(_number, index)| index)
        })
        .copied()
        .or_else(|| {
            // The by-number index is populated per live base pin at
            // graph construction with exactly the scan's fields, so a
            // miss on a built index is final; hand-built graphs with
            // an empty index keep the scan.
            by_number.is_empty().then_some(())
                .and_then(|()| {
                    live_subgraphs.iter().find_map(|subgraph| {
                        let source_index = subgraph.borrow().source_index;
                        subgraph
                            .borrow()
                            .base_pins
                            .iter()
                            .any(|candidate| {
                                let candidate = candidate.borrow();
                                candidate.pin.key.sheet_instance_path == pin.sheet_instance_path
                                    && candidate.pin.key.symbol_uuid == *symbol_uuid
                                    && candidate.pin.key.at == pin.at
                                    && candidate.pin.key.number == pin.number
                            })
                            .then_some(source_index)
                    })
                })
        })
        .or(pin.subgraph_index)?;
    let live_handle = live_handle_positions
        .get(&subgraph_index)
        .and_then(|position| live_subgraphs.get(*position))
        .or_else(|| {
            (!live_handle_positions.is_empty()).then_some(())
                .and_then(|()| None::<&LiveReducedSubgraphHandle>)
                .or_else(|| {
                    live_subgraphs
                        .iter()
                        .find(|handle| handle.borrow().source_index == subgraph_index)
                })
        });
    let live_pin = live_handle
        .and_then(|subgraph| {
            subgraph.borrow().base_pins.iter().find_map(|candidate| {
                let candidate = candidate.borrow();
                (candidate.pin.key.sheet_instance_path == pin.sheet_instance_path
                    && candidate.pin.key.symbol_uuid == *symbol_uuid
                    && candidate.pin.key.at == pin.at
                    && candidate.pin.key.number == pin.number)
                    .then(|| candidate.pin.clone())
            })
        })?;

    Some(ReducedProjectSymbolPin {
        schematic_path: live_pin.schematic_path,
        sheet_instance_path: live_pin.key.sheet_instance_path,
        symbol_uuid: live_pin.key.symbol_uuid,
        at: live_pin.key.at,
        name: live_pin.key.name,
        number: live_pin.number,
        electrical_type: live_pin.electrical_type,
        visible: live_pin.visible,
        reference: live_pin.reference,
        is_power_symbol: live_pin.is_power_symbol,
        subgraph_index: Some(subgraph_index),
    })
}

// upstream: CONNECTION_GRAPH::GetSubgraphForItem or none
// parity_status: partial
// local_kind: local-only-transitional
// divergence: inventory projection still starts from reduced cached inventories for immutable pin
// metadata, but refresh now preserves symbol identity while rebinding connected pins to live
// owners
// local_only_reason: the reduced graph keeps a projected symbol-pin inventory cache because the
// live connection graph is not yet the sole owner for symbol inventory queries
// replaced_by: direct live `CONNECTION_SUBGRAPH`-owned symbol inventory queries
// remove_when: reduced symbol pin inventory caches are no longer needed for connectivity queries
pub(super) fn project_reduced_project_symbol_pin_inventory(
    live_subgraphs: &[LiveReducedSubgraphHandle],
    live_handle_positions: &BTreeMap<usize, usize>,
    by_number: &BTreeMap<
        String,
        BTreeMap<Option<String>, BTreeMap<PointKey, BTreeMap<Option<String>, usize>>>,
    >,
    symbol_uuid: &Option<String>,
    inventory: &ReducedProjectSymbolPinInventory,
) -> ReducedProjectSymbolPinInventory {
    let mut projected = inventory.clone();

    if live_subgraphs.is_empty() {
        return projected;
    }

    projected.pins = inventory
        .pins
        .iter()
        .map(|pin| {
            live_reduced_project_symbol_pin_snapshot(
                live_subgraphs,
                live_handle_positions,
                by_number,
                symbol_uuid,
                pin,
            )
            .unwrap_or_else(|| pin.clone())
        })
        .collect();

    projected
}

#[cfg_attr(not(test), allow(dead_code))]
// upstream: CONNECTION_GRAPH::GetSubgraphForItem or none
// parity_status: partial
// local_kind: local-only-transitional
// divergence: still keeps reduced inventory for immutable symbol metadata and unconnected pins,
// but connected-pin payload now projects from live base-pin owners instead of stale reduced clones
// local_only_reason: keeps ERC/net-name callers on one graph-owned per-symbol pin inventory with
// exercised per-symbol metadata instead of re-walking symbol/lib state ad hoc
// replaced_by: fuller live `SCH_PIN` / `SCH_SYMBOL` owner graph
// remove_when: production callers can iterate live symbol/pin owners directly
pub(crate) fn reduced_project_symbol_pin_inventory(
    graph: &ReducedProjectNetGraph,
    sheet_path: &LoadedSheetPath,
    symbol: &Symbol,
) -> Option<ReducedProjectSymbolPinInventory> {
    graph
        .symbol_pins_by_symbol
        .get(sheet_path.instance_path.as_str())
        .and_then(|by_uuid| by_uuid.get(&symbol.uuid))
        .map(|inventory| {
            project_reduced_project_symbol_pin_inventory(
                &graph.live_subgraphs,
                &graph.live_handle_positions,
                &graph.live_symbol_pin_identities.by_number,
                &symbol.uuid,
                inventory,
            )
        })
}

#[cfg_attr(not(test), allow(dead_code))]
// upstream: CONNECTION_GRAPH::GetNetMap or none
// parity_status: partial
// local_kind: local-only-transitional
// divergence: still iterates graph-owned symbol pin inventories instead of live `SCH_SYMBOL*` /
// `SCH_PIN*` owners, but connected pins now project from live base-pin owners
// local_only_reason: keeps ERC callers on shared graph-owned per-symbol pin inventories by sheet
// instead of re-walking schematic items to rediscover which symbol owners the graph already knows
// about
// replaced_by: fuller live `SCH_SYMBOL` / `SCH_PIN` owner graph
// remove_when: production callers can iterate live symbol/pin owners directly by sheet
pub(crate) fn collect_reduced_project_symbol_pin_inventories_in_sheet(
    graph: &ReducedProjectNetGraph,
    sheet_path: &LoadedSheetPath,
) -> Vec<ReducedProjectSymbolPinInventory> {
    graph
        .symbol_pins_by_symbol
        .get(sheet_path.instance_path.as_str())
        .into_iter()
        .flat_map(|by_uuid| by_uuid.iter())
        .map(|(uuid, inventory)| {
            project_reduced_project_symbol_pin_inventory(
                &graph.live_subgraphs,
                &graph.live_handle_positions,
                &graph.live_symbol_pin_identities.by_number,
                uuid,
                inventory,
            )
        })
        .collect()
}

#[cfg_attr(not(test), allow(dead_code))]
// upstream: CONNECTION_GRAPH::GetNetMap or none
// parity_status: partial
// local_kind: local-only-transitional
// divergence: still iterates graph-owned symbol pin inventories instead of live `SCH_SYMBOL*` /
// `SCH_PIN*` owners, but connected pins now project from live base-pin owners
// local_only_reason: keeps whole-project ERC callers on one graph-owned per-symbol pin inventory
// instead of rediscovering symbol owners by sweeping loaded sheet paths
// replaced_by: fuller live `SCH_SYMBOL` / `SCH_PIN` owner graph
// remove_when: production callers can iterate live symbol/pin owners directly across the project
pub(crate) fn reduced_project_symbol_pin_inventories(
    graph: &ReducedProjectNetGraph,
) -> std::borrow::Cow<'_, [ReducedProjectSymbolPinInventory]> {
    if graph.projected_symbol_pin_inventories.is_empty()
        && !graph.symbol_pins_by_symbol.is_empty()
    {
        // Hand-built graphs without the cached projection: build it
        // on demand (builder-built graphs hit the cache above).
        std::borrow::Cow::Owned(
            graph
                .symbol_pins_by_symbol
                .iter()
                .flat_map(|(_path, by_uuid)| by_uuid.iter())
                .map(|(uuid, inventory)| {
                    project_reduced_project_symbol_pin_inventory(
                        &graph.live_subgraphs,
                        &graph.live_handle_positions,
                        &graph.live_symbol_pin_identities.by_number,
                        uuid,
                        inventory,
                    )
                })
                .collect(),
        )
    } else {
        std::borrow::Cow::Borrowed(&graph.projected_symbol_pin_inventories)
    }
}

#[cfg_attr(not(test), allow(dead_code))]
// Upstream parity: reduced local analogue for iterating a symbol's `SCH_PIN` owners through the
// shared graph. This still returns reduced pin payload instead of exposing live `SCH_PIN*`
// objects, but connected pins now project from the live base-pin owner while unconnected pins stay
// on the graph-owned fallback inventory instead of re-projecting symbol pins ad hoc at each call
// site. Remaining divergence is the fuller live pin object layer behind this inventory boundary.
pub(crate) fn collect_reduced_project_symbol_pins(
    graph: &ReducedProjectNetGraph,
    sheet_path: &LoadedSheetPath,
    symbol: &Symbol,
) -> Vec<ReducedProjectSymbolPin> {
    reduced_project_symbol_pin_inventory(graph, sheet_path, symbol)
        .into_iter()
        .flat_map(|inventory| inventory.pins)
        .collect()
}

// upstream: SCH_CONNECTION::Name(true) through symbol-pin `GetSubgraphForItem()` owner lookup or none
// parity_status: partial
// local_kind: local-only-transitional
// divergence: still returns a `String` snapshot instead of exposing live `SCH_CONNECTION`, but the
// live fallback path now reads the effective chosen-driver local name instead of stale raw
// subgraph `driver_connection`
// local_only_reason: symbol-pin driver-name queries still bridge preserved per-pin local-name state across live and reduced owners
// replaced_by: live `SCH_PIN` / `SCH_CONNECTION` owner lookups once symbol-pin name queries stop using reduced snapshots
// remove_when: production callers can read per-pin `Name(true)` directly from live pin/subgraph owners
pub(super) fn reduced_project_driver_name_for_symbol_pin_by_index(
    graph: &ReducedProjectNetGraph,
    index: usize,
    sheet_path: &LoadedSheetPath,
    symbol: &Symbol,
    at: [f64; 2],
    pin_name: Option<&str>,
    pin_number: Option<&str>,
) -> Option<String> {
    if let Some(subgraph) = live_subgraph_handle_by_projection_index(graph, index) {
        let subgraph = subgraph.borrow();
        return pin_name
            .and_then(|pin_name| {
                subgraph.base_pins.iter().find(|base_pin| {
                    base_pin.borrow().pin.key
                        == reduced_project_base_pin_key(
                            sheet_path, symbol, at, pin_name, pin_number,
                        )
                })
            })
            .or_else(|| {
                subgraph.base_pins.iter().find(|base_pin| {
                    let base_pin = base_pin.borrow();
                    base_pin.pin.key.symbol_uuid == symbol.uuid
                        && base_pin.pin.key.at == point_key(at)
                        && (pin_number.is_none()
                            || base_pin.pin.key.number.as_deref() == pin_number)
                })
            })
            .and_then(|base_pin| {
                let base_pin = base_pin.borrow();
                base_pin
                    .preserved_local_name
                    .as_ref()
                    .is_some()
                    .then(|| base_pin.driver_connection.borrow().local_name.clone())
            })
            .or_else(|| {
                Some(
                    live_reduced_subgraph_effective_driver_connection(&subgraph)
                        .borrow()
                        .local_name
                        .clone(),
                )
            });
    }

    graph.subgraphs.get(index).map(|subgraph| {
        reduced_project_base_pin_for_symbol_pin(
            subgraph, sheet_path, symbol, at, pin_name, pin_number,
        )
        .and_then(|base_pin| {
            base_pin
                .preserve_local_name_on_refresh
                .then(|| base_pin.driver_connection.local_name.clone())
        })
        .unwrap_or_else(|| {
            reduced_project_effective_driver_connection(subgraph)
                .local_name
                .clone()
        })
    })
}

// Upstream parity: reduced local analogue for the symbol-pin `Name(true)` path via
// `CONNECTION_GRAPH::GetSubgraphForItem()`. This is not a 1:1 KiCad connection object because the
// Rust tree still lacks live `SCH_CONNECTION` instances, but the project graph now preserves
// graph-owned per-pin driver connections projected on the reduced base-pin payload itself, and
// both the named and by-location subgraph lookup edges now include projected pin number so
// stacked pins do not collapse to one driver-name query. Base-pin owners now also project
// explicit pin-local-name preservation state from the live pin owner, so this lookup no longer
// guesses from `Net-(` string shapes when deciding whether to report the pin-owned name or the
// chosen subgraph driver name. Remaining divergence is fuller live connection-object caching and
// item ownership.
pub(crate) fn resolve_reduced_project_driver_name_for_symbol_pin(
    graph: &ReducedProjectNetGraph,
    sheet_path: &LoadedSheetPath,
    symbol: &Symbol,
    at: [f64; 2],
    pin_name: Option<&str>,
    pin_number: Option<&str>,
) -> Option<String> {
    resolve_reduced_project_subgraph_index_for_symbol_pin(
        graph, sheet_path, symbol, at, pin_name, pin_number,
    )
    .and_then(|index| {
        reduced_project_driver_name_for_symbol_pin_by_index(
            graph, index, sheet_path, symbol, at, pin_name, pin_number,
        )
    })
}

// upstream: CONNECTION_GRAPH::GetNetFromItem() / GetResolvedSubgraphName() shared by-index owner
// query or none
// parity_status: partial
// local_kind: local-only-transitional
// divergence: still returns reduced net summaries instead of final live `CONNECTION_SUBGRAPH`
// owners
// local_only_reason: keeps the exercised point/label/sheet-pin/symbol-pin net queries on one
// shared graph-owned live-or-reduced owner boundary instead of rebuilding the same summary logic
// per item type
// replaced_by: fuller live `SCH_CONNECTION` / `CONNECTION_SUBGRAPH` item-owner lookup
// remove_when: production callers can consume final live connection/subgraph owners directly
pub(super) fn reduced_project_net_identity_by_index(
    graph: &ReducedProjectNetGraph,
    index: usize,
) -> Option<ReducedProjectNetIdentity> {
    if let Some(handle) = live_subgraph_handle_by_projection_index(graph, index) {
        let live = handle.borrow();
        let driver_connection = live_reduced_subgraph_effective_driver_connection(&live);
        let driver_connection = driver_connection.borrow();
        return Some(ReducedProjectNetIdentity {
            code: live.code,
            name: driver_connection.name.clone(),
            class: live.class.clone(),
            has_no_connect: live.has_no_connect,
        });
    }

    graph.subgraphs.get(index).map(|subgraph| {
        let driver_connection = reduced_project_effective_driver_connection(subgraph);
        ReducedProjectNetIdentity {
            code: subgraph.code,
            name: driver_connection.name.clone(),
            class: subgraph.class.clone(),
            has_no_connect: subgraph.has_no_connect,
        }
    })
}

// upstream: CONNECTION_GRAPH::GetSubgraphForItem() `Name(true)` shared by-index owner query or
// none
// parity_status: partial
// local_kind: local-only-transitional
// divergence: still returns reduced local driver names instead of final live `SCH_CONNECTION`
// objects
// local_only_reason: keeps the exercised point/label/sheet-pin owner-name queries on one shared
// graph-owned live-or-reduced owner boundary instead of rebuilding the same local-name logic per
// item type
// replaced_by: fuller live `SCH_CONNECTION` / `CONNECTION_SUBGRAPH` item-owner lookup
// remove_when: production callers can consume final live connection/subgraph owners directly
pub(super) fn reduced_project_driver_local_name_by_index(
    graph: &ReducedProjectNetGraph,
    index: usize,
) -> Option<String> {
    if let Some(handle) = live_subgraph_handle_by_projection_index(graph, index) {
        let live = handle.borrow();
        return Some(
            live_reduced_subgraph_effective_driver_connection(&live)
                .borrow()
                .local_name
                .clone(),
        );
    }

    graph.subgraphs.get(index).map(|subgraph| {
        reduced_project_effective_driver_connection(subgraph)
            .local_name
            .clone()
    })
}

// upstream: ERC_TESTER::TestNoConnectPins point-owner query or none
// parity_status: partial
// local_kind: local-only-transitional
// divergence: still answers from reduced/live projected subgraph payload instead of final live
// item ownership
// local_only_reason: keeps the exercised no-connect point-owner boolean on one shared
// graph-owned live-or-reduced owner boundary instead of rebuilding the same branch per query path
// replaced_by: fuller live `SCH_PIN` / `CONNECTION_SUBGRAPH` owner graph
// remove_when: no-connect point-owner checks can query final live connected-item state directly
pub(super) fn reduced_project_no_connect_point_owner_by_index(
    graph: &ReducedProjectNetGraph,
    index: usize,
    pin: &ReducedProjectSymbolPin,
) -> bool {
    if let Some(subgraph) = live_subgraph_handle_by_projection_index(graph, index) {
        return live_reduced_no_connect_pin_has_point_owner(&subgraph.borrow(), pin);
    }

    graph
        .subgraphs
        .get(index)
        .is_some_and(|subgraph| reduced_project_no_connect_pin_has_point_owner(subgraph, pin))
}

// upstream: CONNECTION_GRAPH::ercCheckHierSheets parent-sheet-pin connectivity branch or none
// parity_status: partial
// local_kind: local-only-transitional
// divergence: still answers from reduced/live projected subgraph membership instead of final live
// `CONNECTION_SUBGRAPH` / `SCH_SHEET_PIN*` ownership
// local_only_reason: keeps the exercised sheet-pin dangling boolean on one shared graph-owned
// live-or-reduced owner boundary instead of rebuilding the same emptiness test per query path
// replaced_by: fuller live `CONNECTION_SUBGRAPH` owner graph
// remove_when: sheet-pin dangling checks can query final live sheet-pin/subgraph owners directly
pub(super) fn reduced_project_sheet_pin_dangling_by_index(
    graph: &ReducedProjectNetGraph,
    index: usize,
    pin_point: PointKey,
) -> bool {
    if let Some(subgraph) = live_subgraph_handle_by_projection_index(graph, index) {
        let subgraph = subgraph.borrow();

        return subgraph.base_pins.is_empty()
            && subgraph.label_links.is_empty()
            && subgraph.no_connect_points.is_empty()
            && subgraph.wire_items.is_empty()
            && subgraph.bus_items.is_empty()
            && subgraph.hier_ports.is_empty()
            && subgraph
                .hier_sheet_pins
                .iter()
                .filter(|pin| pin.borrow().at == pin_point)
                .nth(1)
                .is_none()
            && !subgraph
                .hier_sheet_pins
                .iter()
                .any(|pin| pin.borrow().at != pin_point);
    }

    let Some(subgraph) = graph.subgraphs.get(index) else {
        return true;
    };

    subgraph.base_pins.is_empty()
        && subgraph.label_links.is_empty()
        && subgraph.no_connect_points.is_empty()
        && subgraph.wire_items.is_empty()
        && subgraph.bus_items.is_empty()
        && subgraph.hier_ports.is_empty()
        && subgraph
            .hier_sheet_pins
            .iter()
            .filter(|pin| pin.at == pin_point)
            .nth(1)
            .is_none()
        && !subgraph
            .hier_sheet_pins
            .iter()
            .any(|pin| pin.at != pin_point)
}

// Upstream parity: reduced local analogue for the connection-point half of
// `CONNECTION_GRAPH::GetSubgraphForItem()` / `GetResolvedSubgraphName()` on the project graph
// path. This is not a 1:1 KiCad item map because the Rust tree still keys the lookup by `(sheet
// instance path, reduced subgraph anchor)` instead of a live item-owned `CONNECTION_SUBGRAPH`,
// but it now reports the graph-owned subgraph name from the required reduced driver owner instead
// of re-deriving the point net name from reduced connection boundary state or treating
// `subgraph.name` as a second owner. Remaining divergence is fuller item identity for labels,
// upstream: CONNECTION_GRAPH::GetNetFromItem connection-point branch or none
// parity_status: partial
// local_kind: local-only-transitional
// divergence: still returns a reduced net summary instead of a live `CONNECTION_SUBGRAPH`
// local_only_reason: point net queries still consume reduced `ReducedProjectNetIdentity` payloads
// replaced_by: live `SCH_CONNECTION` / `CONNECTION_SUBGRAPH` point-owner lookup
// remove_when: point net queries can consume live connection/subgraph owners directly
pub(crate) fn resolve_reduced_project_net_at(
    graph: &ReducedProjectNetGraph,
    sheet_path: &LoadedSheetPath,
    at: [f64; 2],
) -> Option<ReducedProjectNetIdentity> {
    let index = resolve_reduced_project_subgraph_index_at(graph, sheet_path, at)?;
    reduced_project_net_identity_by_index(graph, index)
}

// upstream: CONNECTION_GRAPH::GetSubgraphForItem bus-entry attached-bus scan or none
// parity_status: partial
// local_kind: local-only-transitional
// divergence: still resolves attached buses from reduced same-sheet geometry when the live handle
// path is absent, but now returns only the shared reduced index instead of cloning/exposing a
// whole reduced subgraph entry
// local_only_reason: preserves the reduced fallback owner query until final live bus-entry item
// ownership exists
// replaced_by: fuller live `SCH_BUS_WIRE_ENTRY` / `CONNECTION_SUBGRAPH` owner graph
// remove_when: attached-bus ownership resolves directly from final live item owners
pub(super) fn reduced_connected_bus_subgraph_index_for_wire_item_in(
    reduced_subgraphs: &[ReducedProjectSubgraphEntry],
    owner_subgraph: &ReducedProjectSubgraphEntry,
    wire_item: &ReducedSubgraphWireItem,
) -> Option<usize> {
    if !wire_item.is_bus_entry {
        return None;
    }

    if let Some(index) = wire_item.connected_bus_subgraph_index {
        if let Some(candidate) = reduced_subgraphs.get(index) {
            if candidate.sheet_instance_path == owner_subgraph.sheet_instance_path
                && !candidate.bus_items.is_empty()
            {
                return Some(index);
            }
        }
    }

    let bus_side = if wire_item.start_is_wire_side {
        wire_item.end
    } else {
        wire_item.start
    };

    reduced_subgraphs
        .iter()
        .enumerate()
        .find_map(|(index, candidate)| {
            (candidate.sheet_instance_path == owner_subgraph.sheet_instance_path
                && !candidate.bus_items.is_empty()
                && candidate.bus_items.iter().any(|bus_item| {
                    point_on_kicad_segment(
                        [f64::from_bits(bus_side.0), f64::from_bits(bus_side.1)],
                        [
                            f64::from_bits(bus_item.start.0),
                            f64::from_bits(bus_item.start.1),
                        ],
                        [
                            f64::from_bits(bus_item.end.0),
                            f64::from_bits(bus_item.end.1),
                        ],
                    )
                }))
            .then_some(index)
        })
}

// upstream: CONNECTION_GRAPH::GetSubgraphForItem bus-entry attached-bus owner or none
// parity_status: partial
// local_kind: local-only-transitional
// divergence: still matches reduced wire geometry and live connection handles instead of final
// `SCH_BUS_WIRE_ENTRY*` / `CONNECTION_SUBGRAPH*` item links, but now prefers the shared live
// attached-bus handle over stale reduced `connected_bus_subgraph_index`
// local_only_reason: reduced bus-entry queries still project attached-bus ownership back out of
// the active live graph while full live item ownership is incomplete
// replaced_by: fuller live `SCH_BUS_WIRE_ENTRY` / `CONNECTION_SUBGRAPH` owner graph
// remove_when: bus-entry queries can resolve attached buses directly from final live item owners
pub(super) fn live_reduced_connected_bus_subgraph_index_for_wire_item(
    graph: &ReducedProjectNetGraph,
    owner_subgraph: &ReducedProjectSubgraphEntry,
    wire_item: &ReducedSubgraphWireItem,
) -> Option<usize> {
    if !wire_item.is_bus_entry {
        return None;
    }

    let indexed_owner_item = graph
        .live_bus_entry_identities
        .wire_owner
        .get(owner_subgraph.sheet_instance_path.as_str())
        .and_then(|by_path| by_path.get(wire_item.schematic_path.as_path()))
        .and_then(|by_point| {
            by_point.get(&(
                wire_item.start,
                wire_item.end,
                wire_item.start_is_wire_side,
            ))
        })
        .and_then(|(position, _source_index, item_index)| {
            graph.live_subgraphs.get(*position).and_then(|owner| {
                owner
                    .borrow()
                    .wire_items
                    .get(*item_index)
                    .cloned()
                    .map(|item| (owner.clone(), item))
            })
        });
    let live_wire_item = if let Some((_owner, item)) = indexed_owner_item {
        item
    } else if !graph.live_bus_entry_identities.wire_owner.is_empty() {
        // The wire-owner index is populated per bus-entry wire item
        // at graph construction with exactly the scan's key fields
        // (this fn only runs for bus-entry items), so a miss on a
        // built index is final; hand-built graphs with an empty
        // index keep the scan below.
        return None;
    } else {
        let live_owner = graph.live_subgraphs.iter().find(|handle| {
            let subgraph = handle.borrow();
            subgraph.sheet_instance_path == owner_subgraph.sheet_instance_path
                && subgraph.wire_items.iter().any(|candidate| {
                    let candidate = candidate.borrow();
                    candidate.schematic_path == wire_item.schematic_path
                        && candidate.start == wire_item.start
                        && candidate.end == wire_item.end
                        && candidate.is_bus_entry == wire_item.is_bus_entry
                        && candidate.start_is_wire_side == wire_item.start_is_wire_side
                })
        })?;
        live_owner
            .borrow()
            .wire_items
            .iter()
            .find(|candidate| {
                let candidate = candidate.borrow();
                candidate.schematic_path == wire_item.schematic_path
                    && candidate.start == wire_item.start
                    && candidate.end == wire_item.end
                    && candidate.is_bus_entry == wire_item.is_bus_entry
                    && candidate.start_is_wire_side == wire_item.start_is_wire_side
            })?
            .clone()
    };
    let connected_bus_connection = live_wire_item
        .borrow()
        .connected_bus_connection_handle
        .clone()?;

    if let Some((_, source_index)) =
        graph
            .live_bus_entry_identities
            .bus_connection_owner
            .get(owner_subgraph.sheet_instance_path.as_str())
            .and_then(|by_ptr| by_ptr.get(&(Rc::as_ptr(&connected_bus_connection) as usize)))
    {
        return Some(*source_index);
    }
    // The bus-connection index is populated per non-empty-bus-items
    // subgraph at graph construction with exactly the scan's
    // conditions, so a miss on a built index is final; hand-built
    // graphs with an empty index keep the scan.
    if !graph.live_bus_entry_identities.bus_connection_owner.is_empty() {
        return None;
    }
    graph.live_subgraphs.iter().find_map(|candidate| {
        let candidate_connection =
            live_reduced_subgraph_effective_driver_connection_from_handle(candidate);
        let candidate = candidate.borrow();
        (candidate.sheet_instance_path == owner_subgraph.sheet_instance_path
            && !candidate.bus_items.is_empty()
            && Rc::ptr_eq(&candidate_connection, &connected_bus_connection))
        .then_some(candidate.source_index)
    })
}

// Upstream parity: reduced local analogue for the attached-bus lookup KiCad reaches through the
// connection graph on the bus-entry ERC/query path. This now prefers the graph-owned projected
// attached-bus subgraph index before falling back to the reduced geometric match, so ERC/export
// callers do not need to know how that owner is recovered. Remaining divergence is the still-
// missing fuller live bus-item / `SCH_CONNECTION` object graph behind this reduced owner query.
pub(crate) fn reduced_project_connected_bus_subgraph_index_for_wire_item(
    graph: &ReducedProjectNetGraph,
    subgraph: &ReducedProjectSubgraphEntry,
    wire_item: &ReducedSubgraphWireItem,
) -> Option<usize> {
    if let Some(index) =
        live_reduced_connected_bus_subgraph_index_for_wire_item(graph, subgraph, wire_item)
    {
        if let Some(candidate_handle) = live_subgraph_handle_by_projection_index(graph, index) {
            let candidate = candidate_handle.borrow();
            if candidate.sheet_instance_path == subgraph.sheet_instance_path
                && !candidate.bus_items.is_empty()
            {
                return Some(index);
            }
        } else if let Some(candidate) = graph.subgraphs.get(index) {
            if candidate.sheet_instance_path == subgraph.sheet_instance_path
                && !candidate.bus_items.is_empty()
            {
                return Some(index);
            }
        }
    }

    if !graph.live_handle_positions.is_empty() {
        // Builder-built graphs populate the live bus-entry indexes in
        // the same construction loop as the handle positions, and the
        // live lookup above is final on them (index misses and a
        // missing connection handle included); hand-built or
        // reduced-only graphs keep the geometric fallback.
        return None;
    }

    reduced_connected_bus_subgraph_index_for_wire_item_in(&graph.subgraphs, subgraph, wire_item)
}

// Upstream parity: reduced local analogue for the bus-entry connected-bus endpoint ownership KiCad
// gets from live `SCH_CONNECTION` / `CONNECTION_SUBGRAPH` item links. This is not a 1:1 item-owner
// query because the Rust graph still projects bus-entry attachments into reduced wire items, but it
// keeps the attached-bus endpoint coverage check inside the shared graph owner instead of making
// ERC scan bus segments independently. Remaining divergence is fuller live bus-entry item
// ownership.
pub(crate) fn reduced_project_wire_item_endpoint_has_connected_bus_owner(
    graph: &ReducedProjectNetGraph,
    subgraph: &ReducedProjectSubgraphEntry,
    wire_item: &ReducedSubgraphWireItem,
    endpoint: PointKey,
) -> bool {
    if !wire_item.is_bus_entry {
        return false;
    }

    let bus_side = if wire_item.start_is_wire_side {
        wire_item.end
    } else {
        wire_item.start
    };

    if endpoint != bus_side {
        return false;
    }

    let endpoint_at = [f64::from_bits(endpoint.0), f64::from_bits(endpoint.1)];

    reduced_project_connected_bus_subgraph_index_for_wire_item(graph, subgraph, wire_item)
        .and_then(|index| graph.subgraphs.get(index))
        .is_some_and(|bus_subgraph| {
            bus_subgraph.bus_items.iter().any(|item| {
                point_on_kicad_segment(
                    endpoint_at,
                    [f64::from_bits(item.start.0), f64::from_bits(item.start.1)],
                    [f64::from_bits(item.end.0), f64::from_bits(item.end.1)],
                )
            })
        })
}

pub(super) fn reduced_subgraph_endpoint_has_owner(
    subgraph: &ReducedProjectSubgraphEntry,
    endpoint: PointKey,
    is_bus: bool,
    current_item: Option<&ReducedSubgraphWireItem>,
) -> bool {
    let endpoint_at = [f64::from_bits(endpoint.0), f64::from_bits(endpoint.1)];
    let endpoint_matches = |point: PointKey| point_key_matches(point, endpoint_at);

    if is_bus {
        subgraph.bus_items.iter().any(|item| {
            if current_item.is_some_and(|current| std::ptr::eq(current, item)) {
                return false;
            }
            !item.is_bus_entry && (endpoint_matches(item.start) || endpoint_matches(item.end))
        }) || subgraph
            .label_links
            .iter()
            .any(|label| endpoint_matches(label.at))
            || subgraph
                .hier_sheet_pins
                .iter()
                .any(|pin| endpoint_matches(pin.at))
            || subgraph
                .hier_ports
                .iter()
                .any(|port| endpoint_matches(port.at))
            || subgraph
                .no_connect_points
                .iter()
                .any(|point| endpoint_matches(point.at))
    } else {
        subgraph
            .base_pins
            .iter()
            .any(|base_pin| endpoint_matches(base_pin.key.at))
            || subgraph.wire_items.iter().any(|item| {
                if current_item.is_some_and(|current| std::ptr::eq(current, item)) {
                    return false;
                }
                if item.is_bus_entry {
                    let wire_side = if item.start_is_wire_side {
                        item.start
                    } else {
                        item.end
                    };
                    endpoint_matches(wire_side)
                } else {
                    endpoint_matches(item.start) || endpoint_matches(item.end)
                }
            })
            || subgraph
                .label_links
                .iter()
                .any(|label| endpoint_matches(label.at))
            || subgraph
                .hier_sheet_pins
                .iter()
                .any(|pin| endpoint_matches(pin.at))
            || subgraph
                .hier_ports
                .iter()
                .any(|port| endpoint_matches(port.at))
            || subgraph
                .no_connect_points
                .iter()
                .map(|point| point.at)
                .any(endpoint_matches)
    }
}

// upstream: CONNECTION_GRAPH::ercCheckDanglingWireEndpoints same-name sibling wire-owner branch or none
// parity_status: partial
// local_kind: local-only-transitional
// divergence: still matches reduced wire geometry instead of final `SCH_LINE` / `SCH_BUS_WIRE_ENTRY`
// item links, but now preserves same-sheet wire-segment owners that upstream reaches through item
// connectivity instead of treating named sibling subgraphs as label/pin-only
// local_only_reason: keeps same-name sibling wire-owner detection on the shared graph owner while
// full live item-owner links are still incomplete
// replaced_by: fuller live `CONNECTION_SUBGRAPH` / `SCH_LINE` / `SCH_BUS_WIRE_ENTRY` owner graph
// remove_when: dangling-endpoint checks can resolve same-name sibling wire owners directly from final
// live item links
pub(super) fn reduced_subgraph_endpoint_has_wire_item_owner(
    subgraph: &ReducedProjectSubgraphEntry,
    endpoint: PointKey,
    is_bus: bool,
) -> bool {
    let endpoint_at = [f64::from_bits(endpoint.0), f64::from_bits(endpoint.1)];

    let items = if is_bus {
        &subgraph.bus_items
    } else {
        &subgraph.wire_items
    };

    items.iter().any(|item| {
        if item.is_bus_entry && !is_bus {
            let wire_side = if item.start_is_wire_side {
                item.start
            } else {
                item.end
            };

            point_key_matches(wire_side, endpoint_at)
        } else if !item.is_bus_entry {
            point_key_matches(item.start, endpoint_at) || point_key_matches(item.end, endpoint_at)
        } else {
            false
        }
    })
}

// upstream: CONNECTION_GRAPH::ercCheckDanglingWireEndpoints same-name neighbor-owner branch or none
// parity_status: partial
// local_kind: local-only-transitional
// divergence: still walks reduced same-name index buckets instead of final live
// `m_net_name_to_subgraphs_map` item owners
// local_only_reason: keeps same-name endpoint-owner checks on the shared reduced graph owner for
// hand-built fallback graphs without projecting a second reduced snapshot vector
// replaced_by: fuller live `CONNECTION_SUBGRAPH` / `SCH_LINE` owner graph
// remove_when: reduced fallback endpoint-owner checks are retired in favor of live graph item links
pub(super) fn reduced_same_sheet_named_neighbor_endpoint_has_owner(
    graph: &ReducedProjectNetGraph,
    subgraph: &ReducedProjectSubgraphEntry,
    endpoint: PointKey,
    is_bus: bool,
) -> bool {
    let driver_connection = reduced_project_effective_driver_connection(subgraph);

    if driver_connection.name.is_empty() {
        return false;
    }

    graph
        .subgraphs_by_name
        .get(&driver_connection.name)
        .into_iter()
        .flat_map(|indexes| indexes.iter())
        .filter_map(|index| graph.subgraphs.get(*index))
        .filter(|neighbor| {
            neighbor.sheet_instance_path == subgraph.sheet_instance_path
                && neighbor.subgraph_code != subgraph.subgraph_code
        })
        .any(|neighbor| {
            reduced_subgraph_endpoint_has_owner(neighbor, endpoint, is_bus, None)
                || reduced_subgraph_endpoint_has_wire_item_owner(neighbor, endpoint, is_bus)
        })
}

#[cfg_attr(not(test), allow(dead_code))]
// upstream: CONNECTION_GRAPH::ercCheckDanglingWireEndpoints endpoint-owner branch or none
// parity_status: partial
// local_kind: local-only-transitional
// divergence: still checks reduced subgraph item payload and same-name reduced neighbors instead
// of live `CONNECTION_SUBGRAPH` item owners
// local_only_reason: keeps endpoint ownership traversal on the shared graph owner instead of
// duplicating subgraph membership scans inside ERC
// replaced_by: fuller live `CONNECTION_SUBGRAPH` / `SCH_LINE` owner graph
// remove_when: ERC can query live wire endpoint owner state directly from graph item links
pub(crate) fn reduced_project_wire_endpoint_has_graph_owner(
    graph: &ReducedProjectNetGraph,
    subgraph: &ReducedProjectSubgraphEntry,
    wire_item: &ReducedSubgraphWireItem,
    endpoint: PointKey,
) -> bool {
    reduced_subgraph_endpoint_has_owner(
        subgraph,
        endpoint,
        !wire_item.is_bus_entry,
        Some(wire_item),
    ) || reduced_project_wire_item_endpoint_has_connected_bus_owner(
        graph, subgraph, wire_item, endpoint,
    ) || reduced_same_sheet_named_neighbor_endpoint_has_owner(
        graph,
        subgraph,
        endpoint,
        !wire_item.is_bus_entry,
    ) || (!wire_item.is_bus_entry
        && reduced_same_sheet_pin_endpoint_has_owner(graph, wire_item, endpoint))
}

// upstream: SCH_LINE::UpdateDanglingState() endpoint ownership is
// screen-level by item type (any PIN_END at the endpoint counts for a
// wire, including PT_NC pins whose connections do not propagate), not
// scoped to the wire's own subgraph.
pub(super) fn reduced_same_sheet_pin_endpoint_has_owner(
    graph: &ReducedProjectNetGraph,
    wire_item: &ReducedSubgraphWireItem,
    endpoint: PointKey,
) -> bool {
    let endpoint_at = [f64::from_bits(endpoint.0), f64::from_bits(endpoint.1)];
    if graph.reduced_base_pin_points.is_empty() && !graph.subgraphs.is_empty() {
        // Hand-built graphs without the cached index: scan.
        return graph.subgraphs.iter().any(|subgraph| {
            subgraph.base_pins.iter().any(|pin| {
                pin.schematic_path == wire_item.schematic_path
                    && point_key_matches(pin.key.at, endpoint_at)
            })
        });
    }
    // Index holds every reduced base pin by schematic path; the
    // per-path epsilon match is identical to the former full scan.
    graph
        .reduced_base_pin_points
        .get(&wire_item.schematic_path)
        .is_some_and(|points| {
            points
                .iter()
                .copied()
                .any(|key| point_key_matches(key, endpoint_at))
        })
}

pub(super) fn live_same_sheet_pin_endpoint_has_owner(
    graph: &ReducedProjectNetGraph,
    wire_item: &LiveReducedSubgraphWireItem,
    endpoint: PointKey,
) -> bool {
    if graph
        .live_base_pin_points
        .get(&wire_item.schematic_path)
        .is_some_and(|points| points.contains(&endpoint))
    {
        return true;
    }
    let endpoint_at = [f64::from_bits(endpoint.0), f64::from_bits(endpoint.1)];
    if graph.live_base_pin_points.is_empty() && !graph.live_subgraphs.is_empty() {
        // Hand-built graphs without the cached index: scan.
        return graph.live_subgraphs.iter().any(|subgraph_handle| {
            subgraph_handle.borrow().base_pins.iter().any(|base_pin| {
                let pin = base_pin.borrow();
                pin.pin.schematic_path == wire_item.schematic_path
                    && point_key_matches(pin.pin.key.at, endpoint_at)
            })
        });
    }
    // Index holds every live base pin by (path, point); the per-path
    // epsilon match over its range is identical to the former full
    // scan of every live handle.
    graph
        .live_base_pin_points
        .get(&wire_item.schematic_path)
        .into_iter()
        .flat_map(|points| points.range(PointKey(0, 0)..=PointKey(u64::MAX, u64::MAX)))
        .any(|key| point_key_matches(*key, endpoint_at))
}

pub(super) fn live_reduced_subgraph_endpoint_has_owner(
    subgraph: &LiveReducedSubgraph,
    endpoint: PointKey,
    is_bus: bool,
    current_item: Option<&LiveReducedSubgraphWireItemHandle>,
) -> bool {
    let endpoint_at = [f64::from_bits(endpoint.0), f64::from_bits(endpoint.1)];
    let endpoint_matches = |point: PointKey| point_key_matches(point, endpoint_at);

    if is_bus {
        subgraph.bus_items.iter().any(|item| {
            if current_item.is_some_and(|current| Rc::ptr_eq(current, item)) {
                return false;
            }
            let item = item.borrow();
            !item.is_bus_entry && (endpoint_matches(item.start) || endpoint_matches(item.end))
        }) || subgraph
            .label_links
            .iter()
            .any(|label| endpoint_matches(label.borrow().at))
            || subgraph
                .hier_sheet_pins
                .iter()
                .any(|pin| endpoint_matches(pin.borrow().at))
            || subgraph
                .hier_ports
                .iter()
                .any(|port| endpoint_matches(port.borrow().at))
            || subgraph
                .no_connect_points
                .iter()
                .any(|point| endpoint_matches(point.at))
    } else {
        subgraph
            .base_pins
            .iter()
            .any(|base_pin| endpoint_matches(base_pin.borrow().pin.key.at))
            || subgraph.wire_items.iter().any(|item| {
                if current_item.is_some_and(|current| Rc::ptr_eq(current, item)) {
                    return false;
                }
                let item = item.borrow();
                if item.is_bus_entry {
                    let wire_side = if item.start_is_wire_side {
                        item.start
                    } else {
                        item.end
                    };
                    endpoint_matches(wire_side)
                } else {
                    endpoint_matches(item.start) || endpoint_matches(item.end)
                }
            })
            || subgraph
                .label_links
                .iter()
                .any(|label| endpoint_matches(label.borrow().at))
            || subgraph
                .hier_sheet_pins
                .iter()
                .any(|pin| endpoint_matches(pin.borrow().at))
            || subgraph
                .hier_ports
                .iter()
                .any(|port| endpoint_matches(port.borrow().at))
            || subgraph
                .no_connect_points
                .iter()
                .map(|point| point.at)
                .any(endpoint_matches)
    }
}

// upstream: CONNECTION_GRAPH::ercCheckDanglingWireEndpoints same-name sibling wire-owner branch or none
// parity_status: partial
// local_kind: local-only-transitional
// divergence: still matches reduced live wire geometry instead of final `SCH_LINE` /
// `SCH_BUS_WIRE_ENTRY` item links, but now preserves same-sheet wire-segment owners that upstream
// reaches through item connectivity instead of treating named sibling subgraphs as label/pin-only
// local_only_reason: keeps same-name sibling wire-owner detection on the active live graph while
// full item-owner links are still incomplete
// replaced_by: fuller live `CONNECTION_SUBGRAPH` / `SCH_LINE` / `SCH_BUS_WIRE_ENTRY` owner graph
// remove_when: dangling-endpoint checks can resolve same-name sibling wire owners directly from final
// live item links
pub(super) fn live_reduced_subgraph_endpoint_has_wire_item_owner(
    subgraph: &LiveReducedSubgraph,
    endpoint: PointKey,
    is_bus: bool,
) -> bool {
    let endpoint_at = [f64::from_bits(endpoint.0), f64::from_bits(endpoint.1)];

    let items = if is_bus {
        &subgraph.bus_items
    } else {
        &subgraph.wire_items
    };

    items.iter().any(|item| {
        let item = item.borrow();

        if item.is_bus_entry && !is_bus {
            let wire_side = if item.start_is_wire_side {
                item.start
            } else {
                item.end
            };

            point_key_matches(wire_side, endpoint_at)
        } else if !item.is_bus_entry {
            point_key_matches(item.start, endpoint_at) || point_key_matches(item.end, endpoint_at)
        } else {
            false
        }
    })
}

// upstream: CONNECTION_GRAPH::ercCheckDanglingWireEndpoints bus-entry connected-bus owner branch or none
// parity_status: partial
// local_kind: local-only-transitional
// divergence: still matches connected-bus ownership through reduced live connection handles
// instead of final bus-item pointers, but now resolves that owner from the effective chosen bus
// connection instead of raw subgraph `driver_connection` snapshots
// local_only_reason: keeps live dangling-owner lookup on the active subgraph graph while final
// bus-item pointer ownership remains reduced
// replaced_by: fuller live `CONNECTION_SUBGRAPH` / `SCH_BUS_WIRE_ENTRY` owner graph
// remove_when: dangling checks can query final live connected-bus item owners directly
pub(super) fn live_reduced_wire_item_endpoint_has_connected_bus_owner(
    graph: &ReducedProjectNetGraph,
    wire_item: &LiveReducedSubgraphWireItem,
    endpoint: PointKey,
) -> bool {
    if !wire_item.is_bus_entry {
        return false;
    }

    let bus_side = if wire_item.start_is_wire_side {
        wire_item.end
    } else {
        wire_item.start
    };

    if endpoint != bus_side {
        return false;
    }

    let Some(connected_bus_connection) = wire_item.connected_bus_connection_handle.as_ref() else {
        return false;
    };
    let endpoint_at = [f64::from_bits(endpoint.0), f64::from_bits(endpoint.1)];

    if !graph.live_bus_connection_owners_by_ptr.is_empty() {
        // Builder-built graphs carry the by-pointer owner index with
        // exactly the scan's first-match winner; hand-built graphs
        // without it keep the scan below.
        return graph
            .live_bus_connection_owners_by_ptr
            .get(&(Rc::as_ptr(connected_bus_connection) as usize))
            .and_then(|(position, _source_index)| graph.live_subgraphs.get(*position))
            .is_some_and(|bus_subgraph| {
                bus_subgraph.borrow().bus_items.iter().any(|item| {
                    let item = item.borrow();
                    point_on_kicad_segment(
                        endpoint_at,
                        [f64::from_bits(item.start.0), f64::from_bits(item.start.1)],
                        [f64::from_bits(item.end.0), f64::from_bits(item.end.1)],
                    )
                })
            });
    }
    graph
        .live_subgraphs
        .iter()
        .find(|candidate| {
            let candidate_connection =
                live_reduced_subgraph_effective_driver_connection_from_handle(candidate);
            Rc::ptr_eq(&candidate_connection, connected_bus_connection)
        })
        .is_some_and(|bus_subgraph| {
            bus_subgraph.borrow().bus_items.iter().any(|item| {
                let item = item.borrow();
                point_on_kicad_segment(
                    endpoint_at,
                    [f64::from_bits(item.start.0), f64::from_bits(item.start.1)],
                    [f64::from_bits(item.end.0), f64::from_bits(item.end.1)],
                )
            })
        })
}

// upstream: CONNECTION_GRAPH::ercCheckDanglingWireEndpoints same-name sibling owner branch or none
// parity_status: partial
// local_kind: local-only-transitional
// divergence: consults the live sheet/name cache and reduced live endpoint payloads instead of
// final `CONNECTION_SUBGRAPH` item-owner links
// local_only_reason: keeps dangling-endpoint sibling ownership checks on the active live graph
// while final endpoint ownership still lives on reduced wire snapshots
// replaced_by: fuller live `CONNECTION_SUBGRAPH` / `SCH_LINE` owner graph
// remove_when: dangling-endpoint checks can resolve same-name sibling owners directly from final
// live item-owner links
pub(super) fn live_same_sheet_named_neighbor_endpoint_has_owner(
    graph: &ReducedProjectNetGraph,
    subgraph_handle: &LiveReducedSubgraphHandle,
    endpoint: PointKey,
    is_bus: bool,
) -> bool {
    let subgraph = subgraph_handle.borrow();
    let name = live_reduced_subgraph_effective_driver_connection(&subgraph)
        .borrow()
        .name
        .clone();
    if name.is_empty() {
        return false;
    }
    let sheet_instance_path = subgraph.sheet_instance_path.clone();
    drop(subgraph);

    live_reduced_subgraphs_by_sheet_and_name(graph)
        .get(sheet_instance_path.as_str())
        .and_then(|by_name| by_name.get(name.as_str()))
        .iter()
        .flat_map(|handles| handles.iter())
        .filter(|neighbor| !Rc::ptr_eq(neighbor, subgraph_handle))
        .any(|neighbor| {
            let neighbor = neighbor.borrow();
            live_reduced_subgraph_endpoint_has_owner(&neighbor, endpoint, is_bus, None)
                || live_reduced_subgraph_endpoint_has_wire_item_owner(&neighbor, endpoint, is_bus)
        })
}

// upstream: CONNECTION_GRAPH::ercCheckDanglingWireEndpoints endpoint-owner branch or none
// parity_status: partial
// local_kind: local-only-transitional
// divergence: still checks reduced live item payload and same-name live neighbors instead of final
// `CONNECTION_SUBGRAPH` item owners
// local_only_reason: moves endpoint ownership traversal onto the active live subgraph owner while
// final `SCH_LINE` item ownership is still reduced
// replaced_by: fuller live `CONNECTION_SUBGRAPH` / `SCH_LINE` owner graph
// remove_when: ERC can query final live wire endpoint owner state directly from graph item links
pub(super) fn live_reduced_wire_endpoint_has_graph_owner(
    graph: &ReducedProjectNetGraph,
    subgraph_handle: &LiveReducedSubgraphHandle,
    wire_item_handle: &LiveReducedSubgraphWireItemHandle,
    endpoint: PointKey,
) -> bool {
    let wire_item = wire_item_handle.borrow();
    live_reduced_subgraph_endpoint_has_owner(
        &subgraph_handle.borrow(),
        endpoint,
        wire_item.is_bus,
        Some(wire_item_handle),
    ) || live_reduced_wire_item_endpoint_has_connected_bus_owner(graph, &wire_item, endpoint) || live_same_sheet_named_neighbor_endpoint_has_owner(
        graph,
        subgraph_handle,
        endpoint,
        wire_item.is_bus,
    ) || (!wire_item.is_bus && live_same_sheet_pin_endpoint_has_owner(graph, &wire_item, endpoint))
}

// upstream: SCH_BUS_WIRE_ENTRY::UpdateDanglingState()
// parity_status: partial
// local_kind: local-only-transitional
// divergence: scans reduced live wire and bus segments instead of the native screen endpoint list
// and uses projected coordinates
// local_only_reason: reproduces the entry's two-end wire/bus state transition in the shared graph
// replaced_by: native SCH_BUS_WIRE_ENTRY dangling flags on live connection items
// remove_when: ERC reads entry dangling state from the authoritative graph item owner
pub(super) fn live_bus_wire_entry_dangling_states(
    graph: &ReducedProjectNetGraph,
    entry: &LiveReducedSubgraphWireItem,
) -> [bool; 2] {
    let endpoints = [entry.start, entry.end];
    let mut has_wire = [false; 2];
    let mut has_bus = [false; 2];

    if !graph.live_wire_items_by_path.is_empty() || !graph.live_bus_items_by_path.is_empty() {
        // Builder-built graphs carry per-path wire/bus item indexes
        // with exactly the scan's filtered items; hand-built graphs
        // without them keep the scan below.
        if let Some(items) = graph.live_wire_items_by_path.get(&entry.schematic_path) {
            for (start, end) in items {
                for (endpoint_index, endpoint) in endpoints.iter().enumerate() {
                    has_wire[endpoint_index] |= *endpoint == *start || *endpoint == *end;
                }
            }
        }
        if let Some(items) = graph.live_bus_items_by_path.get(&entry.schematic_path) {
            for (start, end) in items {
                for (endpoint_index, endpoint) in endpoints.iter().enumerate() {
                    let at = [f64::from_bits(endpoint.0), f64::from_bits(endpoint.1)];
                    let start_at = [f64::from_bits(start.0), f64::from_bits(start.1)];
                    let end_at = [f64::from_bits(end.0), f64::from_bits(end.1)];
                    has_bus[endpoint_index] |= point_on_kicad_segment(at, start_at, end_at);
                }
            }
        }
    } else {
        for subgraph_handle in &graph.live_subgraphs {
        let subgraph = subgraph_handle.borrow();
        for item_handle in &subgraph.wire_items {
            let item = item_handle.borrow();
            if item.is_bus_entry || item.schematic_path != entry.schematic_path {
                continue;
            }

            for (endpoint_index, endpoint) in endpoints.iter().enumerate() {
                has_wire[endpoint_index] |= *endpoint == item.start || *endpoint == item.end;
            }
        }

        for item_handle in &subgraph.bus_items {
            let item = item_handle.borrow();
            if item.is_bus_entry || item.schematic_path != entry.schematic_path {
                continue;
            }

            for (endpoint_index, endpoint) in endpoints.iter().enumerate() {
                let at = [f64::from_bits(endpoint.0), f64::from_bits(endpoint.1)];
                let start = [f64::from_bits(item.start.0), f64::from_bits(item.start.1)];
                let end = [f64::from_bits(item.end.0), f64::from_bits(item.end.1)];
                has_bus[endpoint_index] |= point_on_kicad_segment(at, start, end);
            }
        }
        }
    }

    if (has_wire[0] && has_bus[1]) || (has_wire[1] && has_bus[0]) {
        [false, false]
    } else if has_wire[0] || has_bus[0] {
        [false, true]
    } else if has_wire[1] || has_bus[1] {
        [true, false]
    } else {
        [true, true]
    }
}

#[cfg_attr(not(test), allow(dead_code))]
// upstream: CONNECTION_GRAPH::ercCheckBusToBusEntryConflicts non-bus-owner branch or none
// parity_status: partial
// local_kind: local-only-transitional
// divergence: still checks reduced subgraph item payload instead of live `CONNECTION_SUBGRAPH`
// item owners
// local_only_reason: keeps bus-entry non-bus owner classification on the shared graph owner
// instead of duplicating reduced member scans inside ERC
// replaced_by: fuller live `CONNECTION_SUBGRAPH` / bus-entry owner graph
// remove_when: ERC can query live bus-entry owner state directly from graph item links
pub(crate) fn reduced_project_subgraph_has_non_bus_entry_owner(
    subgraph: &ReducedProjectSubgraphEntry,
) -> bool {
    subgraph.wire_items.iter().any(|item| !item.is_bus_entry)
        || !subgraph.base_pins.is_empty()
        || !subgraph.no_connect_points.is_empty()
        || subgraph
            .label_links
            .iter()
            .any(|label| label.connection.connection_type == ReducedProjectConnectionType::Net)
        || subgraph
            .hier_sheet_pins
            .iter()
            .any(|pin| pin.connection.connection_type == ReducedProjectConnectionType::Net)
        || subgraph
            .hier_ports
            .iter()
            .any(|port| port.connection.connection_type == ReducedProjectConnectionType::Net)
}

#[cfg_attr(not(test), allow(dead_code))]
pub(crate) struct ReducedProjectBusToNetConflict {
    pub(crate) diagnostic_path: Option<std::path::PathBuf>,
    pub(crate) at: PointKey,
}

#[derive(Debug)]
#[cfg_attr(not(test), allow(dead_code))]
pub(crate) struct ReducedProjectBusToBusConflict {
    pub(crate) label_at: [f64; 2],
    pub(crate) diagnostic_path: Option<std::path::PathBuf>,
}

#[cfg_attr(not(test), allow(dead_code))]
pub(crate) struct ReducedProjectBusEntryConflictCandidate {
    pub(crate) sheet_instance_path: String,
    pub(crate) bus_entry_path: std::path::PathBuf,
    pub(crate) entry_at: [f64; 2],
    pub(crate) bus_name: String,
    pub(crate) bus_members: Vec<String>,
    pub(crate) test_names: Vec<String>,
    pub(crate) fallback_net_name: String,
    pub(crate) suppress_conflict: bool,
}

#[cfg_attr(not(test), allow(dead_code))]
pub(crate) struct ReducedProjectBusEntryConflict {
    pub(crate) bus_entry_path: std::path::PathBuf,
    pub(crate) entry_at: [f64; 2],
    pub(crate) bus_name: String,
    pub(crate) net_name: String,
}

#[cfg_attr(not(test), allow(dead_code))]
pub(crate) struct ReducedProjectDriverConflict {
    pub(crate) primary_name: String,
    pub(crate) secondary_name: String,
    pub(crate) primary_global_power_pin: bool,
    pub(crate) secondary_global_power_pin: bool,
    pub(crate) diagnostic_path: Option<std::path::PathBuf>,
    pub(crate) secondary_at: Option<PointKey>,
    pub(crate) secondary_identity: String,
    pub(crate) subgraph_rank: usize,
}

#[cfg_attr(not(test), allow(dead_code))]
pub(crate) struct ReducedProjectFloatingWire {
    pub(crate) diagnostic_path: Option<std::path::PathBuf>,
    pub(crate) at: PointKey,
    pub(crate) identity: String,
    pub(crate) subgraph_rank: usize,
}

#[cfg_attr(not(test), allow(dead_code))]
pub(crate) struct ReducedProjectDanglingWireEndpoint {
    pub(crate) is_bus_entry: bool,
    pub(crate) diagnostic_path: std::path::PathBuf,
    pub(crate) at: PointKey,
    pub(crate) identity: String,
    pub(crate) subgraph_rank: usize,
}

#[cfg_attr(not(test), allow(dead_code))]
pub(crate) struct ReducedProjectLabelMultipleWires {
    pub(crate) at: PointKey,
    pub(crate) diagnostic_path: std::path::PathBuf,
}

#[cfg_attr(not(test), allow(dead_code))]
pub(crate) struct ReducedProjectLabelConnectivitySubgraph {
    pub(crate) diagnostic_path: std::path::PathBuf,
    pub(crate) all_pins: usize,
    pub(crate) local_pins: usize,
    pub(crate) has_no_connect: bool,
    #[allow(dead_code)]
    pub(crate) has_multiple_drivers: bool,
    pub(crate) has_local_hierarchy: bool,
    pub(crate) has_bus_member_hierarchy_route: bool,
    // upstream: ercCheckLabels returns before any label reporting when
    //   the subgraph driver connection IsBus() (BUS or BUS_GROUP —
    //   e.g. an unresolved "${param}" hier label parses as a bus group)
    pub(crate) driver_is_bus: bool,
    pub(crate) label_links: Vec<ReducedLabelLink>,
    pub(crate) subgraph_rank: usize,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ReducedProjectLabelConnectivityDiagnosticKind {
    NotConnected,
    SinglePin,
}

#[cfg_attr(not(test), allow(dead_code))]
pub(crate) struct ReducedProjectLabelConnectivityDiagnostic {
    pub(crate) kind: ReducedProjectLabelConnectivityDiagnosticKind,
    pub(crate) diagnostic_path: std::path::PathBuf,
    pub(crate) at: PointKey,
    pub(crate) identity: String,
    pub(crate) subgraph_rank: usize,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
#[cfg_attr(not(test), allow(dead_code))]
pub(crate) struct ReducedProjectLabelNameCaches {
    pub(crate) global_names: BTreeSet<String>,
    pub(crate) local_names_by_sheet: BTreeMap<String, BTreeSet<String>>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
#[cfg_attr(not(test), allow(dead_code))]
pub(crate) struct ReducedProjectNamedLabelEntry {
    pub(crate) kind: LabelKind,
    pub(crate) sheet_instance_path: String,
    pub(crate) local_name: String,
    pub(crate) schematic_path: std::path::PathBuf,
    pub(crate) at: PointKey,
    pub(crate) label_uuid: Option<String>,
    pub(crate) net_name: String,
    pub(crate) source_item_index: usize,
    pub(crate) subgraph_seq: usize,
}

#[cfg_attr(not(test), allow(dead_code))]
pub(crate) struct ReducedProjectSingleGlobalLabel {
    pub(crate) local_name: String,
    pub(crate) schematic_path: std::path::PathBuf,
    pub(crate) at: PointKey,
    pub(crate) label_uuid: Option<String>,
}

#[cfg_attr(not(test), allow(dead_code))]
pub(crate) struct ReducedProjectSameLocalGlobalLabelConflict {
    pub(crate) diagnostic_path: std::path::PathBuf,
    // upstream: marker at the (first) global label's position
    pub(crate) at: PointKey,
    pub(crate) global_label_uuid: Option<String>,
    pub(crate) local_name: String,
}

#[cfg_attr(not(test), allow(dead_code))]
pub(crate) enum ReducedProjectHierarchicalSheetEvent {
    RootHierLabel {
        name: String,
        diagnostic_path: std::path::PathBuf,
        at: PointKey,
    },
    DanglingSheetPin {
        name: String,
        diagnostic_path: std::path::PathBuf,
        at: PointKey,
    },
    MissingChildLabel {
        name: String,
        diagnostic_path: std::path::PathBuf,
        at: PointKey,
    },
    MissingParentPin {
        name: String,
        diagnostic_path: std::path::PathBuf,
        at: PointKey,
    },
}

#[cfg_attr(not(test), allow(dead_code))]
pub(crate) struct ReducedProjectBusToNetConflictEvent {
    pub(crate) diagnostic_path: Option<std::path::PathBuf>,
    pub(crate) at: PointKey,
}

#[cfg_attr(not(test), allow(dead_code))]
pub(crate) enum ReducedProjectNoConnectMarkerOutcome {
    Dangling { diagnostic_path: std::path::PathBuf },
    Connected { diagnostic_path: std::path::PathBuf },
}

#[cfg_attr(not(test), allow(dead_code))]
pub(crate) struct ReducedProjectPinNotConnectedCandidate {
    pub(crate) pin_schematic_path: std::path::PathBuf,
    pub(crate) pin_at: PointKey,
    pub(crate) pin_identity: String,
    pub(crate) subgraph_rank: usize,
}

#[cfg_attr(not(test), allow(dead_code))]
pub(crate) enum ReducedProjectNoConnectEvent {
    MarkerDangling { diagnostic_path: std::path::PathBuf },
    MarkerConnected { diagnostic_path: std::path::PathBuf },
    PinNotConnected {
        diagnostic_path: std::path::PathBuf,
        pin_at: PointKey,
        pin_identity: String,
        subgraph_rank: usize,
    },
}

#[cfg_attr(not(test), allow(dead_code))]
// upstream: CONNECTION_GRAPH::ercCheckBusToNetConflicts bus/net item classification branch or none
// parity_status: partial
// local_kind: local-only-transitional
// divergence: still classifies reduced subgraph item payload instead of live `CONNECTION_SUBGRAPH`
// item owners
// local_only_reason: keeps bus-vs-net ownership classification on the shared graph owner instead
// of duplicating reduced label/sheet-pin/port membership scans inside ERC
// replaced_by: fuller live `CONNECTION_SUBGRAPH` owner graph
// remove_when: ERC can query live subgraph bus/net item classification directly
pub(crate) fn reduced_project_subgraph_bus_to_net_conflict(
    subgraph: &ReducedProjectSubgraphEntry,
) -> Option<ReducedProjectBusToNetConflict> {
    if subgraph.wire_items.iter().any(|item| item.is_bus_entry) {
        return None;
    }

    let mut has_bus_item = !subgraph.bus_items.is_empty();
    let mut has_net_item = !subgraph.wire_items.is_empty();
    // upstream: marker at the first net item (m_items order)
    let mut net_at = subgraph.wire_items.first().map(|item| item.start);
    let mut diagnostic_path = subgraph
        .wire_items
        .first()
        .map(|item| item.schematic_path.clone())
        .or_else(|| {
            subgraph
                .bus_items
                .first()
                .map(|item| item.schematic_path.clone())
        });

    for label in &subgraph.label_links {
        if label.kind == LabelKind::Directive {
            continue;
        }

        if reduced_connection_is_bus(label.connection.connection_type) {
            has_bus_item = true;
        } else {
            has_net_item = true;
            if net_at.is_none() {
                net_at = Some(label.at);
            }
            diagnostic_path.get_or_insert_with(|| label.schematic_path.clone());
        }
    }

    for pin in &subgraph.hier_sheet_pins {
        if reduced_connection_is_bus(pin.connection.connection_type) {
            has_bus_item = true;
        } else {
            has_net_item = true;
            if net_at.is_none() {
                net_at = Some(pin.at);
            }
            diagnostic_path.get_or_insert_with(|| pin.schematic_path.clone());
        }
    }

    for port in &subgraph.hier_ports {
        if reduced_connection_is_bus(port.connection.connection_type) {
            has_bus_item = true;
        } else {
            has_net_item = true;
            if net_at.is_none() {
                net_at = Some(port.at);
            }
            diagnostic_path.get_or_insert_with(|| port.schematic_path.clone());
        }
    }

    (has_bus_item && has_net_item).then_some(ReducedProjectBusToNetConflict {
        diagnostic_path,
        at: net_at.unwrap_or(PointKey(0, 0)),
    })
}

// upstream: CONNECTION_GRAPH::ercCheckBusToNetConflicts bus/net item classification branch or none
// parity_status: partial
// local_kind: local-only-transitional
// divergence: still classifies reduced live owner payload instead of final `CONNECTION_SUBGRAPH`
// item pointers
// local_only_reason: moves the exercised bus-vs-net ERC classification from projected snapshots
// onto the active shared live subgraph owner
// replaced_by: fuller live `CONNECTION_SUBGRAPH` owner graph
// remove_when: ERC can query final live subgraph bus/net item classification directly
pub(super) fn live_reduced_subgraph_bus_to_net_conflict(
    handle: &LiveReducedSubgraphHandle,
) -> Option<ReducedProjectBusToNetConflict> {
    let subgraph = handle.borrow();

    if subgraph
        .wire_items
        .iter()
        .any(|item| item.borrow().is_bus_entry)
    {
        return None;
    }

    let mut has_bus_item = !subgraph.bus_items.is_empty();
    let mut has_net_item = !subgraph.wire_items.is_empty();
    let mut net_at = subgraph
        .wire_items
        .first()
        .map(|item| item.borrow().start);
    let mut diagnostic_path = subgraph
        .wire_items
        .first()
        .map(|item| item.borrow().schematic_path.clone())
        .or_else(|| {
            subgraph
                .bus_items
                .first()
                .map(|item| item.borrow().schematic_path.clone())
        });

    for label in &subgraph.label_links {
        let label = label.borrow();
        if label.kind == LabelKind::Directive {
            continue;
        }

        if reduced_connection_is_bus(label.connection.borrow().connection_type) {
            has_bus_item = true;
        } else {
            has_net_item = true;
            if net_at.is_none() {
                net_at = Some(label.at);
            }
            diagnostic_path.get_or_insert_with(|| label.schematic_path.clone());
        }
    }

    for pin in &subgraph.hier_sheet_pins {
        let pin = pin.borrow();
        if reduced_connection_is_bus(pin.connection.borrow().connection_type) {
            has_bus_item = true;
        } else {
            has_net_item = true;
            if net_at.is_none() {
                net_at = Some(pin.at);
            }
            diagnostic_path.get_or_insert_with(|| pin.schematic_path.clone());
        }
    }

    for port in &subgraph.hier_ports {
        let port = port.borrow();
        if reduced_connection_is_bus(port.connection.borrow().connection_type) {
            has_bus_item = true;
        } else {
            has_net_item = true;
            if net_at.is_none() {
                net_at = Some(port.at);
            }
            diagnostic_path.get_or_insert_with(|| port.schematic_path.clone());
        }
    }

    (has_bus_item && has_net_item).then_some(ReducedProjectBusToNetConflict {
        diagnostic_path,
        at: net_at.unwrap_or(PointKey(0, 0)),
    })
}

#[cfg_attr(not(test), allow(dead_code))]
// upstream: CONNECTION_GRAPH::ercCheckBusToBusConflicts label/port member comparison branch or none
// parity_status: partial
// local_kind: local-only-transitional
// divergence: still compares reduced connection member local names instead of live
// `SCH_CONNECTION` member pointers and `CONNECTION_SUBGRAPH::m_items`
// local_only_reason: keeps bus label/port owner selection on the shared graph owner instead of
// duplicating reduced subgraph member scans inside ERC
// replaced_by: fuller live `CONNECTION_SUBGRAPH` / `SCH_CONNECTION` owner graph
// remove_when: ERC can query live bus-to-bus conflict state directly from graph item links
pub(crate) fn reduced_project_subgraph_bus_to_bus_conflict(
    subgraph: &ReducedProjectSubgraphEntry,
) -> Option<ReducedProjectBusToBusConflict> {
    let label_members = subgraph.label_links.iter().find_map(|label| {
        (matches!(label.kind, LabelKind::Global)
            && reduced_connection_is_bus(label.connection.connection_type))
        .then_some(
            label
                .connection
                .members
                .iter()
                .flat_map(reduced_bus_member_match_names)
                .collect::<Vec<_>>(),
        )
    })?;

    let port_members = subgraph
        .hier_sheet_pins
        .iter()
        .map(|pin| &pin.connection)
        .chain(subgraph.hier_ports.iter().map(|port| &port.connection))
        .find(|connection| reduced_connection_is_bus(connection.connection_type))
        .map(|connection| {
            connection
                .members
                .iter()
                .flat_map(reduced_bus_member_match_names)
                .collect::<Vec<_>>()
        })?;

    let mut diagnostic_path = None::<std::path::PathBuf>;
    let label_at = subgraph.label_links.iter().find_map(|label| {
        (reduced_connection_is_bus(label.connection.connection_type)
            && matches!(label.kind, LabelKind::Global))
        .then(|| {
            diagnostic_path.get_or_insert_with(|| label.schematic_path.clone());
            [f64::from_bits(label.at.0), f64::from_bits(label.at.1)]
        })
    })?;

    let has_match = label_members
        .iter()
        .any(|member| port_members.iter().any(|test| test == member));

    (!has_match).then_some(ReducedProjectBusToBusConflict {
        label_at,
        diagnostic_path,
    })
}

// upstream: CONNECTION_GRAPH::ercCheckBusToBusConflicts label/port member comparison branch or none
// parity_status: partial
// local_kind: local-only-transitional
// divergence: still compares reduced live bus-member local names instead of final
// `SCH_CONNECTION` member pointers
// local_only_reason: moves exercised bus-to-bus member comparison onto the active live subgraph
// owner while the final `SCH_CONNECTION` member tree is still reduced
// replaced_by: fuller live `CONNECTION_SUBGRAPH` / `SCH_CONNECTION` owner graph
// remove_when: ERC can query final live bus-to-bus conflict state directly from graph item links
pub(super) fn live_reduced_subgraph_bus_to_bus_conflict(
    handle: &LiveReducedSubgraphHandle,
) -> Option<ReducedProjectBusToBusConflict> {
    let subgraph = handle.borrow();

    let label_members = subgraph.label_links.iter().find_map(|label| {
        let label = label.borrow();
        let connection = label.connection.borrow();
        (matches!(label.kind, LabelKind::Global)
            && reduced_connection_is_bus(connection.connection_type))
        .then(|| {
            connection
                .members
                .iter()
                .flat_map(reduced_bus_member_match_names_from_live)
                .collect::<Vec<_>>()
        })
    })?;

    let port_members = subgraph
        .hier_sheet_pins
        .iter()
        .filter_map(|pin| {
            let pin = pin.borrow();
            let connection = pin.connection.borrow();
            reduced_connection_is_bus(connection.connection_type).then(|| {
                connection
                    .members
                    .iter()
                    .flat_map(reduced_bus_member_match_names_from_live)
                    .collect::<Vec<_>>()
            })
        })
        .chain(subgraph.hier_ports.iter().filter_map(|port| {
            let port = port.borrow();
            let connection = port.connection.borrow();
            reduced_connection_is_bus(connection.connection_type).then(|| {
                connection
                    .members
                    .iter()
                    .flat_map(reduced_bus_member_match_names_from_live)
                    .collect::<Vec<_>>()
            })
        }))
        .next()?;

    let mut diagnostic_path = None::<std::path::PathBuf>;
    let label_at = subgraph.label_links.iter().find_map(|label| {
        let label = label.borrow();
        (reduced_connection_is_bus(label.connection.borrow().connection_type)
            && matches!(label.kind, LabelKind::Global))
        .then(|| {
            diagnostic_path.get_or_insert_with(|| label.schematic_path.clone());
            [f64::from_bits(label.at.0), f64::from_bits(label.at.1)]
        })
    })?;

    let has_match = label_members
        .iter()
        .any(|member| port_members.iter().any(|test| test == member));

    (!has_match).then_some(ReducedProjectBusToBusConflict {
        label_at,
        diagnostic_path,
    })
}

#[cfg_attr(not(test), allow(dead_code))]
// upstream: CONNECTION_GRAPH::ercCheckBusToBusEntryConflicts bus-entry candidate setup branch or none
// parity_status: partial
// local_kind: local-only-transitional
// divergence: still derives reduced bus-entry candidate names from reduced driver/link payloads
// instead of live `SCH_BUS_WIRE_ENTRY::m_connected_bus_item` plus `SCH_CONNECTION` members, but
// now seeds all reduced driver names into the exercised `test_names` set like upstream instead of
// only the first non-bus candidate
// local_only_reason: keeps bus-entry owner selection, connected-bus lookup, member filtering, and
// priority suppression on the shared graph owner instead of duplicating subgraph scans inside ERC
// replaced_by: fuller live `CONNECTION_SUBGRAPH` / `SCH_CONNECTION` / bus-entry owner graph
// remove_when: ERC can query live bus-entry conflict candidates directly from graph item links
pub(crate) fn reduced_project_subgraph_bus_entry_conflict_candidate(
    graph: &ReducedProjectNetGraph,
    subgraph: &ReducedProjectSubgraphEntry,
) -> Option<ReducedProjectBusEntryConflictCandidate> {
    let bus_entry = subgraph.wire_items.iter().find(|item| item.is_bus_entry)?;

    if !reduced_project_subgraph_has_non_bus_entry_owner(subgraph) {
        return None;
    }

    let entry_at = if bus_entry.start_is_wire_side {
        [
            f64::from_bits(bus_entry.end.0),
            f64::from_bits(bus_entry.end.1),
        ]
    } else {
        [
            f64::from_bits(bus_entry.start.0),
            f64::from_bits(bus_entry.start.1),
        ]
    };

    let connected_bus_index =
        reduced_project_connected_bus_subgraph_index_for_wire_item(graph, subgraph, bus_entry);
    let bus_connection = connected_bus_index
        .and_then(|index| live_subgraph_handle_by_projection_index(graph, index))
        .map(|handle| {
            live_reduced_subgraph_effective_driver_connection_from_handle(&handle)
                .borrow()
                .snapshot()
        })
        .or_else(|| {
            connected_bus_index
                .and_then(|index| graph.subgraphs.get(index))
                .map(|candidate| {
                    reduced_project_effective_driver_connection(candidate).clone()
                })
        })
        .unwrap_or_else(|| reduced_project_effective_driver_connection(subgraph).clone());

    if !reduced_connection_is_bus(bus_connection.connection_type) {
        return None;
    }

    let bus_name = bus_connection.local_name.clone();
    let bus_members = reduced_bus_member_full_local_names(&bus_connection.members);

    if bus_members.is_empty() {
        return None;
    }

    let mut test_names = Vec::new();

    for driver_name in subgraph
        .drivers
        .iter()
        .map(reduced_project_strong_driver_full_name)
        .filter(|name| {
            !name.is_empty()
                && *name != bus_connection.full_local_name
                && *name != bus_connection.local_name
        })
    {
        test_names.push(driver_name.to_string());
    }

    let driver_connection = reduced_project_effective_driver_connection(subgraph);

    if driver_connection.connection_type == ReducedProjectConnectionType::Net
        && !driver_connection.full_local_name.is_empty()
        && !bus_members
            .iter()
            .any(|member| member == &driver_connection.full_local_name)
        && !test_names
            .iter()
            .any(|existing| existing == &driver_connection.full_local_name)
    {
        test_names.push(driver_connection.full_local_name.clone());
    }

    for connection in subgraph
        .label_links
        .iter()
        .map(|link| &link.connection)
        .chain(subgraph.hier_sheet_pins.iter().map(|pin| &pin.connection))
        .chain(subgraph.hier_ports.iter().map(|port| &port.connection))
        .filter(|connection| connection.connection_type == ReducedProjectConnectionType::Net)
    {
        if !test_names
            .iter()
            .any(|existing| existing == &connection.full_local_name)
            && !bus_members
                .iter()
                .any(|member| member == &connection.full_local_name)
        {
            test_names.push(connection.full_local_name.clone());
        }
    }

    for base_pin in &subgraph.base_pins {
        let connection = &base_pin.driver_connection;
        if connection.connection_type == ReducedProjectConnectionType::Net
            && !connection.full_local_name.is_empty()
            && !test_names
                .iter()
                .any(|existing| existing == &connection.full_local_name)
            && !bus_members
                .iter()
                .any(|member| member == &connection.full_local_name)
            && connection.full_local_name != bus_connection.full_local_name
            && connection.local_name != bus_connection.local_name
        {
            test_names.push(connection.full_local_name.clone());
        }
    }

    if test_names.is_empty() {
        test_names.extend(
            subgraph
                .drivers
                .iter()
                .map(reduced_project_strong_driver_full_name)
                .map(str::to_string)
                .filter(|name| {
                    !bus_members.iter().any(|member| member == name)
                        && name != &bus_connection.full_local_name
                        && name != &bus_connection.local_name
                }),
        );
    }

    let fallback_net_name = if !driver_connection.full_local_name.is_empty() {
        driver_connection.full_local_name.clone()
    } else {
        driver_connection.name.clone()
    };

    if test_names.is_empty() && !driver_connection.full_local_name.is_empty() {
        test_names.push(driver_connection.full_local_name.clone());
    }

    let suppress_conflict = reduced_project_subgraph_non_bus_driver_priority(subgraph)
        .is_some_and(|priority| priority >= 6);

    test_names.sort();
    test_names.dedup();

    Some(ReducedProjectBusEntryConflictCandidate {
        sheet_instance_path: subgraph.sheet_instance_path.clone(),
        bus_entry_path: bus_entry.schematic_path.clone(),
        entry_at,
        bus_name,
        bus_members,
        test_names,
        fallback_net_name,
        suppress_conflict,
    })
}

// upstream: CONNECTION_GRAPH::ercCheckBusToBusEntryConflicts bus-entry non-owner filter or none
// parity_status: partial
// local_kind: local-only-transitional
// divergence: still classifies reduced live item buckets instead of final
// `CONNECTION_SUBGRAPH::m_items`
// local_only_reason: keeps bus-entry-only suppression on the active live subgraph owner while
// final `SCH_BUS_WIRE_ENTRY` item ownership is still reduced
// replaced_by: fuller live `CONNECTION_SUBGRAPH` / bus-entry item owner graph
// remove_when: ERC can query final live bus-entry owner classification directly from graph items
pub(super) fn live_reduced_subgraph_has_non_bus_entry_owner(subgraph: &LiveReducedSubgraph) -> bool {
    subgraph
        .wire_items
        .iter()
        .any(|item| !item.borrow().is_bus_entry)
        || !subgraph.base_pins.is_empty()
        || !subgraph.no_connect_points.is_empty()
        || subgraph.label_links.iter().any(|label| {
            label.borrow().connection.borrow().connection_type == ReducedProjectConnectionType::Net
        })
        || subgraph.hier_sheet_pins.iter().any(|pin| {
            pin.borrow().connection.borrow().connection_type == ReducedProjectConnectionType::Net
        })
        || subgraph.hier_ports.iter().any(|port| {
            port.borrow().connection.borrow().connection_type == ReducedProjectConnectionType::Net
        })
}

// upstream: CONNECTION_SUBGRAPH::GetDriverPriority / bus-entry conflict suppression branch or none
// parity_status: partial
// local_kind: local-only-transitional
// divergence: still reads reduced live driver owners instead of final driver item pointers, but
// now keys suppression only from the chosen driver like upstream instead of falling back to other
// non-bus drivers on the subgraph
// local_only_reason: keeps bus-entry conflict suppression on the active live subgraph owner while
// final driver item ownership is still reduced
// replaced_by: fuller live `CONNECTION_SUBGRAPH` driver owner graph
// remove_when: ERC can query final live non-bus driver priority directly from subgraph drivers
pub(super) fn live_reduced_subgraph_non_bus_driver_priority(subgraph: &LiveReducedSubgraph) -> Option<i32> {
    live_reduced_subgraph_primary_driver(subgraph).and_then(|driver| {
        let driver = driver.borrow();
        (!matches!(
            driver.connection_handle().borrow().connection_type,
            ReducedProjectConnectionType::Bus | ReducedProjectConnectionType::BusGroup
        ))
        .then(|| driver.priority())
    })
}

// upstream: CONNECTION_GRAPH::ercCheckBusToBusEntryConflicts bus-entry candidate setup branch or none
// parity_status: partial
// local_kind: local-only-transitional
// divergence: still derives candidate names from reduced live driver/link payloads instead of final
// `SCH_BUS_WIRE_ENTRY::m_connected_bus_item` plus `SCH_CONNECTION` members, but now also reads the
// net-side fallback name from the effective chosen live connection instead of stale raw subgraph
// `driver_connection`
// local_only_reason: moves bus-entry owner selection, connected-bus lookup, member filtering, and
// priority suppression onto the active live subgraph owner
// replaced_by: fuller live `CONNECTION_SUBGRAPH` / `SCH_CONNECTION` / bus-entry owner graph
// remove_when: ERC can query final live bus-entry conflict candidates directly from graph item links
pub(super) fn live_reduced_subgraph_bus_entry_conflict_candidate(
    subgraph_handle: &LiveReducedSubgraphHandle,
) -> Option<ReducedProjectBusEntryConflictCandidate> {
    let subgraph = subgraph_handle.borrow();
    let bus_entry = subgraph
        .wire_items
        .iter()
        .find(|item| item.borrow().is_bus_entry)?
        .borrow();
    let bus_entry_connection = bus_entry.connection.borrow();

    if !live_reduced_subgraph_has_non_bus_entry_owner(&subgraph) {
        return None;
    }

    let entry_at = if bus_entry.start_is_wire_side {
        [
            f64::from_bits(bus_entry.end.0),
            f64::from_bits(bus_entry.end.1),
        ]
    } else {
        [
            f64::from_bits(bus_entry.start.0),
            f64::from_bits(bus_entry.start.1),
        ]
    };

    let bus_connection_handle = bus_entry
        .connected_bus_connection_handle
        .clone()
        .unwrap_or_else(|| live_reduced_subgraph_effective_driver_connection(&subgraph));
    let bus_connection = bus_connection_handle.borrow();

    if !reduced_connection_is_bus(bus_connection.connection_type) {
        return None;
    }

    let bus_name = bus_connection.local_name.clone();
    let bus_full_local_name = bus_connection.full_local_name.clone();
    let bus_local_name = bus_connection.local_name.clone();
    // KiCad checks the scalar members of vectors nested in a bus group.
    let bus_members = live_bus_member_full_local_names(&bus_connection.members);

    if bus_members.is_empty() {
        return None;
    }

    let mut test_names = Vec::new();

    if !bus_entry_connection.full_local_name.is_empty()
        && bus_entry_connection.full_local_name != bus_full_local_name
        && bus_entry_connection.local_name != bus_local_name
    {
        test_names.push(bus_entry_connection.full_local_name.clone());
    }

    for driver_name in subgraph.drivers.iter().filter_map(|driver| {
        let driver = driver.borrow();
        let driver_connection = driver.connection_handle();
        let driver_connection = driver_connection.borrow();
        (!driver_connection.full_local_name.is_empty()
            && driver_connection.full_local_name != bus_full_local_name
            && driver_connection.local_name != bus_local_name)
            .then(|| driver_connection.full_local_name.clone())
    }) {
        test_names.push(driver_name);
    }

    let driver_connection = live_reduced_subgraph_effective_driver_connection(&subgraph);
    let driver_connection = driver_connection.borrow();

    if driver_connection.connection_type == ReducedProjectConnectionType::Net
        && !driver_connection.full_local_name.is_empty()
        && !bus_members
            .iter()
            .any(|member| member == &driver_connection.full_local_name)
        && !test_names
            .iter()
            .any(|existing| existing == &driver_connection.full_local_name)
    {
        test_names.push(driver_connection.full_local_name.clone());
    }

    for connection in subgraph
        .label_links
        .iter()
        .map(|link| link.borrow().connection.clone())
        .chain(
            subgraph
                .hier_sheet_pins
                .iter()
                .map(|pin| pin.borrow().connection.clone()),
        )
        .chain(
            subgraph
                .hier_ports
                .iter()
                .map(|port| port.borrow().connection.clone()),
        )
    {
        let connection = connection.borrow();
        if connection.connection_type == ReducedProjectConnectionType::Net
            && !test_names
                .iter()
                .any(|existing| existing == &connection.full_local_name)
            && !bus_members
                .iter()
                .any(|member| member == &connection.full_local_name)
        {
            test_names.push(connection.full_local_name.clone());
        }
    }

    for base_pin in &subgraph.base_pins {
        let connection = base_pin.borrow().driver_connection.clone();
        let connection = connection.borrow();
        if connection.connection_type == ReducedProjectConnectionType::Net
            && !connection.full_local_name.is_empty()
            && !test_names
                .iter()
                .any(|existing| existing == &connection.full_local_name)
            && !bus_members
                .iter()
                .any(|member| member == &connection.full_local_name)
            && connection.full_local_name != bus_full_local_name
            && connection.local_name != bus_local_name
        {
            test_names.push(connection.full_local_name.clone());
        }
    }

    if test_names.is_empty() {
        test_names.extend(subgraph.drivers.iter().filter_map(|driver| {
            let driver = driver.borrow();
            let driver_connection = driver.connection_handle();
            let driver_connection = driver_connection.borrow();
            let name = driver_connection.full_local_name.clone();
            (!bus_members.iter().any(|member| member == &name)
                && name != bus_full_local_name
                && name != bus_local_name)
                .then_some(name)
        }));
    }

    let fallback_net_name = if !bus_entry_connection.full_local_name.is_empty() {
        bus_entry_connection.full_local_name.clone()
    } else if !driver_connection.full_local_name.is_empty() {
        driver_connection.full_local_name.clone()
    } else {
        driver_connection.name.clone()
    };

    if test_names.is_empty() && !bus_entry_connection.full_local_name.is_empty() {
        test_names.push(bus_entry_connection.full_local_name.clone());
    }

    if test_names.is_empty() && !driver_connection.full_local_name.is_empty() {
        test_names.push(driver_connection.full_local_name.clone());
    }

    let suppress_conflict = live_reduced_subgraph_non_bus_driver_priority(&subgraph)
        .is_some_and(|priority| priority >= 6);

    test_names.sort();
    test_names.dedup();

    Some(ReducedProjectBusEntryConflictCandidate {
        sheet_instance_path: subgraph.sheet_instance_path.clone(),
        bus_entry_path: bus_entry.schematic_path.clone(),
        entry_at,
        bus_name,
        bus_members,
        test_names,
        fallback_net_name,
        suppress_conflict,
    })
}

#[cfg_attr(not(test), allow(dead_code))]
// upstream: CONNECTION_GRAPH::ercCheckBusToBusEntryConflicts exercised name resolution slice or none
// parity_status: partial
// local_kind: local-only-transitional
// divergence: still supplements graph-owned bus-entry candidates with reduced connected-wire-label
// names from schematic geometry, but production candidate setup now reads live subgraph owners
// local_only_reason: keeps bus-entry candidate completion on the shared graph owner instead of
// stitching project graph and loaded-sheet context together inside ERC
// replaced_by: fuller live `CONNECTION_SUBGRAPH` / `SCH_CONNECTION` / bus-entry owner graph
// remove_when: ERC can consume fully-resolved live bus-entry conflict events directly from graph
pub(crate) fn reduced_project_bus_entry_conflicts(
    project: &SchematicProject,
    graph: &ReducedProjectNetGraph,
) -> Vec<ReducedProjectBusEntryConflict> {
    let mut conflicts = Vec::new();
    // First-match indexes for the per-candidate sheet/schematic
    // lookups in the closure below (or_insert keeps find() order).
    let mut sheet_path_index_by_instance: BTreeMap<String, usize> = BTreeMap::new();
    for (index, sheet_path) in project.sheet_paths.iter().enumerate() {
        sheet_path_index_by_instance
            .entry(sheet_path.instance_path.clone())
            .or_insert(index);
    }
    let mut schematic_index_by_path: BTreeMap<std::path::PathBuf, usize> = BTreeMap::new();
    for (index, schematic) in project.schematics.iter().enumerate() {
        schematic_index_by_path
            .entry(schematic.path.clone())
            .or_insert(index);
    }
    let mut process_candidate = |mut candidate: ReducedProjectBusEntryConflictCandidate| {
        if candidate.suppress_conflict {
            return;
        }

        let Some(&sheet_path_index) =
            sheet_path_index_by_instance.get(&candidate.sheet_instance_path)
        else {
            return;
        };
        let sheet_path = &project.sheet_paths[sheet_path_index];
        if let Some(&schematic_index) = schematic_index_by_path.get(&sheet_path.schematic_path) {
            let schematic = &project.schematics[schematic_index];
            let sheet_prefix = reduced_net_name_sheet_path_prefix(
                &project.schematics,
                &project.sheet_paths,
                sheet_path,
                project.project.as_ref(),
                project.current_variant(),
            );
            candidate
                .bus_members
                .extend(reduced_bus_member_full_local_names(
                    &collect_reduced_bus_member_objects_inner(
                        schematic,
                        &candidate.bus_name,
                        "",
                        &sheet_prefix,
                        &mut BTreeSet::new(),
                    ),
                ));
            candidate.bus_members.sort();
            candidate.bus_members.dedup();
        }

        candidate
            .test_names
            .extend(reduced_connected_wire_label_full_names_at(
                project,
                sheet_path,
                candidate.entry_at,
            ));
        candidate.test_names.sort();
        candidate.test_names.dedup();

        if candidate.test_names.iter().any(|name| {
            candidate
                .bus_members
                .iter()
                .any(|member| reduced_bus_conflict_name_matches_member(name, member))
        }) {
            return;
        }

        // upstream: ercCheckBusEntryConnections reports
        // m_driver_connection->Name(), not a test_names pick; test_names
        // only gates membership (upstream std::set<wxString>, hence the
        // sorted builders). fallback_net_name carries the driver
        // connection name; fall back to the set only if it is empty.
        let net_name = if !candidate.fallback_net_name.is_empty() {
            candidate.fallback_net_name.clone()
        } else {
            candidate.test_names.first().cloned().unwrap_or_default()
        };

        conflicts.push(ReducedProjectBusEntryConflict {
            bus_entry_path: candidate.bus_entry_path,
            entry_at: candidate.entry_at,
            bus_name: candidate.bus_name,
            net_name,
        });
    };

    if !graph.live_subgraphs.is_empty() {
        for subgraph in live_reduced_project_run_erc_subgraph_handles(graph).iter() {
            if let Some(candidate) = live_reduced_subgraph_bus_entry_conflict_candidate(subgraph) {
                process_candidate(candidate);
            }
        }
    } else {
        for index in reduced_project_run_erc_subgraph_indexes(graph) {
            let Some(subgraph) = graph.subgraphs.get(index) else {
                continue;
            };

            if let Some(candidate) =
                reduced_project_subgraph_bus_entry_conflict_candidate(graph, subgraph)
            {
                process_candidate(candidate);
            }
        }
    }

    conflicts
}

#[cfg_attr(not(test), allow(dead_code))]
// upstream: CONNECTION_GRAPH::ercCheckMultipleDrivers conflicting-driver selection branch or none
// parity_status: partial
// local_kind: local-only-transitional
// divergence: still selects from reduced driver snapshots instead of live
// `CONNECTION_SUBGRAPH::m_drivers` item pointers and `m_multiple_drivers`
// local_only_reason: keeps driver priority/name identity selection on the shared graph owner
// instead of duplicating reduced subgraph driver scans inside ERC
// replaced_by: fuller live `CONNECTION_SUBGRAPH` / `SCH_CONNECTION` driver owner graph
// remove_when: ERC can query live multiple-driver conflicts directly from graph driver links
pub(crate) fn reduced_project_subgraph_driver_conflict(
    subgraph: &ReducedProjectSubgraphEntry,
) -> Option<ReducedProjectDriverConflict> {
    if !reduced_project_subgraph_has_multiple_drivers(subgraph) {
        return None;
    }

    let primary_driver_index = reduced_project_conflict_primary_driver_index(subgraph)?;
    let primary_driver = subgraph.drivers.get(primary_driver_index)?;
    let secondary_driver =
        reduced_project_conflict_secondary_driver(subgraph, primary_driver_index)?;

    let driver_identity_schematic_path =
        |driver: &ReducedProjectStrongDriver| match driver.identity.as_ref() {
            Some(ReducedProjectDriverIdentity::Label { schematic_path, .. })
            | Some(ReducedProjectDriverIdentity::LabelOccurrence { schematic_path, .. })
            | Some(ReducedProjectDriverIdentity::SheetPin { schematic_path, .. })
            | Some(ReducedProjectDriverIdentity::SymbolPin { schematic_path, .. }) => {
                Some(schematic_path.clone())
            }
            None => None,
        };

    let (secondary_at, secondary_identity) =
        reduced_project_driver_identity_at_and_identity(secondary_driver.identity.as_ref());
    Some(ReducedProjectDriverConflict {
        primary_name: reduced_project_strong_driver_name(primary_driver).to_string(),
        secondary_name: reduced_project_strong_driver_name(secondary_driver).to_string(),
        primary_global_power_pin: reduced_project_driver_is_global_power_pin(
            primary_driver.kind,
            primary_driver.priority,
        ),
        secondary_global_power_pin: reduced_project_driver_is_global_power_pin(
            secondary_driver.kind,
            secondary_driver.priority,
        ),
        diagnostic_path: driver_identity_schematic_path(primary_driver)
            .or_else(|| driver_identity_schematic_path(secondary_driver)),
        secondary_at,
        secondary_identity,
        subgraph_rank: 0,
    })
}

// upstream: CONNECTION_SUBGRAPH::ResolveDrivers chosen-driver fallback or none
// parity_status: partial
// local_kind: local-only-transitional
// divergence: still reads the reduced shared chosen-driver helper instead of final live `m_driver`,
// but no longer reimplements a separate ranked fallback just for ERC conflict selection
// local_only_reason: reduced ERC conflict selection still needs one graph-owned primary-driver
// query while the reduced/shared chosen-driver owner remains transitional
// replaced_by: fuller live `CONNECTION_SUBGRAPH` owner with stored final `m_driver`
// remove_when: reduced ERC conflict selection is removed in favor of the live owner path
pub(super) fn reduced_project_conflict_primary_driver_index(
    subgraph: &ReducedProjectSubgraphEntry,
) -> Option<usize> {
    reduced_project_chosen_driver_index(subgraph)
}

// upstream: CONNECTION_GRAPH::ercCheckMultipleDrivers secondary-driver iteration branch or none
// parity_status: partial
// local_kind: local-only-transitional
// divergence: still selects from reduced strong-driver snapshots instead of iterating final live
// `m_drivers`, but now takes the first eligible label/power secondary driver in list order
// (upstream iterates the pointer-ordered strong-driver set)
// local_only_reason: reduced ERC conflict selection still needs deterministic graph-owned
// secondary-driver choice before the fuller live owner is authoritative everywhere
// replaced_by: fuller live `CONNECTION_SUBGRAPH` owner with final `m_drivers` / `m_driver`
// remove_when: reduced ERC conflict selection is removed in favor of the live owner path
pub(super) fn reduced_project_conflict_secondary_driver<'a>(
    subgraph: &'a ReducedProjectSubgraphEntry,
    primary_driver_index: usize,
) -> Option<&'a ReducedProjectStrongDriver> {
    let primary_driver = subgraph.drivers.get(primary_driver_index)?;

    // upstream: ercCheckMultipleDrivers iterates m_drivers (pointer-ordered
    // strong-driver set) and reports the FIRST eligible secondary; ki2's
    // driver list is in subgraph traversal order, the allocation-order
    // proxy the pointer set reflects for fresh parses.
    subgraph
        .drivers
        .iter()
        .enumerate()
        .filter(|(index, driver)| {
            *index != primary_driver_index
                && matches!(
                    driver.kind,
                    ReducedProjectDriverKind::Label | ReducedProjectDriverKind::PowerPin
                )
                && reduced_project_strong_driver_name(driver)
                    != reduced_project_strong_driver_name(primary_driver)
        })
        .map(|(_index, driver)| driver)
        .next()
}

// upstream: CONNECTION_GRAPH::ercCheckMultipleDrivers conflicting-driver selection branch or none
// parity_status: partial
// local_kind: local-only-transitional
// divergence: still selects from attached live driver-owner handles instead of final
// `CONNECTION_SUBGRAPH::m_drivers` item pointers
// local_only_reason: moves multiple-driver conflict selection onto the active live subgraph owner
// while preserving projected shown driver names for hierarchical labels and sheet pins
// replaced_by: fuller live `CONNECTION_SUBGRAPH` / `SCH_CONNECTION` driver owner graph
// remove_when: ERC can query final live multiple-driver conflicts directly from graph driver links
pub(super) fn live_reduced_subgraph_driver_conflict(
    subgraph_handle: &LiveReducedSubgraphHandle,
) -> Option<ReducedProjectDriverConflict> {
    let subgraph = subgraph_handle.borrow();
    if !live_reduced_subgraph_has_multiple_drivers(&subgraph) {
        return None;
    }
    let primary_driver = live_reduced_subgraph_primary_driver(&subgraph)?;
    let primary_name = primary_driver.borrow().snapshot_local_name();
    let secondary_driver =
        live_reduced_subgraph_conflict_secondary_driver(&subgraph, &primary_name)?;

    let driver_identity_schematic_path =
        |driver: &LiveProjectStrongDriverHandle| match driver.borrow().identity().as_ref() {
            Some(ReducedProjectDriverIdentity::Label { schematic_path, .. })
            | Some(ReducedProjectDriverIdentity::LabelOccurrence { schematic_path, .. })
            | Some(ReducedProjectDriverIdentity::SheetPin { schematic_path, .. })
            | Some(ReducedProjectDriverIdentity::SymbolPin { schematic_path, .. }) => {
                Some(schematic_path.clone())
            }
            None => None,
        };

    let secondary_identity_ref = secondary_driver.borrow().identity();
    let (secondary_at, secondary_identity) =
        reduced_project_driver_identity_at_and_identity(secondary_identity_ref.as_ref());
    Some(ReducedProjectDriverConflict {
        primary_name,
        secondary_name: secondary_driver.borrow().snapshot_local_name(),
        primary_global_power_pin: reduced_project_driver_is_global_power_pin(
            primary_driver.borrow().kind(),
            primary_driver.borrow().priority(),
        ),
        secondary_global_power_pin: reduced_project_driver_is_global_power_pin(
            secondary_driver.borrow().kind(),
            secondary_driver.borrow().priority(),
        ),
        diagnostic_path: driver_identity_schematic_path(&primary_driver)
            .or_else(|| driver_identity_schematic_path(&secondary_driver)),
        secondary_at,
        secondary_identity,
        subgraph_rank: 0,
    })
}

pub(super) fn reduced_project_driver_is_global_power_pin(
    kind: ReducedProjectDriverKind,
    priority: i32,
) -> bool {
    kind == ReducedProjectDriverKind::PowerPin
        && priority == reduced_global_power_pin_driver_priority()
}

// upstream: CONNECTION_GRAPH::ercCheckMultipleDrivers marker position
//   (secondary driver's GetPosition())
// parity_status: partial
// local_kind: upstream-native
// divergence: position comes from the reduced driver identity snapshot
//   instead of the live SCH_ITEM pointer
pub(super) fn reduced_project_driver_identity_at_and_identity(
    identity: Option<&ReducedProjectDriverIdentity>,
) -> (Option<PointKey>, String) {
    match identity {
        Some(ReducedProjectDriverIdentity::Label {
            schematic_path, at, ..
        }) => (
            Some(*at),
            format!("driver-label:{}:{at:?}", schematic_path.display()),
        ),
        Some(ReducedProjectDriverIdentity::LabelOccurrence {
            schematic_path,
            sheet_instance_path,
            at,
            ..
        }) => (
            Some(*at),
            format!(
                "driver-label-occ:{}:{sheet_instance_path}:{at:?}",
                schematic_path.display()
            ),
        ),
        Some(ReducedProjectDriverIdentity::SheetPin {
            schematic_path, at, ..
        }) => (
            Some(*at),
            format!("driver-sheetpin:{}:{at:?}", schematic_path.display()),
        ),
        Some(ReducedProjectDriverIdentity::SymbolPin {
            schematic_path,
            sheet_instance_path,
            symbol_uuid,
            at,
            pin_number,
        }) => (
            Some(*at),
            format!(
                "driver-pin:{}:{sheet_instance_path}:{}:{}:{at:?}",
                schematic_path.display(),
                symbol_uuid.clone().unwrap_or_default(),
                pin_number.clone().unwrap_or_default()
            ),
        ),
        None => (None, String::new()),
    }
}

// upstream: CONNECTION_SUBGRAPH::ResolveDrivers chosen-driver fallback or none
// parity_status: partial
// local_kind: local-only-transitional
// divergence: still ranks attached reduced live driver snapshots instead of reading final live
// `m_driver`, but now uses the same highest-ranked fallback when `chosen_driver` is absent instead
// of taking the first attached driver positionally
// local_only_reason: ERC conflict selection still needs one graph-owned primary-driver query while
// the live subgraph owner can temporarily lose its explicit chosen-driver binding
// replaced_by: fuller live `CONNECTION_SUBGRAPH` owner with stored final `m_driver`
// remove_when: live conflict selection reads the final chosen driver directly from the live owner
pub(super) fn live_reduced_subgraph_primary_driver(
    subgraph: &LiveReducedSubgraph,
) -> Option<LiveProjectStrongDriverHandle> {
    subgraph.chosen_driver.clone().or_else(|| {
        // Rank live drivers by decorated keys computed once per
        // driver, reproducing reduced_project_absorbed_driver_cmp on
        // snapshots without cloning driver/connection snapshots:
        // priority, bus-subset leaf names (bus/group connections
        // only), sheet-pin rank, then reversed low-quality/name/
        // full-name tie-breaks. Name/full-name read the projected
        // snapshot values (shown-text local override included).
        struct LiveDriverRankKey {
            priority: i32,
            name: String,
            full_name: String,
            sheet_pin_rank: i32,
            is_bus: bool,
            bus_leaf_names: Vec<String>,
        }
        let keys: Vec<LiveDriverRankKey> = subgraph
            .drivers
            .iter()
            .map(|driver| {
                let driver = driver.borrow();
                let connection = driver.connection_handle();
                let connection = connection.borrow();
                let is_bus = matches!(
                    connection.connection_type,
                    ReducedProjectConnectionType::Bus | ReducedProjectConnectionType::BusGroup
                );
                LiveDriverRankKey {
                    priority: driver.priority(),
                    name: driver.snapshot_local_name(),
                    full_name: connection.name.clone(),
                    sheet_pin_rank: match driver.identity() {
                        Some(ReducedProjectDriverIdentity::SheetPin {
                            sheet_pin_rank,
                            ..
                        }) => sheet_pin_rank,
                        _ => 0,
                    },
                    is_bus,
                    bus_leaf_names: if is_bus {
                        live_bus_member_full_local_names(&connection.members)
                    } else {
                        Vec::new()
                    },
                }
            })
            .collect();
        subgraph
            .drivers
            .iter()
            .zip(keys.iter())
            .max_by(|(_, lhs), (_, rhs)| {
                let bus_subset_cmp = if !lhs.is_bus || !rhs.is_bus {
                    Ordering::Equal
                } else if lhs.bus_leaf_names.is_empty() || rhs.bus_leaf_names.is_empty() {
                    Ordering::Equal
                } else {
                    let lhs_is_subset = lhs
                        .bus_leaf_names
                        .iter()
                        .all(|member| rhs.bus_leaf_names.contains(member));
                    let rhs_is_subset = rhs
                        .bus_leaf_names
                        .iter()
                        .all(|member| lhs.bus_leaf_names.contains(member));
                    match (lhs_is_subset, rhs_is_subset) {
                        (true, false) => Ordering::Less,
                        (false, true) => Ordering::Greater,
                        _ => Ordering::Equal,
                    }
                };
                lhs.priority
                    .cmp(&rhs.priority)
                    .then_with(|| bus_subset_cmp)
                    .then_with(|| lhs.sheet_pin_rank.cmp(&rhs.sheet_pin_rank))
                    .then_with(|| {
                        rhs.name.contains("-Pad").cmp(&lhs.name.contains("-Pad"))
                    })
                    .then_with(|| rhs.name.cmp(&lhs.name))
                    .then_with(|| rhs.full_name.cmp(&lhs.full_name))
            })
            .map(|(handle, _)| handle.clone())
    })
}

// upstream: CONNECTION_SUBGRAPH::m_driver_connection after ResolveDrivers or none
// parity_status: partial
// local_kind: local-only-transitional
// divergence: still projects the effective chosen connection from reduced live driver-owner
// handles instead of reading a final live `m_driver_connection`, but it now centralizes the
// ranked-primary fallback so propagation branches stop cloning stale subgraph driver connections
// when the explicit chosen-driver handle is absent
// local_only_reason: live propagation still needs one graph-owned chosen-connection query before
// the fuller live `CONNECTION_SUBGRAPH` owner stores final `m_driver` and `m_driver_connection`
// directly
// replaced_by: fuller live `CONNECTION_SUBGRAPH` owner with final chosen-driver connection state
// remove_when: propagation branches read final `m_driver_connection` directly from the live owner
pub(super) fn live_reduced_subgraph_effective_driver_connection(
    subgraph: &LiveReducedSubgraph,
) -> LiveProjectConnectionHandle {
    live_reduced_subgraph_primary_driver(subgraph)
        .as_ref()
        .map(|driver| driver.borrow().connection_handle())
        .unwrap_or_else(|| subgraph.driver_connection.clone())
}

pub(super) fn live_reduced_subgraph_effective_driver_connection_from_handle(
    handle: &LiveReducedSubgraphHandle,
) -> LiveProjectConnectionHandle {
    let subgraph = handle.borrow();
    live_reduced_subgraph_effective_driver_connection(&subgraph)
}

// upstream: CONNECTION_GRAPH::ercCheckMultipleDrivers secondary-driver iteration branch or none
// parity_status: partial
// local_kind: local-only-transitional
// divergence: still selects from attached reduced live driver snapshots instead of iterating
// final live `m_drivers`, but now takes the first eligible label/power secondary driver in
// list order (upstream iterates the pointer-ordered strong-driver set)
// local_only_reason: live ERC conflict selection still needs deterministic graph-owned
// secondary-driver choice while the active live owner remains transitional
// replaced_by: fuller live `CONNECTION_SUBGRAPH` owner with final `m_drivers` / `m_driver`
// remove_when: live conflict selection reads final primary/secondary drivers directly from the
// live owner
pub(super) fn live_reduced_subgraph_conflict_secondary_driver(
    subgraph: &LiveReducedSubgraph,
    primary_name: &str,
) -> Option<LiveProjectStrongDriverHandle> {
    // upstream: first eligible secondary in m_drivers pointer order (see
    // reduced_project_conflict_secondary_driver).
    subgraph
        .drivers
        .iter()
        .filter(|driver| {
            let driver = driver.borrow();
            matches!(
                driver.kind(),
                ReducedProjectDriverKind::Label | ReducedProjectDriverKind::PowerPin
            ) && driver.snapshot_local_name() != primary_name
        })
        .next()
        .cloned()
}

#[cfg_attr(not(test), allow(dead_code))]
// upstream: CONNECTION_GRAPH::ercCheckMultipleDrivers `RunERC()` slice or none
// parity_status: partial
// local_kind: local-only-transitional
// divergence: still emits reduced diagnostic payloads and falls back for hand-built reduced test
// graphs, but production conflict selection now reads active live subgraph driver owners
// local_only_reason: keeps multiple-driver conflict collection on the shared graph owner and
// retires direct reduced subgraph traversal from ERC
// replaced_by: fuller live `CONNECTION_SUBGRAPH` / marker owner graph
// remove_when: ERC can consume final live multiple-driver conflict events directly from graph links
pub(crate) fn reduced_project_driver_conflicts(
    graph: &ReducedProjectNetGraph,
) -> Vec<ReducedProjectDriverConflict> {
    let mut conflicts = Vec::new();

    if !graph.live_subgraphs.is_empty() {
        for (_rank, subgraph) in live_reduced_project_run_erc_subgraph_handles(graph)
            .iter().cloned()
            .enumerate()
        {
            if let Some(mut conflict) = live_reduced_subgraph_driver_conflict(&subgraph) {
                conflict.subgraph_rank = live_subgraph_creation_rank(graph, &subgraph);
                conflicts.push(conflict);
            }
        }
    } else {
        for (rank, index) in reduced_project_run_erc_subgraph_indexes(graph)
            .into_iter()
            .enumerate()
        {
            let Some(subgraph) = graph.subgraphs.get(index) else {
                continue;
            };

            if let Some(mut conflict) = reduced_project_subgraph_driver_conflict(subgraph) {
                conflict.subgraph_rank = rank;
                conflicts.push(conflict);
            }
        }
    }

    conflicts
}

#[cfg_attr(not(test), allow(dead_code))]
// upstream: CONNECTION_GRAPH::ercCheckFloatingWires floating subgraph branch or none
// parity_status: partial
// local_kind: local-only-transitional
// divergence: still checks reduced subgraph item buckets instead of live
// `CONNECTION_SUBGRAPH::m_items` and driver state
// local_only_reason: keeps floating-wire ownership classification on the shared graph owner
// instead of duplicating reduced subgraph item-bucket checks inside ERC
// replaced_by: fuller live `CONNECTION_SUBGRAPH` / wire-item owner graph
// remove_when: ERC can query live floating-wire state directly from graph item links
pub(crate) fn reduced_project_subgraph_floating_wire(
    subgraph: &ReducedProjectSubgraphEntry,
) -> Option<ReducedProjectFloatingWire> {
    // mirror of the live branch below: PT_NC pins do not propagate upstream
    let only_no_connect_pins = !subgraph.base_pins.is_empty()
        && subgraph.base_pins.iter().all(|pin| {
            pin.electrical_type.as_deref() == Some("no_connect")
        });
    let has_non_nc_driver =
        subgraph
            .drivers
            .iter()
            .any(|driver| driver.kind != ReducedProjectDriverKind::Pin)
            || (!only_no_connect_pins
                && reduced_project_chosen_driver_index(subgraph).is_some());
    if has_non_nc_driver
        || subgraph.wire_items.is_empty()
        || !subgraph.hier_sheet_pins.is_empty()
        || !subgraph.hier_ports.is_empty()
        || !subgraph.label_links.is_empty()
        || !subgraph.no_connect_points.is_empty()
    {
        return None;
    }

    Some(ReducedProjectFloatingWire {
        diagnostic_path: subgraph
            .wire_items
            .first()
            .map(|item| item.schematic_path.clone()),
        at: subgraph
            .wire_items
            .first()
            .map(|item| item.start)
            .unwrap_or(point_key([0.0, 0.0])),
        identity: subgraph
            .wire_items
            .first()
            .map(|item| format!("wire:{:?}:{:?}:{:?}", item.schematic_path, item.start, item.end))
            .unwrap_or_default(),
        subgraph_rank: 0,
    })
}

// upstream: CONNECTION_GRAPH::ercCheckFloatingWires floating subgraph branch or none
// parity_status: partial
// local_kind: local-only-transitional
// divergence: still checks reduced live item buckets instead of final `CONNECTION_SUBGRAPH::m_items`
//   and marker-owned floating-wire state. The driver-null condition mirrors upstream's
//   `m_driver` test, including SCH_PIN::ConnectionPropagatesTo: PT_NC pins never join the
//   wire's subgraph upstream, so a subgraph whose only pins/drivers are no_connect-type is
//   driverless here too (QA `noconnects` pin 16 stub wire). The earlier attribution to
//   SCH_SYMBOL::IsAnnotated instance matching was disproven against kicad-cli (passive pin
//   16 clears the marker; unconnected pin 14 gains it).
// local_only_reason: moves floating-wire classification onto the active live subgraph owner while
// the final wire/no-connect item graph is still reduced
// replaced_by: fuller live `CONNECTION_SUBGRAPH` / wire-item owner graph
// remove_when: ERC can query final live floating-wire state directly from graph item links
pub(super) fn live_reduced_subgraph_floating_wire(
    handle: &LiveReducedSubgraphHandle,
) -> Option<ReducedProjectFloatingWire> {
    let subgraph = handle.borrow();
    // PT_NC pins do not propagate connections upstream, so they neither join the
    // wire subgraph nor drive it; treat an NC-pin-only subgraph as pin-less here
    let only_no_connect_pins = !subgraph.base_pins.is_empty()
        && subgraph.base_pins.iter().all(|pin| {
            pin.borrow().pin.electrical_type.as_deref() == Some("no_connect")
        });
    let has_non_nc_driver = subgraph
        .chosen_driver
        .iter()
        .chain(subgraph.drivers.iter())
        .any(|driver| driver.borrow().kind() != ReducedProjectDriverKind::Pin)
        || (!only_no_connect_pins
            && live_reduced_subgraph_primary_driver(&subgraph).is_some());
    // upstream: ercCheckFloatingWires fires iff m_driver is null
    // (pins present do not suppress it; only a chosen driver does).
    if has_non_nc_driver
        || subgraph.wire_items.is_empty()
        || !subgraph.hier_sheet_pins.is_empty()
        || !subgraph.hier_ports.is_empty()
        || !subgraph.label_links.is_empty()
        || !subgraph.no_connect_points.is_empty()
    {
        return None;
    }

    Some(ReducedProjectFloatingWire {
        diagnostic_path: subgraph
            .wire_items
            .first()
            .map(|item| item.borrow().schematic_path.clone()),
        at: subgraph
            .wire_items
            .first()
            .map(|item| item.borrow().start)
            .unwrap_or(point_key([0.0, 0.0])),
        identity: subgraph
            .wire_items
            .first()
            .map(|item| {
                let item = item.borrow();
                format!("wire:{:?}:{:?}:{:?}", item.schematic_path, item.start, item.end)
            })
            .unwrap_or_default(),
        subgraph_rank: 0,
    })
}

#[cfg_attr(not(test), allow(dead_code))]
// upstream: CONNECTION_GRAPH::ercCheckDanglingWireEndpoints endpoint dangling branch or none
// parity_status: partial
// local_kind: local-only-transitional
// divergence: still derives dangling state from reduced endpoint ownership rather than live
// `SCH_LINE::IsStartDangling()` / `SCH_BUS_WIRE_ENTRY::IsStartDangling()` flags
// local_only_reason: keeps endpoint ownership and same-endpoint wire counting on the shared graph
// owner instead of duplicating reduced wire-item scans inside ERC
// replaced_by: fuller live `CONNECTION_SUBGRAPH` / line and bus-entry owner graph
// remove_when: ERC can query live dangling endpoint state directly from graph item links
pub(super) fn reduced_bus_wire_entry_dangling_states(
    graph: &ReducedProjectNetGraph,
    entry: &ReducedSubgraphWireItem,
) -> [bool; 2] {
    let endpoints = [entry.start, entry.end];
    let mut has_wire = [false; 2];
    let mut has_bus = [false; 2];

    for subgraph in &graph.subgraphs {
        for item in &subgraph.wire_items {
            if item.is_bus_entry || item.schematic_path != entry.schematic_path {
                continue;
            }
            for (endpoint_index, endpoint) in endpoints.iter().enumerate() {
                has_wire[endpoint_index] |= *endpoint == item.start || *endpoint == item.end;
            }
        }
        for item in &subgraph.bus_items {
            if item.is_bus_entry || item.schematic_path != entry.schematic_path {
                continue;
            }
            for (endpoint_index, endpoint) in endpoints.iter().enumerate() {
                let at = [f64::from_bits(endpoint.0), f64::from_bits(endpoint.1)];
                let start = [f64::from_bits(item.start.0), f64::from_bits(item.start.1)];
                let end = [f64::from_bits(item.end.0), f64::from_bits(item.end.1)];
                has_bus[endpoint_index] |= point_on_kicad_segment(at, start, end);
            }
        }
    }

    if (has_wire[0] && has_bus[1]) || (has_wire[1] && has_bus[0]) {
        [false, false]
    } else if has_wire[0] || has_bus[0] {
        [false, true]
    } else if has_wire[1] || has_bus[1] {
        [true, false]
    } else {
        [true, true]
    }
}

pub(crate) fn reduced_project_subgraph_dangling_wire_endpoints(
    graph: &ReducedProjectNetGraph,
    subgraph: &ReducedProjectSubgraphEntry,
) -> Vec<ReducedProjectDanglingWireEndpoint> {
    let mut endpoints = Vec::new();

    for wire_item in &subgraph.wire_items {
        // upstream: SCH_BUS_WIRE_ENTRY dangling ends come from
        // UpdateDanglingState's start/end state machine, not from
        // endpoint ownership (a wire at the dangling end still gets
        // the "Unconnected wire to bus entry" marker).
        let bus_entry_states = wire_item
            .is_bus_entry
            .then(|| reduced_bus_wire_entry_dangling_states(graph, wire_item));
        for (endpoint_index, endpoint) in [wire_item.start, wire_item.end].into_iter().enumerate() {
            if let Some(states) = bus_entry_states {
                if states[endpoint_index] {
                    endpoints.push(ReducedProjectDanglingWireEndpoint {
                        is_bus_entry: true,
                        diagnostic_path: wire_item.schematic_path.clone(),
                        at: endpoint,
                        identity: format!(
                            "wire:{:?}:{:?}:{:?}",
                            wire_item.schematic_path, wire_item.start, wire_item.end
                        ),
                        subgraph_rank: 0,
                    });
                }
                continue;
            }
            let endpoint_has_owner =
                reduced_project_wire_endpoint_has_graph_owner(graph, subgraph, wire_item, endpoint);
            let junction_owns_endpoint = graph
                .junction_endpoints
                .get(&wire_item.schematic_path)
                .is_some_and(|points| points.contains(&endpoint));

            if endpoint_has_owner || junction_owns_endpoint {
                continue;
            }

            endpoints.push(ReducedProjectDanglingWireEndpoint {
                is_bus_entry: wire_item.is_bus_entry,
                diagnostic_path: wire_item.schematic_path.clone(),
                at: endpoint,
                identity: format!(
                    "wire:{:?}:{:?}:{:?}",
                    wire_item.schematic_path, wire_item.start, wire_item.end
                ),
                subgraph_rank: 0,
            });
        }
    }

    endpoints
}

// upstream: CONNECTION_GRAPH::ercCheckDanglingWireEndpoints endpoint dangling branch or none
// parity_status: partial
// local_kind: local-only-transitional
// divergence: still derives dangling state from reduced live endpoint ownership rather than final
// `SCH_LINE::IsStartDangling()` / `SCH_BUS_WIRE_ENTRY::IsStartDangling()` flags
// local_only_reason: moves endpoint ownership and same-endpoint wire counting onto the active live
// subgraph owner while final line/bus-entry items are still reduced
// replaced_by: fuller live `CONNECTION_SUBGRAPH` / line and bus-entry owner graph
// remove_when: ERC can query final live dangling endpoint state directly from graph item links
pub(super) fn live_reduced_subgraph_dangling_wire_endpoints(
    graph: &ReducedProjectNetGraph,
    subgraph_handle: &LiveReducedSubgraphHandle,
) -> Vec<ReducedProjectDanglingWireEndpoint> {
    let mut endpoints = Vec::new();
    let subgraph = subgraph_handle.borrow();

    for wire_item_handle in &subgraph.wire_items {
        let wire_item = wire_item_handle.borrow();
        let bus_entry_dangling_states = wire_item
            .is_bus_entry
            .then(|| live_bus_wire_entry_dangling_states(graph, &wire_item));
        for (endpoint_index, endpoint) in [wire_item.start, wire_item.end].into_iter().enumerate() {
            if let Some(states) = bus_entry_dangling_states {
                if states[endpoint_index] {
                    endpoints.push(ReducedProjectDanglingWireEndpoint {
                        is_bus_entry: true,
                        diagnostic_path: wire_item.schematic_path.clone(),
                        at: endpoint,
                        identity: format!(
                            "wire:{:?}:{:?}:{:?}",
                            wire_item.schematic_path, wire_item.start, wire_item.end
                        ),
                        subgraph_rank: 0,
                    });
                }
                continue;
            }

            let endpoint_has_owner = live_reduced_wire_endpoint_has_graph_owner(
                graph,
                subgraph_handle,
                wire_item_handle,
                endpoint,
            );
            let junction_owns_endpoint = !wire_item.is_bus_entry
                && graph
                    .junction_endpoints
                    .get(&wire_item.schematic_path)
                    .is_some_and(|points| points.contains(&endpoint));

            if endpoint_has_owner || junction_owns_endpoint {
                continue;
            }

            endpoints.push(ReducedProjectDanglingWireEndpoint {
                is_bus_entry: wire_item.is_bus_entry,
                diagnostic_path: wire_item.schematic_path.clone(),
                at: endpoint,
                identity: format!(
                    "wire:{:?}:{:?}:{:?}",
                    wire_item.schematic_path, wire_item.start, wire_item.end
                ),
                subgraph_rank: 0,
            });
        }
    }

    endpoints
}

#[cfg_attr(not(test), allow(dead_code))]
// upstream: ERC_TESTER::TestLabelMultipleWires label overlap branch or none
// parity_status: partial
// local_kind: local-only-transitional
// divergence: still falls back to reduced label snapshots for hand-built test graphs and lacks
// final `SCH_LABEL` marker attachment, but production overlap checks read live label owners
// local_only_reason: keeps label/wire overlap ownership on the shared graph owner and starts
// retiring projected reduced label-link scans from ERC-facing paths
// replaced_by: fuller live `CONNECTION_SUBGRAPH` / label item owner graph
// remove_when: ERC can query live label multi-wire overlap directly from graph item links
pub(crate) fn reduced_project_label_multiple_wire_events(
    graph: &ReducedProjectNetGraph,
) -> Vec<ReducedProjectLabelMultipleWires> {
    let mut events = Vec::new();

    if !graph.live_subgraphs.is_empty() {
        for subgraph in live_reduced_project_run_erc_subgraph_handles(graph).iter() {
            let subgraph = subgraph.borrow();
            for label in &subgraph.label_links {
                let label = label.borrow();
                if label.kind != LabelKind::Local || label.non_endpoint_wire_segment_count <= 1 {
                    continue;
                }

                events.push(ReducedProjectLabelMultipleWires {
                    at: label.at,
                    diagnostic_path: label.schematic_path.clone(),
                });
            }
        }
    } else {
        for index in reduced_project_run_erc_subgraph_indexes(graph) {
            let Some(subgraph) = graph.subgraphs.get(index) else {
                continue;
            };

            for label in &subgraph.label_links {
                if label.kind != LabelKind::Local || label.non_endpoint_wire_segment_count <= 1 {
                    continue;
                }

                events.push(ReducedProjectLabelMultipleWires {
                    at: label.at,
                    diagnostic_path: label.schematic_path.clone(),
                });
            }
        }
    }

    events
}

#[cfg_attr(not(test), allow(dead_code))]
// upstream: CONNECTION_GRAPH::ercCheckLabels label-subgraph setup branch or none
// parity_status: partial
// local_kind: local-only-transitional
// divergence: still emits reduced label summary records and still lacks final
// `CONNECTION_SUBGRAPH::m_items` / `SCH_TEXT::IsDangling()` ownership, but production summaries
// now read live subgraph owners when available
// local_only_reason: keeps label subgraph pin/no-connect/local-hierarchy summary ownership on the
// shared graph owner instead of duplicating reduced subgraph scans inside ERC
// replaced_by: fuller live `CONNECTION_SUBGRAPH` / label item owner graph
// remove_when: ERC can query live label-connectivity subgraph summaries directly from graph links
pub(crate) fn reduced_project_label_connectivity_subgraphs(
    graph: &ReducedProjectNetGraph,
) -> Vec<ReducedProjectLabelConnectivitySubgraph> {
    if !graph.live_subgraphs.is_empty() {
        return live_reduced_project_label_connectivity_subgraphs(graph);
    }

    let mut label_subgraphs = Vec::new();

    for (subgraph_rank, subgraph_index) in
        reduced_project_run_erc_subgraph_indexes(graph).into_iter().enumerate()
    {
        let Some(subgraph) = graph.subgraphs.get(subgraph_index) else {
            continue;
        };

        if subgraph.label_links.is_empty() {
            continue;
        }

        let pin_count = subgraph.base_pins.len();
        let has_direct_local_hierarchy =
            !subgraph.hier_sheet_pins.is_empty() || !subgraph.hier_ports.is_empty();
        let has_local_hierarchy = has_direct_local_hierarchy
            && reduced_project_subgraph_has_local_hierarchy_via_bus_parents(graph, subgraph_index);
        let has_no_connect = subgraph.has_no_connect
            || reduced_project_subgraph_has_no_connect_via_parent_chain(graph, subgraph_index);
        let has_multiple_drivers = reduced_project_subgraph_has_multiple_drivers(subgraph);
        let has_bus_member_hierarchy_route =
            reduced_project_subgraph_has_bus_member_hierarchy_route(graph, subgraph_index);
        let mut all_pins = pin_count;
        let mut local_pins = pin_count;
        let mut aggregate_has_no_connect = has_no_connect;
        let mut aggregate_has_local_hierarchy = has_local_hierarchy;

        let driver_connection = reduced_project_effective_driver_connection(&subgraph);

        if !driver_connection.name.is_empty() {
            for neighbor in graph
                .subgraphs_by_name
                .get(&driver_connection.name)
                .into_iter()
                .flat_map(|indexes| indexes.iter())
                .filter_map(|index| graph.subgraphs.get(*index))
            {
                if neighbor.sheet_instance_path == subgraph.sheet_instance_path
                    && neighbor.subgraph_code == subgraph.subgraph_code
                {
                    continue;
                }

                let neighbor_pin_count = neighbor.base_pins.len();
                let neighbor_has_local_hierarchy =
                    !neighbor.hier_sheet_pins.is_empty() || !neighbor.hier_ports.is_empty();

                all_pins += neighbor_pin_count;
                aggregate_has_no_connect |= neighbor.has_no_connect;

                if neighbor.sheet_instance_path == subgraph.sheet_instance_path {
                    local_pins += neighbor_pin_count;
                    aggregate_has_local_hierarchy |= neighbor_has_local_hierarchy;
                }
            }
        }

        label_subgraphs.push(ReducedProjectLabelConnectivitySubgraph {
            diagnostic_path: subgraph
                .label_links
                .first()
                .map(|label| label.schematic_path.clone())
                .unwrap_or_default(),
            all_pins,
            local_pins,
            has_no_connect: aggregate_has_no_connect,
            has_multiple_drivers,
            has_local_hierarchy: aggregate_has_local_hierarchy,
            has_bus_member_hierarchy_route,
            driver_is_bus: matches!(
                driver_connection.connection_type,
                ReducedProjectConnectionType::Bus | ReducedProjectConnectionType::BusGroup
            ),
            label_links: subgraph.label_links.clone(),
            subgraph_rank,
        });
    }

    label_subgraphs
}

// upstream: CONNECTION_GRAPH::ercCheckLabels decision branches
// parity_status: partial
// local_kind: local-only-transitional
// divergence: emits graph-owned findings from reduced label snapshots and live subgraph summaries;
// marker creation and full SCH_TEXT item identity remain outside this owner. Upstream's
// first-dangling-label early return is subsumed here: a dangling label (no pin/label/
// no-connect end or wire/bus segment hit at its position) forms its own subgraph, so the
// per-label continue below emits the same single marker
// local_only_reason: keeps label rule decisions in the graph layer, matching KiCad's ownership,
// while ERC retains only diagnostic presentation
// replaced_by: full live CONNECTION_SUBGRAPH and SCH_TEXT marker-owner path
// remove_when: label decisions can walk final live subgraph items and text owners directly
pub(crate) fn reduced_project_label_connectivity_diagnostics(
    graph: &ReducedProjectNetGraph,
) -> Vec<ReducedProjectLabelConnectivityDiagnostic> {
    let mut diagnostics = Vec::new();

    for label_subgraph in reduced_project_label_connectivity_subgraphs(graph) {
        // upstream: ercCheckLabels returns before any label reporting
        //   when the subgraph driver connection IsBus() — this covers
        //   dynamic-power subgraphs whose winning driver text parses as
        //   bus-group syntax (e.g. unresolved "${param}")
        if label_subgraph.driver_is_bus {
            continue;
        }
        for label in &label_subgraph.label_links {
            if label.kind == LabelKind::Directive
                || matches!(
                    label.connection.connection_type,
                    ReducedProjectConnectionType::Bus | ReducedProjectConnectionType::BusGroup
                )
            {
                continue;
            }

            if label.dangling
                || (label.kind == LabelKind::Local
                    && label_subgraph.local_pins == 0
                    && label_subgraph.all_pins > 1
                    && !label_subgraph.has_no_connect
                    && !label_subgraph.has_local_hierarchy)
                || label_subgraph.all_pins == 0
            {
                diagnostics.push(ReducedProjectLabelConnectivityDiagnostic {
                    kind: ReducedProjectLabelConnectivityDiagnosticKind::NotConnected,
                    diagnostic_path: label_subgraph.diagnostic_path.clone(),
                    at: label.at,
                    identity: format!(
                        "label:{}:{}:{:?}",
                        label.schematic_path.display(),
                        label.label_uuid.clone().unwrap_or_default(),
                        label.kind
                    ),
                    subgraph_rank: label_subgraph.subgraph_rank,
                });
                continue;
            }

            // upstream: ercCheckLabels SINGLE_PIN fires per label when
            //   allPins (across net-name neighbors) == 1 and no no-connect
            //   (the dynamic-power fixture that previously needed a
            //   multiple-drivers guard is suppressed by the driver-is-bus
            //   early return above instead: its winning "${param}" driver
            //   parses as a bus group)
            if label_subgraph.all_pins == 1 && !label_subgraph.has_no_connect {
                diagnostics.push(ReducedProjectLabelConnectivityDiagnostic {
                    kind: ReducedProjectLabelConnectivityDiagnosticKind::SinglePin,
                    diagnostic_path: label_subgraph.diagnostic_path.clone(),
                    at: label.at,
                    identity: format!(
                        "label:{}:{}:{:?}",
                        label.schematic_path.display(),
                        label.label_uuid.clone().unwrap_or_default(),
                        label.kind
                    ),
                    subgraph_rank: label_subgraph.subgraph_rank,
                });
            }
        }
    }

    diagnostics
}

// upstream: CONNECTION_GRAPH::ercCheckLabels local-hierarchy bus-parent branch or none
// parity_status: partial
// local_kind: local-only-transitional
// divergence: still walks reduced live parent handles instead of final
// `CONNECTION_SUBGRAPH` parent links
// local_only_reason: moves the exercised local-hierarchy query onto the active live subgraph owner
// while final subgraph parent ownership is still reduced
// replaced_by: fuller live `CONNECTION_SUBGRAPH` owner graph
// remove_when: ERC can query final live local-hierarchy state directly from subgraph owners
pub(super) fn live_reduced_subgraph_has_local_hierarchy_via_bus_parents(
    subgraph_handle: &LiveReducedSubgraphHandle,
) -> bool {
    let subgraph = subgraph_handle.borrow();

    subgraph.bus_parent_handles.iter().any(|parent| {
        let Some(parent) = parent.upgrade() else {
            return false;
        };
        let parent = parent.borrow();

        parent.sheet_instance_path == subgraph.sheet_instance_path
            && (!parent.hier_sheet_pins.is_empty() || !parent.hier_ports.is_empty())
    })
}

// upstream: CONNECTION_GRAPH::ercCheckLabels no-connect bus-parent chain branch or none
// parity_status: partial
// local_kind: local-only-transitional
// divergence: still walks reduced live parent handles and no-connect flags instead of final
// `CONNECTION_SUBGRAPH` hierarchy/parent ownership
// local_only_reason: moves the exercised inherited no-connect query onto the active live subgraph
// owner while final hierarchy and bus-parent ownership is still reduced
// replaced_by: fuller live `CONNECTION_SUBGRAPH` owner graph
// remove_when: ERC can query final inherited no-connect state directly from subgraph owners
pub(super) fn live_reduced_subgraph_has_no_connect_via_parent_chain(
    graph: &ReducedProjectNetGraph,
    subgraph_handle: &LiveReducedSubgraphHandle,
) -> bool {
    let live_subgraphs = &graph.live_subgraphs;
    let mut pending = subgraph_handle
        .borrow()
        .bus_parent_handles
        .iter()
        .filter_map(Weak::upgrade)
        .collect::<Vec<_>>();
    let mut seen = BTreeSet::new();

    while let Some(parent) = pending.pop() {
        if !seen.insert(live_subgraph_handle_id(&parent)) {
            continue;
        }

        if parent.borrow().has_no_connect {
            return true;
        }

        for hier_parent in live_subgraph_parent_handles_from_handle(
            live_subgraphs,
            &parent,
            Some(&graph.live_hierarchy_parents),
        ) {
            if !seen.insert(live_subgraph_handle_id(&hier_parent)) {
                continue;
            }
            if hier_parent.borrow().has_no_connect {
                return true;
            }
            pending.push(hier_parent);
        }
    }

    false
}

pub(super) fn live_reduced_label_link_snapshot(label: &LiveReducedLabelLink) -> ReducedLabelLink {
    ReducedLabelLink {
        schematic_path: label.schematic_path.clone(),
        source_item_index: label.source_item_index,
        label_uuid: label.label_uuid.clone(),
        at: label.at,
        kind: label.kind,
        dangling: label.dangling,
        non_endpoint_wire_segment_count: label.non_endpoint_wire_segment_count,
        connection: label.connection.borrow().snapshot(),
    }
}

// upstream: CONNECTION_GRAPH::GetResolvedSubgraphName bucket walk plus hierarchical bus-member
// routing side effects in `ercCheckLabels` or none
// parity_status: partial
// local_kind: local-only-transitional
// divergence: KiCad discovers this through stale `m_net_name_to_subgraphs_map` membership while
// we detect the exercised routed-member shape directly from reduced bus-parent and hierarchy links
// local_only_reason: keeps the routed-member ownership in connectivity so ERC does not infer it
// from diagnostics or schematic scans
// replaced_by: fuller live `CONNECTION_SUBGRAPH` / cached resolved-name owner parity
// remove_when: label summaries can query final live resolved-name membership directly
pub(super) fn reduced_project_subgraph_has_bus_member_hierarchy_route(
    graph: &ReducedProjectNetGraph,
    subgraph_index: usize,
) -> bool {
    let subgraph = &graph.subgraphs[subgraph_index];

    for parent_link in &subgraph.bus_parent_links {
        let mut pending = vec![parent_link.subgraph_index];
        let mut seen = BTreeSet::new();

        while let Some(bus_index) = pending.pop() {
            if !seen.insert(bus_index) {
                continue;
            }

            let bus = &graph.subgraphs[bus_index];

            if let Some(parent_index) = bus.hier_parent_index {
                pending.push(parent_index);
            }

            pending.extend(bus.hier_child_indexes.iter().copied());

            for neighbor in &bus.bus_neighbor_links {
                if neighbor.member.full_local_name != parent_link.member.full_local_name
                    || neighbor.subgraph_index == subgraph_index
                {
                    continue;
                }

                let candidate = &graph.subgraphs[neighbor.subgraph_index];

                if candidate.sheet_instance_path != subgraph.sheet_instance_path
                    && (!candidate.hier_sheet_pins.is_empty() || !candidate.hier_ports.is_empty())
                {
                    return true;
                }
            }
        }
    }

    false
}

// upstream: CONNECTION_GRAPH::GetResolvedSubgraphName bucket walk plus hierarchical bus-member
// routing side effects in `ercCheckLabels` or none
// parity_status: partial
// local_kind: local-only-transitional
// divergence: KiCad discovers this through stale `m_net_name_to_subgraphs_map` membership while
// we detect the exercised routed-member shape directly from live bus-parent and hierarchy handles
// local_only_reason: keeps the routed-member ownership in connectivity so ERC does not infer it
// from diagnostics or schematic scans
// replaced_by: fuller live `CONNECTION_SUBGRAPH` / cached resolved-name owner parity
// remove_when: label summaries can query final live resolved-name membership directly
pub(super) fn live_reduced_subgraph_has_bus_member_hierarchy_route(
    subgraph_handle: &LiveReducedSubgraphHandle,
) -> bool {
    let subgraph = subgraph_handle.borrow();

    for parent_link in &subgraph.bus_parent_links {
        let member_name = parent_link.borrow().member.borrow().full_local_name.clone();
        let mut pending = parent_link
            .borrow()
            .subgraph_handle
            .upgrade()
            .into_iter()
            .collect::<Vec<_>>();
        let mut seen = BTreeSet::new();

        while let Some(bus_handle) = pending.pop() {
            let bus_id = live_subgraph_handle_id(&bus_handle);
            if !seen.insert(bus_id) {
                continue;
            }

            let bus = bus_handle.borrow();

            if let Some(parent) = bus.hier_parent_handle.as_ref().and_then(Weak::upgrade) {
                pending.push(parent);
            }

            pending.extend(bus.hier_child_handles.iter().filter_map(Weak::upgrade));

            for neighbor in &bus.bus_neighbor_links {
                let neighbor = neighbor.borrow();

                if neighbor.member.borrow().full_local_name != member_name {
                    continue;
                }

                let Some(candidate_handle) = neighbor.subgraph_handle.upgrade() else {
                    continue;
                };

                if Rc::ptr_eq(&candidate_handle, subgraph_handle) {
                    continue;
                }

                let candidate = candidate_handle.borrow();

                if candidate.sheet_instance_path != subgraph.sheet_instance_path
                    && (!candidate.hier_sheet_pins.is_empty() || !candidate.hier_ports.is_empty())
                {
                    return true;
                }
            }
        }
    }

    false
}

// upstream: CONNECTION_GRAPH::ercCheckLabels label-subgraph setup branch or none
// parity_status: partial
// local_kind: local-only-transitional
// divergence: still emits reduced summary records, but production summaries now read live
// `CONNECTION_SUBGRAPH`-analogue owners for labels, pins, hierarchy, and no-connect state
// local_only_reason: moves label subgraph pin/no-connect/local-hierarchy summary ownership onto the
// active live graph owner while final marker-attached `SCH_TEXT` ownership is still reduced
// replaced_by: fuller live `CONNECTION_SUBGRAPH` / label item owner graph
// remove_when: ERC can query final live label-connectivity summaries directly from graph links
pub(super) fn live_reduced_project_label_connectivity_subgraphs(
    graph: &ReducedProjectNetGraph,
) -> Vec<ReducedProjectLabelConnectivitySubgraph> {
    let mut label_subgraphs = Vec::new();
    let subgraphs_by_name = live_reduced_subgraphs_by_name(graph);

    for (_handles_index, subgraph_handle) in
        live_reduced_project_run_erc_subgraph_handles(graph).iter().cloned().enumerate()
    {
        let subgraph_rank = live_subgraph_creation_rank(graph, &subgraph_handle);
        let subgraph = subgraph_handle.borrow();

        if subgraph.label_links.is_empty() {
            continue;
        }

        let pin_count = subgraph.base_pins.len();
        let has_direct_local_hierarchy =
            !subgraph.hier_sheet_pins.is_empty() || !subgraph.hier_ports.is_empty();
        let has_local_hierarchy = has_direct_local_hierarchy
            && live_reduced_subgraph_has_local_hierarchy_via_bus_parents(&subgraph_handle);
        let has_no_connect = subgraph.has_no_connect
            || live_reduced_subgraph_has_no_connect_via_parent_chain(graph, &subgraph_handle);
        let has_multiple_drivers = live_reduced_subgraph_has_multiple_drivers(&subgraph);
        let has_bus_member_hierarchy_route =
            live_reduced_subgraph_has_bus_member_hierarchy_route(&subgraph_handle);
        let mut all_pins = pin_count;
        let mut local_pins = pin_count;
        let mut aggregate_has_no_connect = has_no_connect;
        let mut aggregate_has_local_hierarchy = has_local_hierarchy;
        let driver_name = live_reduced_subgraph_effective_driver_connection(&subgraph)
            .borrow()
            .name
            .clone();

        if !driver_name.is_empty() {
            for neighbor_handle in subgraphs_by_name.get(&driver_name).into_iter().flatten() {
                if Rc::ptr_eq(neighbor_handle, &subgraph_handle) {
                    continue;
                }

                let neighbor = neighbor_handle.borrow();
                let neighbor_pin_count = neighbor.base_pins.len();
                let neighbor_has_local_hierarchy =
                    !neighbor.hier_sheet_pins.is_empty() || !neighbor.hier_ports.is_empty();

                all_pins += neighbor_pin_count;
                aggregate_has_no_connect |= neighbor.has_no_connect;

                if neighbor.sheet_instance_path == subgraph.sheet_instance_path {
                    local_pins += neighbor_pin_count;
                    aggregate_has_local_hierarchy |= neighbor_has_local_hierarchy;
                }
            }
        }

        label_subgraphs.push(ReducedProjectLabelConnectivitySubgraph {
            diagnostic_path: subgraph
                .label_links
                .first()
                .map(|label| label.borrow().schematic_path.clone())
                .unwrap_or_default(),
            all_pins,
            local_pins,
            has_no_connect: aggregate_has_no_connect,
            has_multiple_drivers,
            has_local_hierarchy: aggregate_has_local_hierarchy,
            has_bus_member_hierarchy_route,
            driver_is_bus: matches!(
                live_reduced_subgraph_effective_driver_connection(&subgraph)
                    .borrow()
                    .connection_type,
                ReducedProjectConnectionType::Bus | ReducedProjectConnectionType::BusGroup
            ),
            label_links: subgraph
                .label_links
                .iter()
                .map(|label| live_reduced_label_link_snapshot(&label.borrow()))
                .collect(),
            subgraph_rank,
        });
    }

    label_subgraphs
}

#[cfg_attr(not(test), allow(dead_code))]
// upstream: CONNECTION_GRAPH::ercCheckNoConnects same-name label cache branch or none
// parity_status: partial
// local_kind: local-only-transitional
// divergence: still falls back to reduced snapshots for hand-built test graphs, but production
// cache building now reads retained live label owners
// local_only_reason: keeps global/local label name ownership on the shared graph owner and starts
// retiring projected reduced label-link scans from ERC-facing paths
// replaced_by: fuller live `CONNECTION_SUBGRAPH` / label item owner graph
// remove_when: ERC can query live same-name label presence directly from graph item links
pub(crate) fn reduced_project_label_name_caches(
    graph: &ReducedProjectNetGraph,
) -> std::borrow::Cow<'_, ReducedProjectLabelNameCaches> {
    if graph.label_name_caches.global_names.is_empty()
        && graph.label_name_caches.local_names_by_sheet.is_empty()
    {
        // Hand-built graphs without the cached sets (and builder
        // graphs with no labels): build on demand from the entries.
        let mut global_names = BTreeSet::new();
        let mut local_names_by_sheet: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();

        for label in reduced_project_named_label_entries(graph).iter() {
            match label.kind {
                LabelKind::Global => {
                    global_names.insert(label.local_name.clone());
                }
                LabelKind::Local | LabelKind::Hierarchical => {
                    local_names_by_sheet
                        .entry(label.sheet_instance_path.clone())
                        .or_default()
                        .insert(label.local_name.clone());
                }
                LabelKind::Directive => {}
            }
        }

        return std::borrow::Cow::Owned(ReducedProjectLabelNameCaches {
            global_names,
            local_names_by_sheet,
        });
    }
    std::borrow::Cow::Borrowed(&graph.label_name_caches)
}

pub(super) fn build_reduced_project_label_name_caches(
    named_label_entries: &[ReducedProjectNamedLabelEntry],
) -> ReducedProjectLabelNameCaches {
    let mut global_names = BTreeSet::new();
    let mut local_names_by_sheet: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();

    for label in named_label_entries {
        match label.kind {
            LabelKind::Global => {
                global_names.insert(label.local_name.clone());
            }
            LabelKind::Local | LabelKind::Hierarchical => {
                local_names_by_sheet
                    .entry(label.sheet_instance_path.clone())
                    .or_default()
                    .insert(label.local_name.clone());
            }
            LabelKind::Directive => {}
        }
    }

    ReducedProjectLabelNameCaches {
        global_names,
        local_names_by_sheet,
    }
}

pub(super) fn live_reduced_project_named_label_entries(
    graph: &ReducedProjectNetGraph,
) -> Vec<ReducedProjectNamedLabelEntry> {
    live_reduced_project_named_label_entries_from_handles(&graph.live_subgraphs)
}

pub(super) fn live_reduced_project_named_label_entries_from_handles(
    live_subgraphs: &[LiveReducedSubgraphHandle],
) -> Vec<ReducedProjectNamedLabelEntry> {
    let mut labels = Vec::new();

    for (subgraph_seq, handle) in live_subgraphs.iter().enumerate() {
        let subgraph = handle.borrow();
        for label in &subgraph.label_links {
            let label = label.borrow();
            match label.kind {
                LabelKind::Local | LabelKind::Global | LabelKind::Hierarchical => {
                    let local_name = if label.shown_text_local_name.is_empty() {
                        label.connection.borrow().local_name.clone()
                    } else {
                        label.shown_text_local_name.clone()
                    };
                    labels.push(ReducedProjectNamedLabelEntry {
                        kind: label.kind,
                        sheet_instance_path: subgraph.sheet_instance_path.clone(),
                        local_name,
                        schematic_path: label.schematic_path.clone(),
                        at: label.at,
                        label_uuid: label.label_uuid.clone(),
                        net_name: label.driver_connection.borrow().name.clone(),
                        source_item_index: label.source_item_index,
                        subgraph_seq,
                    });
                }
                LabelKind::Directive => {}
            }
        }
    }

    labels
}

pub(super) fn reduced_project_named_label_entries_in_reduced_graph(
    graph: &ReducedProjectNetGraph,
) -> Vec<ReducedProjectNamedLabelEntry> {
    let mut labels = Vec::new();

    for (subgraph_seq, subgraph) in graph.subgraphs.iter().enumerate() {
        for label in &subgraph.label_links {
            if label.kind == LabelKind::Directive {
                continue;
            }

            labels.push(ReducedProjectNamedLabelEntry {
                kind: label.kind,
                sheet_instance_path: subgraph.sheet_instance_path.clone(),
                local_name: label.connection.local_name.clone(),
                schematic_path: label.schematic_path.clone(),
                at: label.at,
                label_uuid: label.label_uuid.clone(),
                net_name: label.connection.name.clone(),
                source_item_index: label.source_item_index,
                subgraph_seq,
            });
        }
    }

    labels
}

#[cfg_attr(not(test), allow(dead_code))]
// upstream: assorted `ERC_TESTER` label-name scans or none
// parity_status: partial
// local_kind: local-only-transitional
// divergence: still falls back to reduced named label snapshots for hand-built test graphs and
// still lacks final `SCH_LABEL_BASE` marker attachment
// local_only_reason: keeps named label ownership on the shared graph owner and starts retiring
// projected reduced label-link flatmaps from ERC-facing paths
// replaced_by: fuller live `CONNECTION_SUBGRAPH` / label item owner graph
// remove_when: ERC can query live named label items directly from graph item links
pub(crate) fn reduced_project_named_label_entries(
    graph: &ReducedProjectNetGraph,
) -> std::borrow::Cow<'_, [ReducedProjectNamedLabelEntry]> {
    if graph.named_label_entries.is_empty() {
        // Hand-built graphs without the cached entries (and builder
        // graphs with no labels): recompute on demand.
        if !graph.live_subgraphs.is_empty() {
            return std::borrow::Cow::Owned(live_reduced_project_named_label_entries(graph));
        }
        return std::borrow::Cow::Owned(
            reduced_project_named_label_entries_in_reduced_graph(graph),
        );
    }
    std::borrow::Cow::Borrowed(&graph.named_label_entries)
}

#[cfg_attr(not(test), allow(dead_code))]
// upstream: CONNECTION_GRAPH::ercCheckSingleGlobalLabel() exercised label-count slice or none
// parity_status: partial
// local_kind: local-only-transitional
// divergence: still counts reduced named label snapshots instead of live label item owners and
// marker attachments
// local_only_reason: keeps single-global label aggregation on the shared graph owner instead of
// duplicating reduced label-entry scans inside ERC
// replaced_by: fuller live `CONNECTION_SUBGRAPH` / label item owner graph
// remove_when: ERC can query live single-global label conflicts directly from graph item links
pub(crate) fn reduced_project_single_global_labels(
    graph: &ReducedProjectNetGraph,
) -> Vec<ReducedProjectSingleGlobalLabel> {
    let mut label_data =
        BTreeMap::<String, (usize, Option<(std::path::PathBuf, PointKey, Option<String>)>)>::new();

    for label in reduced_project_named_label_entries(graph)
        .iter()
        .filter(|label| label.kind == LabelKind::Global)
    {
        let entry = label_data.entry(label.local_name.clone()).or_insert_with(|| {
            (
                0,
                Some((
                    label.schematic_path.clone(),
                    label.at,
                    label.label_uuid.clone(),
                )),
            )
        });
        entry.0 += 1;

        if entry.0 > 1 {
            entry.1 = None;
        }
    }

    label_data
        .into_iter()
        .filter_map(|(local_name, (count, first))| {
            if count != 1 {
                return None;
            }
            let (schematic_path, at, label_uuid) = first?;
            Some(ReducedProjectSingleGlobalLabel {
                local_name,
                schematic_path,
                at,
                label_uuid,
            })
        })
        .collect()
}

#[cfg_attr(not(test), allow(dead_code))]
// upstream: ERC_TESTER::TestSameLocalGlobalLabel() exercised label-name collision slice or none
// parity_status: partial
// local_kind: local-only-transitional
// divergence: still compares reduced named label snapshots instead of live marker-owned label items
// local_only_reason: keeps local-vs-global label collision aggregation on the shared graph owner
// instead of duplicating reduced label-entry scans inside ERC
// replaced_by: fuller live `CONNECTION_SUBGRAPH` / label item owner graph
// remove_when: ERC can query live local-vs-global label conflicts directly from graph item links
pub(crate) fn reduced_project_same_local_global_label_conflicts(
    graph: &ReducedProjectNetGraph,
) -> Vec<ReducedProjectSameLocalGlobalLabelConflict> {
    let mut globals =
        BTreeMap::<String, (std::path::PathBuf, PointKey, Option<String>)>::new();
    let mut locals = BTreeSet::<String>::new();

    for label in reduced_project_named_label_entries(graph).iter() {
        match label.kind {
            LabelKind::Global => {
                globals.entry(label.local_name.clone()).or_insert((
                    label.schematic_path.clone(),
                    label.at,
                    label.label_uuid.clone(),
                ));
            }
            LabelKind::Local => {
                locals.insert(label.local_name.clone());
            }
            _ => {}
        }
    }

    globals
        .into_iter()
        .filter_map(|(local_name, (diagnostic_path, at, global_label_uuid))| {
            locals.contains(&local_name).then_some(
                ReducedProjectSameLocalGlobalLabelConflict {
                    diagnostic_path,
                    at,
                    global_label_uuid,
                    local_name,
                },
            )
        })
        .collect()
}

pub(super) fn reduced_project_child_sheet_path_for_sheet<'a>(
    project: &'a SchematicProject,
    parent_path: &LoadedSheetPath,
    sheet: &crate::model::Sheet,
) -> Option<&'a LoadedSheetPath> {
    project.child_sheet_path_for_uuid(
        &parent_path.instance_path,
        sheet.uuid.as_deref(),
    )
}

#[cfg_attr(not(test), allow(dead_code))]
// upstream: CONNECTION_GRAPH::ercCheckHierSheets or none
// parity_status: partial
// local_kind: local-only-transitional
// divergence: still emits reduced hierarchical-sheet events using loaded project sheets and graph
// helpers instead of live `SCH_SHEET_PATH`, `SCH_SHEET_PIN::IsDangling()`, and marker owners
// local_only_reason: keeps hierarchical sheet mismatch/dangling event generation on the shared
// graph-owner boundary instead of rebuilding it inside ERC
// replaced_by: fuller live `CONNECTION_GRAPH::ercCheckHierSheets()` owner graph
// remove_when: ERC can consume live hierarchical-sheet events directly from graph/sheet owners
pub(crate) fn reduced_project_hierarchical_sheet_events(
    project: &SchematicProject,
    graph: &ReducedProjectNetGraph,
) -> Vec<ReducedProjectHierarchicalSheetEvent> {
    let mut events = Vec::new();
    // Sheet-pin and child-label name sets are pure functions of
    // (parent instance, child UUID) / child instance; memoize per
    // sheet item instead of rescanning handles per Sheet item.
    let mut sheet_pin_names_cache: BTreeMap<
        String,
        BTreeMap<Option<String>, std::collections::BTreeSet<String>>,
    > = BTreeMap::new();
    let mut child_label_names_cache: BTreeMap<String, std::collections::BTreeSet<String>> =
        BTreeMap::new();

    for sheet_path in &project.sheet_paths {
        let Some(schematic) = project.schematic(&sheet_path.schematic_path) else {
            continue;
        };

        if project
            .parent_sheet_path(&sheet_path.instance_path)
            .is_none()
        {
            for (name, path, at) in
                reduced_project_hier_port_entries_in_sheet(graph, &sheet_path.instance_path)
            {
                events.push(ReducedProjectHierarchicalSheetEvent::RootHierLabel {
                    name,
                    diagnostic_path: path,
                    at,
                });
            }
        }

        for item in &schematic.screen.items {
            let SchItem::Sheet(sheet) = item else {
                continue;
            };

            for pin in &sheet.pins {
                if reduced_project_sheet_pin_is_dangling(
                    graph,
                    sheet_path,
                    pin.at,
                    sheet.uuid.as_deref(),
                ) {
                    events.push(ReducedProjectHierarchicalSheetEvent::DanglingSheetPin {
                        name: pin.name.clone(),
                        diagnostic_path: sheet_path.schematic_path.clone(),
                        at: PointKey(pin.at[0].to_bits(), pin.at[1].to_bits()),
                    });
                }
            }

            let Some(_) = sheet.uuid.as_deref() else {
                continue;
            };
            let Some(child_sheet_path) =
                reduced_project_child_sheet_path_for_sheet(project, sheet_path, sheet)
            else {
                continue;
            };
            let pins = sheet_pin_names_cache
                .entry(sheet_path.instance_path.clone())
                .or_default()
                .entry(sheet.uuid.clone())
                .or_insert_with(|| {
                    reduced_project_sheet_pin_names(
                        graph,
                        &sheet_path.instance_path,
                        sheet.uuid.as_deref(),
                    )
                });
            let child_labels = child_label_names_cache
                .entry(child_sheet_path.instance_path.clone())
                .or_insert_with(|| {
                    reduced_project_hier_port_names_in_sheet(
                        graph,
                        &child_sheet_path.instance_path,
                    )
                });

            for name in pins.difference(&child_labels) {
                // upstream: marker at the unmatched sheet pin
                let at = sheet
                    .pins
                    .iter()
                    .find(|pin| &pin.name == name)
                    .map(|pin| PointKey(pin.at[0].to_bits(), pin.at[1].to_bits()))
                    .unwrap_or(PointKey(0, 0));
                events.push(ReducedProjectHierarchicalSheetEvent::MissingChildLabel {
                    name: name.clone(),
                    diagnostic_path: sheet_path.schematic_path.clone(),
                    at,
                });
            }

            for name in child_labels.difference(&pins) {
                // upstream: marker at the unmatched hierarchical label
                let at = reduced_project_hier_port_entries_in_sheet(
                    graph,
                    &child_sheet_path.instance_path,
                )
                .into_iter()
                .find(|(entry_name, _, _)| entry_name == name)
                .map(|(_, _, at)| at)
                .unwrap_or(PointKey(0, 0));
                events.push(ReducedProjectHierarchicalSheetEvent::MissingParentPin {
                    name: name.clone(),
                    diagnostic_path: child_sheet_path.schematic_path.clone(),
                    at,
                });
            }
        }
    }

    events
}

#[cfg_attr(not(test), allow(dead_code))]
// upstream: CONNECTION_GRAPH::ercCheckBusToNetConflicts `RunERC()` slice or none
// parity_status: partial
// local_kind: local-only-transitional
// divergence: still emits reduced diagnostic events and falls back for hand-built reduced test
// graphs, but production classification now reads the active live subgraph owner
// local_only_reason: keeps bus-to-net conflict event collection on the shared graph owner and
// starts retiring projected reduced snapshot classification from ERC-facing paths
// replaced_by: fuller live `CONNECTION_SUBGRAPH` / marker owner graph
// remove_when: ERC can consume live bus-to-net conflict events directly from graph item links
pub(crate) fn reduced_project_bus_to_net_conflicts(
    graph: &ReducedProjectNetGraph,
) -> Vec<ReducedProjectBusToNetConflictEvent> {
    let mut events = Vec::new();

    if !graph.live_subgraphs.is_empty() {
        for subgraph in live_reduced_project_run_erc_subgraph_handles(graph).iter() {
            if let Some(conflict) = live_reduced_subgraph_bus_to_net_conflict(subgraph) {
                events.push(ReducedProjectBusToNetConflictEvent {
                    diagnostic_path: conflict.diagnostic_path,
                    at: conflict.at,
                });
            }
        }
    } else {
        for index in reduced_project_run_erc_subgraph_indexes(graph) {
            let Some(subgraph) = graph.subgraphs.get(index) else {
                continue;
            };

            if let Some(conflict) = reduced_project_subgraph_bus_to_net_conflict(subgraph) {
                events.push(ReducedProjectBusToNetConflictEvent {
                    diagnostic_path: conflict.diagnostic_path,
                    at: conflict.at,
                });
            }
        }
    }

    events
}

// upstream: CONNECTION_GRAPH::ercCheckNoConnects unique-pins `SCH_PIN::IsStacked()` branch or
// none
// parity_status: partial
// local_kind: local-only-transitional
// divergence: still approximates `SCH_PIN::IsStacked()` from reduced pin snapshots instead of
// live `SCH_PIN` item identity
// local_only_reason: keeps the exercised stacked-pin suppression on the shared graph owner while
// final live pin identity is still reduced
// replaced_by: fuller live `SCH_PIN` / `CONNECTION_SUBGRAPH` owner graph
// remove_when: no-connect classification can deduplicate live pin owners directly
pub(super) fn reduced_base_pins_are_stacked(lhs: &ReducedProjectBasePin, rhs: &ReducedProjectBasePin) -> bool {
    // upstream: SCH_PIN::IsStacked() — same parent, same position, same
    // name, and types equal or either side passive/free (PT_NIC).
    let is_passive_or_nic = |electrical_type: &Option<String>| {
        matches!(
            electrical_type.as_deref(),
            Some("passive") | Some("free")
        )
    };
    lhs.key.sheet_instance_path == rhs.key.sheet_instance_path
        && lhs.key.symbol_uuid == rhs.key.symbol_uuid
        && lhs.key.name == rhs.key.name
        && (lhs.electrical_type == rhs.electrical_type
            || is_passive_or_nic(&lhs.electrical_type)
            || is_passive_or_nic(&rhs.electrical_type))
        && lhs.key.at == rhs.key.at
}

// upstream: CONNECTION_GRAPH::ercCheckNoConnects unique-pins `SCH_PIN::IsStacked()` branch or
// none
// parity_status: partial
// local_kind: local-only-transitional
// divergence: still approximates stacked-pin uniqueness from reduced pin snapshots instead of
// live `SCH_PIN::IsStacked()` item identity
// local_only_reason: centralizes explicit no-connect stacked-pin suppression on the shared graph
// owner so reduced/live branches do not drift
// replaced_by: fuller live `SCH_PIN` / `CONNECTION_SUBGRAPH` owner graph
// remove_when: no-connect classification can deduplicate live pin owners directly
// Live-owner form of reduced_base_pins_are_stacked over pin
// payloads: the predicate reads only key/electrical_type, so no
// projected pin snapshots (which clone both connections) are made.
pub(super) fn live_base_pins_are_stacked(lhs: &LiveReducedBasePin, rhs: &LiveReducedBasePin) -> bool {
    let is_passive_or_nic = |electrical_type: &Option<String>| {
        matches!(
            electrical_type.as_deref(),
            Some("passive") | Some("free")
        )
    };
    lhs.pin.key.sheet_instance_path == rhs.pin.key.sheet_instance_path
        && lhs.pin.key.symbol_uuid == rhs.pin.key.symbol_uuid
        && lhs.pin.key.name == rhs.pin.key.name
        && (lhs.pin.electrical_type == rhs.pin.electrical_type
            || is_passive_or_nic(&lhs.pin.electrical_type)
            || is_passive_or_nic(&rhs.pin.electrical_type))
        && lhs.pin.key.at == rhs.pin.key.at
}

pub(super) fn live_unique_stacked_pin_count(pins: &[LiveReducedBasePinHandle]) -> usize {
    let mut unique_pins = Vec::<&LiveReducedBasePinHandle>::new();

    for pin in pins {
        if unique_pins
            .iter()
            .any(|existing| {
                live_base_pins_are_stacked(&existing.borrow(), &pin.borrow())
            })
        {
            continue;
        }

        unique_pins.push(pin);
        // Callers only distinguish 0 / 1 / more-than-one.
        if unique_pins.len() >= 2 {
            return 2;
        }
    }

    unique_pins.len()
}

pub(super) fn reduced_unique_stacked_pin_count<'a>(
    pins: impl IntoIterator<Item = &'a ReducedProjectBasePin>,
) -> usize {
    let mut unique_pins = Vec::<&ReducedProjectBasePin>::new();

    for pin in pins {
        if unique_pins
            .iter()
            .any(|existing| reduced_base_pins_are_stacked(existing, pin))
        {
            continue;
        }

        unique_pins.push(pin);
        // Callers only distinguish 0 / 1 / more-than-one.
        if unique_pins.len() >= 2 {
            return 2;
        }
    }

    unique_pins.len()
}

// upstream: CONNECTION_GRAPH::ercCheckNoConnects no-connect suppression
//   via SCH_SYMBOL::GetPin(position) over screen-overlapping symbols —
//   returns true when some symbol's FIRST pin at the position (m_pins
//   order, unit/body-style filtered by the selected-unit projection)
//   has type PT_NC. A PT_NC pin lives in its own subgraph, so the
//   lookup must be graph-global on the sheet occurrence, not scoped
//   to the flagged subgraph's base pins.
// parity_status: partial
// local_kind: upstream-native
// divergence: m_pins order for same-position pins is approximated by
//   SCH_PIN::compare's StrNumCmp(number) key (same type/layer/unit
//   after projection filtering); symbol identity falls back to
//   reference when the pin carries no symbol uuid (hand-built graphs)
pub(super) fn reduced_nc_pin_suppresses_no_connect(
    graph: &ReducedProjectNetGraph,
    sheet_instance_path: &str,
    at: PointKey,
) -> bool {
    // (symbol_uuid, reference) -> (number, electrical_type) of the
    // first pin at the point in StrNumCmp order
    let mut first_by_symbol: BTreeMap<
        (Option<String>, Option<String>),
        (String, Option<String>),
    > = BTreeMap::new();
    for subgraph in &graph.subgraphs {
        for base_pin in &subgraph.base_pins {
            if base_pin.key.sheet_instance_path != sheet_instance_path || base_pin.key.at != at {
                continue;
            }
            let number = base_pin.number.clone().unwrap_or_default();
            let group = (
                base_pin.key.symbol_uuid.clone(),
                base_pin.reference.clone(),
            );
            let replace = match first_by_symbol.get(&group) {
                Some((best_number, _)) => {
                    crate::netlist::str_num_cmp(&number, best_number, false)
                        == std::cmp::Ordering::Less
                }
                None => true,
            };
            if replace {
                first_by_symbol
                    .insert(group, (number, base_pin.electrical_type.clone()));
            }
        }
    }
    first_by_symbol
        .values()
        .any(|(_, electrical_type)| electrical_type.as_deref() == Some("no_connect"))
}

// Live-handle form of the GetPin(position) suppression set, built
// before any subgraph borrow is held (the outcome loop borrows each
// subgraph while iterating it).
pub(super) fn live_nc_suppressed_points(
    graph: &ReducedProjectNetGraph,
) -> std::collections::BTreeSet<(String, PointKey)> {
    let mut first_by_symbol: BTreeMap<
        (String, PointKey, Option<String>, Option<String>),
        (String, Option<String>),
    > = BTreeMap::new();
    for subgraph_handle in &graph.live_subgraphs {
        for base_pin_handle in &subgraph_handle.borrow().base_pins {
            let base_pin = base_pin_handle.borrow();
            let payload = &base_pin.pin;
            let number = payload.number.clone().unwrap_or_default();
            let group = (
                payload.key.sheet_instance_path.clone(),
                payload.key.at,
                payload.key.symbol_uuid.clone(),
                payload.reference.clone(),
            );
            let replace = match first_by_symbol.get(&group) {
                Some((best_number, _)) => {
                    crate::netlist::str_num_cmp(&number, best_number, false)
                        == std::cmp::Ordering::Less
                }
                None => true,
            };
            if replace {
                first_by_symbol
                    .insert(group, (number, payload.electrical_type.clone()));
            }
        }
    }
    first_by_symbol
        .iter()
        .filter(|(_, (_, electrical_type))| {
            electrical_type.as_deref() == Some("no_connect")
        })
        .map(|((sheet, at, _, _), _)| (sheet.clone(), *at))
        .collect()
}

#[cfg_attr(not(test), allow(dead_code))]
// upstream: CONNECTION_GRAPH::ercCheckNoConnects explicit no-connect branch or none
// parity_status: partial
// local_kind: local-only-transitional
// divergence: still evaluates reduced no-connect points and reduced same-name subgraph indexes
// instead of live `m_no_connect` plus `m_net_name_to_subgraphs_map` item owners
// local_only_reason: keeps explicit no-connect marker classification on the shared graph owner
// instead of duplicating reduced subgraph and same-name aggregation scans inside ERC
// replaced_by: fuller live `CONNECTION_SUBGRAPH` / no-connect item owner graph
// remove_when: ERC can query live no-connect marker outcomes directly from graph item links
pub(crate) fn reduced_project_no_connect_marker_outcomes(
    graph: &ReducedProjectNetGraph,
) -> Vec<ReducedProjectNoConnectMarkerOutcome> {
    if !graph.live_subgraphs.is_empty() {
        return live_reduced_project_no_connect_marker_outcomes(graph);
    }

    let mut outcomes = Vec::new();
    let mut seen = BTreeSet::new();

    for index in 0..graph.subgraphs.len() {
        let Some(subgraph) = graph.subgraphs.get(index) else {
            continue;
        };

        if subgraph.no_connect_points.is_empty() {
            continue;
        }

        if !seen.insert((subgraph.sheet_instance_path.clone(), subgraph.subgraph_code)) {
            continue;
        }

        let has_unique_label =
            !subgraph.label_links.is_empty() || !subgraph.hier_ports.is_empty();
        let driver_connection = reduced_project_effective_driver_connection(&subgraph);
        let (unique_pin_count, has_unique_label) = if driver_connection.name.is_empty() {
            (
                reduced_unique_stacked_pin_count(subgraph.base_pins.iter()),
                has_unique_label,
            )
        } else {
            let unique_pin_count = reduced_unique_stacked_pin_count(
                graph
                    .subgraphs_by_name
                    .get(&driver_connection.name)
                    .into_iter()
                    .flat_map(|indexes| indexes.iter())
                    .filter_map(|index| graph.subgraphs.get(*index))
                    .flat_map(|neighbor| neighbor.base_pins.iter()),
            );
            let has_unique_label = graph
                .subgraphs_by_name
                .get(&driver_connection.name)
                .into_iter()
                .flat_map(|indexes| indexes.iter())
                .filter_map(|index| graph.subgraphs.get(*index))
                .any(|neighbor| {
                    !neighbor.label_links.is_empty() || !neighbor.hier_ports.is_empty()
                });
            (unique_pin_count, has_unique_label)
        };

        for no_connect_point in &subgraph.no_connect_points {
            let has_sheet_pin = subgraph
                .hier_sheet_pins
                .iter()
                .any(|pin| pin.at == no_connect_point.at);
            let has_hierarchical_label = subgraph
                .hier_ports
                .iter()
                .any(|label| label.at == no_connect_point.at);
            let has_nc_pin = reduced_nc_pin_suppresses_no_connect(
                graph,
                &subgraph.sheet_instance_path,
                no_connect_point.at,
            );

            if has_sheet_pin || has_hierarchical_label || has_nc_pin {
                continue;
            }

            if unique_pin_count <= 1 {
                if unique_pin_count == 0 && !has_unique_label {
                    outcomes.push(ReducedProjectNoConnectMarkerOutcome::Dangling {
                        diagnostic_path: no_connect_point.schematic_path.clone(),
                    });
                }

                continue;
            }

            outcomes.push(ReducedProjectNoConnectMarkerOutcome::Connected {
                diagnostic_path: no_connect_point.schematic_path.clone(),
            });
        }
    }

    outcomes
}

// upstream: CONNECTION_GRAPH::ercCheckNoConnects explicit no-connect branch or none
// parity_status: partial
// local_kind: local-only-transitional
// divergence: still evaluates reduced live no-connect points and same-name live subgraph handles
// instead of final `m_no_connect` plus `m_net_name_to_subgraphs_map` item owners
// local_only_reason: moves explicit no-connect marker classification onto the active live subgraph
// owner while final no-connect item ownership is still reduced
// replaced_by: fuller live `CONNECTION_SUBGRAPH` / no-connect item owner graph
// remove_when: ERC can query final live no-connect marker outcomes directly from graph item links
pub(super) fn live_reduced_project_no_connect_marker_outcomes(
    graph: &ReducedProjectNetGraph,
) -> Vec<ReducedProjectNoConnectMarkerOutcome> {
    let mut outcomes = Vec::new();
    let mut seen = BTreeSet::new();
    let nc_suppressed_points = live_nc_suppressed_points(graph);
    let subgraphs_by_name = live_reduced_subgraphs_by_name(graph);

    for subgraph_handle in graph
        .live_subgraphs
        .iter()
        .filter(|subgraph| !subgraph.borrow().no_connect_points.is_empty())
    {
        let subgraph_id = live_subgraph_handle_id(&subgraph_handle);
        let sheet_instance_path = subgraph_handle.borrow().sheet_instance_path.clone();

        if !seen.insert((sheet_instance_path.clone(), subgraph_id)) {
            continue;
        }

        let subgraph = subgraph_handle.borrow();

        // Unique counts are subgraph-constant (driver name fixed per
        // subgraph); compute once instead of per no-connect point.
        let has_unique_label =
            !subgraph.label_links.is_empty() || !subgraph.hier_ports.is_empty();
        let driver_name = live_reduced_subgraph_effective_driver_connection(&subgraph)
            .borrow()
            .name
            .clone();
        let (unique_pin_count, has_unique_label) = if driver_name.is_empty() {
            (
                live_unique_stacked_pin_count(&subgraph.base_pins),
                has_unique_label,
            )
        } else {
            let neighbor_base_pins = subgraphs_by_name
                .get(&driver_name)
                .into_iter()
                .flat_map(|neighbors| neighbors.iter())
                .flat_map(|neighbor| neighbor.borrow().base_pins.clone())
                .collect::<Vec<_>>();
            let unique_pin_count = live_unique_stacked_pin_count(&neighbor_base_pins);
            let has_unique_label = subgraphs_by_name
                .get(&driver_name)
                .into_iter()
                .flat_map(|neighbors| neighbors.iter())
                .any(|neighbor| {
                    let neighbor = neighbor.borrow();
                    !neighbor.label_links.is_empty() || !neighbor.hier_ports.is_empty()
                });
            (unique_pin_count, has_unique_label)
        };

        for no_connect_point in &subgraph.no_connect_points {
            let has_sheet_pin = subgraph
                .hier_sheet_pins
                .iter()
                .any(|pin| pin.borrow().at == no_connect_point.at);
            let has_hierarchical_label = subgraph
                .hier_ports
                .iter()
                .any(|label| label.borrow().at == no_connect_point.at);
            let has_nc_pin = nc_suppressed_points
                .contains(&(sheet_instance_path.clone(), no_connect_point.at));

            if has_sheet_pin || has_hierarchical_label || has_nc_pin {
                continue;
            }

            if unique_pin_count <= 1 {
                if unique_pin_count == 0 && !has_unique_label {
                    outcomes.push(ReducedProjectNoConnectMarkerOutcome::Dangling {
                        diagnostic_path: no_connect_point.schematic_path.clone(),
                    });
                }

                continue;
            }

            outcomes.push(ReducedProjectNoConnectMarkerOutcome::Connected {
                diagnostic_path: no_connect_point.schematic_path.clone(),
            });
        }
    }

    outcomes
}

// upstream: CONNECTION_GRAPH::ercCheckNoConnects multi-pin power-symbol connected-items branch or
// none
// parity_status: partial
// local_kind: local-only-transitional
// divergence: still approximates `SCH_PIN::ConnectedItems()` from reduced point-local graph
// ownership instead of live `SCH_PIN` item links
// local_only_reason: keeps the exercised per-pin graphical-connection probe on the shared graph
// owner instead of rebuilding point-local ownership scans inside ERC
// replaced_by: fuller live `SCH_PIN` / `CONNECTION_SUBGRAPH` owner graph
// remove_when: pin-not-connected checks can query per-pin live connected-item state directly
pub(super) fn reduced_project_pin_has_point_local_connection(
    subgraph: &ReducedProjectSubgraphEntry,
    pin: &ReducedProjectBasePin,
) -> bool {
    let at = pin.key.at;

    subgraph
        .wire_items
        .iter()
        .any(|item| item.start == at || item.end == at)
        || subgraph
            .bus_items
            .iter()
            .any(|item| item.start == at || item.end == at)
        || subgraph.label_links.iter().any(|label| label.at == at)
        || subgraph
            .no_connect_points
            .iter()
            .any(|point| point.at == at)
        || subgraph.hier_sheet_pins.iter().any(|pin| pin.at == at)
        || subgraph.hier_ports.iter().any(|port| port.at == at)
        || subgraph.base_pins.iter().any(|other_pin| {
            other_pin.key.at == at && !reduced_base_pins_are_stacked(other_pin, pin)
        })
}

// upstream: CONNECTION_GRAPH::ercCheckNoConnects multi-pin power-symbol connected-items branch or
// none
// parity_status: partial
// local_kind: local-only-transitional
// divergence: still approximates `SCH_PIN::ConnectedItems()` from reduced live point-local owners
// instead of final live `SCH_PIN` item links
// local_only_reason: keeps the exercised per-pin graphical-connection probe on the active live
// graph owner instead of rebuilding point-local ownership scans inside ERC
// replaced_by: fuller live `SCH_PIN` / `CONNECTION_SUBGRAPH` owner graph
// remove_when: pin-not-connected checks can query per-pin live connected-item state directly
pub(super) fn live_reduced_pin_has_point_local_connection(
    subgraph: &LiveReducedSubgraph,
    pin: &LiveReducedBasePin,
) -> bool {
    let at = pin.pin.key.at;

    subgraph.wire_items.iter().any(|item| {
        let item = item.borrow();
        item.start == at || item.end == at
    }) || subgraph.bus_items.iter().any(|item| {
        let item = item.borrow();
        item.start == at || item.end == at
    }) || subgraph
        .label_links
        .iter()
        .any(|label| label.borrow().at == at)
        || subgraph
            .no_connect_points
            .iter()
            .any(|point| point.at == at)
        || subgraph
            .hier_sheet_pins
            .iter()
            .any(|pin| pin.borrow().at == at)
        || subgraph
            .hier_ports
            .iter()
            .any(|port| port.borrow().at == at)
        || subgraph.base_pins.iter().any(|other_pin| {
            let other_pin = other_pin.borrow();
            other_pin.pin.key.at == at
                && !(other_pin.pin.key.sheet_instance_path == pin.pin.key.sheet_instance_path
                    && other_pin.pin.key.symbol_uuid == pin.pin.key.symbol_uuid
                    && other_pin.pin.key.name == pin.pin.key.name
                    && other_pin.pin.electrical_type == pin.pin.electrical_type
                    && other_pin.pin.key.at == pin.pin.key.at)
        })
}

#[cfg_attr(not(test), allow(dead_code))]
// upstream: CONNECTION_GRAPH::ercCheckNoConnects pin-without-no-connect branch or none
// parity_status: partial
// local_kind: local-only-transitional
// divergence: still falls back to reduced snapshots for hand-built test graphs, but production
// candidate selection now reads the active live subgraph owner instead of projected subgraphs
// local_only_reason: keeps pin-not-connected candidate selection on the shared graph owner instead
// of duplicating reduced subgraph scans inside ERC
// replaced_by: fuller live `CONNECTION_SUBGRAPH` / pin owner graph
// remove_when: ERC can query live pin-not-connected candidates directly from graph item links
pub(crate) fn reduced_project_pin_not_connected_candidates(
    graph: &ReducedProjectNetGraph,
    label_name_caches: &ReducedProjectLabelNameCaches,
) -> Vec<ReducedProjectPinNotConnectedCandidate> {
    if !graph.live_subgraphs.is_empty() {
        return live_reduced_project_pin_not_connected_candidates(graph, label_name_caches);
    }

    let mut candidates = Vec::new();

    for (subgraph_rank, subgraph) in graph.subgraphs.iter().enumerate() {
        if subgraph.has_no_connect
            || !subgraph.no_connect_points.is_empty()
            || subgraph.base_pins.is_empty()
        {
            continue;
        }

        let mut has_other_connections = !subgraph.label_links.is_empty()
            || !subgraph.hier_sheet_pins.is_empty()
            || !subgraph.hier_ports.is_empty();
        let pins = subgraph
            .base_pins
            .iter()
            .collect::<BTreeSet<_>>()
            .into_iter()
            .collect::<Vec<_>>();

        if pins.is_empty() {
            continue;
        }

        if !has_other_connections && pins.len() > 1 {
            for test_pin in pins.iter().skip(1) {
                let shares_symbol_point = test_pin.key.symbol_uuid == pins[0].key.symbol_uuid
                    && test_pin.key.at == pins[0].key.at;
                if test_pin.key != pins[0].key && !shares_symbol_point {
                    has_other_connections = true;
                    break;
                }
            }
        }

        let mut pin = pins[0];

        for test_pin in &pins {
            if test_pin.electrical_type.as_deref() == Some("power_in") && !test_pin.is_power_symbol
            {
                pin = test_pin;
                break;
            }
        }

        if !has_other_connections && !pin.is_power_symbol {
            if label_name_caches
                .global_names
                .contains(&pin.connection.name)
                || label_name_caches
                    .local_names_by_sheet
                    .get(subgraph.sheet_instance_path.as_str())
                    .is_some_and(|names| names.contains(pin.connection.local_name.as_str()))
            {
                has_other_connections = true;
            }
        }

        let driver_connection = reduced_project_effective_driver_connection(&subgraph);
        let same_name_has_no_connect_sibling = (driver_connection.name.starts_with("Net-(")
            || driver_connection.name.starts_with("unconnected-("))
            && graph
                .subgraphs_by_name
                .get(&driver_connection.name)
                .into_iter()
                .flat_map(|indexes| indexes.iter())
                .filter_map(|index| graph.subgraphs.get(*index))
                .any(|neighbor| {
                    neighbor.subgraph_code != subgraph.subgraph_code
                        && (neighbor.has_no_connect || !neighbor.no_connect_points.is_empty())
                });

        if same_name_has_no_connect_sibling {
            continue;
        }

        if !has_other_connections
            && pin.electrical_type.as_deref() != Some("no_connect")
            && pin.electrical_type.as_deref() != Some("free")
        {
            candidates.push(ReducedProjectPinNotConnectedCandidate {
                pin_schematic_path: pin.schematic_path.clone(),
                pin_at: pin.key.at,
                pin_identity: format!(
                    "{}#{}#{}",
                    pin.key.symbol_uuid.clone().unwrap_or_default(),
                    pin.number.clone().unwrap_or_default(),
                    pin.schematic_path.display()
                ),
                subgraph_rank,
            });
        }

        if pins.len() > 1 {
            for test_pin in &pins {
                if test_pin.is_power_symbol
                    && test_pin.electrical_type.as_deref() != Some("no_connect")
                    && test_pin.electrical_type.as_deref() != Some("free")
                    && !reduced_project_pin_has_point_local_connection(&subgraph, test_pin)
                {
                    candidates.push(ReducedProjectPinNotConnectedCandidate {
                        pin_schematic_path: test_pin.schematic_path.clone(),
                        pin_at: test_pin.key.at,
                        pin_identity: format!(
                            "{}#{}#{}",
                            test_pin.key.symbol_uuid.clone().unwrap_or_default(),
                            test_pin.number.clone().unwrap_or_default(),
                            test_pin.schematic_path.display()
                        ),
                        subgraph_rank,
                    });
                }
            }
        }
    }

    candidates
}

// upstream: CONNECTION_GRAPH::ercCheckNoConnects pin-without-no-connect branch or none
// parity_status: partial
// local_kind: local-only-transitional
// divergence: still classifies reduced live pin payload instead of final
// `CONNECTION_SUBGRAPH::m_items`, `GetDriverPriority`, and live pin connected-item walks
// local_only_reason: moves the exercised pin-not-connected candidate branch onto the active live
// subgraph owner while final `SCH_PIN` item ownership is still reduced
// replaced_by: fuller live `CONNECTION_SUBGRAPH` / pin owner graph
// remove_when: ERC can query final live pin-not-connected candidates directly from graph item links
pub(super) fn live_reduced_project_pin_not_connected_candidates(
    graph: &ReducedProjectNetGraph,
    label_name_caches: &ReducedProjectLabelNameCaches,
) -> Vec<ReducedProjectPinNotConnectedCandidate> {
    let mut candidates = Vec::new();
    let subgraphs_by_name = live_reduced_subgraphs_by_name(graph);

    // upstream: CONNECTION_GRAPH::RunERC() seenDriverInstances de-duplication
    //   (same driver SCH_ITEM* across reused-screen occurrences is checked once)
    // parity_status: partial
    // local_kind: upstream-native
    // divergence: de-duplication key is the reduced driver identity with the
    //   sheet occurrence stripped, instead of the live item pointer
    // local_only_reason: none
    // replaced_by: none
    // remove_when: none
    for (_handles_index, subgraph_handle) in
        live_reduced_project_run_erc_subgraph_handles(graph).iter().enumerate()
    {
        let subgraph_rank = live_subgraph_creation_rank(graph, &subgraph_handle);
        let subgraph = subgraph_handle.borrow();

        if subgraph.has_no_connect
            || !subgraph.no_connect_points.is_empty()
            || subgraph.base_pins.is_empty()
        {
            continue;
        }

        let mut has_other_connections = !subgraph.label_links.is_empty()
            || !subgraph.hier_sheet_pins.is_empty()
            || !subgraph.hier_ports.is_empty();
        // Snapshot-BTreeSet order/dedup reproduced live: stable sort
        // by snapshot Ord compared live, then consecutive dedup
        // keeps the first-inserted among equals, as BTreeSet did.
        let mut pins = subgraph.base_pins.clone();
        pins.sort_by(|lhs, rhs| {
            live_base_pin_snapshot_cmp(&lhs.borrow(), &rhs.borrow())
        });
        pins.dedup_by(|lhs, rhs| {
            live_base_pin_snapshot_cmp(&lhs.borrow(), &rhs.borrow()) == Ordering::Equal
        });

        if pins.is_empty() {
            continue;
        }

        if !has_other_connections && pins.len() > 1 {
            for test_pin in pins.iter().skip(1) {
                let test_pin = test_pin.borrow();
                let first_pin = pins[0].borrow();
                let shares_symbol_point =
                    test_pin.pin.key.symbol_uuid == first_pin.pin.key.symbol_uuid
                        && test_pin.pin.key.at == first_pin.pin.key.at;
                if test_pin.pin.key != first_pin.pin.key && !shares_symbol_point {
                    has_other_connections = true;
                    break;
                }
            }
        }

        let mut pin = &pins[0];

        for test_pin in &pins {
            let test_pin_borrowed = test_pin.borrow();
            if test_pin_borrowed.pin.electrical_type.as_deref() == Some("power_in")
                && !test_pin_borrowed.pin.is_power_symbol
            {
                pin = test_pin;
                break;
            }
        }

        {
            let pin_borrowed = pin.borrow();
            if !has_other_connections && !pin_borrowed.pin.is_power_symbol {
                if label_name_caches
                    .global_names
                    .contains(&pin_borrowed.connection.borrow().name)
                    || {
                        let connection = pin_borrowed.connection.borrow();
                        label_name_caches
                            .local_names_by_sheet
                            .get(subgraph.sheet_instance_path.as_str())
                            .is_some_and(|names| names.contains(connection.local_name.as_str()))
                    }
                {
                    has_other_connections = true;
                }
            }
        }

        let driver_name = live_reduced_subgraph_effective_driver_connection(&subgraph)
            .borrow()
            .name
            .clone();
        let same_name_has_no_connect_sibling = (driver_name.starts_with("Net-(")
            || driver_name.starts_with("unconnected-("))
            && subgraphs_by_name
                .get(&driver_name)
                .into_iter()
                .flat_map(|neighbors| neighbors.iter())
                .any(|neighbor_handle| {
                    if Rc::ptr_eq(neighbor_handle, subgraph_handle) {
                        return false;
                    }

                    let neighbor = neighbor_handle.borrow();
                    neighbor.has_no_connect || !neighbor.no_connect_points.is_empty()
                });

        if same_name_has_no_connect_sibling {
            continue;
        }

        if !has_other_connections
            && pin.borrow().pin.electrical_type.as_deref() != Some("no_connect")
            && pin.borrow().pin.electrical_type.as_deref() != Some("free")
        {
            let pin_borrowed = pin.borrow();
            candidates.push(ReducedProjectPinNotConnectedCandidate {
                pin_schematic_path: pin_borrowed.pin.schematic_path.clone(),
                pin_at: pin_borrowed.pin.key.at,
                pin_identity: format!(
                    "{}#{}#{}",
                    pin_borrowed.pin.key.symbol_uuid.clone().unwrap_or_default(),
                    pin_borrowed.pin.number.clone().unwrap_or_default(),
                    pin_borrowed.pin.schematic_path.display()
                ),
                subgraph_rank,
            });
        }

        if pins.len() > 1 {
            for test_pin in &pins {
                let test_pin_borrowed = test_pin.borrow();
                if test_pin_borrowed.pin.is_power_symbol
                    && test_pin_borrowed.pin.electrical_type.as_deref() != Some("no_connect")
                    && test_pin_borrowed.pin.electrical_type.as_deref() != Some("free")
                    && !live_reduced_pin_has_point_local_connection(
                        &subgraph,
                        &test_pin_borrowed,
                    )
                {
                    candidates.push(ReducedProjectPinNotConnectedCandidate {
                        pin_schematic_path: test_pin_borrowed.pin.schematic_path.clone(),
                        pin_at: test_pin_borrowed.pin.key.at,
                        pin_identity: format!(
                            "{}#{}#{}",
                            test_pin_borrowed.pin.key.symbol_uuid.clone().unwrap_or_default(),
                            test_pin_borrowed.pin.number.clone().unwrap_or_default(),
                            test_pin_borrowed.pin.schematic_path.display()
                        ),
                        subgraph_rank,
                    });
                }
            }
        }
    }

    candidates
}

#[cfg_attr(not(test), allow(dead_code))]
// upstream: CONNECTION_GRAPH::ercCheckNoConnects `RunERC()` exercised output slice or none
// parity_status: partial
// local_kind: local-only-transitional
// divergence: still emits reduced no-connect events instead of live marker-attached
// `CONNECTION_SUBGRAPH` / pin owners
// local_only_reason: keeps explicit no-connect and pin-not-connected event collection on the
// shared graph owner instead of stitching reduced caches and subgraph scans together inside ERC
// replaced_by: fuller live `CONNECTION_SUBGRAPH` / no-connect item / pin owner graph
// remove_when: ERC can consume live no-connect diagnostics directly from graph item links
pub(crate) fn reduced_project_no_connect_events(
    graph: &ReducedProjectNetGraph,
) -> Vec<ReducedProjectNoConnectEvent> {
    let mut events = Vec::new();
    let label_name_caches = reduced_project_label_name_caches(graph);

    for outcome in reduced_project_no_connect_marker_outcomes(graph) {
        events.push(match outcome {
            ReducedProjectNoConnectMarkerOutcome::Dangling { diagnostic_path } => {
                ReducedProjectNoConnectEvent::MarkerDangling { diagnostic_path }
            }
            ReducedProjectNoConnectMarkerOutcome::Connected { diagnostic_path } => {
                ReducedProjectNoConnectEvent::MarkerConnected { diagnostic_path }
            }
        });
    }

    for candidate in reduced_project_pin_not_connected_candidates(graph, &label_name_caches) {
        events.push(ReducedProjectNoConnectEvent::PinNotConnected {
            diagnostic_path: candidate.pin_schematic_path,
            pin_at: candidate.pin_at,
            pin_identity: candidate.pin_identity,
            subgraph_rank: candidate.subgraph_rank,
        });
    }

    events
}

#[cfg_attr(not(test), allow(dead_code))]
// upstream: CONNECTION_GRAPH::ercCheckDanglingWireEndpoints `RunERC()` slice or none
// parity_status: partial
// local_kind: local-only-transitional
// divergence: still emits reduced diagnostic events and falls back for hand-built reduced test
// graphs, but production endpoint checks now read the active live subgraph owner
// local_only_reason: keeps dangling-endpoint event collection on the shared graph owner and starts
// retiring projected reduced endpoint-owner checks from ERC-facing paths
// replaced_by: fuller live `CONNECTION_SUBGRAPH` / line and bus-entry owner graph
// remove_when: ERC can consume live dangling-endpoint events directly from graph item links
pub(crate) fn reduced_project_dangling_wire_endpoint_events(
    graph: &ReducedProjectNetGraph,
) -> Vec<ReducedProjectDanglingWireEndpoint> {
    let mut endpoints = Vec::new();

    if !graph.live_subgraphs.is_empty() {
        // Upstream iterates each screen item in exactly one subgraph's
        // m_items; layered live copies of the same wire item must not
        // emit duplicate endpoint events for one sheet occurrence.
        let mut seen: BTreeSet<(String, String, PointKey, bool)> = BTreeSet::new();
        for (rank, subgraph) in live_reduced_project_run_erc_subgraph_handles(graph)
            .iter().cloned()
            .enumerate()
        {
            let sheet_instance_path = subgraph.borrow().sheet_instance_path.clone();
            for mut endpoint in live_reduced_subgraph_dangling_wire_endpoints(graph, &subgraph) {
                endpoint.subgraph_rank = live_subgraph_creation_rank(graph, &subgraph);
                if seen.insert((
                    sheet_instance_path.clone(),
                    endpoint.identity.clone(),
                    endpoint.at,
                    endpoint.is_bus_entry,
                )) {
                    endpoints.push(endpoint);
                }
            }
            let _ = rank;
        }
    } else {
        for (rank, index) in reduced_project_run_erc_subgraph_indexes(graph)
            .into_iter()
            .enumerate()
        {
            let Some(subgraph) = graph.subgraphs.get(index) else {
                continue;
            };

            for mut endpoint in reduced_project_subgraph_dangling_wire_endpoints(graph, subgraph) {
                endpoint.subgraph_rank = rank;
                endpoints.push(endpoint);
            }
        }
    }

    endpoints
}

#[cfg_attr(not(test), allow(dead_code))]
// upstream: CONNECTION_GRAPH::ercCheckFloatingWires `RunERC()` slice or none
// parity_status: partial
// local_kind: local-only-transitional
// divergence: still emits reduced diagnostic events and falls back for hand-built reduced test
// graphs, but production classification now reads the active live subgraph owner
// local_only_reason: keeps floating-wire event collection on the shared graph owner and starts
// retiring projected reduced item-bucket checks from ERC-facing paths
// replaced_by: fuller live `CONNECTION_SUBGRAPH` / marker owner graph
// remove_when: ERC can consume live floating-wire events directly from graph item links
pub(crate) fn reduced_project_floating_wire_events(
    graph: &ReducedProjectNetGraph,
) -> Vec<ReducedProjectFloatingWire> {
    let mut events = Vec::new();

    if !graph.live_subgraphs.is_empty() {
        // See dangling-endpoint dedup: one floating-wire marker per
        // wire item per sheet occurrence (upstream ercCheckFloatingWires
        // fires once per driver-less subgraph, and a screen item belongs
        // to exactly one subgraph).
        let mut seen: BTreeSet<(String, String)> = BTreeSet::new();
        for (rank, subgraph) in live_reduced_project_run_erc_subgraph_handles(graph)
            .iter().cloned()
            .enumerate()
        {
            if let Some(mut event) = live_reduced_subgraph_floating_wire(&subgraph) {
                event.subgraph_rank = live_subgraph_creation_rank(graph, &subgraph);
                if seen.insert((
                    subgraph.borrow().sheet_instance_path.clone(),
                    event.identity.clone(),
                )) {
                    events.push(event);
                }
            }
            let _ = rank;
        }
    } else {
        for (rank, index) in reduced_project_run_erc_subgraph_indexes(graph)
            .into_iter()
            .enumerate()
        {
            let Some(subgraph) = graph.subgraphs.get(index) else {
                continue;
            };

            if let Some(mut event) = reduced_project_subgraph_floating_wire(subgraph) {
                event.subgraph_rank = rank;
                events.push(event);
            }
        }
    }

    events
}

#[cfg_attr(not(test), allow(dead_code))]
// upstream: CONNECTION_GRAPH::ercCheckBusToBusConflicts `RunERC()` slice or none
// parity_status: partial
// local_kind: local-only-transitional
// divergence: still emits reduced diagnostic events and falls back for hand-built reduced test
// graphs, but production comparison now reads the active live subgraph owner
// local_only_reason: keeps bus-to-bus conflict event collection on the shared graph owner and
// starts retiring projected reduced snapshot comparison from ERC-facing paths
// replaced_by: fuller live `CONNECTION_SUBGRAPH` / marker owner graph
// remove_when: ERC can consume live bus-to-bus conflict events directly from graph item links
pub(crate) fn reduced_project_bus_to_bus_conflicts(
    graph: &ReducedProjectNetGraph,
) -> Vec<ReducedProjectBusToBusConflict> {
    let mut conflicts = Vec::new();

    if !graph.live_subgraphs.is_empty() {
        for subgraph in live_reduced_project_run_erc_subgraph_handles(graph).iter() {
            if let Some(conflict) = live_reduced_subgraph_bus_to_bus_conflict(subgraph) {
                conflicts.push(conflict);
            }
        }
    } else {
        for index in reduced_project_run_erc_subgraph_indexes(graph) {
            let Some(subgraph) = graph.subgraphs.get(index) else {
                continue;
            };

            if let Some(conflict) = reduced_project_subgraph_bus_to_bus_conflict(subgraph) {
                conflicts.push(conflict);
            }
        }
    }

    conflicts
}

pub(super) fn assign_reduced_connected_bus_subgraph_indexes(
    reduced_subgraphs: &mut [ReducedProjectSubgraphEntry],
) {
    // Bus candidates grouped by sheet instance path (candidate order
    // preserved within each group). The former flat scan only ever
    // matched candidates on the wire item's own sheet path, so the
    // first match within the group is the former first match overall.
    let mut bus_candidates_by_path: BTreeMap<
        String,
        Vec<(usize, Vec<(PointKey, PointKey)>)>,
    > = BTreeMap::new();
    for (index, subgraph) in reduced_subgraphs.iter().enumerate() {
        if subgraph.bus_items.is_empty() {
            continue;
        }
        bus_candidates_by_path
            .entry(subgraph.sheet_instance_path.clone())
            .or_default()
            .push((
                index,
                subgraph
                    .bus_items
                    .iter()
                    .map(|item| (item.start, item.end))
                    .collect::<Vec<_>>(),
            ));
    }

    for subgraph in reduced_subgraphs.iter_mut() {
        if !subgraph.wire_items.iter().any(|item| item.is_bus_entry) {
            continue;
        }
        let sheet_instance_path = subgraph.sheet_instance_path.clone();
        let Some(sheet_candidates) = bus_candidates_by_path.get(&sheet_instance_path) else {
            // The former flat scan assigned this None result to every
            // bus-entry wire item here, overwriting any preset value
            // from projection; preserve that assignment exactly.
            for wire_item in &mut subgraph.wire_items {
                if wire_item.is_bus_entry {
                    wire_item.connected_bus_subgraph_index = None;
                }
            }
            continue;
        };
        for wire_item in &mut subgraph.wire_items {
            if !wire_item.is_bus_entry {
                continue;
            }

            let bus_side = if wire_item.start_is_wire_side {
                wire_item.end
            } else {
                wire_item.start
            };
            wire_item.connected_bus_subgraph_index = sheet_candidates.iter().find_map(
                |(candidate_index, bus_segments)| {
                    (bus_segments.iter().any(|(start, end)| {
                        point_on_kicad_segment(
                            [f64::from_bits(bus_side.0), f64::from_bits(bus_side.1)],
                            [f64::from_bits(start.0), f64::from_bits(start.1)],
                            [f64::from_bits(end.0), f64::from_bits(end.1)],
                        )
                    }))
                    .then_some(*candidate_index)
                },
            );
        }
    }
}

// upstream: SCH_TEXT::UpdateDanglingState() overlap test as applied by
//   SCH_SCREEN::TestDanglingEnds()
// parity_status: partial
// local_kind: upstream-native
// divergence: geometry point-on-segment checks over reduced segments instead
//   of live item overlap queries; bus segments count as connections
// local_only_reason: none
// replaced_by: none
// remove_when: none
// All Wire/Bus/Polyline segment windows of a schematic (including
// zero-length windows), for label-overlap dangling checks.
pub(super) fn collect_line_overlap_segments(schematic: &Schematic) -> Vec<[[f64; 2]; 2]> {
    let mut segments = Vec::new();
    for item in &schematic.screen.items {
        let points = match item {
            SchItem::Wire(line) | SchItem::Bus(line) => &line.points,
            SchItem::Polyline(line) => &line.points,
            _ => continue,
        };
        segments.extend(points.windows(2).map(|pair| [pair[0], pair[1]]));
    }
    segments
}

// Upstream parity: ERC_TESTER::TestLabelMultipleWires exercised wire-touch count branch.
// upstream: ERC_TESTER::TestLabelMultipleWires exercised wire-touch count branch
// parity_status: partial
// local_kind: local-only-transitional
// divergence: counts reduced wire segments by geometry instead of asking live SCH_TEXT/SCH_LINE
// overlap state
// local_only_reason: keeps label multiple-wire ERC input on the shared graph snapshot while live
// label item ownership is still missing
// replaced_by: fuller live CONNECTION_SUBGRAPH/SCH_TEXT/SCH_LINE item owner
// remove_when: label multiple-wire ERC consumes live graph item overlap state directly
pub(super) fn label_non_endpoint_wire_segment_count(wire_segments: &[[[f64; 2]; 2]], at: [f64; 2]) -> usize {
    wire_segments
        .iter()
        .filter(|segment| {
            point_on_kicad_segment(at, segment[0], segment[1])
                && !points_equal(at, segment[0])
                && !points_equal(at, segment[1])
        })
        .count()
}

// Upstream parity: per-subgraph directive-label membership for
// `CONNECTION_GRAPH::ercCheckDirectiveLabels()` (SCH_DIRECTIVE_LABEL::
// IsDangling() = dangling state and no connected rule area). Computed
// over the graph builder's final per-occurrence MergeSubgraphs instead
// of a separate per-schematic snapshot scan.
pub(super) fn collect_reduced_subgraph_directive_label_links(
    schematic: &Schematic,
    merge_subgraph: &MergeSubgraph,
    point_snapshot: &BTreeMap<PointKey, ConnectionPointSnapshot>,
    wire_segments: &[[[f64; 2]; 2]],
    line_overlap_segments: &[[[f64; 2]; 2]],
    rule_area_cache: &crate::rule_area::ScreenRuleAreaCache,
) -> Vec<ReducedDirectiveLabelLink> {
    // Identity-driven (subgraph m_items label identities); the
    // connected-rule-area half of IsDangling() reads the upstream cache
    // (border CollideEdge attachment only — interior directives are NOT
    // attached and stay dangling).
    let mut label_indexes: Vec<usize> = merge_subgraph
        .items
        .iter()
        .filter_map(|identity| match identity {
            ConnectionItemIdentity::ScreenItem {
                screen_item_index,
            } if matches!(
                schematic.screen.items.get(*screen_item_index),
                Some(SchItem::Label(_))
            ) =>
            {
                Some(*screen_item_index)
            }
            _ => None,
        })
        .collect();
    label_indexes.sort_unstable();
    label_indexes.dedup();

    label_indexes
        .into_iter()
        .filter_map(|label_index| {
            let label = match schematic.screen.items.get(label_index) {
                Some(SchItem::Label(label)) => label,
                _ => return None,
            };
            if label.kind != LabelKind::Directive
                || rule_area_cache.is_directive_attached(label_index)
            {
                return None;
            }
            // upstream: SCH_TEXT dangling state from the subgraph's own
            //   items at the label point (snapshot members owned here)
            let snapshot_members = point_snapshot.get(&point_key(label.at));
            let overlapping_label_count_exceeds_one = snapshot_members.is_some_and(|point| {
                point
                    .members
                    .iter()
                    .filter(|member| {
                        member.kind == ConnectionMemberKind::Label
                            && merge_subgraph.items.contains(&member.source_item)
                    })
                    .nth(1)
                    .is_some()
            });
            let has_pin_or_marker_at_label = snapshot_members.is_some_and(|point| {
                point.members.iter().any(|member| {
                    merge_subgraph.items.contains(&member.source_item)
                        && matches!(
                            member.kind,
                            ConnectionMemberKind::SymbolPin
                                | ConnectionMemberKind::SheetPin
                                | ConnectionMemberKind::NoConnectMarker
                        )
                })
            });
            let dangling = !(has_pin_or_marker_at_label || overlapping_label_count_exceeds_one)
                && !wire_segments
                    .iter()
                    .any(|segment| point_on_kicad_segment(label.at, segment[0], segment[1]))
                && !line_overlap_segments
                    .iter()
                    .any(|segment| point_on_kicad_segment(label.at, segment[0], segment[1]));
            dangling.then_some(ReducedDirectiveLabelLink {
                schematic_path: schematic.path.clone(),
                at: point_key(label.at),
            })
        })
        .collect()
}

// Upstream parity: reduced local analogue for the wire-only traversal KiCad uses for several
// connection-point queries before it reaches fuller live `SCH_CONNECTION` ownership. This is not
// a 1:1 graph walk because the Rust tree still expands over reduced geometric wire segments
// instead of live connection objects, but it centralizes the exercised wire-only connected-set
// traversal so ERC and reduced connectivity callers stop open-coding their own segment scans.
// Remaining divergence is fuller live `SCH_CONNECTION` / `CONNECTION_SUBGRAPH` ownership.
pub(crate) fn connected_wire_segment_indices(
    segments: &[[[f64; 2]; 2]],
    junctions: &[[f64; 2]],
    anchor: [f64; 2],
) -> Vec<usize> {
    // Indexed equivalent of the previous full rescans: endpoint and
    // junction containment maps built once per call, expansion via
    // map lookups. Result is the same sorted deduped set.
    let mut by_endpoint: BTreeMap<PointKey, Vec<usize>> = BTreeMap::new();
    for (index, segment) in segments.iter().enumerate() {
        by_endpoint.entry(point_key(segment[0])).or_default().push(index);
        by_endpoint.entry(point_key(segment[1])).or_default().push(index);
    }
    let mut by_junction: Vec<Vec<usize>> = Vec::new();
    let mut segment_junctions: Vec<Vec<usize>> = vec![Vec::new(); segments.len()];
    for (junction_index, junction) in junctions.iter().enumerate() {
        let mut containing = Vec::new();
        for (index, segment) in segments.iter().enumerate() {
            if point_on_kicad_segment(*junction, segment[0], segment[1]) {
                containing.push(index);
                segment_junctions[index].push(junction_index);
            }
        }
        by_junction.push(containing);
    }

    let mut connected_set = BTreeSet::new();
    let mut frontier = Vec::new();
    for (index, segment) in segments.iter().enumerate() {
        if point_on_kicad_segment(anchor, segment[0], segment[1])
            && connected_set.insert(index)
        {
            frontier.push(index);
        }
    }

    while let Some(current) = frontier.pop() {
        let segment = segments[current];
        let mut neighbors: Vec<usize> = Vec::new();
        if let Some(list) = by_endpoint.get(&point_key(segment[0])) {
            neighbors.extend(list.iter().copied());
        }
        if let Some(list) = by_endpoint.get(&point_key(segment[1])) {
            neighbors.extend(list.iter().copied());
        }
        for junction_index in &segment_junctions[current] {
            neighbors.extend(by_junction[*junction_index].iter().copied());
        }
        for index in neighbors {
            if connected_set.insert(index) {
                frontier.push(index);
            }
        }
    }

    connected_set.into_iter().collect()
}

// Upstream parity: reduced local analogue for the connected-wire label-name query KiCad reaches
// through the connection graph on bus-entry ERC paths. This is not a 1:1 `SCH_CONNECTION` owner
// because the Rust tree still walks reduced wire segments and computes shown label text on demand,
// but it keeps the wire-only label-name selection on the shared connectivity owner instead of
// re-deriving it independently inside ERC. Remaining divergence is fuller live item ownership and
// cached connection-object names.
pub(crate) fn reduced_connected_wire_label_full_names_at(
    project: &SchematicProject,
    sheet_path: &LoadedSheetPath,
    at: [f64; 2],
) -> Vec<String> {
    let Some(schematic) = project.schematic(&sheet_path.schematic_path) else {
        return Vec::new();
    };

    // Wire segments/junctions come from the shared fingerprint-cached
    // schematic facts (identical lists to the previous per-call scans);
    // no cache-derived component synthesis runs on this path.
    let facts = cached_schematic_facts(schematic, Some(sheet_path));
    let wire_segments = &facts.wire_segments;
    let junctions = &facts.junctions;
    let connected_segments = connected_wire_segment_indices(wire_segments, junctions, at);
    let sheet_path_prefix = reduced_net_name_sheet_path_prefix(
        &project.schematics,
        &project.sheet_paths,
        sheet_path,
        project.project.as_ref(),
        project.current_variant(),
    );

    let mut names = schematic
        .screen
        .items
        .iter()
        .filter_map(|item| match item {
            SchItem::Label(label) if label.kind != LabelKind::Directive => connected_segments
                .iter()
                .copied()
                .any(|segment_index| {
                    let segment = wire_segments[segment_index];
                    point_on_kicad_segment(label.at, segment[0], segment[1])
                })
                .then(|| {
                    let shown = shown_label_text_without_connectivity(
                        &project.schematics,
                        &project.sheet_paths,
                        sheet_path,
                        project.project.as_ref(),
                        project.current_variant(),
                        label,
                    );
                    let source = match label.kind {
                        LabelKind::Global => ReducedNetNameSource::GlobalLabel,
                        LabelKind::Local => ReducedNetNameSource::LocalLabel,
                        LabelKind::Hierarchical => ReducedNetNameSource::HierarchicalLabel,
                        LabelKind::Directive => unreachable!(),
                    };

                    reduced_driver_full_name(
                        &shown,
                        source,
                        if label.kind == LabelKind::Global {
                            ""
                        } else {
                            &sheet_path_prefix
                        },
                    )
                }),
            _ => None,
        })
        .collect::<Vec<_>>();
    names.sort();
    names.dedup();
    names
}





// upstream: CONNECTION_SUBGRAPH::GetDriverPriority label branches
// parity_status: same
// local_kind: upstream-native
// divergence: none for reduced label-kind priority values
// local_only_reason: none
// replaced_by: fuller live `SCH_LABEL_BASE` driver item owner
// remove_when: label priority reads directly from live KiCad-shaped item owners
pub(super) fn reduced_label_driver_priority(label: &Label) -> i32 {
    match label.kind {
        LabelKind::Global => reduced_global_label_driver_priority(),
        LabelKind::Local => reduced_local_label_driver_priority(),
        LabelKind::Hierarchical => reduced_hierarchical_label_driver_priority(),
        LabelKind::Directive => reduced_none_driver_priority(),
    }
}

// upstream: CONNECTION_SUBGRAPH::GetDriverPriority default/none branch
// parity_status: same
// local_kind: upstream-native
// divergence: none for the reduced priority value
// local_only_reason: none
// replaced_by: fuller live `SCH_ITEM` driver item owner
// remove_when: driver priority reads directly from live KiCad-shaped item owners
pub(super) fn reduced_none_driver_priority() -> i32 {
    0
}

// upstream: CONNECTION_SUBGRAPH::GetDriverPriority SCH_HIER_LABEL_T branch
// parity_status: same
// local_kind: upstream-native
// divergence: none for the reduced priority value
// local_only_reason: none
// replaced_by: fuller live `SCH_HIERLABEL` driver item owner
// remove_when: hierarchical-label priority reads directly from live KiCad-shaped item owners
pub(super) fn reduced_hierarchical_label_driver_priority() -> i32 {
    3
}

// upstream: CONNECTION_SUBGRAPH::GetDriverPriority SCH_LABEL_T branch
// parity_status: same
// local_kind: upstream-native
// divergence: none for the reduced priority value
// local_only_reason: none
// replaced_by: fuller live `SCH_LABEL` driver item owner
// remove_when: local-label priority reads directly from live KiCad-shaped item owners
pub(super) fn reduced_local_label_driver_priority() -> i32 {
    4
}

// upstream: CONNECTION_SUBGRAPH::GetDriverPriority SCH_GLOBAL_LABEL_T branch
// parity_status: same
// local_kind: upstream-native
// divergence: none for the reduced priority value
// local_only_reason: none
// replaced_by: fuller live `SCH_GLOBALLABEL` driver item owner
// remove_when: global-label priority reads directly from live KiCad-shaped item owners
pub(super) fn reduced_global_label_driver_priority() -> i32 {
    7
}

// upstream: CONNECTION_SUBGRAPH::ResolveDrivers candidate_cmp sheet-pin shape branch
// parity_status: partial
// local_kind: upstream-native
// divergence: reduced `SheetPinShape` carrier instead of live `SCH_SHEET_PIN`
// local_only_reason: none
// replaced_by: fuller live `SCH_SHEET_PIN` driver item owner
// remove_when: sheet-pin candidate comparison runs on live KiCad-shaped item owners
pub(super) fn reduced_sheet_pin_driver_rank(shape: SheetPinShape) -> i32 {
    match shape {
        SheetPinShape::Output => 1,
        SheetPinShape::Input
        | SheetPinShape::Bidirectional
        | SheetPinShape::TriState
        | SheetPinShape::Unspecified => 0,
    }
}

// upstream: CONNECTION_SUBGRAPH::GetDriverPriority SCH_SHEET_PIN_T branch
// parity_status: same
// local_kind: upstream-native
// divergence: none for the reduced priority value
// local_only_reason: none
// replaced_by: fuller live `SCH_SHEET_PIN` driver item owner
// remove_when: sheet-pin priority reads directly from live KiCad-shaped item owners
pub(super) fn reduced_sheet_pin_driver_priority() -> i32 {
    2
}

// upstream: CONNECTION_SUBGRAPH::GetDriverPriority SCH_PIN_T non-power branch
// parity_status: same
// local_kind: upstream-native
// divergence: none for the reduced priority value
// local_only_reason: none
// replaced_by: fuller live `SCH_PIN` driver item owner
// remove_when: pin priority reads directly from live KiCad-shaped item owners
pub(super) fn reduced_pin_driver_priority() -> i32 {
    1
}

// upstream: CONNECTION_SUBGRAPH::GetDriverPriority global power-pin branch
// parity_status: same
// local_kind: upstream-native
// divergence: none for the reduced priority value
// local_only_reason: none
// replaced_by: fuller live `SCH_PIN` driver item owner
// remove_when: global-power priority reads directly from live KiCad-shaped item owners
pub(super) fn reduced_global_power_pin_driver_priority() -> i32 {
    6
}

// upstream: CONNECTION_SUBGRAPH::GetDriverPriority local power-pin branch
// parity_status: same
// local_kind: upstream-native
// divergence: none for the reduced priority value
// local_only_reason: none
// replaced_by: fuller live `SCH_PIN` driver item owner
// remove_when: local-power priority reads directly from live KiCad-shaped item owners
pub(super) fn reduced_local_power_pin_driver_priority() -> i32 {
    5
}

pub(super) fn reduced_power_pin_driver_priority(symbol: &Symbol, pin: &ProjectedSymbolPin) -> Option<i32> {
    let lib_symbol = symbol.lib_symbol.as_ref()?;

    if pin.electrical_type.as_deref() != Some("power_in") {
        return None;
    }

    if lib_symbol.local_power {
        Some(reduced_local_power_pin_driver_priority())
    } else if lib_symbol.power || !pin.visible {
        // SCH_PIN::IsGlobalPower preserves legacy implicit power connections
        // for hidden power-input pins on ordinary symbols.
        Some(reduced_global_power_pin_driver_priority())
    } else {
        None
    }
}

// upstream: SCH_PIN::GetDefaultNetName( aSheet ) power branch, via
//   CONNECTION_SUBGRAPH::driverName() SCH_PIN_T branch
// parity_status: partial
// local_kind: upstream-native
// divergence: symbol Value is the raw field text (no shown-text/variant
//   resolution); an empty/missing Value falls back to the pin name
//   instead of upstream's empty name, and live pin alternates are not
//   modelled. For lib-pin parents that are global/local power symbols
//   upstream returns the symbol Value for every pin; only legacy
//   implicit-power pins on non-power lib symbols use the pin name.
pub(super) fn reduced_power_pin_driver_text(symbol: &Symbol, pin: &ProjectedSymbolPin) -> Option<String> {
    let pin_name = pin
        .name
        .as_deref()
        .map(str::trim)
        .filter(|name| !name.is_empty() && *name != "~")
        .map(str::to_string);
    let is_power_lib = symbol
        .lib_symbol
        .as_ref()
        .is_some_and(|library| library.power || library.local_power);
    if is_power_lib {
        symbol_value_text(symbol)
            .filter(|value| !value.trim().is_empty())
            .or(pin_name)
    } else {
        pin_name.or_else(|| symbol_value_text(symbol))
    }
}

pub(super) fn symbol_value_text(symbol: &Symbol) -> Option<String> {
    symbol
        .properties
        .iter()
        .find(|property| property.kind == crate::model::PropertyKind::SymbolValue)
        .map(|property| property.value.clone())
}

pub(super) fn symbol_reference_text(symbol: &Symbol) -> Option<String> {
    symbol
        .properties
        .iter()
        .find(|property| property.kind == crate::model::PropertyKind::SymbolReference)
        .map(|property| property.value.clone())
}

// upstream: CONNECTION_SUBGRAPH::GetDriverPriority SCH_PIN_T non-power exclusion branch
// parity_status: partial
// local_kind: upstream-native
// divergence: checks the reduced local-lib symbol reference field instead of live SCH_SYMBOL
// local_only_reason: current connectivity still projects pins from reduced symbol/lib-symbol data
// replaced_by: fuller live SCH_PIN/SCH_SYMBOL driver item owner
// remove_when: driver priority reads directly from live KiCad-shaped item owners
pub(super) fn reduced_symbol_lib_reference_starts_with_hash(symbol: &Symbol) -> bool {
    symbol
        .lib_symbol
        .as_ref()
        .and_then(|lib_symbol| {
            lib_symbol
                .properties
                .iter()
                .find(|property| property.kind == crate::model::PropertyKind::SymbolReference)
        })
        .is_some_and(|property| property.value.starts_with('#'))
}

// upstream: CONNECTION_GRAPH::updateSymbolConnectivity() / updatePinConnectivity()
// parity_status: partial
// local_kind: local-only-transitional
// divergence: uses reduced projected pin state; live connection objects and their cached
// GetDefaultNetName behavior remain absent
// local_only_reason: stores the reset and initialization state needed by reduced base-pin owners
// replaced_by: live per-occurrence SCH_PIN::InitializeConnection() and updatePinConnectivity()
// remove_when: CONNECTION_SUBGRAPH owns live item connection objects
pub(super) fn reduced_initialized_symbol_pin_connection(
    symbol: &Symbol,
    pin: &ProjectedSymbolPin,
    sheet_instance_path: &str,
    resolved_value: Option<&str>,
) -> ReducedProjectConnection {
    let mut connection = ReducedProjectConnection {
        net_code: 0,
        connection_type: ReducedProjectConnectionType::Net,
        name: String::new(),
        local_name: String::new(),
        full_local_name: String::new(),
        sheet_instance_path: sheet_instance_path.to_string(),
        members: Vec::new(),
    };

    let is_global_power_pin = pin.electrical_type.as_deref() == Some("power_in")
        && symbol
            .lib_symbol
            .as_ref()
            .is_some_and(|library| library.power || (!library.local_power && !pin.visible));
    if is_global_power_pin {
        let is_power_symbol = symbol
            .lib_symbol
            .as_ref()
            .is_some_and(|library| library.power || library.local_power);
        let default_name = if is_power_symbol {
            resolved_value.unwrap_or_default()
        } else {
            pin.name.as_deref().unwrap_or("??")
        };
        let name = crate::string_utils::escape_string_netname(default_name);
        connection.name = name.clone();
        connection.local_name = name.clone();
        connection.full_local_name = name;
    }

    connection
}

// upstream: CONNECTION_SUBGRAPH::ResolveDrivers() reduced fallback preparation, none for this
// combined local helper
// parity_status: partial
// local_kind: local-only-transitional
// divergence: pre-seeds a reduced driver fallback name before graph driver resolution rather than
// preserving updateItemConnectivity()'s initial connection state
// local_only_reason: keeps existing reduced net-name and export behavior while graph ownership is
// migrated
// replaced_by: live CONNECTION_SUBGRAPH::ResolveDrivers() over initialized item connections
// remove_when: reduced base-pin driver fallback is replaced by graph-owned resolution
pub(super) fn reduced_seeded_symbol_pin_connection(
    symbol: &Symbol,
    pin: &ProjectedSymbolPin,
    unit_pins: &[ProjectedSymbolPin],
    sheet_instance_path: &str,
    resolved_reference: Option<&str>,
    project: Option<&crate::loader::LoadedProjectSettings>,
) -> ReducedProjectConnection {
    let mut connection = ReducedProjectConnection {
        net_code: 0,
        connection_type: ReducedProjectConnectionType::Net,
        name: String::new(),
        local_name: String::new(),
        full_local_name: String::new(),
        sheet_instance_path: sheet_instance_path.to_string(),
        members: Vec::new(),
    };

    if reduced_power_pin_driver_priority(symbol, pin).is_some() {
        if let Some(name) = reduced_power_pin_driver_text(symbol, pin) {
            connection.name = name.clone();
            connection.local_name = name.clone();
            connection.full_local_name = name;
        }
    } else if let Some(name) = reduced_symbol_pin_default_net_name(
        symbol,
        pin,
        unit_pins,
        false,
        resolved_reference,
        project,
    ) {
        connection.name = name.clone();
        connection.local_name = name.clone();
        connection.full_local_name = name;
    }

    connection
}

// upstream: SCH_PIN::GetDefaultNetName() default single-unit projection
// parity_status: partial
// local_kind: local-only-transitional
// divergence: uses reduced library pin data and the placed symbol unit fallback
// local_only_reason: preserves existing reduced net-name consumers while adding occurrence-aware
// name resolution to cache initialization
// replaced_by: live SCH_PIN::GetDefaultNetName( aPath )
// remove_when: graph pin connections are initialized from native per-occurrence pin owners
pub(super) fn reduced_symbol_pin_default_net_name(
    symbol: &Symbol,
    pin: &ProjectedSymbolPin,
    unit_pins: &[ProjectedSymbolPin],
    force_no_connect: bool,
    resolved_reference: Option<&str>,
    project: Option<&crate::loader::LoadedProjectSettings>,
) -> Option<String> {
    reduced_symbol_pin_default_net_name_for_unit(
        symbol,
        pin,
        unit_pins,
        force_no_connect,
        resolved_reference,
        Some(schematic_subreference(project, symbol.unit.unwrap_or(1))),
    )
}

// upstream: SCH_PIN::GetDefaultNetName() multi-unit `GetRef( aPath, true )` branch
// parity_status: partial
// local_kind: local-only-transitional
// divergence: lib-pin base-name branch and duplicate shown-name check now
//   mirror upstream (issue22286-verified); still does not model live
//   pin-cache state or instance reference resolution
// local_only_reason: keeps projected default pin names distinct across reused unit occurrences
// replaced_by: live SCH_PIN::GetDefaultNetName( aPath )
// remove_when: graph pin connections are initialized from native per-occurrence pin owners
pub(super) fn reduced_symbol_pin_default_net_name_for_unit(
    symbol: &Symbol,
    pin: &ProjectedSymbolPin,
    unit_pins: &[ProjectedSymbolPin],
    force_no_connect: bool,
    resolved_reference: Option<&str>,
    subreference: Option<String>,
) -> Option<String> {
    let escape_netname = |name: String| crate::string_utils::escape_string_netname(&name);
    let reference = resolved_reference
        .map(str::to_string)
        .or_else(|| symbol_reference_text(symbol))?;
    let pin_number = pin.number.as_deref()?;
    let effective_pad_number = reduced_effective_pad_number(pin_number);

    // upstream: SCH_PIN::GetDefaultNetName() assigns the "unconnected-("
    // prefix (aForceNoConnect || PT_NC) before every naming branch,
    // including the unannotated-symbol one.
    let unconnected = force_no_connect || pin.electrical_type.as_deref() == Some("no_connect");
    let prefix = if unconnected {
        "unconnected-("
    } else {
        "Net-("
    };

    if reference.ends_with('?') {
        let symbol_uuid = symbol.uuid.as_deref()?;
        // upstream: SCH_PIN::GetDefaultNetName() assigns the
        // "unconnected-(" prefix (aForceNoConnect || PT_NC) BEFORE the
        // unannotated-symbol branch, so an unannotated NC pin is named
        // "unconnected-(<uuid>-Pad<N>)", not "Net-(...)".
        return Some(escape_netname(format!(
            "{prefix}{symbol_uuid}-Pad{effective_pad_number})"
        )));
    }

    // upstream: GetDefaultNetName branches on the LIB pin's shown name
    //   (base name — lib pins carry no selected alternate in m_alt) and
    //   emits that base name; the duplicate check compares placed-pin
    //   shown names (selected alternate when present)
    let pin_name = pin
        .base_name
        .as_deref()
        .filter(|name| !name.is_empty() && *name != pin_number && *name != "~");
    let name_is_duplicated = pin.name.as_deref().is_some_and(|shown_name| {
        unit_pins.iter().any(|other| {
            other.number.as_deref() != Some(pin_number)
                && other.name.as_deref() == Some(shown_name)
                && unconnected == (other.electrical_type.as_deref() == Some("no_connect"))
        })
    });

    if let Some(pin_name) = pin_name {
        let mut name = format!("{prefix}{reference}");
        if symbol
            .lib_symbol
            .as_ref()
            .is_some_and(|library| library.unit_count() > 1)
        {
            name.push_str(subreference.as_deref().unwrap_or_else(|| ""));
        }
        name.push('-');
        name.push_str(pin_name);

        if unconnected || name_is_duplicated {
            name.push_str(&format!("-Pad{effective_pad_number}"));
        }

        name.push(')');
        return Some(escape_netname(name));
    }

    Some(escape_netname(format!(
        "{prefix}{reference}-Pad{effective_pad_number})"
    )))
}

pub(super) fn label_uses_connectivity_dependent_text(label: &Label) -> bool {
    // Driver-candidate gating by token, mirroring what
    // shown_label_text_without_connectivity can resolve at
    // ResolveDrivers driver-naming time:
    // - direct ${NET_CLASS} / ${NET_NAME} / ${SHORT_NET_NAME}: modeled
    //   (reset/current-sheet connection semantics; see the loader
    //   resolver), including on bus/bus-entry components — kicad-cli
    //   probes show the ${NET_CLASS} global winning over bus-member
    //   rename on the wire side, so no bus skip applies;
    // - cross-reference pin-function forms ${REF:NET_NAME(pin)} /
    //   ${REF:SHORT_NET_NAME(pin)} / ${REF:NET_CLASS(pin)}: modeled
    //   (driver-time pin connection name; see loader pin-function
    //   resolution);
    // - ${CONNECTION_TYPE} and any other token merely containing a
    //   NET_* substring (e.g. ${FOO_NET_NAME}, nested forms): cannot
    //   be resolved without the graph, so the label stays out of
    //   driver candidacy. Literal text outside ${...} never
    //   disqualifies.
    let upper = label.text.to_ascii_uppercase();
    let mut rest = upper.as_str();
    while let Some(start) = rest.find("${") {
        let after = &rest[start + 2..];
        let Some(end) = after.find('}') else {
            break;
        };
        let token = &after[..end];
        if token.contains("CONNECTION_TYPE") {
            return true;
        }
        let modeled = matches!(
            token,
            "NET_NAME" | "SHORT_NET_NAME" | "NET_CLASS"
        ) || token
            .rsplit_once(':')
            .is_some_and(|(_, field)| {
                ["NET_NAME(", "SHORT_NET_NAME(", "NET_CLASS("]
                    .iter()
                    .any(|prefix| field.starts_with(prefix) && field.ends_with(')'))
            });
        if !modeled
            && (token.contains("NET_NAME")
                || token.contains("SHORT_NET_NAME")
                || token.contains("NET_CLASS"))
        {
            return true;
        }
        rest = &after[end + 1..];
    }
    false
}


// upstream: SCH_PIN::GetDefaultNetName() prefix ordering
// parity_status: same
// local_kind: upstream-native
#[cfg(test)]
mod default_net_name_tests {
    use super::*;

    fn nc_pin() -> ProjectedSymbolPin {
        ProjectedSymbolPin {
            pin_index: 0,
            at: [0.0, 0.0],
            base_name: Some("NC".to_string()),
            name: Some("NC".to_string()),
            number: Some("1".to_string()),
            electrical_type: Some("no_connect".to_string()),
            visible: true,
        }
    }

    fn unannotated_symbol(uuid: &str) -> Symbol {
        let mut symbol = Symbol::new();
        symbol.uuid = Some(uuid.to_string());
        symbol
    }

    // upstream: GetDefaultNetName() assigns the "unconnected-(" prefix
    // (aForceNoConnect || PT_NC) BEFORE the unannotated-symbol branch,
    // so an unannotated NC pin is "unconnected-(<uuid>-Pad<N>)".
    #[test]
    fn unannotated_nc_pin_uses_unconnected_prefix() {
        let symbol = unannotated_symbol("00000000-0000-0000-0000-000000000001");
        let pin = nc_pin();
        let name = reduced_symbol_pin_default_net_name_for_unit(
            &symbol,
            &pin,
            std::slice::from_ref(&pin),
            false,
            Some("?"),
            None,
        )
        .expect("unannotated uuid name");
        assert_eq!(name, "unconnected-(00000000-0000-0000-0000-000000000001-Pad1)");
    }

    // Same prefix ordering for aForceNoConnect on an unannotated
    // normal (non-NC) pin.
    #[test]
    fn unannotated_forced_no_connect_pin_uses_unconnected_prefix() {
        let symbol = unannotated_symbol("00000000-0000-0000-0000-000000000002");
        let mut pin = nc_pin();
        pin.electrical_type = Some("passive".to_string());
        pin.base_name = Some("IN".to_string());
        pin.name = Some("IN".to_string());
        let name = reduced_symbol_pin_default_net_name_for_unit(
            &symbol,
            &pin,
            std::slice::from_ref(&pin),
            true,
            Some("?"),
            None,
        )
        .expect("unannotated uuid name");
        assert_eq!(name, "unconnected-(00000000-0000-0000-0000-000000000002-Pad1)");
    }
}
