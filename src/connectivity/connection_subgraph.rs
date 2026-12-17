// Upstream analogue: eeschema/connection_subgraph.cpp

#[allow(unused_imports)]
use super::*;

// upstream: CONNECTION_GRAPH::buildItemSubGraphs() + CONNECTION_SUBGRAPH::AddItem()
// parity_status: partial
// local_kind: upstream-native
// divergence: built over the projected ConnectedItems cache (Gate 1 identity/order
//   still reduced); per-sheet connection-map iteration collapses to the single
//   occurrence cache, and driver eligibility is supplied by the caller instead of
//   SCH_CONNECTION::IsDriver() on live connections
// local_only_reason: none
// replaced_by: none
// remove_when: none
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct BuiltItemSubgraph {
    pub(crate) code: i32,
    pub(crate) items: std::collections::BTreeSet<ConnectionItemIdentity>,
    pub(crate) drivers: Vec<ConnectionItemIdentity>,
    pub(crate) has_no_connect: bool,
}

pub(crate) fn build_item_subgraphs(
    occurrence: &ConnectedItemsForOccurrence,
    is_driver: &dyn Fn(&ConnectionItemIdentity) -> bool,
    is_no_connect_item: &dyn Fn(&ConnectionItemIdentity) -> bool,
) -> Vec<BuiltItemSubgraph> {
    let mut code_of: BTreeMap<ConnectionItemIdentity, i32> = BTreeMap::new();
    let mut next_code: i32 = 1;
    let mut subgraphs = Vec::new();

    for item in &occurrence.item_order {
        if code_of.contains_key(item) {
            continue;
        }
        let code = next_code;
        next_code += 1;
        let mut subgraph = BuiltItemSubgraph {
            code,
            items: BTreeSet::new(),
            drivers: Vec::new(),
            has_no_connect: false,
        };
        // Membership mirror of subgraph.drivers (whose Vec order is
        // encounter order): the former linear contains scan per
        // candidate driver is replaced by set insertion, with the
        // push happening exactly on first insertion.
        let mut driver_set: BTreeSet<ConnectionItemIdentity> = BTreeSet::new();
        let add_item = |subgraph: &mut BuiltItemSubgraph,
                            code_of: &mut BTreeMap<ConnectionItemIdentity, i32>,
                            driver_set: &mut BTreeSet<ConnectionItemIdentity>,
                            candidate: ConnectionItemIdentity| {
            code_of.insert(candidate, code);
            subgraph.items.insert(candidate);
            if is_driver(&candidate) && driver_set.insert(candidate) {
                subgraph.drivers.push(candidate);
            }
        };
        add_item(&mut subgraph, &mut code_of, &mut driver_set, *item);

        // CONNECTIVITY_CANDIDATE flags, scoped to this subgraph build like upstream
        let mut flagged: BTreeSet<ConnectionItemIdentity> = BTreeSet::new();
        let mut memberlist: Vec<ConnectionItemIdentity> = Vec::new();
        let get_items = |candidate: ConnectionItemIdentity,
                             code_of: &BTreeMap<ConnectionItemIdentity, i32>,
                             flagged: &mut BTreeSet<ConnectionItemIdentity>|
         -> bool {
            let unique = !flagged.contains(&candidate);
            if !code_of.contains_key(&candidate) {
                flagged.insert(candidate);
            }
            unique && !code_of.contains_key(&candidate)
        };

        if let Some(neighbors) = occurrence.by_item.get(item) {
            for candidate in neighbors.iter().copied() {
                if get_items(candidate, &code_of, &mut flagged) {
                    memberlist.push(candidate);
                }
            }
        }

        let mut index = 0;
        while index < memberlist.len() {
            let connected_item = memberlist[index];
            index += 1;
            if is_no_connect_item(&connected_item) {
                subgraph.has_no_connect = true;
            }
            if code_of.contains_key(&connected_item) {
                continue;
            }
            add_item(&mut subgraph, &mut code_of, &mut driver_set, connected_item);
            if let Some(neighbors) = occurrence.by_item.get(&connected_item) {
                for citem in neighbors.iter().copied() {
                    if flagged.contains(&citem) {
                        continue;
                    }
                    if get_items(citem, &code_of, &mut flagged) {
                        memberlist.push(citem);
                    }
                }
            }
        }

        subgraphs.push(subgraph);
    }

    subgraphs
}

// upstream: CONNECTION_SUBGRAPH::Absorb() + CONNECTION_GRAPH::processSubGraphs()
//   merge loop (connections_to_check / add_connections_to_check) and the
//   invalidated-subgraph driver reselection that follows it
// parity_status: partial
// local_kind: upstream-native
// divergence: operates on explicit MergeSubgraph inputs instead of live
//   CONNECTION_SUBGRAPH objects; driver reselection is supplied by the caller
//   (production cutover will pass the ResolveDrivers ranking), and connection
//   de-duplication uses (tag, name, bus-ness) keys instead of shared-pointer
//   identity. Net-code assignment after reselection is not ported here.
// local_only_reason: none
// replaced_by: none
// remove_when: none
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct MergeConnection {
    pub(crate) short_name: String,
    pub(crate) is_bus: bool,
    pub(crate) type_code: i32,
    pub(crate) members: Vec<String>,
}

#[derive(Clone, Debug)]
pub(crate) struct MergeSubgraph {
    pub(crate) code: i32,
    pub(crate) sheet: String,
    pub(crate) items: std::collections::BTreeSet<ConnectionItemIdentity>,
    pub(crate) drivers: Vec<ConnectionItemIdentity>,
    pub(crate) chosen_driver: Option<ConnectionItemIdentity>,
    pub(crate) driver_connection: MergeConnection,
    pub(crate) strong_driver: bool,
    pub(crate) multiple_drivers: bool,
    // upstream: CONNECTION_SUBGRAPH::m_no_connect — the subgraph's
    // no-connect marker (or PT_NC pin); driverName() applies
    // forceNoConnect to pin default names when set.
    pub(crate) has_no_connect: bool,
    // getDefaultConnection() results for non-chosen items, keyed by item
    pub(crate) secondary_connections: Vec<(ConnectionItemIdentity, MergeConnection)>,
    // GetNameForDriver() / power-pin default net names, keyed by driver item
    pub(crate) driver_names: BTreeMap<ConnectionItemIdentity, String>,
    pub(crate) power_pin_drivers: std::collections::BTreeSet<ConnectionItemIdentity>,
    pub(crate) sheet_pin_drivers: std::collections::BTreeSet<ConnectionItemIdentity>,
    pub(crate) absorbed: bool,
    pub(crate) absorbed_by: Option<i32>,
    pub(crate) absorbed_codes: std::collections::BTreeSet<i32>,
    pub(crate) bus_neighbors: BTreeMap<String, std::collections::BTreeSet<i32>>,
    pub(crate) bus_parents: BTreeMap<String, std::collections::BTreeSet<i32>>,
}

impl MergeSubgraph {
    pub(super) fn absorb(
        &mut self,
        other_code: i32,
        others: &mut BTreeMap<i32, MergeSubgraph>,
        is_driver: &dyn Fn(&ConnectionItemIdentity) -> bool,
    ) {
        let other = others.get_mut(&other_code).expect("absorb target exists");
        for item in &other.items {
            self.items.insert(*item);
            if is_driver(item) && !self.drivers.contains(item) {
                self.drivers.push(*item);
            }
        }
        self.absorbed_codes.insert(other_code);
        self.absorbed_codes.extend(other.absorbed_codes.iter().copied());
        self.bus_neighbors
            .extend(other.bus_neighbors.iter().map(|(k, v)| (k.clone(), v.clone())));
        self.bus_parents
            .extend(other.bus_parents.iter().map(|(k, v)| (k.clone(), v.clone())));
        self.multiple_drivers |= other.multiple_drivers;
        self.has_no_connect |= other.has_no_connect;
        other.absorbed = true;
        other.chosen_driver = None;
        // set_absorbed_by(other), recursively over its absorbed set
        let mut stack = vec![other_code];
        while let Some(code) = stack.pop() {
            if let Some(child) = others.get_mut(&code) {
                child.absorbed_by = Some(self.code);
                stack.extend(child.absorbed_codes.iter().copied());
            }
        }
    }
}

pub(crate) fn merge_subgraphs(
    subgraphs: &mut Vec<MergeSubgraph>,
    is_driver: &dyn Fn(&ConnectionItemIdentity) -> bool,
    resolve_chosen_driver: &dyn Fn(&[ConnectionItemIdentity], &MergeSubgraph) -> Option<ConnectionItemIdentity>,
) -> Vec<i32> {
    let mut by_code: BTreeMap<i32, MergeSubgraph> =
        subgraphs.drain(..).map(|sg| (sg.code, sg)).collect();
    let order: Vec<i32> = by_code.keys().copied().collect();
    // Strong candidates per sheet (strong_driver never mutates during
    // the merge; absorbed/self are rechecked at use below).
    let mut strong_codes_by_sheet: BTreeMap<String, Vec<i32>> = BTreeMap::new();
    for sg in by_code.values() {
        if sg.strong_driver {
            if !strong_codes_by_sheet.contains_key(sg.sheet.as_str()) {
                strong_codes_by_sheet.insert(sg.sheet.clone(), Vec::new());
            }
            strong_codes_by_sheet
                .get_mut(sg.sheet.as_str())
                .expect("strong-codes sheet bucket just ensured")
                .push(sg.code);
        }
    }
    let mut invalidated: std::collections::BTreeSet<i32> = std::collections::BTreeSet::new();

    for code in &order {
        let (sheet, strong) = {
            let sg = &by_code[code];
            (sg.sheet.clone(), sg.strong_driver && !sg.absorbed)
        };
        if !strong {
            continue;
        }
        let candidate_codes: &[i32] = strong_codes_by_sheet
            .get(&sheet)
            .map(|codes| codes.as_slice())
            .unwrap_or(&[]);

        // connections_to_check entries: (tag, connection); tag enforces the
        // pointer-identity de-duplication upstream performs on shared_ptrs
        let mut to_check: Vec<(String, MergeConnection)> = Vec::new();
        let mut checked: std::collections::BTreeSet<String> = std::collections::BTreeSet::new();
        {
            let sg = &by_code[code];
            to_check.push(("self".to_string(), sg.driver_connection.clone()));
        }
        let add_connections_to_check = |sg_code: i32,
                                            by_code: &BTreeMap<i32, MergeSubgraph>,
                                            to_check: &mut Vec<(String, MergeConnection)>| {
            let Some(sg) = by_code.get(&sg_code) else {
                return;
            };
            for (item, connection) in &sg.secondary_connections {
                if Some(*item) == sg.chosen_driver {
                    continue;
                }
                if connection.type_code != sg.driver_connection.type_code {
                    continue;
                }
                if connection.short_name == sg.driver_connection.short_name {
                    continue;
                }
                to_check.push((
                    format!("sg{sg_code}:{}", item_index_key(*item)),
                    connection.clone(),
                ));
            }
        };
        add_connections_to_check(*code, &by_code, &mut to_check);

        let mut index = 0;
        while index < to_check.len() {
            let (tag, member) = to_check[index].clone();
            index += 1;
            if !checked.insert(tag) {
                continue;
            }
            if member.is_bus {
                for member_name in &member.members {
                    to_check.push((
                        format!("busmember:{member_name}"),
                        MergeConnection {
                            short_name: member_name.clone(),
                            is_bus: false,
                            type_code: 0,
                            members: Vec::new(),
                        },
                    ));
                }
            }
            let test_name = member.short_name.clone();
            for candidate_code in candidate_codes {
                let (candidate_absorbed, matched) = {
                    let Some(candidate) = by_code.get(candidate_code) else {
                        continue;
                    };
                    if candidate.absorbed || *candidate_code == *code {
                        continue;
                    }
                    let mut matched =
                        candidate.driver_connection.short_name == test_name;
                    if !matched && candidate.multiple_drivers {
                        for driver in &candidate.drivers {
                            if Some(*driver) == candidate.chosen_driver {
                                continue;
                            }
                            if candidate.sheet_pin_drivers.contains(driver) {
                                continue;
                            }
                            if candidate.power_pin_drivers.contains(driver) {
                                if candidate.driver_names.get(driver) == Some(&test_name) {
                                    matched = true;
                                    break;
                                }
                            } else if candidate.driver_names.get(driver) == Some(&test_name) {
                                matched = true;
                                break;
                            }
                        }
                    }
                    (candidate.absorbed, matched)
                };
                if candidate_absorbed || !matched {
                    continue;
                }
                let (self_is_bus, candidate_is_bus, same_type) = {
                    let sg = &by_code[code];
                    let candidate = &by_code[candidate_code];
                    (
                        sg.driver_connection.is_bus,
                        candidate.driver_connection.is_bus,
                        sg.driver_connection.type_code
                            == candidate.driver_connection.type_code,
                    )
                };
                if self_is_bus && !candidate_is_bus {
                    let sg = by_code.get_mut(code).expect("self subgraph");
                    if !sg.bus_neighbors.contains_key(test_name.as_str()) {
                        sg.bus_neighbors.insert(test_name.clone(), BTreeSet::new());
                    }
                    sg.bus_neighbors
                        .get_mut(test_name.as_str())
                        .expect("bus neighbor bucket just ensured")
                        .insert(*candidate_code);
                    let candidate = by_code.get_mut(candidate_code).expect("candidate");
                    if !candidate.bus_parents.contains_key(test_name.as_str()) {
                        candidate.bus_parents.insert(test_name.clone(), BTreeSet::new());
                    }
                    candidate
                        .bus_parents
                        .get_mut(test_name.as_str())
                        .expect("bus parent bucket just ensured")
                        .insert(*code);
                } else if (!self_is_bus && !candidate_is_bus) || same_type {
                    add_connections_to_check(*candidate_code, &by_code, &mut to_check);
                    // absorb via code-keyed map without holding two borrows
                    let mut target = by_code.remove(code).expect("self subgraph");
                    target.absorb(*candidate_code, &mut by_code, is_driver);
                    by_code.insert(*code, target);
                    invalidated.insert(*code);
                }
            }
        }
    }

    // Reselect drivers on invalidated, non-absorbed subgraphs (upstream
    // ResolveDrivers() after invalidation); net-code assignment is left to
    // the production cutover.
    for code in &invalidated {
        let Some(sg) = by_code.get(code) else {
            continue;
        };
        if sg.absorbed {
            continue;
        }
        let chosen = resolve_chosen_driver(&sg.drivers.clone(), sg);
        if let Some(sg) = by_code.get_mut(code) {
            sg.chosen_driver = chosen;
        }
    }

    let invalidated: Vec<i32> = invalidated.into_iter().collect();
    *subgraphs = by_code.into_values().collect();
    invalidated
}

// upstream: CONNECTION_GRAPH::buildConnectionGraph() driver-resolution inputs
//   (CONNECTION_SUBGRAPH::ResolveDrivers() candidate connections and
//   GetNameForDriver() names) feeding processSubGraphs()
// parity_status: partial
// local_kind: upstream-native
// divergence: ResolveDrivers() candidate ordering is ported (priority tiers,
//   bus-superset, power-parent, output-sheet-pin, "-Pad" quality, then name),
//   but m_drivers iteration uses local identity order instead of native
//   pointer order and annotation/excluded-from-netlist checks use the reduced
//   symbol carriers; bus neighbor/parent links come from the cache's
//   connected_bus_items map rather than live m_connected_bus_item state
// local_only_reason: none
// replaced_by: none
// remove_when: none
pub(crate) fn merge_inputs_from_cache(
    occurrence: &ConnectedItemsForOccurrence,
    built: &[BuiltItemSubgraph],
    schematic: &Schematic,
    sheet_path: &crate::loader::LoadedSheetPath,
    graph_inputs: &ReducedProjectGraphInputs<'_>,
) -> Vec<MergeSubgraph> {
    let sheet_instance_path = &sheet_path.instance_path;
    let pin_projection_cache: std::cell::RefCell<
        BTreeMap<usize, std::rc::Rc<Vec<ProjectedSymbolPin>>>,
    > = std::cell::RefCell::new(BTreeMap::new());
    fn type_code(ty: ReducedProjectConnectionType) -> i32 {
        match ty {
            ReducedProjectConnectionType::None => 0,
            ReducedProjectConnectionType::Net => 1,
            ReducedProjectConnectionType::Bus => 2,
            ReducedProjectConnectionType::BusGroup => 3,
        }
    }
    fn derived_name(
        occurrence: &ConnectedItemsForOccurrence,
        schematic: &Schematic,
        sheet_path: &crate::loader::LoadedSheetPath,
        graph_inputs: &ReducedProjectGraphInputs<'_>,
        pin_cache: &std::cell::RefCell<
            BTreeMap<usize, std::rc::Rc<Vec<ProjectedSymbolPin>>>,
        >,
        force_no_connect: bool,
        item: ConnectionItemIdentity,
    ) -> String {
        match item {
            ConnectionItemIdentity::ScreenItem {
                screen_item_index,
            } => match schematic.screen.items.get(screen_item_index) {
                // upstream: CONNECTION_SUBGRAPH::driverName() escapes
                // label->GetShownText(&m_sheet, false) — the shown,
                // text-variable-resolved label text, not the raw stored
                // text — so ${...} variables resolve at driver-name time.
                Some(SchItem::Label(label)) => shown_label_text_without_connectivity(
                    graph_inputs.schematics,
                    graph_inputs.sheet_paths,
                    sheet_path,
                    graph_inputs.project,
                    graph_inputs.current_variant,
                    label,
                ),
                _ => String::new(),
            },
            ConnectionItemIdentity::SymbolPin {
                screen_item_index,
                pin_index,
            } => {
                // upstream: SCH_PIN::GetDefaultNetName() power branch
                //   (symbol Value for pins whose lib-pin parent is a
                //   global/local power symbol, else the pin name;
                //   see reduced_power_pin_driver_text), so adapter
                // secondary-driver matching must use the same text or
                // power pins will not absorb like the downstream
                // processSubGraphs pass.
                if occurrence.global_power_pins.contains(&item) {
                    if let Some(SchItem::Symbol(symbol)) =
                        schematic.screen.items.get(screen_item_index)
                    {
                        // upstream: occurrence-projected pin identity
                        // (cache pin_index is from GetPins(&sheet)).
                        let pins = {
                            let cache = pin_cache.borrow();
                            cache.get(&screen_item_index).cloned()
                        };
                        let pins = match pins {
                            Some(pins) => pins,
                            None => {
                                let pins = std::rc::Rc::new(
                                    projected_symbol_pin_info_for_sheet(symbol, sheet_path),
                                );
                                pin_cache
                                    .borrow_mut()
                                    .insert(screen_item_index, pins.clone());
                                pins
                            }
                        };
                        if let Some(pin) = projected_pin_by_index(&pins, pin_index)
                            && let Some(name) = reduced_power_pin_driver_text(symbol, pin)
                        {
                            return name;
                        }
                    }
                }
                // upstream: driverName() forwards m_no_connect != nullptr
                // as GetDefaultNetName's aForceNoConnect, so a pin driven
                // in a marker-carrying subgraph is named
                // "unconnected-(REF-PadN)" even when its electrical type is
                // ordinary. Power pins keep their power names (the
                // GetDefaultNetName power branch precedes the force).
                if force_no_connect {
                    if let Some(SchItem::Symbol(symbol)) =
                        schematic.screen.items.get(screen_item_index)
                    {
                        let pins = {
                            let cache = pin_cache.borrow();
                            cache.get(&screen_item_index).cloned()
                        };
                        let pins = match pins {
                            Some(pins) => pins,
                            None => {
                                let pins = std::rc::Rc::new(
                                    projected_symbol_pin_info_for_sheet(symbol, sheet_path),
                                );
                                pin_cache
                                    .borrow_mut()
                                    .insert(screen_item_index, pins.clone());
                                pins
                            }
                        };
                        if let Some(pin) = projected_pin_by_index(&pins, pin_index)
                            && let Some(name) = projected_pin_default_net_name(
                                graph_inputs,
                                sheet_path,
                                symbol,
                                &pin,
                                &pins,
                                true,
                            )
                        {
                            return name;
                        }
                    }
                }
                occurrence
                    .connection_names
                    .get(&item)
                    .cloned()
                    .or_else(|| occurrence.default_net_names.get(&item).cloned().flatten())
                    // upstream SCH_PIN::GetDefaultNetName() always yields a name
                    // (generated from reference/pin when unannotated); a unique
                    // placeholder preserves the no-absorption property for pins
                    // whose projected default name is unavailable locally.
                    .unwrap_or_else(|| format!("Net-({})", item_index_key(item)))
            }
            ConnectionItemIdentity::SheetPin {
                screen_item_index,
                pin_index,
            } => match schematic.screen.items.get(screen_item_index) {
                // upstream: sheet-pin driver names resolve shown text on
                // the pin's parent sheet path (driverName() pushes the
                // parent before resolving).
                Some(SchItem::Sheet(sheet)) => {
                    let pin = sheet.pins.get(pin_index);
                    match pin {
                        Some(pin) => reduced_shown_sheet_pin_text(
                            graph_inputs.schematics,
                            graph_inputs.sheet_paths,
                            sheet_path,
                            sheet,
                            graph_inputs.project,
                            graph_inputs.current_variant,
                            None,
                            pin,
                        ),
                        None => String::new(),
                    }
                }
                _ => String::new(),
            },
        }
    }
    fn connection_for(
        occurrence: &ConnectedItemsForOccurrence,
        schematic: &Schematic,
        sheet_path: &crate::loader::LoadedSheetPath,
        graph_inputs: &ReducedProjectGraphInputs<'_>,
        pin_cache: &std::cell::RefCell<
            BTreeMap<usize, std::rc::Rc<Vec<ProjectedSymbolPin>>>,
        >,
        force_no_connect: bool,
        item: ConnectionItemIdentity,
    ) -> MergeConnection {
        let ty = occurrence
            .connection_types
            .get(&item)
            .copied()
            .unwrap_or(ReducedProjectConnectionType::None);
        let short_name = derived_name(
            occurrence,
            schematic,
            sheet_path,
            graph_inputs,
            pin_cache,
            force_no_connect,
            item,
        );
        // upstream: SCH_CONNECTION::ConfigureFromLabel() derives the
        // connection type (and bus members) from the driver name at
        // ResolveDrivers() time; items whose cache type is unset
        // (labels, sheet pins) take their type from the parsed name.
        let ty = if ty == ReducedProjectConnectionType::None {
            if reduced_bus_vector_members(&short_name).is_some() {
                ReducedProjectConnectionType::Bus
            } else if crate::net_settings::NetSettings::parse_bus_group(&short_name).is_some()
            {
                ReducedProjectConnectionType::BusGroup
            } else {
                ReducedProjectConnectionType::Net
            }
        } else {
            ty
        };
        let members = match item {
            ConnectionItemIdentity::ScreenItem { .. } => {
                // upstream: ConfigureFromLabel() parses bus vectors from
                // the shown driver name (GetNameForDriver output).
                reduced_bus_vector_members(&short_name).unwrap_or_default()
            }
            ConnectionItemIdentity::SheetPin { .. } => {
                reduced_bus_vector_members(&short_name).unwrap_or_default()
            }
            _ => Vec::new(),
        };
        MergeConnection {
            short_name,
            is_bus: ty == ReducedProjectConnectionType::Bus
                || ty == ReducedProjectConnectionType::BusGroup
                || !members.is_empty(),
            type_code: type_code(ty),
            members,
        }
    }

    // Projected pins per symbol parent, for ResolveDrivers() electrical-type
    // and power-parent checks on this sheet occurrence.
    let projected_by_parent: BTreeMap<usize, Vec<ProjectedSymbolPin>> = schematic
        .screen
        .items
        .iter()
        .enumerate()
        .filter_map(|(index, item)| match item {
            SchItem::Symbol(symbol) => {
                Some((index, projected_symbol_pin_info_for_sheet(symbol, sheet_path)))
            }
            _ => None,
        })
        .collect();
    let symbol_ref = |parent_index: usize| -> (bool, bool, bool, bool) {
        // (annotated, excluded_from_board, in_netlist, reference_starts_with_hash)
        match schematic.screen.items.get(parent_index) {
            Some(SchItem::Symbol(symbol)) => {
                let reference = symbol
                    .properties
                    .iter()
                    .find(|p| p.kind == crate::model::PropertyKind::SymbolReference)
                    .map(|p| p.value.clone())
                    .unwrap_or_default();
                (
                    // upstream: SCH_SYMBOL::IsAnnotated( sheet ) — instance
                    // for this sheet path with non-empty reference not
                    // ending in '?'; field reference text alone does not
                    // annotate (legacy files without instances leave
                    // regular pins driver-less, e.g. standalone bus_pci).
                    symbol.instances.iter().any(|instance| {
                        instance.path == sheet_path.instance_path
                            && instance
                                .reference
                                .as_deref()
                                .is_some_and(|reference| {
                                    !reference.is_empty() && !reference.ends_with('?')
                                })
                    }),
                    !symbol.on_board,
                    symbol.in_bom,
                    reference.starts_with('#'),
                )
            }
            _ => (false, false, false, false),
        }
    };
    let is_power_parent = |parent_index: usize| -> (bool, bool) {
        match schematic.screen.items.get(parent_index) {
            Some(SchItem::Symbol(symbol)) => match &symbol.lib_symbol {
                Some(lib) => (lib.power, lib.local_power),
                None => (false, false),
            },
            _ => (false, false),
        }
    };
    // upstream: SCH_CONNECTION::IsDriver() (driver eligibility collected by
    //   CONNECTION_SUBGRAPH::AddItem into m_drivers) combined with
    //   CONNECTION_SUBGRAPH::GetDriverPriority() tiers:
    //   NONE=0 PIN=1 SHEET_PIN=2 HIER_LABEL=3 LOCAL_LABEL=4
    //   LOCAL_POWER_PIN=5 GLOBAL_POWER_PIN=6 GLOBAL=7
    let driver_priority = |item: ConnectionItemIdentity| -> (bool, i32) {
        match item {
            ConnectionItemIdentity::SheetPin { .. } => (true, 2),
            ConnectionItemIdentity::ScreenItem {
                screen_item_index,
            } => match schematic.screen.items.get(screen_item_index) {
                Some(SchItem::Label(label)) => match label.kind {
                    crate::model::LabelKind::Hierarchical => (true, 3),
                    crate::model::LabelKind::Local => (true, 4),
                    crate::model::LabelKind::Global => (true, 7),
                    crate::model::LabelKind::Directive => (false, 0),
                },
                _ => (false, 0),
            },
            ConnectionItemIdentity::SymbolPin {
                screen_item_index,
                pin_index,
            } => {
                let projected = projected_by_parent
                    .get(&screen_item_index)
                    .and_then(|pins| projected_pin_by_index(pins, pin_index));
                let electrical = projected.and_then(|p| p.electrical_type.as_deref());
                let (_global_parent, local_parent) = is_power_parent(screen_item_index);
                let is_global = occurrence.global_power_pins.contains(&item);
                let is_local = !is_global
                    && electrical == Some("power_in")
                    && local_parent;
                let (annotated, excluded_from_board, _in_netlist, hash_ref) =
                    symbol_ref(screen_item_index);
                let is_driver = is_global || is_local || annotated;
                let priority = if is_global {
                    6
                } else if is_local {
                    5
                } else if excluded_from_board || hash_ref {
                    0
                } else {
                    1
                };
                (is_driver, priority)
            }
        }
    };
    let bus_members_of = |item: ConnectionItemIdentity| -> Vec<String> {
        match item {
            ConnectionItemIdentity::ScreenItem {
                screen_item_index,
            } => match schematic.screen.items.get(screen_item_index) {
                Some(SchItem::Label(label)) => {
                    reduced_bus_vector_members(&label.text).unwrap_or_default()
                }
                _ => Vec::new(),
            },
            _ => Vec::new(),
        }
    };
    let code_of: BTreeMap<ConnectionItemIdentity, i32> = built
        .iter()
        .flat_map(|sg| sg.items.iter().map(|item| (*item, sg.code)))
        .collect();

            let rank_chosen = |all_drivers: &[ConnectionItemIdentity], has_no_connect: bool| -> (Option<ConnectionItemIdentity>, Vec<ConnectionItemIdentity>, bool, bool) {
                let mut highest_priority = -1i32;
                let mut candidates: Vec<ConnectionItemIdentity> = Vec::new();
                let mut strong_drivers: Vec<ConnectionItemIdentity> = Vec::new();
                for item in all_drivers.iter() {
                    let priority = driver_priority(*item).1;
                    if priority == 1 {
                        let parent = item.screen_item_index();
                        if !symbol_ref(parent).2 {
                            // PIN candidates from excluded-from-netlist symbols
                            // are skipped entirely (upstream continue).
                            continue;
                        }
                    }
                    if priority >= 3 {
                        strong_drivers.push(*item);
                    }
                    if priority > highest_priority {
                        candidates.clear();
                        candidates.push(*item);
                        highest_priority = priority;
                    } else if !candidates.is_empty() && priority == highest_priority {
                        candidates.push(*item);
                    }
                }
                let strong_driver = highest_priority >= 3;
                let multiple_drivers = strong_drivers.len() > 1;
                let drivers: Vec<ConnectionItemIdentity> = if strong_driver {
                    strong_drivers.clone()
                } else {
                    all_drivers.to_vec()
                };
                let chosen_driver = if candidates.is_empty() {
                    if strong_driver { None } else { drivers.first().copied() }
                } else {
                    // Decorate once per candidate: bus members, power
                    // flags, sheet-pin shape, and derived name were
                    // previously recomputed per comparison.
                    struct RankedCandidate {
                        item: ConnectionItemIdentity,
                        is_bus: bool,
                        bus_members: Vec<String>,
                        power: (bool, bool),
                        sheet_shape: Option<crate::model::SheetPinShape>,
                        name: String,
                    }
                    let mut ranked: Vec<RankedCandidate> = candidates
                        .iter()
                        .map(|&item| {
                            let bus_members = bus_members_of(item);
                            RankedCandidate {
                                is_bus: occurrence
                                    .connection_types
                                    .get(&item)
                                    .is_some_and(|ty| {
                                        matches!(
                                            ty,
                                            ReducedProjectConnectionType::Bus
                                                | ReducedProjectConnectionType::BusGroup
                                        )
                                    })
                                    || !bus_members.is_empty(),
                                power: match item {
                                    ConnectionItemIdentity::SymbolPin {
                                        screen_item_index: parent,
                                        ..
                                    } => is_power_parent(parent),
                                    _ => (false, false),
                                },
                                sheet_shape: match item {
                                    ConnectionItemIdentity::SheetPin {
                                        screen_item_index: parent,
                                        pin_index: pin,
                                    } => match schematic.screen.items.get(parent) {
                                        Some(SchItem::Sheet(sheet)) => {
                                            sheet.pins.get(pin).map(|p| p.shape)
                                        }
                                        _ => None,
                                    },
                                    _ => None,
                                },
                                name: derived_name(
                                    occurrence,
                                    schematic,
                                    sheet_path,
                                    graph_inputs,
                                    &pin_projection_cache,
                                    has_no_connect,
                                    item,
                                ),
                                bus_members,
                                item,
                            }
                        })
                        .collect();
                    ranked.sort_by(|a, b| {
                        // 1. Prefer bus supersets over subsets.
                        if a.is_bus && b.is_bus {
                            let a_sub_b =
                                a.bus_members.iter().all(|m| b.bus_members.contains(m));
                            let b_sub_a =
                                b.bus_members.iter().all(|m| a.bus_members.contains(m));
                            if b_sub_a && !a_sub_b {
                                return std::cmp::Ordering::Less;
                            }
                            if !b_sub_a && a_sub_b {
                                return std::cmp::Ordering::Greater;
                            }
                        }
                        // 2. Prefer pins on power symbols (global, then local).
                        if let (
                            ConnectionItemIdentity::SymbolPin { .. },
                            ConnectionItemIdentity::SymbolPin { .. },
                        ) = (a.item, b.item)
                        {
                            let (ag, al) = a.power;
                            let (bg, bl) = b.power;
                            if ag != bg {
                                return if ag {
                                    std::cmp::Ordering::Less
                                } else {
                                    std::cmp::Ordering::Greater
                                };
                            }
                            if al != bl {
                                return if al {
                                    std::cmp::Ordering::Less
                                } else {
                                    std::cmp::Ordering::Greater
                                };
                            }
                        }
                        // 3. Prefer output sheet pins over input sheet pins.
                        if let (
                            ConnectionItemIdentity::SheetPin { .. },
                            ConnectionItemIdentity::SheetPin { .. },
                        ) = (a.item, b.item)
                        {
                            if a.sheet_shape != b.sheet_shape {
                                let a_out =
                                    a.sheet_shape == Some(crate::model::SheetPinShape::Output);
                                let b_out =
                                    b.sheet_shape == Some(crate::model::SheetPinShape::Output);
                                if a_out != b_out {
                                    return if a_out {
                                        std::cmp::Ordering::Less
                                    } else {
                                        std::cmp::Ordering::Greater
                                    };
                                }
                            }
                        }
                        // 4/5. Avoid "-Pad" names, then alphabetical.
                        let a_low = a.name.contains("-Pad");
                        let b_low = b.name.contains("-Pad");
                        if a_low != b_low {
                            return if a_low {
                                std::cmp::Ordering::Greater
                            } else {
                                std::cmp::Ordering::Less
                            };
                        }
                        a.name.cmp(&b.name)
                    });
                    ranked.first().map(|candidate| candidate.item)
                };
                (chosen_driver, drivers, strong_driver, multiple_drivers)
            };

    let built_inputs: Vec<MergeSubgraph> = built
        .iter()
        .map(|sg| {
            // upstream: CONNECTION_SUBGRAPH::ResolveDrivers() over the
            //   AddItem-collected m_drivers (IsDriver items in this subgraph)
            let all_drivers: Vec<ConnectionItemIdentity> = sg
                .items
                .iter()
                .copied()
                .filter(|item| driver_priority(*item).0)
                .collect();
            let (chosen_driver, drivers, strong_driver, multiple_drivers) =
                rank_chosen(&all_drivers, sg.has_no_connect);
            let driver_connection = chosen_driver.map_or(
                MergeConnection {
                    short_name: String::new(),
                    is_bus: false,
                    type_code: 0,
                    members: Vec::new(),
                },
                |d| connection_for(occurrence, schematic, sheet_path, graph_inputs, &pin_projection_cache, sg.has_no_connect, d),
            );
            let secondary_connections = drivers
                .iter()
                .copied()
                .filter(|item| Some(*item) != chosen_driver)
                .filter_map(|item| {
                    let conn = connection_for(occurrence, schematic, sheet_path, graph_inputs, &pin_projection_cache, sg.has_no_connect, item);
                    (!conn.short_name.is_empty()).then_some((item, conn))
                })
                .collect();
            let driver_names = drivers
                .iter()
                .filter_map(|d| {
                    let name = derived_name(occurrence, schematic, sheet_path, graph_inputs, &pin_projection_cache, sg.has_no_connect, *d);
                    (!name.is_empty()).then_some((*d, name))
                })
                .collect();
            let mut bus_neighbors: BTreeMap<String, std::collections::BTreeSet<i32>> =
                BTreeMap::new();
            let mut bus_parents: BTreeMap<String, std::collections::BTreeSet<i32>> =
                BTreeMap::new();
            for item in &sg.items {
                if let Some(bus_item) = occurrence.connected_bus_items.get(item) {
                    if let Some(bus_code) = code_of.get(bus_item) {
                        bus_neighbors
                            .entry(derived_name(occurrence, schematic, sheet_path, graph_inputs, &pin_projection_cache, false, *item))
                            .or_default()
                            .insert(*bus_code);
                    }
                }
            }
            for (entry_item, bus_item) in &occurrence.connected_bus_items {
                if sg.items.contains(bus_item) {
                    if let Some(entry_code) = code_of.get(entry_item) {
                        bus_parents
                            .entry(derived_name(occurrence, schematic, sheet_path, graph_inputs, &pin_projection_cache, false, *entry_item))
                            .or_default()
                            .insert(*entry_code);
                    }
                }
            }
            MergeSubgraph {
                code: sg.code,
                sheet: sheet_instance_path.to_string(),
                items: sg.items.clone(),
                drivers: drivers.clone(),
                chosen_driver,
                driver_connection,
                strong_driver,
                multiple_drivers,
                has_no_connect: sg.has_no_connect,
                secondary_connections,
                driver_names,
                power_pin_drivers: drivers
                    .iter()
                    .copied()
                    .filter(|d| occurrence.global_power_pins.contains(d))
                    .collect(),
                sheet_pin_drivers: drivers
                    .iter()
                    .copied()
                    .filter(|d| matches!(d, ConnectionItemIdentity::SheetPin { .. }))
                    .collect(),
                absorbed: false,
                absorbed_by: None,
                absorbed_codes: std::collections::BTreeSet::new(),
                bus_neighbors,
                bus_parents,
            }
        })
        .collect();
    let mut merged: Vec<MergeSubgraph> = built_inputs;
    // upstream: CONNECTION_GRAPH::processSubGraphs() weak-driver rename
    // loop, which runs before the absorption loop: weakly driven
    // subgraphs whose net name is not unique in the name map get a
    // numeric suffix ("_1", "_2", ...), bus groups via their prefix.
    // Full-name collision classes mirror reduced_driver_full_name
    // prefixing (local/hier/sheet-pin/local-power names collide only
    // within the same sheet prefix; global/power/pin names collide
    // project-wide in short form). Downstream production rename stays
    // as the project-wide finisher for cross-occurrence collisions.
    let mut weak_renames: BTreeMap<i32, (ConnectionItemIdentity, String)> = BTreeMap::new();
    {
        fn rename_key(
            sg: &MergeSubgraph,
            prefix_class: bool,
            short_name: &str,
        ) -> String {
            let _ = sg;
            if prefix_class {
                format!("P:{short_name}")
            } else {
                format!("N:{short_name}")
            }
        }
        fn source_is_prefixed(
            sg: &MergeSubgraph,
            driver_priority: &dyn Fn(ConnectionItemIdentity) -> (bool, i32),
        ) -> bool {
            sg.chosen_driver
                .is_some_and(|chosen| matches!(driver_priority(chosen).1, 2..=5))
        }
        let mut by_name: BTreeMap<String, Vec<usize>> = BTreeMap::new();
        for (index, sg) in merged.iter().enumerate() {
            let short = &sg.driver_connection.short_name;
            if short.is_empty() {
                continue;
            }
            let prefixed = source_is_prefixed(sg, &driver_priority);
            by_name
                .entry(rename_key(sg, prefixed, short))
                .or_default()
                .push(index);
            if short.contains('[') && matches!(sg.driver_connection.type_code, 2 | 3) {
                let prefix_only = format!("{}[]", short.split('[').next().unwrap_or(""));
                by_name
                    .entry(rename_key(sg, prefixed, &prefix_only))
                    .or_default()
                    .push(index);
            }
        }
        for index in 0..merged.len() {
            if merged[index].strong_driver {
                continue;
            }
            let Some(chosen) = merged[index].chosen_driver else {
                continue;
            };
            let short = merged[index].driver_connection.short_name.clone();
            if short.is_empty() || short.contains("${") {
                continue;
            }
            let prefixed = source_is_prefixed(&merged[index], &driver_priority);
            let mut conflict_key = rename_key(&merged[index], prefixed, &short);
            let mut conflict_count = by_name
                .get(&conflict_key)
                .map(|indexes| indexes.len())
                .unwrap_or_default();
            if conflict_count <= 1 && merged[index].driver_connection.type_code == 2 {
                let prefix_only = format!("{}[]", short.split('[').next().unwrap_or(""));
                let prefix_key = rename_key(&merged[index], prefixed, &prefix_only);
                if let Some(indexes) = by_name.get(&prefix_key) {
                    if indexes.len() > 1 {
                        conflict_key = prefix_key;
                        conflict_count = indexes.len();
                    }
                }
            }
            if conflict_count <= 1 {
                continue;
            }
            let type_code = merged[index].driver_connection.type_code;
            let mut suffix = 1usize;
            let new_short = loop {
                let candidate = if type_code == 3 {
                    let prefix = short
                        .split_once('{')
                        .map(|(prefix, _)| prefix)
                        .filter(|prefix| !prefix.is_empty())
                        .unwrap_or("BUS");
                    let old_name = short
                        .split_once('{')
                        .map(|(_, inner)| inner)
                        .unwrap_or(short.as_str());
                    format!("{prefix}_{suffix}{{{old_name}")
                } else {
                    format!("{short}_{suffix}")
                };
                suffix += 1;
                let candidate_key = rename_key(&merged[index], prefixed, &candidate);
                if !by_name.contains_key(&candidate_key) {
                    break candidate;
                }
            };
            if let Some(indexes) = by_name.get_mut(&conflict_key) {
                indexes.retain(|candidate| *candidate != index);
            }
            let old_key = rename_key(&merged[index], prefixed, &short);
            if old_key != conflict_key {
                if let Some(indexes) = by_name.get_mut(&old_key) {
                    indexes.retain(|candidate| *candidate != index);
                }
            }
            merged[index].driver_connection.short_name = new_short.clone();
            merged[index].driver_names.insert(chosen, new_short.clone());
            weak_renames.insert(merged[index].code, (chosen, new_short.clone()));
            let new_key = rename_key(&merged[index], prefixed, &new_short);
            by_name.entry(new_key).or_default().push(index);
        }
    }
    let _ = merge_subgraphs(
        &mut merged,
        &|item| driver_priority(*item).0,
        &|drivers, sg| rank_chosen(drivers, sg.has_no_connect).0.or(sg.chosen_driver),
    );
    // upstream: processSubGraphs invalidated-subgraph ResolveDrivers()
    // re-selection over the merged driver set, with the driver connection
    // rebuilt from the newly chosen driver.
    for sg in merged.iter_mut() {
        if sg.absorbed {
            continue;
        }
        if let Some(chosen) = rank_chosen(&sg.drivers, sg.has_no_connect).0 {
            sg.chosen_driver = Some(chosen);
            sg.driver_connection = connection_for(occurrence, schematic, sheet_path, graph_inputs, &pin_projection_cache, sg.has_no_connect, chosen);
        }
    }
    // Reselection rebuilds the driver connection from the chosen driver,
    // which would lose the weak-rename suffix when the chosen driver is
    // unchanged; reapply it in that case.
    for sg in merged.iter_mut() {
        if sg.absorbed {
            continue;
        }
        if let Some((renamed_chosen, new_short)) = weak_renames.get(&sg.code) {
            if sg.chosen_driver == Some(*renamed_chosen) {
                sg.driver_connection.short_name = new_short.clone();
                sg.driver_names.insert(*renamed_chosen, new_short.clone());
            }
        }
    }
    merged
}

pub(super) fn item_index_key(item: ConnectionItemIdentity) -> String {
    match item {
        ConnectionItemIdentity::ScreenItem {
            screen_item_index,
        } => format!("s{screen_item_index}"),
        ConnectionItemIdentity::SymbolPin {
            screen_item_index,
            pin_index,
        } => format!("p{screen_item_index}:{pin_index}"),
        ConnectionItemIdentity::SheetPin {
            screen_item_index,
            pin_index,
        } => format!("h{screen_item_index}:{pin_index}"),
    }
}


#[derive(Clone, Debug)]
pub(super) struct LiveReducedLabelLink {
    pub(super) schematic_path: std::path::PathBuf,
    pub(super) source_item_index: usize,
    pub(super) label_uuid: Option<String>,
    pub(super) at: PointKey,
    pub(super) kind: LabelKind,
    pub(super) dangling: bool,
    pub(super) non_endpoint_wire_segment_count: usize,
    pub(super) connection: LiveProjectConnectionHandle,
    pub(super) driver_connection: LiveProjectConnectionHandle,
    pub(super) driver: Option<LiveProjectStrongDriverHandle>,
    pub(super) shown_text_local_name: String,
}
pub(super) type LiveReducedLabelLinkHandle = Rc<RefCell<LiveReducedLabelLink>>;

#[derive(Clone, Debug)]
pub(super) struct LiveReducedHierSheetPinLink {
    pub(super) schematic_path: std::path::PathBuf,
    pub(super) at: PointKey,
    pub(super) child_sheet_uuid: Option<String>,
    pub(super) connection: LiveProjectConnectionHandle,
    pub(super) driver_connection: LiveProjectConnectionHandle,
    pub(super) driver: Option<LiveProjectStrongDriverHandle>,
    pub(super) shown_text_local_name: String,
}
pub(super) type LiveReducedHierSheetPinLinkHandle = Rc<RefCell<LiveReducedHierSheetPinLink>>;

#[derive(Clone, Debug)]
pub(super) struct LiveReducedHierPortLink {
    pub(super) schematic_path: std::path::PathBuf,
    pub(super) at: PointKey,
    pub(super) connection: LiveProjectConnectionHandle,
    pub(super) driver_connection: LiveProjectConnectionHandle,
    pub(super) driver: Option<LiveProjectStrongDriverHandle>,
    pub(super) shown_text_local_name: String,
}
pub(super) type LiveReducedHierPortLinkHandle = Rc<RefCell<LiveReducedHierPortLink>>;

#[derive(Clone, Debug)]
pub(super) struct LiveReducedBasePinPayload {
    pub(super) schematic_path: std::path::PathBuf,
    pub(super) key: ReducedNetBasePinKey,
    pub(super) reference: Option<String>,
    pub(super) number: Option<String>,
    pub(super) electrical_type: Option<String>,
    pub(super) visible: bool,
    pub(super) is_power_symbol: bool,
}

#[derive(Clone, Debug)]
// Upstream parity: reduced local live pin-item payload under the shared graph. This still keeps a
// reduced projected pin payload instead of a live `SCH_PIN*`, but it now separates immutable pin
// identity/type data from the shared live connection owner so the active live pin carrier stops
// shadowing a second copied reduced connection beside the real live connection handle. Symbol-pin
// driver identity now derives from this owner payload instead of living as copied side state on
// the live pin carrier.
pub(super) struct LiveReducedBasePin {
    pub(super) pin: LiveReducedBasePinPayload,
    pub(super) export_nodes: Vec<ReducedNetNode>,
    pub(super) connection: LiveProjectConnectionHandle,
    pub(super) driver_connection: LiveProjectConnectionHandle,
    pub(super) driver: Option<LiveProjectStrongDriverHandle>,
    pub(super) preserved_local_name: Option<String>,
}

pub(super) type LiveReducedBasePinHandle = Rc<RefCell<LiveReducedBasePin>>;

impl LiveReducedLabelLink {
    // Upstream parity: local item-owner analogue for the exercised
    // `CONNECTION_SUBGRAPH::UpdateItemConnections()` label branch. This still mutates a reduced
    // live item carrier instead of a real `SCH_LABEL`, but the label owner now decides whether to
    // adopt the chosen live connection, keeps shown-text local-name ownership on the label owner,
    // and keeps the `item != m_driver` skip on the owner path instead of leaving that policy in a
    // separate helper loop.
    pub(super) fn refresh_from_driver_connection(
        &mut self,
        chosen_driver: Option<&LiveProjectStrongDriverHandle>,
        driver_connection: &LiveProjectConnectionHandle,
        driver_connection_type: ReducedProjectConnectionType,
    ) {
        if chosen_driver
            .zip(self.driver.as_ref())
            .is_some_and(|(chosen, owner)| Rc::ptr_eq(chosen, owner))
        {
            return;
        }

        if reduced_connection_kind_mismatch(
            driver_connection_type,
            self.connection.borrow().connection_type,
        ) {
            return;
        }

        clone_live_connection_owner_into_live_connection_owner(
            &mut self.connection.borrow_mut(),
            &driver_connection.borrow(),
        );
        if !self.shown_text_local_name.is_empty() {
            self.connection.borrow_mut().local_name = self.shown_text_local_name.clone();
        }
    }

    // Upstream parity: local live label-owner analogue for binding one exercised strong driver
    // back onto the chosen item owner. This still returns a reduced local driver-owner variant
    // instead of a fuller live driver-item object, but it moves label attachment state and the
    // label-owned driver connection onto the label owner instead of open-coding both inside the
    // subgraph builder.
    pub(super) fn attach_strong_driver(
        &mut self,
        owner: &LiveReducedLabelLinkHandle,
        sheet_instance_path: &str,
        source_driver_connection: &LiveProjectConnectionHandle,
        driver: &LiveProjectStrongDriverHandle,
        kind: ReducedProjectDriverKind,
        priority: i32,
    ) -> LiveProjectStrongDriverOwner {
        self.driver = Some(driver.clone());
        clone_live_connection_owner_into_live_connection_owner(
            &mut self.driver_connection.borrow_mut(),
            &source_driver_connection.borrow(),
        );
        LiveProjectStrongDriverOwner::Label {
            owner: Rc::downgrade(owner),
            sheet_instance_path: sheet_instance_path.to_string(),
            kind,
            priority,
        }
    }

    pub(super) fn project_item_connection_onto_reduced(&self, target: &mut ReducedProjectConnection) {
        self.connection.borrow().project_onto_reduced(target);
        if !self.shown_text_local_name.is_empty() {
            target.local_name = self.shown_text_local_name.clone();
        }
    }

    // Upstream parity: local text-driver projection analogue for
    // `CONNECTION_SUBGRAPH::GetNameForDriver()` on label drivers. The live connection may have
    // been propagated to the chosen net name, but the driver-conflict name remains owned by the
    // label shown text until the fuller `SCH_LABEL_BASE` driver item is ported.
    pub(super) fn project_driver_connection_onto_reduced(&self, target: &mut ReducedProjectConnection) {
        self.driver_connection.borrow().project_onto_reduced(target);
        if !self.shown_text_local_name.is_empty() {
            target.local_name = self.shown_text_local_name.clone();
        }
    }
}

impl LiveReducedHierSheetPinLink {
    // Upstream parity: local item-owner analogue for the exercised sheet-pin branch of
    // `CONNECTION_SUBGRAPH::UpdateItemConnections()`. This still runs on a reduced live link owner
    // instead of a real `SCH_SHEET_PIN`, but the owner now applies the chosen-driver skip,
    // keeps shown-text local-name ownership on the sheet-pin owner, and applies the
    // connection-kind guard directly.
    pub(super) fn refresh_from_driver_connection(
        &mut self,
        chosen_driver: Option<&LiveProjectStrongDriverHandle>,
        driver_connection: &LiveProjectConnectionHandle,
        driver_connection_type: ReducedProjectConnectionType,
    ) {
        if chosen_driver
            .zip(self.driver.as_ref())
            .is_some_and(|(chosen, owner)| Rc::ptr_eq(chosen, owner))
        {
            return;
        }

        if reduced_connection_kind_mismatch(
            driver_connection_type,
            self.connection.borrow().connection_type,
        ) {
            return;
        }

        clone_live_connection_owner_into_live_connection_owner(
            &mut self.connection.borrow_mut(),
            &driver_connection.borrow(),
        );
        if !self.shown_text_local_name.is_empty() {
            self.connection.borrow_mut().local_name = self.shown_text_local_name.clone();
        }
    }

    // Upstream parity: local live sheet-pin-owner analogue for exercised strong-driver binding.
    // The fuller live driver-item graph is still missing, but the shared sheet-pin owner now owns
    // both the driver attachment and the sheet-pin-owned driver connection instead of leaving
    // them in surrounding builder logic or reduced snapshots.
    pub(super) fn attach_strong_driver(
        &mut self,
        owner: &LiveReducedHierSheetPinLinkHandle,
        source_driver_connection: &LiveProjectConnectionHandle,
        driver: &LiveProjectStrongDriverHandle,
        kind: ReducedProjectDriverKind,
        priority: i32,
        sheet_pin_rank: i32,
    ) -> LiveProjectStrongDriverOwner {
        self.driver = Some(driver.clone());
        clone_live_connection_owner_into_live_connection_owner(
            &mut self.driver_connection.borrow_mut(),
            &source_driver_connection.borrow(),
        );
        LiveProjectStrongDriverOwner::SheetPin {
            owner: Rc::downgrade(owner),
            kind,
            priority,
            sheet_pin_rank,
        }
    }

    pub(super) fn project_item_connection_onto_reduced(&self, target: &mut ReducedProjectConnection) {
        self.connection.borrow().project_onto_reduced(target);
        if !self.shown_text_local_name.is_empty() {
            target.local_name = self.shown_text_local_name.clone();
        }
    }

    // Upstream parity: local sheet-pin driver projection analogue for
    // `CONNECTION_SUBGRAPH::GetNameForDriver()`. The reduced live owner still carries the shown
    // text instead of a full `SCH_SHEET_PIN`, so projection reapplies that text after connection
    // propagation has rewritten the attached driver connection.
    pub(super) fn project_driver_connection_onto_reduced(&self, target: &mut ReducedProjectConnection) {
        self.driver_connection.borrow().project_onto_reduced(target);
        if !self.shown_text_local_name.is_empty() {
            target.local_name = self.shown_text_local_name.clone();
        }
    }
}

impl LiveReducedHierPortLink {
    // Upstream parity: local item-owner analogue for the exercised hierarchical-port branch of
    // `CONNECTION_SUBGRAPH::UpdateItemConnections()`. The live owner still wraps reduced payload,
    // but it now owns shown-text local-name preservation and the exercised update decision instead
    // of helper-side branch duplication.
    pub(super) fn refresh_from_driver_connection(
        &mut self,
        chosen_driver: Option<&LiveProjectStrongDriverHandle>,
        driver_connection: &LiveProjectConnectionHandle,
        driver_connection_type: ReducedProjectConnectionType,
    ) {
        if chosen_driver
            .zip(self.driver.as_ref())
            .is_some_and(|(chosen, owner)| Rc::ptr_eq(chosen, owner))
        {
            return;
        }

        if reduced_connection_kind_mismatch(
            driver_connection_type,
            self.connection.borrow().connection_type,
        ) {
            return;
        }

        clone_live_connection_owner_into_live_connection_owner(
            &mut self.connection.borrow_mut(),
            &driver_connection.borrow(),
        );
        if !self.shown_text_local_name.is_empty() {
            self.connection.borrow_mut().local_name = self.shown_text_local_name.clone();
        }
    }

    // Upstream parity: local live hierarchical-port-owner analogue for exercised strong-driver
    // binding on the shared graph. The live port owner now keeps its own driver connection so
    // chosen-driver matching can stay on live owners for exercised hierarchical-label branches.
    pub(super) fn attach_strong_driver(
        &mut self,
        owner: &LiveReducedHierPortLinkHandle,
        sheet_instance_path: &str,
        source_driver_connection: &LiveProjectConnectionHandle,
        driver: &LiveProjectStrongDriverHandle,
        kind: ReducedProjectDriverKind,
        priority: i32,
    ) -> LiveProjectStrongDriverOwner {
        self.driver = Some(driver.clone());
        clone_live_connection_owner_into_live_connection_owner(
            &mut self.driver_connection.borrow_mut(),
            &source_driver_connection.borrow(),
        );
        LiveProjectStrongDriverOwner::HierPort {
            owner: Rc::downgrade(owner),
            sheet_instance_path: sheet_instance_path.to_string(),
            kind,
            priority,
        }
    }

    pub(super) fn project_item_connection_onto_reduced(&self, target: &mut ReducedProjectConnection) {
        self.connection.borrow().project_onto_reduced(target);
        if !self.shown_text_local_name.is_empty() {
            target.local_name = self.shown_text_local_name.clone();
        }
    }

    // Upstream parity: local hierarchical-label driver projection analogue for
    // `CONNECTION_SUBGRAPH::GetNameForDriver()`. This preserves the hierarchical-port shown text
    // for driver diagnostics even when the live driver connection has been cloned from a stronger
    // hierarchy-chain driver.
    pub(super) fn project_driver_connection_onto_reduced(&self, target: &mut ReducedProjectConnection) {
        self.driver_connection.borrow().project_onto_reduced(target);
        if !self.shown_text_local_name.is_empty() {
            target.local_name = self.shown_text_local_name.clone();
        }
    }
}

impl LiveReducedBasePin {
    // Upstream parity: local pin-owner analogue for the exercised pin branch of
    // `CONNECTION_SUBGRAPH::UpdateItemConnections()`. This still updates a reduced live base-pin
    // owner instead of a real `SCH_PIN`, but the owner now decides whether to preserve explicit
    // pin-local text, skip the chosen driver, and adopt the chosen live connection. Attached
    // strong-driver pins now widen their dedicated pin-driver connection owner onto that same
    // chosen net identity while preserving explicit pin-owned local driver text through owner
    // state instead of a clone-time string heuristic, so active symbol-pin driver reads stop
    // staying on pre-propagation setup snapshots after graph updates.
    pub(super) fn refresh_from_driver_connection(
        &mut self,
        chosen_driver: Option<&LiveProjectStrongDriverHandle>,
        driver_connection: &LiveProjectConnectionHandle,
        driver_connection_type: ReducedProjectConnectionType,
        refresh_attached_strong_driver_pins: bool,
    ) {
        if chosen_driver
            .zip(self.driver.as_ref())
            .is_some_and(|(chosen, owner)| Rc::ptr_eq(chosen, owner))
        {
            return;
        }

        if !refresh_attached_strong_driver_pins && self.driver.is_some() {
            return;
        }

        if reduced_connection_kind_mismatch(
            driver_connection_type,
            self.connection.borrow().connection_type,
        ) {
            return;
        }

        if !Rc::ptr_eq(&self.connection, driver_connection) {
            clone_live_connection_owner_into_live_base_pin_connection_owner(
                &mut self.connection.borrow_mut(),
                &driver_connection.borrow(),
                self.preserved_local_name.as_deref(),
            );
        }

        if refresh_attached_strong_driver_pins && self.driver.is_some() {
            if !Rc::ptr_eq(&self.driver_connection, driver_connection) {
                clone_live_connection_owner_into_live_base_pin_connection_owner(
                    &mut self.driver_connection.borrow_mut(),
                    &driver_connection.borrow(),
                    self.preserved_local_name.as_deref(),
                );
            }
        }
    }

    // Upstream parity: local base-pin owner analogue for the exercised chosen-driver self-update
    // KiCad gets because `m_driver_connection` and the chosen pin's `Connection()` are the same
    // live object. Chosen symbol-pin owners now alias their item connection onto that live driver
    // handle on the active path; this fallback keeps the older reduced split-owner path safe until
    // the fuller live pin object exists.
    pub(super) fn refresh_from_owned_driver_connection(&mut self) {
        if Rc::ptr_eq(&self.connection, &self.driver_connection) {
            return;
        }
        let driver_connection = self
            .driver
            .as_ref()
            .map(|driver| driver.borrow().connection_handle())
            .unwrap_or_else(|| self.driver_connection.clone());
        clone_live_connection_owner_into_live_base_pin_connection_owner(
            &mut self.connection.borrow_mut(),
            &driver_connection.borrow(),
            None,
        );
    }

    // Upstream parity: local base-pin-owner analogue for the chosen symbol-pin path where KiCad's
    // pin `Connection()` and `m_driver_connection` are the same live object. This keeps the
    // exercised chosen symbol-pin branch on one shared live connection handle instead of relying
    // on later self-refresh to copy names across split local owners.
    pub(super) fn adopt_driver_connection_as_item_connection(&mut self) {
        if !Rc::ptr_eq(&self.connection, &self.driver_connection) {
            self.connection = self.driver_connection.clone();
        }
    }

    // Upstream parity: local live base-pin-owner analogue for exercised symbol-pin/power-pin
    // strong-driver binding. This still uses the reduced live base-pin owner instead of a fuller
    // live `SCH_PIN`, but the base-pin owner now owns the driver attachment itself, keeps the
    // pre-seeded pin-driver connection owner, and marks explicit pin-local text preservation on
    // the owner itself instead of re-deriving it from connection strings during later refresh.
    pub(super) fn attach_strong_driver(
        &mut self,
        owner: &LiveReducedBasePinHandle,
        driver: &LiveProjectStrongDriverHandle,
        kind: ReducedProjectDriverKind,
        priority: i32,
    ) -> LiveProjectStrongDriverOwner {
        self.driver = Some(driver.clone());
        self.preserved_local_name = Some(self.driver_connection.borrow().local_name.clone());
        LiveProjectStrongDriverOwner::SymbolPin {
            owner: Rc::downgrade(owner),
            kind,
            priority,
        }
    }
}

pub(super) fn live_connection_snapshot_eq(
    lhs: &LiveProjectConnectionHandle,
    rhs: &LiveProjectConnectionHandle,
) -> bool {
    if Rc::ptr_eq(lhs, rhs) {
        return true;
    }
    // Snapshot equality requires every scalar field to match; reject
    // on those before cloning member trees into snapshots.
    let scalars_match = {
        let lhs = lhs.borrow();
        let rhs = rhs.borrow();
        lhs.net_code == rhs.net_code
            && lhs.connection_type == rhs.connection_type
            && lhs.name == rhs.name
            && lhs.local_name == rhs.local_name
            && lhs.full_local_name == rhs.full_local_name
            && lhs.sheet_instance_path == rhs.sheet_instance_path
    };
    if !scalars_match {
        return false;
    }
    // Snapshot members are the live member snapshots in order;
    // compare pairwise live (scalar-first per member) instead of
    // cloning both member trees into snapshots.
    let (lhs_members, rhs_members) = {
        (
            lhs.borrow().members.clone(),
            rhs.borrow().members.clone(),
        )
    };
    lhs_members.len() == rhs_members.len()
        && lhs_members
            .iter()
            .zip(rhs_members.iter())
            .all(|(l, r)| live_bus_member_handles_eq(l, r))
}

pub(super) fn live_connection_snapshot_cmp(
    lhs: &LiveProjectConnectionHandle,
    rhs: &LiveProjectConnectionHandle,
) -> Ordering {
    if Rc::ptr_eq(lhs, rhs) {
        return Ordering::Equal;
    }
    // Same scalar field order as the derived snapshot Ord; only
    // member-equal scalars fall through to the snapshot comparison
    // (which then sees equal scalars and compares members).
    let scalar_cmp = {
        let lhs = lhs.borrow();
        let rhs = rhs.borrow();
        lhs.net_code
            .cmp(&rhs.net_code)
            .then_with(|| lhs.connection_type.cmp(&rhs.connection_type))
            .then_with(|| lhs.name.cmp(&rhs.name))
            .then_with(|| lhs.local_name.cmp(&rhs.local_name))
            .then_with(|| lhs.full_local_name.cmp(&rhs.full_local_name))
            .then_with(|| lhs.sheet_instance_path.cmp(&rhs.sheet_instance_path))
    };
    if scalar_cmp != Ordering::Equal {
        return scalar_cmp;
    }
    // Snapshot members are the live member snapshots in order;
    // compare pairwise live instead of cloning both trees.
    let (lhs_members, rhs_members) = {
        (
            lhs.borrow().members.clone(),
            rhs.borrow().members.clone(),
        )
    };
    for (l, r) in lhs_members.iter().zip(rhs_members.iter()) {
        let member_cmp = live_bus_member_handles_cmp(l, r);
        if member_cmp != Ordering::Equal {
            return member_cmp;
        }
    }
    lhs_members.len().cmp(&rhs_members.len())
}

pub(super) fn live_strong_driver_snapshot_eq(
    lhs: &LiveProjectStrongDriverHandle,
    rhs: &LiveProjectStrongDriverHandle,
) -> bool {
    if Rc::ptr_eq(lhs, rhs) {
        return true;
    }
    // kind/priority/identity are snapshot fields verbatim
    // (project_onto_reduced copies them directly), so a mismatch
    // there rejects without snapshot clones. The connection is not
    // pre-checked: shown-text overrides in projection can mask raw
    // connection differences.
    let (lhs_kind, lhs_priority, lhs_identity) = {
        let lhs = lhs.borrow();
        (lhs.kind(), lhs.priority(), lhs.identity())
    };
    let (rhs_kind, rhs_priority, rhs_identity) = {
        let rhs = rhs.borrow();
        (rhs.kind(), rhs.priority(), rhs.identity())
    };
    lhs_kind == rhs_kind
        && lhs_priority == rhs_priority
        && lhs_identity == rhs_identity
        && lhs.borrow().snapshot() == rhs.borrow().snapshot()
}

pub(super) fn live_optional_driver_snapshot_eq(
    lhs: &Option<LiveProjectStrongDriverHandle>,
    rhs: &Option<LiveProjectStrongDriverHandle>,
) -> bool {
    match (lhs, rhs) {
        (None, None) => true,
        (Some(lhs), Some(rhs)) => live_strong_driver_snapshot_eq(lhs, rhs),
        _ => false,
    }
}

pub(super) fn live_optional_driver_snapshot_cmp(
    lhs: &Option<LiveProjectStrongDriverHandle>,
    rhs: &Option<LiveProjectStrongDriverHandle>,
) -> Ordering {
    match (lhs, rhs) {
        (None, None) => Ordering::Equal,
        (None, Some(_)) => Ordering::Less,
        (Some(_), None) => Ordering::Greater,
        (Some(lhs), Some(rhs)) => {
            if Rc::ptr_eq(lhs, rhs) {
                return Ordering::Equal;
            }
            // Snapshot Ord compares kind, then priority, then
            // connection: those first two fields decide here without
            // snapshot clones when they differ.
            let (lhs_kind, lhs_priority) = {
                let lhs = lhs.borrow();
                (lhs.kind(), lhs.priority())
            };
            let (rhs_kind, rhs_priority) = {
                let rhs = rhs.borrow();
                (rhs.kind(), rhs.priority())
            };
            let kind_cmp = lhs_kind.cmp(&rhs_kind);
            if kind_cmp != Ordering::Equal {
                return kind_cmp;
            }
            let priority_cmp = lhs_priority.cmp(&rhs_priority);
            if priority_cmp != Ordering::Equal {
                return priority_cmp;
            }
            lhs.borrow().snapshot().cmp(&rhs.borrow().snapshot())
        }
    }
}

#[allow(dead_code)]
pub(super) fn live_optional_driver_snapshot(
    driver: &Option<LiveProjectStrongDriverHandle>,
) -> Option<ReducedProjectStrongDriver> {
    driver.as_ref().map(|driver| driver.borrow().snapshot())
}

impl PartialEq for LiveReducedHierSheetPinLink {
    fn eq(&self, other: &Self) -> bool {
        self.schematic_path == other.schematic_path
            && self.at == other.at
            && self.child_sheet_uuid == other.child_sheet_uuid
            && self.shown_text_local_name == other.shown_text_local_name
            && live_connection_snapshot_eq(&self.connection, &other.connection)
            && live_connection_snapshot_eq(&self.driver_connection, &other.driver_connection)
            && live_optional_driver_snapshot_eq(&self.driver, &other.driver)
    }
}

impl Eq for LiveReducedHierSheetPinLink {}

impl PartialOrd for LiveReducedHierSheetPinLink {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl Ord for LiveReducedHierSheetPinLink {
    fn cmp(&self, other: &Self) -> Ordering {
        self.schematic_path
            .cmp(&other.schematic_path)
            .then_with(|| self.at.cmp(&other.at))
            .then_with(|| self.child_sheet_uuid.cmp(&other.child_sheet_uuid))
            .then_with(|| {
                self.shown_text_local_name
                    .cmp(&other.shown_text_local_name)
            })
            .then_with(|| live_connection_snapshot_cmp(&self.connection, &other.connection))
            .then_with(|| {
                live_connection_snapshot_cmp(&self.driver_connection, &other.driver_connection)
            })
            .then_with(|| live_optional_driver_snapshot_cmp(&self.driver, &other.driver))
    }
}

impl PartialEq for LiveReducedHierPortLink {
    fn eq(&self, other: &Self) -> bool {
        self.schematic_path == other.schematic_path
            && self.at == other.at
            && self.shown_text_local_name == other.shown_text_local_name
            && live_connection_snapshot_eq(&self.connection, &other.connection)
            && live_connection_snapshot_eq(&self.driver_connection, &other.driver_connection)
            && live_optional_driver_snapshot_eq(&self.driver, &other.driver)
    }
}

impl Eq for LiveReducedHierPortLink {}

impl PartialOrd for LiveReducedHierPortLink {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl Ord for LiveReducedHierPortLink {
    fn cmp(&self, other: &Self) -> Ordering {
        self.schematic_path
            .cmp(&other.schematic_path)
            .then_with(|| self.at.cmp(&other.at))
            .then_with(|| {
                self.shown_text_local_name
                    .cmp(&other.shown_text_local_name)
            })
            .then_with(|| live_connection_snapshot_cmp(&self.connection, &other.connection))
            .then_with(|| {
                live_connection_snapshot_cmp(&self.driver_connection, &other.driver_connection)
            })
            .then_with(|| live_optional_driver_snapshot_cmp(&self.driver, &other.driver))
    }
}

impl PartialEq for LiveReducedBasePin {
    fn eq(&self, other: &Self) -> bool {
        self.pin.schematic_path == other.pin.schematic_path
            && self.pin.key == other.pin.key
            && self.pin.number == other.pin.number
            && self.pin.electrical_type == other.pin.electrical_type
            && self.export_nodes == other.export_nodes
            && live_connection_snapshot_eq(&self.connection, &other.connection)
            && live_connection_snapshot_eq(&self.driver_connection, &other.driver_connection)
            && live_optional_driver_snapshot_eq(&self.driver, &other.driver)
    }
}

impl Eq for LiveReducedBasePin {}

impl PartialOrd for LiveReducedBasePin {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl Ord for LiveReducedBasePin {
    fn cmp(&self, other: &Self) -> Ordering {
        self.pin
            .schematic_path
            .cmp(&other.pin.schematic_path)
            .then_with(|| self.pin.key.cmp(&other.pin.key))
            .then_with(|| self.pin.number.cmp(&other.pin.number))
            .then_with(|| self.pin.electrical_type.cmp(&other.pin.electrical_type))
            .then_with(|| self.export_nodes.cmp(&other.export_nodes))
            .then_with(|| live_connection_snapshot_cmp(&self.connection, &other.connection))
            .then_with(|| {
                live_connection_snapshot_cmp(&self.driver_connection, &other.driver_connection)
            })
            .then_with(|| live_optional_driver_snapshot_cmp(&self.driver, &other.driver))
    }
}

#[derive(Clone, Debug)]
pub(super) struct LiveReducedSubgraphWireItem {
    pub(super) schematic_path: std::path::PathBuf,
    pub(super) start: PointKey,
    pub(super) end: PointKey,
    pub(super) is_bus: bool,
    pub(super) is_bus_entry: bool,
    pub(super) start_is_wire_side: bool,
    pub(super) connection: LiveProjectConnectionHandle,
    pub(super) connected_bus_connection_handle: Option<LiveProjectConnectionHandle>,
}

impl LiveReducedSubgraphWireItem {
    // Upstream parity: local wire-item analogue for the exercised connected-bus attachment KiCad
    // keeps on bus entries during graph build. This still identifies the attached bus from reduced
    // wire geometry instead of real `SCH_LINE*` pointers, but the shared wire-item owner now owns
    // the geometric match plus the attached-bus connection handle instead of leaving that
    // decision in a free graph builder loop or routing it through a second bus-item indirection
    // on the active path. Reduced projection derives the attached bus subgraph index back out
    // from that shared bus connection owner instead of keeping a second live subgraph weak handle
    // on the active wire-item path. Remaining divergence is the still-missing fuller live item
    // pointer graph beyond these direct owner handles.
    pub(super) fn attach_connected_bus_subgraph(
        &mut self,
        bus_side: PointKey,
        sheet_instance_path: &str,
        bus_subgraphs: &[(
            String,
            LiveProjectConnectionHandle,
            Weak<RefCell<LiveReducedSubgraph>>,
            Vec<(PointKey, PointKey)>,
        )],
        bus_endpoint_owners: &BTreeMap<String, BTreeMap<PointKey, usize>>,
    ) {
        if !self.is_bus_entry {
            return;
        }

        // Earliest bus subgraph (in slice order) with an exact endpoint
        // hit wins any interior hit at a later index, so the interior
        // scan only runs over subgraphs before it. First-match
        // semantics of the former full scan are preserved.
        let endpoint_index = bus_endpoint_owners
            .get(sheet_instance_path)
            .and_then(|by_point| by_point.get(&bus_side))
            .copied();
        let interior_limit = endpoint_index.unwrap_or(usize::MAX);
        let attached_bus = bus_subgraphs
            .iter()
            .enumerate()
            .take(interior_limit)
            .find_map(
                |(
                    _index,
                    (bus_sheet_path, bus_connection, _bus_subgraph, bus_segments),
                )| {
                    (*bus_sheet_path == sheet_instance_path
                        && bus_segments.iter().any(|(start, end)| {
                            point_on_kicad_segment(
                                [f64::from_bits(bus_side.0), f64::from_bits(bus_side.1)],
                                [f64::from_bits(start.0), f64::from_bits(start.1)],
                                [f64::from_bits(end.0), f64::from_bits(end.1)],
                            )
                        }))
                    .then(|| bus_connection.clone())
                },
            )
            .or_else(|| {
                endpoint_index.map(|index| bus_subgraphs[index].1.clone())
            });

        match attached_bus {
            Some(connection) => {
                self.connected_bus_connection_handle = Some(connection);
            }
            None => {
                self.connected_bus_connection_handle = None;
            }
        }
    }

    // Upstream parity: local wire/bus-item analogue for the exercised item loop inside
    // `CONNECTION_SUBGRAPH::UpdateItemConnections()`. This still refreshes reduced wire geometry
    // owners instead of real `SCH_LINE*` item connections, and exercised wire/bus items still
    // keep their split compatibility owners until the fuller live item graph lands. The refresh
    // path now explicitly no-ops when a caller already points the item at the shared subgraph
    // connection handle, so future live-owner convergence does not self-clone through one
    // `RefCell`. The bus/net mismatch guard stays aligned with the upstream mutation gate.
    // Remaining divergence is the still-missing fuller live item pointer graph beyond these
    // direct owner handles.
    pub(super) fn refresh_from_driver_connection(
        &mut self,
        driver_connection: &LiveProjectConnectionHandle,
        driver_connection_type: ReducedProjectConnectionType,
    ) {
        if Rc::ptr_eq(&self.connection, driver_connection) {
            return;
        }

        if reduced_connection_kind_mismatch(
            driver_connection_type,
            self.connection.borrow().connection_type,
        ) {
            return;
        }

        clone_live_connection_owner_into_live_connection_owner(
            &mut self.connection.borrow_mut(),
            &driver_connection.borrow(),
        );
    }
}

impl PartialEq for LiveReducedSubgraphWireItem {
    fn eq(&self, other: &Self) -> bool {
        self.start == other.start
            && self.schematic_path == other.schematic_path
            && self.end == other.end
            && self.is_bus == other.is_bus
            && self.is_bus_entry == other.is_bus_entry
            && self.start_is_wire_side == other.start_is_wire_side
            && live_reduced_subgraph_wire_item_extra_eq(self, other)
    }
}

impl Eq for LiveReducedSubgraphWireItem {}

#[cfg(test)]
pub(super) fn live_reduced_subgraph_wire_item_extra_eq(
    _left: &LiveReducedSubgraphWireItem,
    _right: &LiveReducedSubgraphWireItem,
) -> bool {
    true
}

#[cfg(not(test))]
pub(super) fn live_reduced_subgraph_wire_item_extra_eq(
    _left: &LiveReducedSubgraphWireItem,
    _right: &LiveReducedSubgraphWireItem,
) -> bool {
    true
}

pub(super) type LiveReducedSubgraphWireItemHandle = Rc<RefCell<LiveReducedSubgraphWireItem>>;

#[derive(Clone, Debug)]
pub(super) struct LiveReducedSubgraphLink {
    pub(super) member: LiveProjectBusMemberHandle,
    #[cfg(test)]
    pub(super) subgraph_index: usize,
    pub(super) subgraph_handle: Weak<RefCell<LiveReducedSubgraph>>,
}

#[cfg(test)]
pub(super) fn live_reduced_subgraph_link_extra_projection_eq(
    left: &LiveReducedSubgraphLink,
    right: &LiveReducedSubgraphLink,
) -> bool {
    left.subgraph_index == right.subgraph_index
}

#[cfg(not(test))]
pub(super) fn live_reduced_subgraph_link_extra_projection_eq(
    _left: &LiveReducedSubgraphLink,
    _right: &LiveReducedSubgraphLink,
) -> bool {
    true
}

impl PartialEq for LiveReducedSubgraphLink {
    fn eq(&self, other: &Self) -> bool {
        live_bus_member_handles_eq(&self.member, &other.member)
            && live_reduced_subgraph_link_extra_projection_eq(self, other)
    }
}

impl Eq for LiveReducedSubgraphLink {}

pub(super) type LiveReducedSubgraphLinkHandle = Rc<RefCell<LiveReducedSubgraphLink>>;

impl PartialOrd for LiveReducedSubgraphLink {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl Ord for LiveReducedSubgraphLink {
    fn cmp(&self, other: &Self) -> Ordering {
        let member_cmp = live_bus_member_handles_cmp(&self.member, &other.member);
        if member_cmp != Ordering::Equal {
            return member_cmp;
        }

        #[cfg(test)]
        {
            self.subgraph_index.cmp(&other.subgraph_index)
        }

        #[cfg(not(test))]
        {
            Ordering::Equal
        }
    }
}

impl LiveReducedSubgraphLink {
    // Upstream parity: local live-link analogue for the reduced bus-link projection boundary after
    // graph mutation. Consumers still read reduced parent/neighbor links, but the shared live link
    // owner now decides which member and target subgraph index it projects instead of leaving that
    // boundary logic in a free helper around the owner graph.
    pub(super) fn projection_index(&self, live_subgraphs: &[LiveReducedSubgraphHandle]) -> usize {
        Weak::upgrade(&self.subgraph_handle)
            .map(|subgraph| live_subgraph_projection_index(live_subgraphs, &subgraph))
            .unwrap_or_else(|| {
                #[cfg(test)]
                {
                    self.subgraph_index
                }

                #[cfg(not(test))]
                {
                    unreachable!("active live bus link lookup requires an attached subgraph handle")
                }
            })
    }

    pub(super) fn project_onto_reduced(
        &self,
        live_subgraphs: &[LiveReducedSubgraphHandle],
    ) -> ReducedProjectBusNeighborLink {
        ReducedProjectBusNeighborLink {
            member: live_bus_member_handle_snapshot(&self.member),
            subgraph_index: self.projection_index(live_subgraphs),
        }
    }
}

#[derive(Clone, Debug)]
pub(super) struct LiveReducedSubgraph {
    pub(super) source_index: usize,
    pub(super) code: usize,
    pub(super) class: String,
    pub(super) driver_connection: LiveProjectConnectionHandle,
    pub(super) drivers: Vec<LiveProjectStrongDriverHandle>,
    pub(super) chosen_driver: Option<LiveProjectStrongDriverHandle>,
    pub(super) sheet_instance_path: String,
    pub(super) has_no_connect: bool,
    pub(super) points: Vec<PointKey>,
    pub(super) source_items: BTreeMap<usize, BTreeSet<ConnectionMemberKind>>,
    pub(super) unowned_export_nodes: Vec<ReducedNetNode>,
    pub(super) bus_neighbor_links: Vec<LiveReducedSubgraphLinkHandle>,
    pub(super) bus_parent_links: Vec<LiveReducedSubgraphLinkHandle>,
    #[cfg(test)]
    pub(super) bus_parent_indexes: Vec<usize>,
    pub(super) bus_parent_handles: Vec<Weak<RefCell<LiveReducedSubgraph>>>,
    pub(super) base_pins: Vec<LiveReducedBasePinHandle>,
    #[cfg(test)]
    pub(super) hier_parent_index: Option<usize>,
    #[cfg(test)]
    pub(super) hier_child_indexes: Vec<usize>,
    pub(super) hier_parent_handle: Option<Weak<RefCell<LiveReducedSubgraph>>>,
    pub(super) hier_child_handles: Vec<Weak<RefCell<LiveReducedSubgraph>>>,
    pub(super) label_links: Vec<LiveReducedLabelLinkHandle>,
    pub(super) no_connect_points: Vec<ReducedNoConnectPoint>,
    pub(super) hier_sheet_pins: Vec<LiveReducedHierSheetPinLinkHandle>,
    pub(super) hier_ports: Vec<LiveReducedHierPortLinkHandle>,
    pub(super) bus_items: Vec<LiveReducedSubgraphWireItemHandle>,
    pub(super) wire_items: Vec<LiveReducedSubgraphWireItemHandle>,
    pub(super) dirty: bool,
}

impl LiveReducedSubgraph {
    // upstream: CONNECTION_GRAPH build-time `CONNECTION_SUBGRAPH` attachment or none
    // parity_status: partial
    // local_kind: local-only-transitional
    // divergence: still attaches reduced live owners instead of real `SCH_ITEM*` / `SCH_CONNECTION`
    // graph objects; chosen-driver attachment now seeds from the same ranked reduced fallback as
    // later live-owner queries, but still binds reduced live owners instead of final item pointers
    // local_only_reason: current active graph still uses reduced live owners while the fuller live
    // `CONNECTION_SUBGRAPH` / driver-item graph is being ported
    // replaced_by: fuller live `CONNECTION_SUBGRAPH` owner with real item/driver pointers
    // remove_when: active graph build attaches final live KiCad-shaped owners directly
    pub(super) fn attach_from_reduced(
        &mut self,
        reduced_subgraph: &ReducedProjectSubgraphEntry,
        live_subgraphs: &[LiveReducedSubgraphHandle],
    ) {
        self.code = reduced_subgraph.code;
        self.class = reduced_subgraph.class.clone();
        self.attach_topology_from_reduced(reduced_subgraph, live_subgraphs);

        let live_drivers = self.drivers.clone();
        let chosen_driver = reduced_project_chosen_driver_index(reduced_subgraph)
            .and_then(|index| live_drivers.get(index).cloned());

        for driver in &live_drivers {
            let driver_ref = driver.borrow();
            let identity = driver_ref.identity();
            let driver_kind = driver_ref.kind();
            let priority = driver_ref.priority();
            let floating_connection = match &*driver.borrow() {
                LiveProjectStrongDriverOwner::Floating { connection, .. } => connection.clone(),
                _ => driver_ref.connection_handle(),
            };
            drop(driver_ref);
            let owner = self.attach_driver_owner_for_identity(
                identity,
                driver,
                &floating_connection,
                driver_kind,
                priority,
            );
            let mut driver_ref = driver.borrow_mut();
            *driver_ref = owner;
            drop(driver_ref);

            self.attach_strong_driver(driver, chosen_driver.as_ref());
        }

        self.refresh_base_pin_connections_from_driver(false);
        self.attach_item_connections_from_driver();
    }

    // upstream: CONNECTION_GRAPH bus-entry `m_connected_bus_item` attachment during graph build or none
    // parity_status: partial
    // local_kind: local-only-transitional
    // divergence: still stores attached-bus connection handles instead of final bus-item pointers,
    // but now keys that ownership from the connected bus-item owner instead of final live
    // `SCH_LINE*` pointers
    // local_only_reason: keeps attached-bus ownership on the active live subgraph graph before the
    // fuller live bus-item owner graph exists
    // replaced_by: fuller live `CONNECTION_SUBGRAPH` / `SCH_BUS_WIRE_ENTRY` owner graph
    // remove_when: bus-entry items point directly at final live connected-bus item owners
    pub(super) fn attach_connected_bus_items(live_subgraphs: &[LiveReducedSubgraphHandle]) {
        let bus_subgraphs = live_subgraphs
            .iter()
            .filter_map(|handle| {
                let subgraph = handle.borrow();
                (!subgraph.bus_items.is_empty()).then(|| {
                    (
                        subgraph.sheet_instance_path.clone(),
                        live_reduced_subgraph_effective_driver_connection(&subgraph),
                        Rc::downgrade(handle),
                        subgraph
                            .bus_items
                            .iter()
                            .map(|item| {
                                let item = item.borrow();
                                (item.start, item.end)
                            })
                            .collect::<Vec<_>>(),
                    )
                })
            })
            .collect::<Vec<_>>();

        // Earliest bus-subgraph index per exact segment endpoint,
        // built once and shared by every bus-entry attachment below.
        let mut bus_endpoint_owners: BTreeMap<String, BTreeMap<PointKey, usize>> =
            BTreeMap::new();
        for (index, (bus_sheet_path, _connection, _handle, bus_segments)) in
            bus_subgraphs.iter().enumerate()
        {
            if !bus_endpoint_owners.contains_key(bus_sheet_path.as_str()) {
                bus_endpoint_owners.insert(bus_sheet_path.clone(), BTreeMap::new());
            }
            let by_point = bus_endpoint_owners
                .get_mut(bus_sheet_path.as_str())
                .expect("bus endpoint sheet bucket just ensured");
            for (start, end) in bus_segments {
                by_point.entry(*start).or_insert(index);
                by_point.entry(*end).or_insert(index);
            }
        }

        for handle in live_subgraphs {
            let sheet_instance_path = {
                let subgraph = handle.borrow();
                subgraph.sheet_instance_path.clone()
            };
            let subgraph = handle.borrow_mut();

            for item_handle in &subgraph.wire_items {
                let bus_side = {
                    let item = item_handle.borrow();
                    if item.start_is_wire_side {
                        item.end
                    } else {
                        item.start
                    }
                };
                item_handle.borrow_mut().attach_connected_bus_subgraph(
                    bus_side,
                    &sheet_instance_path,
                    &bus_subgraphs,
                    &bus_endpoint_owners,
                );
            }
        }
    }

    // upstream: CONNECTION_SUBGRAPH::ResolveDrivers chosen `m_driver` / `m_driver_connection` or none
    // parity_status: partial
    // local_kind: local-only-transitional
    // divergence: still compares reduced live owner handles instead of final live item pointers,
    // but chosen-driver attachment now depends entirely on the ranked reduced chosen-owner seed
    // instead of a second same-connection fallback rule during attachment
    // local_only_reason: active build still needs one owner-side chosen-driver attachment point
    // before the fuller live driver-item graph exists
    // replaced_by: fuller live `CONNECTION_SUBGRAPH` owner with final `m_driver` / `m_driver_connection`
    // remove_when: chosen-driver attachment reads the final live owner graph directly
    pub(super) fn attach_strong_driver(
        &mut self,
        driver: &LiveProjectStrongDriverHandle,
        chosen_driver: Option<&LiveProjectStrongDriverHandle>,
    ) {
        let is_chosen_driver = chosen_driver.is_some_and(|chosen| Rc::ptr_eq(driver, chosen));

        if is_chosen_driver {
            self.chosen_driver = Some(driver.clone());
            self.driver_connection = driver.borrow().connection_handle();
            match &*driver.borrow() {
                LiveProjectStrongDriverOwner::SymbolPin { owner, .. } => {
                    if let Some(base_pin) = owner.upgrade() {
                        base_pin
                            .borrow_mut()
                            .adopt_driver_connection_as_item_connection();
                    }
                }
                LiveProjectStrongDriverOwner::Label { .. }
                | LiveProjectStrongDriverOwner::SheetPin { .. }
                | LiveProjectStrongDriverOwner::HierPort { .. }
                | LiveProjectStrongDriverOwner::Floating { .. } => {}
            }
        }
    }

    // Upstream parity: local live-subgraph analogue for binding one reduced strong-driver
    // identity back onto the exercised live item owner it belongs to before chosen-driver
    // selection. Production graph build now requires those exercised drivers to bind to concrete
    // live item owners; unattached floating owners remain only for reduced/manual test scaffolding
    // until the fuller live driver-item graph exists. The shared subgraph owner now owns the
    // item-match and attachment flow instead of leaving that selection as one large free-function
    // match around the graph.
    pub(super) fn attach_driver_owner_for_identity(
        &mut self,
        identity: Option<ReducedProjectDriverIdentity>,
        driver: &LiveProjectStrongDriverHandle,
        floating_connection: &LiveProjectConnectionHandle,
        driver_kind: ReducedProjectDriverKind,
        priority: i32,
    ) -> LiveProjectStrongDriverOwner {
        let fallback_identity = identity.clone();
        match identity {
            Some(ReducedProjectDriverIdentity::Label { at, kind, .. })
            | Some(ReducedProjectDriverIdentity::LabelOccurrence { at, kind, .. }) => {
                if kind == reduced_label_kind_sort_key(LabelKind::Hierarchical) {
                    self.hier_ports
                        .iter()
                        .find(|port| port.borrow().at == at)
                        .map(|port| {
                            port.borrow_mut().attach_strong_driver(
                                port,
                                &self.sheet_instance_path,
                                floating_connection,
                                driver,
                                driver_kind,
                                priority,
                            )
                        })
                        .unwrap_or_else(|| {
                            unattached_live_strong_driver_owner(
                                fallback_identity,
                                floating_connection,
                                driver_kind,
                                priority,
                            )
                        })
                } else {
                    self.label_links
                        .iter()
                        .find(|link| {
                            let link = link.borrow();
                            link.at == at && reduced_label_kind_sort_key(link.kind) == kind
                        })
                        .map(|link| {
                            link.borrow_mut().attach_strong_driver(
                                link,
                                &self.sheet_instance_path,
                                floating_connection,
                                driver,
                                driver_kind,
                                priority,
                            )
                        })
                        .unwrap_or_else(|| {
                            unattached_live_strong_driver_owner(
                                fallback_identity,
                                floating_connection,
                                driver_kind,
                                priority,
                            )
                        })
                }
            }
            Some(ReducedProjectDriverIdentity::SheetPin {
                at,
                child_sheet_uuid,
                sheet_pin_rank,
                ..
            }) => self
                .hier_sheet_pins
                .iter()
                .find(|pin| {
                    let pin = pin.borrow();
                    pin.at == at && pin.child_sheet_uuid == child_sheet_uuid
                })
                .map(|pin| {
                    pin.borrow_mut().attach_strong_driver(
                        pin,
                        floating_connection,
                        driver,
                        driver_kind,
                        priority,
                        sheet_pin_rank,
                    )
                })
                .unwrap_or_else(|| {
                    unattached_live_strong_driver_owner(
                        fallback_identity,
                        floating_connection,
                        driver_kind,
                        priority,
                    )
                }),
            Some(ReducedProjectDriverIdentity::SymbolPin {
                sheet_instance_path,
                symbol_uuid,
                at,
                pin_number,
                ..
            }) => self
                .base_pins
                .iter()
                .find(|base_pin| {
                    let key = &base_pin.borrow().pin.key;
                    key.sheet_instance_path == sheet_instance_path
                        && key.symbol_uuid.as_ref() == symbol_uuid.as_ref()
                        && key.at == at
                        && key.number.as_ref() == pin_number.as_ref()
                })
                .map(|base_pin| {
                    base_pin.borrow_mut().attach_strong_driver(
                        base_pin,
                        driver,
                        driver_kind,
                        priority,
                    )
                })
                .unwrap_or_else(|| {
                    unattached_live_strong_driver_owner(
                        fallback_identity,
                        floating_connection,
                        driver_kind,
                        priority,
                    )
                }),
            None => unattached_live_strong_driver_owner(
                None,
                floating_connection,
                driver_kind,
                priority,
            ),
        }
    }

    // Upstream parity: local live-subgraph analogue for the exercised topology seeding KiCad
    // performs while building one `CONNECTION_SUBGRAPH`. This still seeds from reduced graph
    // indexes instead of fuller pointer-owned items, but the shared subgraph owner now owns its
    // initial parent/neighbor/hierarchy handle attachment instead of leaving that setup in free
    // builder loops around the graph.
    pub(super) fn attach_topology_from_reduced(
        &mut self,
        reduced_subgraph: &ReducedProjectSubgraphEntry,
        live_subgraphs: &[LiveReducedSubgraphHandle],
    ) {
        for (link, reduced_link) in self
            .bus_neighbor_links
            .iter_mut()
            .zip(reduced_subgraph.bus_neighbor_links.iter())
        {
            link.borrow_mut().subgraph_handle = live_subgraphs
                .get(reduced_link.subgraph_index)
                .map(Rc::downgrade)
                .expect("active live bus-neighbor link requires an attached subgraph handle");
        }

        for (link, reduced_link) in self
            .bus_parent_links
            .iter_mut()
            .zip(reduced_subgraph.bus_parent_links.iter())
        {
            link.borrow_mut().subgraph_handle = live_subgraphs
                .get(reduced_link.subgraph_index)
                .map(Rc::downgrade)
                .expect("active live bus-parent link requires an attached subgraph handle");
        }

        self.bus_parent_handles = reduced_subgraph
            .bus_parent_indexes
            .iter()
            .filter_map(|index| live_subgraphs.get(*index).map(Rc::downgrade))
            .collect();

        self.hier_parent_handle = reduced_subgraph
            .hier_parent_index
            .and_then(|index| live_subgraphs.get(index).map(Rc::downgrade));
        self.hier_child_handles = reduced_subgraph
            .hier_child_indexes
            .iter()
            .filter_map(|index| live_subgraphs.get(*index).map(Rc::downgrade))
            .collect();
    }

    // Upstream parity: local live-subgraph analogue for binding exercised wire/bus item
    // connections onto the chosen live subgraph connection during graph build. The item payload is
    // still reduced, but the shared subgraph owner now owns that exercised item-connection
    // attachment instead of leaving it in a separate builder loop. Remaining divergence is the
    // still-missing fuller live item pointer graph beyond these direct connection handles.
    pub(super) fn attach_item_connections_from_driver(&mut self) {
        let driver_connection = live_reduced_subgraph_effective_driver_connection(self);
        let driver_connection_type = driver_connection.borrow().connection_type;
        for item in &self.bus_items {
            item.borrow_mut()
                .refresh_from_driver_connection(&driver_connection, driver_connection_type);
        }
        for item in &self.wire_items {
            item.borrow_mut()
                .refresh_from_driver_connection(&driver_connection, driver_connection_type);
        }
    }

    // upstream: CONNECTION_SUBGRAPH::UpdateItemConnections or none
    // parity_status: partial
    // local_kind: local-only-transitional
    // divergence: still mutates reduced live pin owners instead of real `SCH_PIN*`, but now uses
    // the same ranked-primary driver connection fallback when the explicit chosen-driver handle is
    // absent instead of cloning the stale subgraph `driver_connection`
    // local_only_reason: keeps exercised pin refresh on the shared live subgraph owner until the
    // fuller live driver-item graph exists
    // replaced_by: fuller live `CONNECTION_SUBGRAPH` / `SCH_PIN` owner graph
    // remove_when: live pin refresh runs directly on final item owners without reduced carriers
    pub(super) fn refresh_base_pin_connections_from_driver(
        &mut self,
        refresh_attached_strong_driver_pins: bool,
    ) {
        let driver_connection = live_reduced_subgraph_effective_driver_connection(self);
        let driver_connection_type = driver_connection.borrow().connection_type;
        let chosen_driver = live_reduced_subgraph_primary_driver(self);

        for base_pin in &self.base_pins {
            base_pin.borrow_mut().refresh_from_driver_connection(
                chosen_driver.as_ref(),
                &driver_connection,
                driver_connection_type,
                refresh_attached_strong_driver_pins,
            );
        }
    }

    // upstream: CONNECTION_SUBGRAPH::UpdateItemConnections or none
    // parity_status: partial
    // local_kind: local-only-transitional
    // divergence: still mutates reduced live item owners instead of real `SCH_ITEM*`, but now
    // follows the same ranked-primary driver connection fallback when the explicit chosen-driver
    // handle is absent instead of cloning the stale subgraph `driver_connection`
    // local_only_reason: keeps exercised item refresh on the shared live subgraph owner until the
    // fuller live driver-item graph exists
    // replaced_by: fuller live `CONNECTION_SUBGRAPH` / `SCH_ITEM` owner graph
    // remove_when: live item refresh runs directly on final item owners without reduced carriers
    pub(super) fn refresh_item_connections_from_driver(&mut self) {
        let driver_connection = live_reduced_subgraph_effective_driver_connection(self);
        let driver_connection_type = driver_connection.borrow().connection_type;
        let chosen_driver = live_reduced_subgraph_primary_driver(self);

        for link in &self.label_links {
            link.borrow_mut().refresh_from_driver_connection(
                chosen_driver.as_ref(),
                &driver_connection,
                driver_connection_type,
            );
        }
        for pin in &self.hier_sheet_pins {
            pin.borrow_mut().refresh_from_driver_connection(
                chosen_driver.as_ref(),
                &driver_connection,
                driver_connection_type,
            );
        }
        for port in &self.hier_ports {
            port.borrow_mut().refresh_from_driver_connection(
                chosen_driver.as_ref(),
                &driver_connection,
                driver_connection_type,
            );
        }
        for item in &self.bus_items {
            item.borrow_mut()
                .refresh_from_driver_connection(&driver_connection, driver_connection_type);
        }
        for item in &self.wire_items {
            item.borrow_mut()
                .refresh_from_driver_connection(&driver_connection, driver_connection_type);
        }

        self.refresh_base_pin_connections_from_driver(true);
    }

    // upstream: CONNECTION_SUBGRAPH projection of final `m_driver` / `m_drivers` state or none
    // parity_status: partial
    // local_kind: local-only-transitional
    // divergence: still projects back onto reduced snapshots instead of exposing the live owner
    // directly, but now also projects the effective chosen connection itself instead of stale raw
    // subgraph `driver_connection` when the explicit live chosen-driver handle is absent
    // local_only_reason: reduced graph consumers still need projected subgraph snapshots while the
    // live `CONNECTION_SUBGRAPH` object model remains incomplete
    // replaced_by: direct live `CONNECTION_SUBGRAPH` access for downstream graph consumers
    // remove_when: reduced projection is retired in favor of live subgraph ownership
    pub(super) fn project_driver_and_item_state_onto_reduced(
        &self,
        reduced: &mut ReducedProjectSubgraphEntry,
    ) {
        let live_driver = live_reduced_subgraph_effective_driver_connection(self);
        let live_driver = live_driver.borrow();
        reduced.driver_connection = live_driver.snapshot();
        reduced.sync_boundary_state_from_driver_owner();
        reduced.drivers = live_strong_driver_handles_to_snapshots(&self.drivers);
        let chosen_driver = live_reduced_subgraph_primary_driver(self);
        reduced.chosen_driver_index = chosen_driver.as_ref().and_then(|chosen| {
            self.drivers
                .iter()
                .position(|driver| Rc::ptr_eq(driver, chosen))
        });

        for (target, source) in reduced.label_links.iter_mut().zip(self.label_links.iter()) {
            let source = source.borrow();
            source.project_item_connection_onto_reduced(&mut target.connection);
        }

        for (target, source) in reduced
            .hier_sheet_pins
            .iter_mut()
            .zip(self.hier_sheet_pins.iter())
        {
            let source = source.borrow();
            source.project_item_connection_onto_reduced(&mut target.connection);
        }

        for (target, source) in reduced.hier_ports.iter_mut().zip(self.hier_ports.iter()) {
            let source = source.borrow();
            source.project_item_connection_onto_reduced(&mut target.connection);
        }

        for (target, source) in reduced.base_pins.iter_mut().zip(self.base_pins.iter()) {
            let source = source.borrow();
            source
                .connection
                .borrow()
                .project_onto_reduced(&mut target.connection);
            source
                .driver_connection
                .borrow()
                .project_onto_reduced(&mut target.driver_connection);
        }
    }

    // upstream: CONNECTION_GRAPH reduced graph-owner projection edge or none
    // parity_status: partial
    // local_kind: local-only-transitional
    // divergence: still projects live owners back into reduced indices instead of exposing final
    // live item/subgraph pointers, but attached bus-entry indexes now resolve from the effective
    // chosen bus connection instead of stale raw subgraph `driver_connection` handles
    // local_only_reason: reduced consumers still need one projection pass while the fuller live
    // graph remains incomplete
    // replaced_by: direct live `CONNECTION_SUBGRAPH` / item-pointer consumers
    // remove_when: downstream callers consume live subgraph and item owners instead of reduced indexes
    pub(super) fn project_onto_reduced(
        &self,
        reduced: &mut ReducedProjectSubgraphEntry,
        subgraph_handle: &LiveReducedSubgraphHandle,
        live_subgraphs: &[LiveReducedSubgraphHandle],
        connection_positions: &BTreeMap<usize, usize>,
        hierarchy_parents: &LiveHierarchyParentMap,
    ) {
        self.project_driver_and_item_state_onto_reduced(reduced);

        reduced.bus_neighbor_links = self
            .bus_neighbor_links
            .iter()
            .map(|link| link.borrow().project_onto_reduced(live_subgraphs))
            .collect();
        reduced.bus_parent_links = self
            .bus_parent_links
            .iter()
            .map(|link| link.borrow().project_onto_reduced(live_subgraphs))
            .collect();
        let (hier_parent_index, hier_child_indexes) =
            reduced_project_hierarchy_indexes_from_live_subgraph(
                live_subgraphs,
                subgraph_handle,
                Some(hierarchy_parents),
            );
        reduced.hier_parent_index = hier_parent_index;
        reduced.hier_child_indexes = hier_child_indexes;
        reduced.bus_parent_indexes =
            reduced_project_bus_parent_indexes_from_live_subgraph(live_subgraphs, self);

        for (target, source) in reduced.wire_items.iter_mut().zip(self.wire_items.iter()) {
            target.connected_bus_subgraph_index = source
                .borrow()
                .connected_bus_connection_handle
                .as_ref()
                .and_then(|connection| {
                    connection_positions
                        .get(&(Rc::as_ptr(connection) as usize))
                        .copied()
                        .or_else(|| {
                            // The sole caller builds connection_positions
                            // from this same slice with the identical
                            // effective-connection identity test, so a
                            // miss on a built map is final; empty maps
                            // (hand-built callers) keep the scan.
                            if !connection_positions.is_empty() {
                                return None;
                            }
                            live_subgraphs.iter().position(|candidate| {
                                let candidate_connection =
                                    live_reduced_subgraph_effective_driver_connection_from_handle(
                                        candidate,
                                    );
                                Rc::ptr_eq(&candidate_connection, connection)
                            })
                        })
                });
        }
    }

    // Upstream parity: local live-subgraph analogue for the exercised post-propagation
    // `UpdateItemConnections()` follow-up branches KiCad runs after names settle. This still
    // operates on reduced live owners instead of fuller item pointers, but the shared subgraph
    // owner now owns the self-driven symbol-pin no-connect rename refresh and the self-driven
    // sheet-pin child-bus promotion branch instead of leaving those branches open-coded in the
    // outer handle loop.
    pub(super) fn refresh_post_propagation_item_connections(handle: &LiveReducedSubgraphHandle) {
        handle.borrow_mut().dirty = false;
        sync_live_reduced_item_connections_from_driver_handle(handle);

        if {
            let subgraph = handle.borrow();
            let effective_connection = live_reduced_subgraph_effective_driver_connection(&subgraph);
            live_subgraph_is_self_driven_symbol_pin(&subgraph)
                && effective_connection.borrow().name.contains("Net-(")
        } {
            let primary_driver = {
                let subgraph = handle.borrow();
                let pin = subgraph.base_pins.first().map(|pin| pin.borrow());
                subgraph
                    .driver_connection
                    .borrow_mut()
                    .force_no_connect_name(pin.as_ref().map(|pin| &pin.pin));
                live_reduced_subgraph_primary_driver(&subgraph)
            };
            if let Some(driver) = primary_driver {
                if let LiveProjectStrongDriverOwner::SymbolPin { owner, .. } = &*driver.borrow() {
                    if let Some(base_pin) = owner.upgrade() {
                        base_pin.borrow_mut().refresh_from_owned_driver_connection();
                    }
                }
            }
            sync_live_reduced_item_connections_from_driver_handle(handle);
        }

        if {
            let subgraph = handle.borrow();
            let effective_connection = live_reduced_subgraph_effective_driver_connection(&subgraph);
            live_subgraph_is_self_driven_sheet_pin(&subgraph)
                && matches!(
                    effective_connection.borrow().connection_type,
                    ReducedProjectConnectionType::Net
                )
        } && live_subgraph_child_handles_from_handle(handle)
            .into_iter()
            .any(|child_handle| {
                let parent = handle.borrow();
                let child = child_handle.borrow();
                let child_connection = live_reduced_subgraph_effective_driver_connection(&child);
                let child_connection = child_connection.borrow();

                let child_port_names: Vec<String> = child
                    .hier_ports
                    .iter()
                    .map(|port| {
                        let port = port.borrow();
                        live_hierarchy_link_shown_text_local_name(
                            &port.shown_text_local_name,
                            &port.connection,
                        )
                    })
                    .collect();
                let matching_hier_port = parent.hier_sheet_pins.iter().any(|pin| {
                    let pin = pin.borrow();
                    let pin_shown = live_hierarchy_link_shown_text_local_name(
                        &pin.shown_text_local_name,
                        &pin.connection,
                    );
                    child_port_names.iter().any(|port_name| port_name == &pin_shown)
                });

                matching_hier_port
                    && matches!(
                        child_connection.connection_type,
                        ReducedProjectConnectionType::Bus | ReducedProjectConnectionType::BusGroup
                    )
            })
        {
            handle
                .borrow()
                .driver_connection
                .borrow_mut()
                .connection_type = ReducedProjectConnectionType::Bus;
        }
    }

    // Upstream parity: local live-subgraph analogue for the hierarchy-chain slice inside
    // `propagateToNeighbors()`. This still mutates reduced live carriers instead of full local
    // `CONNECTION_SUBGRAPH` objects, but the shared subgraph owner now owns the traversal,
    // chosen-driver rewrite, and immediate bus-neighbor propagation for one hierarchy-connected
    // component. The rewrite now stays on the chosen live driver handle instead of snapshotting a
    // reduced-shaped chosen connection through the active propagation path.
    pub(super) fn propagate_hierarchy_chain(
        start: &LiveReducedSubgraphHandle,
        live_subgraphs: &[LiveReducedSubgraphHandle],
        global_subgraphs: &[LiveReducedSubgraphHandle],
        parents_by_child: &LiveHierarchyParentMap,
        force: bool,
        stale_members: &mut Vec<LiveProjectBusMemberHandle>,
    ) {
        let start_has_hier_ports = !start.borrow().hier_ports.is_empty();
        let start_has_hier_pins = !start.borrow().hier_sheet_pins.is_empty();
        if !force && start_has_hier_ports && start_has_hier_pins {
            start.borrow_mut().dirty = true;
            return;
        } else if !start_has_hier_ports && !start_has_hier_pins {
            start.borrow_mut().dirty = false;
            return;
        }

        let mut stack = vec![start.clone()];
        let mut visited = Vec::<LiveReducedSubgraphHandle>::new();
        let mut visited_set = BTreeSet::<usize>::new();

        visited_set.insert(live_subgraph_handle_id(start));

        while let Some(handle) = stack.pop() {
            let handle_connection_type = {
                let handle_ref = handle.borrow();
                live_reduced_subgraph_effective_driver_connection(&handle_ref)
                    .borrow()
                    .connection_type
            };
            for parent_handle in
                live_subgraph_parent_handles_from_handle(live_subgraphs, &handle, Some(parents_by_child))
            {
                if parent_handle.borrow().hier_sheet_pins.is_empty() {
                    continue;
                }

                let parent_connection_type = {
                    let parent = parent_handle.borrow();
                    live_reduced_subgraph_effective_driver_connection(&parent)
                        .borrow()
                        .connection_type
                };
                if parent_connection_type != handle_connection_type {
                    continue;
                }

                if live_subgraphs_have_matching_hierarchy_driver_names(&parent_handle, &handle)
                    && visited_set.insert(live_subgraph_handle_id(&parent_handle))
                {
                    stack.push(parent_handle);
                }
            }

            for child_handle in live_subgraph_child_handles_from_handle(&handle) {
                if child_handle.borrow().hier_ports.is_empty() {
                    continue;
                }
                if live_subgraph_has_no_strong_drivers(&child_handle.borrow()) {
                    continue;
                }
                if !live_subgraphs_have_matching_hierarchy_driver_names(&handle, &child_handle) {
                    continue;
                }
                if visited_set.insert(live_subgraph_handle_id(&child_handle)) {
                    stack.push(child_handle);
                }
            }
            visited.push(handle);
        }

        let mut best_handle = start.clone();
        let mut best_depth = reduced_sheet_path_depth(&start.borrow().sheet_instance_path);
        let mut highest = live_reduced_subgraph_driver_priority(&start.borrow());
        let mut best_is_strong = highest >= reduced_hierarchical_label_driver_priority();
        let mut best_name = {
            let start_ref = start.borrow();
            live_reduced_subgraph_effective_driver_connection(&start_ref)
                .borrow()
                .name
                .clone()
        };

        if highest < reduced_global_power_pin_driver_priority() {
            for handle in visited.iter().filter(|handle| !Rc::ptr_eq(handle, start)) {
                let priority = live_reduced_subgraph_driver_priority(&handle.borrow());
                let candidate_strong = priority >= reduced_hierarchical_label_driver_priority();
                // Depth/name only matter for the tie-break clauses
                // below; compute them lazily (and cache for the
                // replacement assignment) instead of per candidate.
                let mut candidate_depth: Option<usize> = None;
                let mut candidate_name: Option<String> = None;
                let wins = (priority >= reduced_global_power_pin_driver_priority())
                    || (!best_is_strong && candidate_strong)
                    || (priority > highest && candidate_strong)
                    || (priority == highest
                        && candidate_strong
                        && *candidate_depth.get_or_insert_with(|| {
                            reduced_sheet_path_depth(&handle.borrow().sheet_instance_path)
                        }) < best_depth)
                    || ((best_is_strong == candidate_strong)
                        && *candidate_depth.get_or_insert_with(|| {
                            reduced_sheet_path_depth(&handle.borrow().sheet_instance_path)
                        }) <= best_depth
                        && (priority == highest)
                        && {
                            let name = candidate_name.get_or_insert_with(|| {
                                let handle_ref = handle.borrow();
                                live_reduced_subgraph_effective_driver_connection(&handle_ref)
                                    .borrow()
                                    .name
                                    .clone()
                            });
                            *name < best_name
                        });

                if wins {
                    best_handle = handle.clone();
                    best_depth = *candidate_depth.get_or_insert_with(|| {
                        reduced_sheet_path_depth(&handle.borrow().sheet_instance_path)
                    });
                    highest = priority;
                    best_is_strong = candidate_strong;
                    best_name = candidate_name.take().unwrap_or_else(|| {
                        let handle_ref = handle.borrow();
                        live_reduced_subgraph_effective_driver_connection(&handle_ref)
                            .borrow()
                            .name
                            .clone()
                    });
                }
            }
        }

        let chosen_connection = {
            let best = best_handle.borrow();
            live_reduced_subgraph_effective_driver_connection(&best)
        };
        let chosen_is_bus = matches!(
            chosen_connection.borrow().connection_type,
            ReducedProjectConnectionType::Bus | ReducedProjectConnectionType::BusGroup
        );

        for handle in &visited {
            // Upstream clones into every visited subgraph including the
            // best driver itself, where m_driver_connection is the same
            // object as the source, so the self-clone is a no-op and
            // in-place member upgrades survive. With distinct reduced
            // handles, copying the chosen snapshot back would reset
            // those upgrades; skip the best handle explicitly.
            if Rc::ptr_eq(handle, &best_handle) {
                handle.borrow_mut().dirty = false;
                continue;
            }
            let target_connection = handle.borrow().driver_connection.clone();
            clone_live_connection_handle_from_handle_if_changed(
                &target_connection,
                &chosen_connection,
            );
            handle.borrow_mut().dirty = false;
        }

        if chosen_is_bus {
            // Upstream propagate_bus_neighbors() recurses into each updated
            // neighbor (propagateToNeighbors) and clones the neighbor's
            // post-hierarchy connection back into the bus member, marking
            // it stale for the second pass. The refresh helper only clones
            // and marks dirty, so consume its recurse targets here.
            let recurse_targets =
                Self::refresh_bus_neighbor_drivers(live_subgraphs, &visited, stale_members);
            if !recurse_targets.is_empty() {
                // Caller-collected global list is stable during propagation
                // (stored driver priorities; empty-drivers fallback is
                // below the global threshold either way).
                for (target, member) in recurse_targets {
                    Self::propagate_neighbors(
                        &target,
                        live_subgraphs,
                        &global_subgraphs,
                        parents_by_child,
                        force,
                        &mut BTreeSet::new(),
                        &mut Vec::new(),
                    );
                    let target_connection = target.borrow().driver_connection.clone();
                    if target_connection.borrow().name != member.borrow().name
                        && target_connection.borrow().name != member.borrow().full_local_name
                    {
                        clone_live_connection_owner_into_live_bus_member(
                            &mut member.borrow_mut(),
                            &target_connection.borrow(),
                        );
                        if !stale_members
                            .iter()
                            .any(|candidate| live_bus_member_handles_eq(candidate, &member))
                        {
                            stale_members.push(member);
                        }
                    }
                }
            }
        }
    }

    // Upstream parity: local live-subgraph analogue for collecting the hierarchy-visited slice
    // around one dirty subgraph during `propagateToNeighbors()`. Bus-parent and bus-neighbor
    // mutations are handled by their own branches and should not expand this visited chain. Parent
    // and child hierarchy scans intentionally remain independent, matching upstream's two visit
    // loops in `propagateToNeighbors()`.
    pub(super) fn collect_propagation_component_handles(
        start: &LiveReducedSubgraphHandle,
        _live_subgraphs: &[LiveReducedSubgraphHandle],
        parents_by_child: &LiveHierarchyParentMap,
    ) -> Vec<LiveReducedSubgraphHandle> {
        let mut queue = VecDeque::from([start.clone()]);
        let mut visited = BTreeSet::from([live_subgraph_handle_id(start)]);
        let mut component = Vec::new();

        while let Some(handle) = queue.pop_front() {
            let handle_connection_type = {
                let handle_ref = handle.borrow();
                live_reduced_subgraph_effective_driver_connection(&handle_ref)
                    .borrow()
                    .connection_type
            };
            for parent_handle in live_subgraph_parent_handles_from_handle(
                _live_subgraphs,
                &handle,
                Some(parents_by_child),
            ) {
                if parent_handle.borrow().hier_sheet_pins.is_empty() {
                    continue;
                }

                let parent_connection_type = {
                    let parent = parent_handle.borrow();
                    live_reduced_subgraph_effective_driver_connection(&parent)
                        .borrow()
                        .connection_type
                };
                if parent_connection_type != handle_connection_type {
                    continue;
                }

                if live_subgraphs_have_matching_hierarchy_driver_names(&parent_handle, &handle)
                    && visited.insert(live_subgraph_handle_id(&parent_handle))
                {
                    queue.push_back(parent_handle);
                }
            }

            for child_handle in live_subgraph_child_handles_from_handle(&handle) {
                if child_handle.borrow().hier_ports.is_empty() {
                    continue;
                }
                if live_subgraph_has_no_strong_drivers(&child_handle.borrow()) {
                    continue;
                }
                if !live_subgraphs_have_matching_hierarchy_driver_names(&handle, &child_handle) {
                    continue;
                }
                if visited.insert(live_subgraph_handle_id(&child_handle)) {
                    queue.push_back(child_handle);
                }
            }
            component.push(handle);
        }

        component.sort_by_cached_key(live_subgraph_handle_id);
        component
    }

    // Upstream parity: local live-subgraph analogue for the `global_subgraphs` snapshot KiCad
    // builds once from `!m_local_driver` candidates before the secondary-driver promotion pass.
    pub(super) fn collect_global_subgraph_handles(
        live_subgraphs: &[LiveReducedSubgraphHandle],
    ) -> Vec<LiveReducedSubgraphHandle> {
        live_subgraphs
            .iter()
            .filter(|handle| !live_subgraph_has_local_driver(&handle.borrow()))
            .cloned()
            .collect()
    }

    // Upstream parity: local live-subgraph analogue for the global-secondary-driver promotion
    // branch KiCad runs before neighbor propagation. The active path now keeps the promotion walk
    // on the shared subgraph owner instead of an outer free helper around the handle graph.
    pub(super) fn refresh_global_secondary_driver_promotions<'a>(
        start: &LiveReducedSubgraphHandle,
        global_subgraphs: &'a [LiveReducedSubgraphHandle],
    ) -> Vec<&'a LiveReducedSubgraphHandle> {
        if live_subgraph_has_local_driver(&start.borrow())
            || !live_reduced_subgraph_has_multiple_drivers(&start.borrow())
        {
            return Vec::new();
        }

        let chosen_connection = {
            let start_ref = start.borrow();
            live_reduced_subgraph_effective_driver_connection(&start_ref)
        };
        let chosen_driver = {
            let start_ref = start.borrow();
            live_reduced_subgraph_primary_driver(&start_ref)
        };
        let start_sheet = start.borrow().sheet_instance_path.clone();
        let secondary_drivers = start.borrow().drivers.clone();
        let mut promoted = Vec::new();

        for secondary_driver in secondary_drivers {
            if chosen_driver
                .as_ref()
                .is_some_and(|chosen_driver| Rc::ptr_eq(chosen_driver, &secondary_driver))
            {
                continue;
            }

            let secondary_name = secondary_driver.borrow().driver_name();

            if secondary_name == chosen_connection.borrow().name {
                continue;
            }

            let secondary_is_global =
                secondary_driver.borrow().priority() >= reduced_global_power_pin_driver_priority();

            for handle in global_subgraphs.iter() {
                if Rc::ptr_eq(handle, start) {
                    continue;
                }

                if !secondary_is_global && handle.borrow().sheet_instance_path != start_sheet {
                    continue;
                }

                if !handle.borrow().drivers.iter().any(|candidate_driver| {
                    candidate_driver.borrow().driver_name() == secondary_name
                }) {
                    continue;
                }

                let target_connection = handle.borrow().driver_connection.clone();
                clone_live_connection_handle_from_handle_if_changed(
                    &target_connection,
                    &chosen_connection,
                );
                handle.borrow_mut().dirty = false;

                promoted.push(handle);
            }
        }

        promoted.sort_by_cached_key(|handle| live_subgraph_handle_id(handle));
        promoted.dedup_by(|left, right| Rc::ptr_eq(left, right));
        promoted
    }

    // upstream: CONNECTION_GRAPH::propagateToNeighbors and CONNECTION_GRAPH::processSubGraphs
    // parity_status: partial
    // local_kind: local-only-transitional
    // divergence: reduced carriers still schedule a local dirty revisit scan.
    // Like upstream, each recursive visit replays only the bus members it invalidates.
    // local_only_reason: reduced propagation may dirty other carriers outside the active component.
    // replaced_by: live subgraph propagation with upstream dirty-root scheduling.
    // remove_when: the local revisit scan is no longer needed.
    pub(super) fn propagate_neighbors_from_selected_start(
        start: &LiveReducedSubgraphHandle,
        live_subgraphs: &[LiveReducedSubgraphHandle],
        global_subgraphs: &[LiveReducedSubgraphHandle],
        parents_by_child: &LiveHierarchyParentMap,
        force: bool,
        visiting: &mut BTreeSet<usize>,
        stale_members: &mut Vec<LiveProjectBusMemberHandle>,
        selected_clean_start: bool,
    ) {
        let start_id = live_subgraph_handle_id(start);
        if (!start.borrow().dirty && !selected_clean_start) || !visiting.insert(start_id) {
            return;
        }

        if !force {
            let promoted =
                Self::refresh_global_secondary_driver_promotions(start, global_subgraphs);

            for promoted_handle in promoted {
                Self::propagate_neighbors_from_selected_start(
                    &promoted_handle,
                    live_subgraphs,
                    global_subgraphs,
                    parents_by_child,
                    false,
                    visiting,
                    &mut Vec::new(),
                    true,
                );
            }
        }

        let active =
            Self::collect_propagation_component_handles(start, live_subgraphs, parents_by_child);
        let mut dirty_active = active
            .iter()
            .filter(|handle| handle.borrow().dirty)
            .cloned()
            .collect::<Vec<_>>();

        if selected_clean_start && !dirty_active.iter().any(|handle| Rc::ptr_eq(handle, start)) {
            dirty_active.push(start.clone());
        }

        for handle in &dirty_active {
            handle.borrow_mut().dirty = false;
        }

        let bus_neighbor_recurse_targets =
            Self::refresh_bus_neighbor_drivers(live_subgraphs, &dirty_active, stale_members);

        for (target, member) in bus_neighbor_recurse_targets {
            if Rc::ptr_eq(&target, start) {
                continue;
            }

            Self::propagate_neighbors_from_selected_start(
                &target,
                live_subgraphs,
                global_subgraphs,
                parents_by_child,
                force,
                visiting,
                &mut Vec::new(),
                false,
            );

            let target_connection = target.borrow().driver_connection.clone();
            if target_connection.borrow().name != member.borrow().name
                && target_connection.borrow().name != member.borrow().full_local_name
            {
                clone_live_connection_owner_into_live_bus_member(
                    &mut member.borrow_mut(),
                    &target_connection.borrow(),
                );

                if !stale_members
                    .iter()
                    .any(|candidate| live_bus_member_handles_eq(candidate, &member))
                {
                    stale_members.push(member);
                }
            }
        }

        for handle in &dirty_active {
            let has_hierarchy_links = {
                let subgraph = handle.borrow();
                !subgraph.hier_ports.is_empty() || !subgraph.hier_sheet_pins.is_empty()
            };

            if !has_hierarchy_links {
                continue;
            }

            Self::propagate_hierarchy_chain(
                handle,
                live_subgraphs,
                global_subgraphs,
                parents_by_child,
                force,
                stale_members,
            );
        }
        // Upstream runs the stale-member second pass immediately after
        // hierarchy/bus propagation, before any parent-member rematch;
        // refreshing parent members first would overwrite a member just
        // upgraded by clone-back with the child's still-stale connection.
        Self::replay_stale_bus_members(live_subgraphs, &active, stale_members);
        Self::refresh_bus_parent_members(live_subgraphs, &dirty_active);

        let recurse_targets: Vec<&LiveReducedSubgraphHandle> = live_subgraphs
            .iter()
            .filter(|handle| {
                !Rc::ptr_eq(handle, start)
                    && handle.borrow().dirty
                    // Leave sheets linked in both directions for the forced root pass.
                    && (force
                        || !live_subgraph_has_both_hierarchy_ports_and_pins_from_handle(handle))
            })
            .collect();

        visiting.remove(&start_id);
        for handle in recurse_targets {
            Self::propagate_neighbors_from_selected_start(
                &handle,
                live_subgraphs,
                global_subgraphs,
                parents_by_child,
                force,
                visiting,
                &mut Vec::new(),
                false,
            );
        }

        if start.borrow().dirty
            && !(!force && live_subgraph_has_both_hierarchy_ports_and_pins_from_handle(start))
        {
            Self::propagate_neighbors_from_selected_start(
                start,
                live_subgraphs,
                global_subgraphs,
                parents_by_child,
                force,
                visiting,
                &mut Vec::new(),
                true,
            );
        }
    }

    // Upstream parity: thin entrypoint for ordinary dirty-root traversal into the selected-start
    // propagation walk above.
    pub(super) fn propagate_neighbors(
        start: &LiveReducedSubgraphHandle,
        live_subgraphs: &[LiveReducedSubgraphHandle],
        global_subgraphs: &[LiveReducedSubgraphHandle],
        parents_by_child: &LiveHierarchyParentMap,
        force: bool,
        visiting: &mut BTreeSet<usize>,
        stale_members: &mut Vec<LiveProjectBusMemberHandle>,
    ) {
        Self::propagate_neighbors_from_selected_start(
            start,
            live_subgraphs,
            global_subgraphs,
            parents_by_child,
            force,
            visiting,
            stale_members,
            false,
        );
    }

    // Upstream parity: local live-subgraph analogue for the repeated dirty-root walk KiCad drives
    // from live subgraphs during graph build. The active handle path now keeps that root loop on
    // the shared subgraph owner instead of a free outer coordinator around the graph.
    pub(super) fn run_dirty_roots(live_subgraphs: &[LiveReducedSubgraphHandle], force: bool) {
        let global_subgraphs = Self::collect_global_subgraph_handles(live_subgraphs);
        let parents_by_child = live_hierarchy_parent_map(live_subgraphs);

        for start in live_subgraphs {
            if !start.borrow().dirty {
                continue;
            }

            let mut stale_members = Vec::new();
            let mut visiting = BTreeSet::new();
            Self::propagate_neighbors(
                start,
                live_subgraphs,
                &global_subgraphs,
                &parents_by_child,
                force,
                &mut visiting,
                &mut stale_members,
            );
        }
    }

    // Upstream parity: local live-subgraph analogue for the bus-neighbor mutation branch inside
    // `propagateToNeighbors()`. The active recursive walk now keeps this driver/member promotion
    // step on the shared subgraph owner instead of a free helper around the handle graph, and the
    // reduced link walk now mirrors KiCad's secondary-driver retry when the original member
    // snapshot no longer matches the parent bus.
    pub(super) fn refresh_bus_neighbor_drivers(
        live_subgraphs: &[LiveReducedSubgraphHandle],
        component: &[LiveReducedSubgraphHandle],
        stale_members: &mut Vec<LiveProjectBusMemberHandle>,
    ) -> Vec<(LiveReducedSubgraphHandle, LiveProjectBusMemberHandle)> {
        let mut recurse_targets = Vec::new();

        for parent_handle in component {
            let parent_connection =
                live_reduced_subgraph_effective_driver_connection_from_handle(parent_handle);
            let is_bus = matches!(
                parent_connection.borrow().connection_type,
                ReducedProjectConnectionType::Bus | ReducedProjectConnectionType::BusGroup
            );
            if !is_bus {
                continue;
            }

            let parent_sheet_instance_path =
                parent_connection.borrow().sheet_instance_path.clone();

            // Decorate-sort-undecorate: name/index keys are computed
            // once per link instead of per comparison (the former
            // comparator borrowed member names and upgraded weak
            // handles on every comparison).
            let mut decorated_links: Vec<(
                String,
                usize,
                LiveReducedSubgraphLinkHandle,
            )> = live_subgraph_bus_neighbor_links_from_handle(parent_handle)
                .into_iter()
                .map(|link| {
                    let name = link.borrow().member.borrow().name.clone();
                    let link_index = live_subgraph_link_index(live_subgraphs, &link);
                    (name, link_index, link)
                })
                .collect();
            // Parent-order link indexes for the current-link lookup
            // below (member handles are still read fresh per lookup,
            // so in-loop member replacements stay visible).
            let parent_link_indexes: Vec<usize> =
                decorated_links.iter().map(|(_name, index, _link)| *index).collect();
            decorated_links.sort_by(|left, right| {
                left.0.cmp(&right.0).then(left.1.cmp(&right.1))
            });
            let sorted_links: Vec<LiveReducedSubgraphLinkHandle> =
                decorated_links.into_iter().map(|(_name, _index, link)| link).collect();

            for link in &sorted_links {
                let Some(neighbor_handle) = live_subgraph_handle_for_link(live_subgraphs, link)
                else {
                    continue;
                };
                let current_link_member = {
                    let target_index = live_subgraph_link_index(live_subgraphs, link);
                    let parent = parent_handle.borrow();
                    parent
                        .bus_neighbor_links
                        .iter()
                        .zip(parent_link_indexes.iter())
                        .find(|(_candidate, candidate_index)| **candidate_index == target_index)
                        .map(|(candidate, _index)| candidate.borrow().member.clone())
                        .unwrap_or_else(|| link.borrow().member.clone())
                };
                let parent_member = {
                    let parent_connection = parent_connection.borrow();
                    parent_connection
                        .find_member_live(&current_link_member.borrow())
                        .or_else(|| {
                            Self::find_bus_neighbor_member_from_secondary_drivers(
                                live_subgraphs,
                                &sorted_links,
                                &current_link_member,
                                &parent_connection,
                            )
                        })
                };
                let Some(parent_member) = parent_member else {
                    continue;
                };

                let (name_matches_parent, promoted_connection, sheet_differs_from_neighbor) = {
                    let neighbor_connection =
                        live_reduced_subgraph_effective_driver_connection_from_handle(
                            &neighbor_handle,
                        );
                    let neighbor_connection = neighbor_connection.borrow();
                    (
                        neighbor_connection.name == parent_member.borrow().name,
                        neighbor_connection.clone(),
                        neighbor_connection.sheet_instance_path
                            != neighbor_handle.borrow().sheet_instance_path,
                    )
                };
                if name_matches_parent {
                    continue;
                }

                if promoted_connection.connection_type != ReducedProjectConnectionType::Net {
                    continue;
                }

                if sheet_differs_from_neighbor {
                    if promoted_connection.sheet_instance_path != parent_sheet_instance_path {
                        continue;
                    }

                    let parent_has_search = {
                        let parent_connection = parent_connection.borrow();
                        let search = reduced_live_net_connection_from_label_name(
                            &promoted_connection.name,
                            &neighbor_handle.borrow().sheet_instance_path,
                        );
                        parent_connection
                            .find_member_for_connection(&search)
                            .is_some()
                    };
                    if parent_has_search {
                        continue;
                    }
                }

                if live_reduced_subgraph_driver_priority(&neighbor_handle.borrow())
                    >= reduced_global_power_pin_driver_priority()
                {
                    let old_member = parent_member.clone();
                    let refreshed_member = {
                        clone_live_connection_owner_into_live_bus_member(
                            &mut parent_member.borrow_mut(),
                            &promoted_connection,
                        );
                        parent_member.clone()
                    };

                    {
                        let mut parent = parent_handle.borrow_mut();
                        let refreshed_member = refreshed_member.clone();
                        for candidate_link in &mut parent.bus_neighbor_links {
                            let mut candidate_link = candidate_link.borrow_mut();
                            if Rc::ptr_eq(&candidate_link.member, &old_member)
                                || live_bus_member_handles_eq(&candidate_link.member, &old_member)
                            {
                                candidate_link.member = refreshed_member.clone();
                            }
                        }
                        for candidate_link in &mut parent.bus_parent_links {
                            let mut candidate_link = candidate_link.borrow_mut();
                            if Rc::ptr_eq(&candidate_link.member, &old_member)
                                || live_bus_member_handles_eq(&candidate_link.member, &old_member)
                            {
                                candidate_link.member = refreshed_member.clone();
                            }
                        }
                    }

                    if !stale_members
                        .iter()
                        .any(|candidate| live_bus_member_handles_eq(candidate, &refreshed_member))
                    {
                        stale_members.push(refreshed_member);
                    }
                    continue;
                }

                clone_live_bus_member_into_live_connection_owner(
                    &mut neighbor_handle.borrow().driver_connection.borrow_mut(),
                    &parent_member.borrow(),
                    &parent_sheet_instance_path,
                );
                // Upstream m_driver_connection is the chosen driver item's
                // connection object; when the reduced live carriers are
                // distinct handles, the clone must reach the effective
                // (chosen-driver) connection too or projection re-derives
                // the pre-clone name from the driver snapshot.
                {
                    let effective = live_reduced_subgraph_effective_driver_connection_from_handle(
                        &neighbor_handle,
                    );
                    let driver_connection = neighbor_handle.borrow().driver_connection.clone();
                    if !Rc::ptr_eq(&effective, &driver_connection) {
                        clone_live_bus_member_into_live_connection_owner(
                            &mut effective.borrow_mut(),
                            &parent_member.borrow(),
                            &parent_sheet_instance_path,
                        );
                    }
                }
                neighbor_handle.borrow_mut().dirty = true;
                recurse_targets.push((neighbor_handle, parent_member));
            }
        }

        recurse_targets.sort_by_cached_key(|(handle, member)| {
            (
                live_subgraph_handle_id(handle),
                live_bus_member_handle_id(member),
            )
        });
        recurse_targets.dedup_by(|(left_handle, left_member), (right_handle, right_member)| {
            Rc::ptr_eq(left_handle, right_handle) && Rc::ptr_eq(left_member, right_member)
        });
        recurse_targets
    }

    // Upstream parity: local live-subgraph analogue for the "try harder" secondary-driver loop
    // inside `CONNECTION_GRAPH::propagateToNeighbors()`. KiCad re-runs `matchBusMember()` using
    // each secondary driver's default connection when the cached bus-member link is stale; the
    // reduced owner still matches by live connection/member carriers instead of full
    // `SCH_ITEM*`/`SCH_CONNECTION*` objects, but it now retries every net-typed secondary driver
    // instead of only label/power subsets so ordinary-pin default names can rematch stale bus
    // links like upstream.
    pub(super) fn find_bus_neighbor_member_from_secondary_drivers(
        live_subgraphs: &[LiveReducedSubgraphHandle],
        sorted_links: &[LiveReducedSubgraphLinkHandle],
        current_link_member: &LiveProjectBusMemberHandle,
        parent_connection: &LiveProjectConnection,
    ) -> Option<LiveProjectBusMemberHandle> {
        for candidate_link in sorted_links {
            let same_member = {
                let candidate_link = candidate_link.borrow();
                live_bus_member_handles_eq(&candidate_link.member, current_link_member)
            };
            if !same_member {
                continue;
            }

            let Some(candidate_handle) =
                live_subgraph_handle_for_link(live_subgraphs, candidate_link)
            else {
                continue;
            };
            let candidate_drivers = {
                let candidate = candidate_handle.borrow();
                if !live_reduced_subgraph_has_multiple_drivers(&candidate) {
                    continue;
                }
                candidate.drivers.clone()
            };

            for driver in candidate_drivers {
                let driver_connection = {
                    let driver = driver.borrow();
                    driver.connection_handle()
                };
                if driver_connection.borrow().connection_type != ReducedProjectConnectionType::Net {
                    continue;
                }
                if let Some(member) =
                    parent_connection.find_member_for_connection(&driver_connection.borrow())
                {
                    return Some(member);
                }
            }
        }

        None
    }

    // Upstream parity: local live-subgraph analogue for refreshing parent-bus members from dirty
    // child net connections during the active recursive walk. Upstream mutates the matched bus
    // member in place inside `propagateToNeighbors()` and continues the current visited-chain
    // propagation without requeueing the parent bus as a fresh dirty root.
    pub(super) fn refresh_bus_parent_members(
        live_subgraphs: &[LiveReducedSubgraphHandle],
        component: &[LiveReducedSubgraphHandle],
    ) {
        for child_handle in component {
            let child_connection =
                live_reduced_subgraph_effective_driver_connection_from_handle(child_handle);
            if child_connection.borrow().connection_type != ReducedProjectConnectionType::Net {
                continue;
            }

            let child_sheet_instance_path = child_handle.borrow().sheet_instance_path.clone();
            let child_connection_sheet = child_connection.borrow().sheet_instance_path.clone();
            let child_ref = child_handle.borrow();

            for link in &child_ref.bus_parent_links {
                let Some(parent_handle) = live_subgraph_handle_for_link(live_subgraphs, &link)
                else {
                    continue;
                };
                let parent_connection =
                    live_reduced_subgraph_effective_driver_connection_from_handle(&parent_handle);
                if child_connection_sheet != child_sheet_instance_path
                    && child_connection_sheet
                        != parent_handle.borrow().sheet_instance_path
                {
                    continue;
                }

                if parent_connection
                    .borrow()
                    .find_member_for_connection(&child_connection.borrow())
                    .is_some()
                {
                    continue;
                }

                {
                    let mut parent_connection = parent_connection.borrow_mut();
                    let link_member = link.borrow().member.clone();
                    let Some(member) =
                        parent_connection.find_member_mut_live(&link_member.borrow())
                    else {
                        continue;
                    };
                    clone_live_connection_owner_into_live_bus_member(
                        &mut member.borrow_mut(),
                        &child_connection.borrow(),
                    );
                }
            }
        }
    }

    // Upstream parity: local live-subgraph analogue for replaying stale bus members across the
    // active recursive live graph after neighbor and parent refresh mutate bus members in place.
    // The live path now relies only on `matchBusMember()`-shaped member lookup through the live
    // connection owner instead of a local "first plain member" fallback, so stale replay no longer
    // rewrites unrelated vectorless bus members that upstream would leave untouched.
    pub(super) fn replay_stale_bus_members(
        live_subgraphs: &[LiveReducedSubgraphHandle],
        component: &[LiveReducedSubgraphHandle],
        stale_members: &mut Vec<LiveProjectBusMemberHandle>,
    ) {
        let cached_stale_members = stale_members.clone();

        for stale_member in &cached_stale_members {
            for handle in component {
                let is_bus = {
                    let connection =
                        live_reduced_subgraph_effective_driver_connection_from_handle(handle);
                    let connection = connection.borrow();
                    matches!(
                        connection.connection_type,
                        ReducedProjectConnectionType::Bus | ReducedProjectConnectionType::BusGroup
                    )
                };
                if !is_bus {
                    continue;
                }

                let matched = {
                    let subgraph = handle.borrow();
                    let mut connection = subgraph.driver_connection.borrow_mut();
                    let stale_member_ref = stale_member.borrow();
                    let member = connection.find_member_mut_live(&stale_member_ref);
                    drop(stale_member_ref);
                    let Some(member) = member else {
                        continue;
                    };
                    if !Rc::ptr_eq(&member, stale_member) {
                        clone_live_bus_member_into_live_bus_member(
                            &mut member.borrow_mut(),
                            &stale_member.borrow(),
                        );
                    }
                    true
                };

                if matched {
                    Self::refresh_bus_neighbor_drivers(
                        live_subgraphs,
                        std::slice::from_ref(handle),
                        stale_members,
                    );
                }
            }
        }
    }

    // Upstream parity: local live-subgraph analogue for rematching bus parent/neighbor links
    // after propagation. The active handle path already mutates shared link owners in place; the
    // shared subgraph owner now also owns that post-pass rematch control flow instead of leaving
    // it in a free helper around the graph.
    pub(super) fn refresh_bus_link_members(
        live_subgraphs: &[LiveReducedSubgraphHandle],
        component: &[LiveReducedSubgraphHandle],
    ) {
        let mut refreshed_parent_links =
            BTreeMap::<usize, Vec<LiveReducedSubgraphLinkHandle>>::new();

        let mut parent_connection_cache: BTreeMap<usize, LiveProjectConnectionHandle> =
            BTreeMap::new();
        for child_handle in component {
            let child_id = live_subgraph_handle_id(child_handle);
            let child_connection =
                live_reduced_subgraph_effective_driver_connection_from_handle(child_handle);
            let child_ref = child_handle.borrow();
            let existing_parent_links = &child_ref.bus_parent_links;

            let mut parent_handles = live_subgraph_bus_parent_handles_from_handle(child_handle)
                .into_iter()
                .collect::<Vec<_>>();
            for link in existing_parent_links {
                let Some(parent_handle) = live_subgraph_handle_for_link(live_subgraphs, link)
                else {
                    continue;
                };
                if !parent_handles
                    .iter()
                    .any(|candidate| Rc::ptr_eq(candidate, &parent_handle))
                {
                    parent_handles.push(parent_handle);
                }
            }

            // Weak identity comparison for the finds below: the target
            // handles are alive for the whole walk, so ptr_eq on the
            // links' weak handles matches upgrade-then-Rc::ptr_eq
            // without upgrading (and refcounting) per candidate.
            let child_weak = Rc::downgrade(child_handle);
            for parent_handle in parent_handles {
                // existing_member and the later existing_link were the
                // same first-match scan over existing_parent_links;
                // derive both from the one matching link.
                let parent_weak = Rc::downgrade(&parent_handle);
                let existing_link = existing_parent_links
                    .iter()
                    .find(|link| link.borrow().subgraph_handle.ptr_eq(&parent_weak));
                let existing_member =
                    existing_link.map(|link| link.borrow().member.clone());

                let parent_neighbor_member = parent_handle
                    .borrow()
                    .bus_neighbor_links
                    .iter()
                    .find(|link| link.borrow().subgraph_handle.ptr_eq(&child_weak))
                    .map(|link| link.borrow().member.clone());

                let parent_connection = parent_connection_cache
                    .entry(live_subgraph_handle_id(&parent_handle))
                    .or_insert_with(|| {
                        live_reduced_subgraph_effective_driver_connection_from_handle(
                            &parent_handle,
                        )
                    });
                let refreshed_member = existing_member
                    .as_ref()
                    .and_then(|search| {
                        parent_connection.borrow().find_member_live(&search.borrow())
                    })
                    .or_else(|| {
                        parent_neighbor_member.as_ref().and_then(|search| {
                            parent_connection.borrow().find_member_live(&search.borrow())
                        })
                    })
                    .or_else(|| {
                        parent_connection
                            .borrow()
                            .find_member_for_connection(&child_connection.borrow())
                    });

                let Some(refreshed_member) = refreshed_member else {
                    if let Some(existing_link) = existing_link {
                        refreshed_parent_links
                            .entry(child_id)
                            .or_default()
                            .push(existing_link.clone());
                    }
                    continue;
                };

                refreshed_parent_links.entry(child_id).or_default().push(
                    update_live_subgraph_link_handle(
                        existing_link,
                        refreshed_member,
                        &parent_handle,
                    ),
                );
            }
        }

        let mut refreshed_neighbor_links =
            BTreeMap::<usize, Vec<LiveReducedSubgraphLinkHandle>>::new();

        for child_handle in component {
            let child_id = live_subgraph_handle_id(child_handle);
            for link in refreshed_parent_links.get(&child_id).into_iter().flatten() {
                let Some(neighbor_handle) = live_subgraph_handle_for_link(live_subgraphs, link)
                else {
                    continue;
                };
                let child_weak = Rc::downgrade(child_handle);
                let existing_link = neighbor_handle
                    .borrow()
                    .bus_neighbor_links
                    .iter()
                    .find(|candidate| candidate.borrow().subgraph_handle.ptr_eq(&child_weak))
                    .cloned();
                refreshed_neighbor_links
                    .entry(live_subgraph_handle_id(&neighbor_handle))
                    .or_default()
                    .push(update_live_subgraph_link_handle(
                        existing_link.as_ref(),
                        link.borrow().member.clone(),
                        child_handle,
                    ));
            }
        }

        let mut applied_link_handles = BTreeSet::new();
        for handle in component {
            let handle_id = live_subgraph_handle_id(handle);
            if !applied_link_handles.insert(handle_id) {
                continue;
            }
            let mut live = handle.borrow_mut();
            let mut next_parent_links = refreshed_parent_links
                .remove(&handle_id)
                .unwrap_or_default();
            sort_dedup_live_subgraph_link_handles(&mut next_parent_links);
            let mut next_neighbor_links = refreshed_neighbor_links
                .remove(&handle_id)
                .unwrap_or_default();
            sort_dedup_live_subgraph_link_handles(&mut next_neighbor_links);
            live.bus_parent_links = next_parent_links;
            live.bus_neighbor_links = next_neighbor_links;
        }
    }

    // Upstream parity: local live-subgraph analogue for the multiple-parent rename/recache pass
    // KiCad runs before rebuilding final caches. The shared subgraph owner now also owns that
    // post-pass rename control flow instead of leaving it in a free helper around the handle graph.
    pub(super) fn refresh_multiple_bus_parent_names(live_subgraphs: &[LiveReducedSubgraphHandle]) {
        let (mut subgraphs_by_name, mut subgraphs_by_sheet_and_name) =
            build_live_reduced_name_handle_caches_from_handles(live_subgraphs);

        for subgraph_handle in live_subgraphs {
            let subgraph_ref = subgraph_handle.borrow();
            if subgraph_ref.bus_parent_links.len() < 2 {
                continue;
            }

            let connection =
                live_reduced_subgraph_effective_driver_connection_from_handle(subgraph_handle);
            if connection.borrow().connection_type != ReducedProjectConnectionType::Net {
                continue;
            }

            for link in &subgraph_ref.bus_parent_links {
                let Some(parent_handle) = live_subgraph_handle_for_link(live_subgraphs, link)
                else {
                    continue;
                };
                let old_names = {
                    let parent_connection =
                        live_reduced_subgraph_effective_driver_connection_from_handle(
                            &parent_handle,
                        );
                    let mut parent_connection = parent_connection.borrow_mut();
                    let link_member = link.borrow().member.clone();
                    let Some(member) =
                        parent_connection.find_member_mut_live(&link_member.borrow())
                    else {
                        continue;
                    };

                    if member.borrow().name == connection.borrow().name {
                        continue;
                    }

                    let old_name = member.borrow().name.clone();
                    let old_full_local_name = member.borrow().full_local_name.clone();
                    clone_live_connection_owner_into_live_bus_member(
                        &mut member.borrow_mut(),
                        &connection.borrow(),
                    );
                    let mut old_names = vec![old_name];
                    if !old_full_local_name.is_empty()
                        && !old_names.iter().any(|name| name == &old_full_local_name)
                    {
                        old_names.push(old_full_local_name);
                    }
                    old_names
                };

                let mut candidate_handles = Vec::new();
                for old_name in &old_names {
                    candidate_handles
                        .extend(subgraphs_by_name.get(old_name).cloned().unwrap_or_default());
                }
                candidate_handles.sort_by_cached_key(live_subgraph_handle_id);
                candidate_handles.dedup_by(|left, right| Rc::ptr_eq(left, right));

                for candidate_handle in candidate_handles {
                    let old_candidate_name = candidate_handle.borrow().cache_name();
                    if old_names.iter().any(|name| name == &old_candidate_name) {
                        let target_connection =
                            live_reduced_subgraph_effective_driver_connection_from_handle(
                                &candidate_handle,
                            );
                        let changed = clone_live_connection_handle_from_handle_if_changed(
                            &target_connection,
                            &connection,
                        );
                        if changed {
                            recache_live_reduced_subgraph_name_handle_cache_from_handles(
                                &mut subgraphs_by_name,
                                &mut subgraphs_by_sheet_and_name,
                                &candidate_handle,
                                &old_candidate_name,
                            );
                        }
                    }
                }
            }
        }
    }

    // Upstream parity: local live-subgraph analogue for the same-name cache keys KiCad rebuilds
    // around propagated `CONNECTION_SUBGRAPH`s. The graph still keeps reduced cache maps instead
    // of full live subgraph objects, but the shared live subgraph owner now decides which
    // effective chosen-driver name and prefix entries belong in those caches instead of free
    // helpers rebuilding keys around stale subgraph snapshots.
    pub(super) fn cache_name(&self) -> String {
        live_reduced_subgraph_effective_driver_connection(self)
            .borrow()
            .name
            .clone()
    }

    pub(super) fn cache_prefix_name(&self) -> Option<String> {
        let name = self.cache_name();
        name.contains('[')
            .then(|| format!("{}[]", name.split('[').next().unwrap_or("")))
    }

    #[cfg_attr(not(test), allow(dead_code))]
    pub(super) fn insert_into_index_name_caches(
        &self,
        subgraphs_by_name: &mut BTreeMap<String, Vec<usize>>,
        subgraphs_by_sheet_and_name: &mut BTreeMap<String, BTreeMap<String, Vec<usize>>>,
        subgraph_index: usize,
    ) {
        let name = self.cache_name();
        subgraphs_by_name
            .entry(name.clone())
            .or_default()
            .push(subgraph_index);

        if let Some(prefix_only) = self.cache_prefix_name() {
            subgraphs_by_name
                .entry(prefix_only)
                .or_default()
                .push(subgraph_index);
        }

        subgraphs_by_sheet_and_name
            .entry(self.sheet_instance_path.clone())
            .or_default()
            .entry(name)
            .or_default()
            .push(subgraph_index);
    }

    pub(super) fn insert_into_handle_name_caches(
        &self,
        subgraphs_by_name: &mut BTreeMap<String, Vec<LiveReducedSubgraphHandle>>,
        subgraphs_by_sheet_and_name: &mut BTreeMap<
            String,
            BTreeMap<String, Vec<LiveReducedSubgraphHandle>>,
        >,
        subgraph_handle: &LiveReducedSubgraphHandle,
    ) {
        let name = self.cache_name();
        if !subgraphs_by_name.contains_key(name.as_str()) {
            subgraphs_by_name.insert(name.clone(), Vec::new());
        }
        subgraphs_by_name
            .get_mut(name.as_str())
            .expect("name bucket just ensured")
            .push(subgraph_handle.clone());

        if let Some(prefix_only) = self.cache_prefix_name() {
            subgraphs_by_name
                .entry(prefix_only)
                .or_default()
                .push(subgraph_handle.clone());
        }

        if !subgraphs_by_sheet_and_name
            .get(self.sheet_instance_path.as_str())
            .is_some_and(|by_name| by_name.contains_key(name.as_str()))
        {
            subgraphs_by_sheet_and_name
                .entry(self.sheet_instance_path.clone())
                .or_default()
                .insert(name.clone(), Vec::new());
        }
        subgraphs_by_sheet_and_name
            .get_mut(self.sheet_instance_path.as_str())
            .and_then(|by_name| by_name.get_mut(name.as_str()))
            .expect("sheet/name bucket just ensured")
            .push(subgraph_handle.clone());
    }
}

#[cfg(test)]
pub(super) fn live_reduced_subgraph_extra_projection_eq(
    left: &LiveReducedSubgraph,
    right: &LiveReducedSubgraph,
) -> bool {
    left.source_index == right.source_index
        && left.bus_parent_indexes == right.bus_parent_indexes
        && left.hier_parent_index == right.hier_parent_index
        && left.hier_child_indexes == right.hier_child_indexes
}

#[cfg(not(test))]
pub(super) fn live_reduced_subgraph_extra_projection_eq(
    _left: &LiveReducedSubgraph,
    _right: &LiveReducedSubgraph,
) -> bool {
    true
}

// Upstream parity: reduced live-pin snapshot helper for the shared graph owner. This still
// projects back to reduced pin payload instead of a live `SCH_PIN`, but it now keeps the fuller
// reduced base-pin payload on the live owner, including schematic-path identity, instead of
// collapsing the active pin carrier down to only its key before comparison or projection helpers
// use it.
// Snapshot equality for a base-pin pair without cloning both
// projected pins: LiveReducedBasePin::eq covers the snapshot's
// schematic_path/key/number/electrical_type/connection/
// driver_connection/driver fields (connections/drivers via the
// scalar-gated snapshot helpers), and the remaining snapshot
// fields are compared directly here.
pub(super) fn live_base_pin_handles_snapshot_eq(
    lhs: &LiveReducedBasePinHandle,
    rhs: &LiveReducedBasePinHandle,
) -> bool {
    if Rc::ptr_eq(lhs, rhs) {
        return true;
    }
    let lhs = lhs.borrow();
    let rhs = rhs.borrow();
    lhs.eq(&*rhs)
        && lhs.pin.reference == rhs.pin.reference
        && lhs.pin.visible == rhs.pin.visible
        && lhs.pin.is_power_symbol == rhs.pin.is_power_symbol
        && lhs.preserved_local_name.is_some() == rhs.preserved_local_name.is_some()
}

// Snapshot Ord for a live base pin, compared live in
// ReducedProjectBasePin derived field order (connection fields via
// the scalar-gated snapshot cmp, preserve flag last) without
// cloning either projected pin.
pub(super) fn live_base_pin_snapshot_cmp(
    lhs: &LiveReducedBasePin,
    rhs: &LiveReducedBasePin,
) -> Ordering {
    lhs.pin
        .schematic_path
        .cmp(&rhs.pin.schematic_path)
        .then_with(|| lhs.pin.key.cmp(&rhs.pin.key))
        .then_with(|| lhs.pin.reference.cmp(&rhs.pin.reference))
        .then_with(|| lhs.pin.number.cmp(&rhs.pin.number))
        .then_with(|| lhs.pin.electrical_type.cmp(&rhs.pin.electrical_type))
        .then_with(|| lhs.pin.visible.cmp(&rhs.pin.visible))
        .then_with(|| lhs.pin.is_power_symbol.cmp(&rhs.pin.is_power_symbol))
        .then_with(|| live_connection_snapshot_cmp(&lhs.connection, &rhs.connection))
        .then_with(|| {
            live_connection_snapshot_cmp(&lhs.driver_connection, &rhs.driver_connection)
        })
        .then_with(|| {
            lhs.preserved_local_name
                .is_some()
                .cmp(&rhs.preserved_local_name.is_some())
        })
}

pub(super) fn live_base_pin_handle_snapshot(base_pin: &LiveReducedBasePinHandle) -> ReducedProjectBasePin {
    let base_pin = base_pin.borrow();
    ReducedProjectBasePin {
        schematic_path: base_pin.pin.schematic_path.clone(),
        key: base_pin.pin.key.clone(),
        reference: base_pin.pin.reference.clone(),
        number: base_pin.pin.number.clone(),
        electrical_type: base_pin.pin.electrical_type.clone(),
        visible: base_pin.pin.visible,
        is_power_symbol: base_pin.pin.is_power_symbol,
        connection: base_pin.connection.borrow().snapshot(),
        driver_connection: base_pin.driver_connection.borrow().snapshot(),
        preserve_local_name_on_refresh: base_pin.preserved_local_name.is_some(),
    }
}

#[allow(dead_code)]
pub(super) fn live_base_pin_handles_to_snapshots(
    base_pins: &[LiveReducedBasePinHandle],
) -> Vec<ReducedProjectBasePin> {
    base_pins
        .iter()
        .map(live_base_pin_handle_snapshot)
        .collect()
}

// upstream: NETLIST_EXPORTER_XML::makeListOfNets iterates subgraph-owned SCH_PIN items
// parity_status: partial
// local_kind: local-only-transitional
// divergence: node attributes are seeded from reduced graph records until live `SCH_PIN` owners
//   are built directly from placed symbol pins
// local_only_reason: keeps exporter node ownership attached to the live pin owners used by the
//   shared connection graph
// replaced_by: direct node projection from final live `SCH_PIN` and parent `SCH_SYMBOL` owners
// remove_when: graph construction creates live pin owners from the loader's placed symbol items
pub(super) fn live_subgraph_export_nodes(
    subgraph: &LiveReducedSubgraph,
) -> Vec<(ReducedNetNode, Option<ReducedProjectBasePin>)> {
    let mut nodes = Vec::new();
    for base_pin in &subgraph.base_pins {
        let export_nodes = base_pin.borrow().export_nodes.clone();
        if export_nodes.is_empty() {
            continue;
        }
        let snapshot = live_base_pin_handle_snapshot(base_pin);
        nodes.extend(
            export_nodes
                .into_iter()
                .map(|node| (node, Some(snapshot.clone()))),
        );
    }
    nodes.extend(
        subgraph
            .unowned_export_nodes
            .iter()
            .cloned()
            .map(|node| (node, None)),
    );
    nodes
}

impl PartialEq for LiveReducedSubgraph {
    // upstream: none
    // parity_status: local-only
    // local_kind: local-only-permanent
    // divergence: this compares Rust owner state for graph deduplication/tests, not a KiCad
    //   routine
    // local_only_reason: shared live handles need value equality for deterministic projection
    // replaced_by: none
    // remove_when: none
    fn eq(&self, other: &Self) -> bool {
        // Cheap discriminators first; snapshot comparisons last (they
        // clone projected connections). Pure predicate: order-free.
        self.sheet_instance_path == other.sheet_instance_path
            && self.code == other.code
            && self.class == other.class
            && self.has_no_connect == other.has_no_connect
            && self.points == other.points
            && self.source_items == other.source_items
            && self.unowned_export_nodes == other.unowned_export_nodes
            && self.dirty == other.dirty
            && live_reduced_subgraph_extra_projection_eq(self, other)
            && self.driver_connection == other.driver_connection
            && live_reduced_subgraph_driver_priority(self)
                == live_reduced_subgraph_driver_priority(other)
            && self.drivers.len() == other.drivers.len()
            && self.drivers.iter().zip(other.drivers.iter()).all(|(lhs, rhs)| {
                live_strong_driver_snapshot_eq(lhs, rhs)
            })
            && self.base_pins.len() == other.base_pins.len()
            && self.base_pins.iter().zip(other.base_pins.iter()).all(|(lhs, rhs)| {
                live_base_pin_handles_snapshot_eq(lhs, rhs)
            })
            && self
                .base_pins
                .iter()
                .zip(other.base_pins.iter())
                .all(|(lhs, rhs)| lhs.borrow().export_nodes == rhs.borrow().export_nodes)
            && self.label_links == other.label_links
            && self.no_connect_points == other.no_connect_points
            && self.hier_sheet_pins == other.hier_sheet_pins
            && self.hier_ports == other.hier_ports
            && self.bus_items == other.bus_items
            && self.wire_items == other.wire_items
    }
}

impl Eq for LiveReducedSubgraph {}

// upstream: CONNECTION_GRAPH::GetSubgraphForItem() item map lookup
// parity_status: partial
// local_kind: local-only-transitional
// divergence: uses per-occurrence screen item indexes populated from reduced connectivity instead
// of live SCH_ITEM pointers and their initialized per-sheet connections
// local_only_reason: provides an occurrence-scoped live-owner query while item identity is being
// ported into the graph builder
// replaced_by: item pointer lookup over the final live CONNECTION_SUBGRAPH graph
// remove_when: graph construction owns real schematic item identities per sheet occurrence
#[cfg_attr(not(test), allow(dead_code))]
pub(super) fn live_reduced_project_subgraph_index_for_item(
    subgraphs: &[LiveReducedSubgraphHandle],
    sheet_instance_path: &str,
    item_index: usize,
) -> Option<usize> {
    subgraphs.iter().find_map(|subgraph| {
        let subgraph = subgraph.borrow();
        (subgraph.sheet_instance_path == sheet_instance_path
            && subgraph.source_items.contains_key(&item_index))
        .then_some(subgraph.source_index)
    })
}

pub(super) type LiveReducedSubgraphHandle = Rc<RefCell<LiveReducedSubgraph>>;

pub(super) fn live_subgraph_handle_id(handle: &LiveReducedSubgraphHandle) -> usize {
    Rc::as_ptr(handle) as usize
}

// upstream: CONNECTION_SUBGRAPH owner identity / graph-owned projection mapping or none
// parity_status: partial
// local_kind: local-only-transitional
// divergence: still projects through a carried reduced source index instead of final
// `CONNECTION_SUBGRAPH*` identity, but no longer depends on incidental live-handle slice order
// local_only_reason: reduced projection readers still need a stable graph-owned mapping back to
// reduced subgraph entries while live-owner parity work is in flight
// replaced_by: direct live `CONNECTION_SUBGRAPH` identity once reduced projection is retired
// remove_when: downstream readers consume live subgraph owners directly instead of reduced indexes
pub(super) fn live_subgraph_projection_index(
    _live_subgraphs: &[LiveReducedSubgraphHandle],
    target: &LiveReducedSubgraphHandle,
) -> usize {
    target.borrow().source_index
}

// upstream: CONNECTION_GRAPH::GetSubgraphs() owner identity lookup or none
// parity_status: partial
// local_kind: local-only-transitional
// divergence: still resolves a reduced projection index back onto a live reduced handle instead of
// exposing stable `CONNECTION_SUBGRAPH*` storage directly
// local_only_reason: reduced-index callers still need one graph-owned bridge back to the active
// live subgraph owner while downstream consumers are not fully live-handle-native
// replaced_by: fuller live `CONNECTION_SUBGRAPH` owner storage once reduced-index lookups are retired
// remove_when: graph readers stop converting reduced projection indexes back into live handles
pub(super) fn live_subgraph_handle_by_projection_index(
    graph: &ReducedProjectNetGraph,
    index: usize,
) -> Option<LiveReducedSubgraphHandle> {
    if let Some(position) = graph.live_handle_positions.get(&index) {
        if let Some(handle) = graph.live_subgraphs.get(*position) {
            return Some(handle.clone());
        }
    }
    if !graph.live_handle_positions.is_empty() {
        // Positions are populated per live handle at graph
        // construction, so a miss on a built index is final;
        // hand-built graphs with an empty index keep the scan.
        return None;
    }
    graph
        .live_subgraphs
        .iter()
        .find(|handle| handle.borrow().source_index == index)
        .cloned()
}

pub(super) fn live_subgraph_link_handle_cmp(
    left: &LiveReducedSubgraphLinkHandle,
    right: &LiveReducedSubgraphLinkHandle,
) -> Ordering {
    let left = left.borrow();
    let right = right.borrow();
    left.cmp(&right)
}

pub(super) fn sort_dedup_live_subgraph_link_handles(links: &mut Vec<LiveReducedSubgraphLinkHandle>) {
    links.sort_by(live_subgraph_link_handle_cmp);
    links.dedup_by(|left, right| {
        let left = left.borrow();
        let right = right.borrow();
        *left == *right
    });
}

// Upstream parity: local live-owner helper for preserving one shared link carrier while the
// active graph rematches parent/neighbor topology after propagation. KiCad mutates one
// `CONNECTION_SUBGRAPH` link graph in place; this reduced bridge still carries a narrower link
// wrapper, but it now updates that shared wrapper instead of recreating fresh link values on each
// rematch pass.
pub(super) fn update_live_subgraph_link_handle(
    existing: Option<&LiveReducedSubgraphLinkHandle>,
    member: LiveProjectBusMemberHandle,
    target_handle: &LiveReducedSubgraphHandle,
) -> LiveReducedSubgraphLinkHandle {
    if let Some(existing) = existing {
        let existing_handle = existing.clone();
        let mut existing = existing_handle.borrow_mut();
        existing.member = member;
        #[cfg(test)]
        {
            existing.subgraph_index = target_handle.borrow().source_index;
        }
        existing.subgraph_handle = Rc::downgrade(target_handle);
        drop(existing);
        return existing_handle;
    }

    Rc::new(RefCell::new(LiveReducedSubgraphLink {
        member,
        #[cfg(test)]
        subgraph_index: target_handle.borrow().source_index,
        subgraph_handle: Rc::downgrade(target_handle),
    }))
}

// All callers only test for zero qualifying strong drivers, so
// existence (early-exit all) replaces the full count.
pub(super) fn live_subgraph_has_no_strong_drivers(subgraph: &LiveReducedSubgraph) -> bool {
    subgraph.drivers.iter().all(|driver| {
        driver.borrow().priority() < reduced_hierarchical_label_driver_priority()
    })
}

// upstream: CONNECTION_SUBGRAPH::m_multiple_drivers as set by ResolveDrivers()
// parity_status: partial
// local_kind: upstream-native
// divergence: derives the flag from reduced/live strong-driver sets instead of the final
// `CONNECTION_SUBGRAPH::m_drivers` item set
// local_only_reason: current graph still stores reduced/live driver owners instead of KiCad item
// pointers, but this keeps `ercCheckMultipleDrivers()`/secondary-promotion gates on one shared
// predicate instead of re-deriving them ad hoc
// replaced_by: fuller live `CONNECTION_SUBGRAPH` owner with stored `m_multiple_drivers`
// remove_when: conflict and propagation branches read the final live subgraph flag directly
pub(super) fn reduced_project_subgraph_has_multiple_drivers(subgraph: &ReducedProjectSubgraphEntry) -> bool {
    subgraph
        .drivers
        .iter()
        .filter(|driver| driver.priority >= reduced_hierarchical_label_driver_priority())
        .nth(1)
        .is_some()
}

// upstream: CONNECTION_SUBGRAPH::m_multiple_drivers as set by ResolveDrivers()
// parity_status: partial
// local_kind: upstream-native
// divergence: derives the flag from reduced/live strong-driver owners instead of the final
// `CONNECTION_SUBGRAPH::m_drivers` item set
// local_only_reason: current graph still stores reduced/live driver owners instead of KiCad item
// pointers, but this keeps `ercCheckMultipleDrivers()`/secondary-promotion gates on one shared
// predicate instead of re-deriving them ad hoc
// replaced_by: fuller live `CONNECTION_SUBGRAPH` owner with stored `m_multiple_drivers`
// remove_when: conflict and propagation branches read the final live subgraph flag directly
pub(super) fn live_reduced_subgraph_has_multiple_drivers(subgraph: &LiveReducedSubgraph) -> bool {
    // Early-exit form of count > 1 (as in the reduced twin above):
    // only the existence of a second qualifying driver matters.
    subgraph
        .drivers
        .iter()
        .filter(|driver| driver.borrow().priority() >= reduced_hierarchical_label_driver_priority())
        .nth(1)
        .is_some()
}

// upstream: CONNECTION_SUBGRAPH::m_local_driver after ResolveDrivers()
// parity_status: partial
// local_kind: local-only-transitional
// divergence: still derives locality from reduced live driver-owner priorities instead of final
// `m_drivers`, and intentionally uses the highest available driver priority instead of the chosen
// driver because upstream `m_local_driver` tracks candidate-set strength, not final name choice
// local_only_reason: secondary-driver promotion still needs the upstream-shaped global-vs-local
// gate before the fuller live `CONNECTION_SUBGRAPH` owner stores `m_local_driver`
// replaced_by: fuller live `CONNECTION_SUBGRAPH` owner with stored `m_local_driver`
// remove_when: secondary promotion reads final `m_local_driver` directly from the live owner
pub(super) fn live_subgraph_has_local_driver(subgraph: &LiveReducedSubgraph) -> bool {
    // Highest-priority < global-power-priority iff no driver reaches
    // it (the no-drivers fallback priorities 1/0 are both below), so
    // this early-exits at the first qualifying driver.
    subgraph.drivers.iter().all(|driver| {
        driver.borrow().priority() < reduced_global_power_pin_driver_priority()
    })
}

pub(super) fn live_subgraph_base_pin_count(subgraph: &LiveReducedSubgraph) -> usize {
    subgraph.base_pins.len()
}

// upstream: CONNECTION_SUBGRAPH::GetDriverPriority / ResolveDrivers chosen-driver priority
// parity_status: partial
// local_kind: local-only-transitional
// divergence: still reads reduced live driver owners instead of final `m_driver`, but now uses the
// same shared chosen-driver fallback owner as the rest of the live graph instead of open-coding a
// separate chosen-vs-highest-priority branch here
// local_only_reason: propagation/suppression branches still need a graph-owned priority query
// before the fuller live `CONNECTION_SUBGRAPH` owner stores final `m_driver`
// replaced_by: fuller live `CONNECTION_SUBGRAPH` owner with final chosen-driver state
// remove_when: propagation reads final `m_driver` priority directly from the live subgraph owner
pub(super) fn live_reduced_subgraph_driver_priority(subgraph: &LiveReducedSubgraph) -> i32 {
    live_reduced_subgraph_primary_driver(subgraph)
        .as_ref()
        .map(|driver| driver.borrow().priority())
        .or_else(|| {
            (!matches!(
                subgraph.driver_connection.borrow().connection_type,
                ReducedProjectConnectionType::None
            ))
            .then_some(reduced_pin_driver_priority())
        })
        .unwrap_or(0)
}

pub(super) fn live_reduced_subgraph_driver_identity(
    subgraph: &LiveReducedSubgraph,
) -> Option<ReducedProjectDriverIdentity> {
    live_reduced_subgraph_primary_driver(subgraph).and_then(|driver| driver.borrow().identity())
}

pub(super) fn live_subgraph_is_self_driven_symbol_pin(subgraph: &LiveReducedSubgraph) -> bool {
    let has_weak_symbol_pin_driver = subgraph.drivers.len() == 1
        && matches!(
            &*subgraph.drivers[0].borrow(),
            LiveProjectStrongDriverOwner::SymbolPin { kind, priority, .. }
                if *kind == ReducedProjectDriverKind::Pin
                    && *priority == reduced_pin_driver_priority()
        );

    (live_subgraph_has_no_strong_drivers(subgraph) || has_weak_symbol_pin_driver)
        && live_subgraph_base_pin_count(subgraph) == 1
        && subgraph.hier_sheet_pins.is_empty()
}

pub(super) fn live_subgraph_is_self_driven_sheet_pin(subgraph: &LiveReducedSubgraph) -> bool {
    live_subgraph_has_no_strong_drivers(subgraph)
        && subgraph.base_pins.is_empty()
        && !subgraph.hier_sheet_pins.is_empty()
}

pub(super) fn live_hierarchy_link_shown_text_local_name(
    shown_text_local_name: &str,
    connection: &LiveProjectConnectionHandle,
) -> String {
    if shown_text_local_name.is_empty() {
        connection.borrow().local_name.clone()
    } else {
        shown_text_local_name.to_string()
    }
}

// Upstream parity: local bridge toward shared mutable `CONNECTION_SUBGRAPH` ownership during live
// graph propagation. This still wraps the existing reduced live subgraph carrier instead of a full
// local `CONNECTION_SUBGRAPH` analogue, but it now constructs the active graph directly as shared
// live handles instead of first building a temporary value-owned live-subgraph vector. Base-pin
// item and pin-driver connection owners now also seed from their distinct reduced owners here
// instead of collapsing the pin-driver side back onto the item connection during handle
// construction, and exercised text-item driver owners now also seed from their reduced
// item-owned connections instead of starting from empty `NONE` sentinels before attachment.
pub(super) fn build_live_reduced_subgraph_handles(
    reduced_subgraphs: &[ReducedProjectSubgraphEntry],
) -> Vec<LiveReducedSubgraphHandle> {
    let handles = reduced_subgraphs
        .iter()
        .enumerate()
        .map(|(_index, subgraph)| {
            let bus_item_seed_connection = subgraph
                .label_links
                .iter()
                .map(|link| &link.connection)
                .chain(subgraph.hier_sheet_pins.iter().map(|pin| &pin.connection))
                .chain(subgraph.hier_ports.iter().map(|port| &port.connection))
                .find(|connection| reduced_connection_is_bus(connection.connection_type))
                .cloned()
                .or_else(|| {
                    reduced_connection_is_bus(subgraph.resolved_connection.connection_type)
                        .then(|| subgraph.resolved_connection.clone())
                })
                .unwrap_or_else(|| subgraph.driver_connection.clone());
            let mut export_nodes_by_pin =
                BTreeMap::<ReducedNetBasePinKey, Vec<ReducedNetNode>>::new();
            let mut unowned_export_nodes = Vec::new();
            for node in &subgraph.nodes {
                if let Some(owner) = reduced_export_node_owner(node, &subgraph.base_pins) {
                    if !export_nodes_by_pin.contains_key(&owner.key) {
                        export_nodes_by_pin.insert(owner.key.clone(), Vec::new());
                    }
                    export_nodes_by_pin
                        .get_mut(&owner.key)
                        .expect("export-node pin bucket just ensured")
                        .push(node.clone());
                } else {
                    unowned_export_nodes.push(node.clone());
                }
            }
            let live_driver_connection = Rc::new(RefCell::new(
                subgraph.driver_connection.clone().into(),
            ));
            Rc::new(RefCell::new(LiveReducedSubgraph {
                source_index: _index,
                code: subgraph.code,
                class: subgraph.class.clone(),
                driver_connection: live_driver_connection.clone(),
                drivers: reduced_strong_drivers_into_live_handles(subgraph.drivers.clone()),
                chosen_driver: None,
                sheet_instance_path: subgraph.sheet_instance_path.clone(),
                has_no_connect: subgraph.has_no_connect,
                points: subgraph.points.clone(),
                source_items: subgraph.source_items.clone(),
                unowned_export_nodes,
                bus_neighbor_links: subgraph
                    .bus_neighbor_links
                    .iter()
                    .cloned()
                    .map(|link| {
                        Rc::new(RefCell::new(LiveReducedSubgraphLink {
                            member: Rc::new(RefCell::new(link.member.into())),
                            #[cfg(test)]
                            subgraph_index: link.subgraph_index,
                            subgraph_handle: Weak::new(),
                        }))
                    })
                    .collect(),
                bus_parent_links: subgraph
                    .bus_parent_links
                    .iter()
                    .cloned()
                    .map(|link| {
                        Rc::new(RefCell::new(LiveReducedSubgraphLink {
                            member: Rc::new(RefCell::new(link.member.into())),
                            #[cfg(test)]
                            subgraph_index: link.subgraph_index,
                            subgraph_handle: Weak::new(),
                        }))
                    })
                    .collect(),
                #[cfg(test)]
                bus_parent_indexes: subgraph.bus_parent_indexes.clone(),
                bus_parent_handles: Vec::new(),
                base_pins: subgraph
                    .base_pins
                    .iter()
                    .map(|pin| {
                        Rc::new(RefCell::new(LiveReducedBasePin {
                            pin: LiveReducedBasePinPayload {
                                schematic_path: pin.schematic_path.clone(),
                                key: pin.key.clone(),
                                reference: pin.reference.clone(),
                                number: pin.number.clone(),
                                electrical_type: pin.electrical_type.clone(),
                                visible: pin.visible,
                                is_power_symbol: pin.is_power_symbol,
                            },
                            export_nodes: export_nodes_by_pin
                                .get(&pin.key)
                                .cloned()
                                .unwrap_or_default(),
                            connection: Rc::new(RefCell::new(pin.connection.clone().into())),
                            driver_connection: Rc::new(RefCell::new(
                                pin.driver_connection.clone().into(),
                            )),
                            driver: None,
                            preserved_local_name: pin
                                .preserve_local_name_on_refresh
                                .then(|| pin.driver_connection.local_name.clone()),
                        }))
                    })
                    .collect(),
                #[cfg(test)]
                hier_parent_index: subgraph.hier_parent_index,
                #[cfg(test)]
                hier_child_indexes: subgraph.hier_child_indexes.clone(),
                hier_parent_handle: None,
                hier_child_handles: Vec::new(),
                label_links: subgraph
                    .label_links
                    .iter()
                    .map(|link| {
                        Rc::new(RefCell::new(LiveReducedLabelLink {
                            schematic_path: link.schematic_path.clone(),
                            source_item_index: link.source_item_index,
                            label_uuid: link.label_uuid.clone(),
                            at: link.at,
                            kind: link.kind,
                            dangling: link.dangling,
                            non_endpoint_wire_segment_count: link.non_endpoint_wire_segment_count,
                            connection: Rc::new(RefCell::new(link.connection.clone().into())),
                            driver_connection: Rc::new(RefCell::new(
                                link.connection.clone().into(),
                            )),
                            driver: None,
                            shown_text_local_name: link.connection.local_name.clone(),
                        }))
                    })
                    .collect(),
                no_connect_points: subgraph.no_connect_points.clone(),
                hier_sheet_pins: subgraph
                    .hier_sheet_pins
                    .iter()
                    .cloned()
                    .map(|pin| {
                        Rc::new(RefCell::new(LiveReducedHierSheetPinLink {
                            schematic_path: pin.schematic_path.clone(),
                            at: pin.at,
                            child_sheet_uuid: pin.child_sheet_uuid,
                            connection: Rc::new(RefCell::new(pin.connection.clone().into())),
                            driver_connection: Rc::new(RefCell::new(pin.connection.clone().into())),
                            driver: None,
                            shown_text_local_name: pin.connection.local_name.clone(),
                        }))
                    })
                    .collect(),
                hier_ports: subgraph
                    .hier_ports
                    .iter()
                    .map(|port| {
                        Rc::new(RefCell::new(LiveReducedHierPortLink {
                            schematic_path: port.schematic_path.clone(),
                            at: port.at,
                            connection: Rc::new(RefCell::new(port.connection.clone().into())),
                            driver_connection: Rc::new(RefCell::new(
                                port.connection.clone().into(),
                            )),
                            driver: None,
                            shown_text_local_name: port.connection.local_name.clone(),
                        }))
                    })
                    .collect(),
                bus_items: subgraph
                    .bus_items
                    .iter()
                    .map(|item| {
                        Rc::new(RefCell::new(LiveReducedSubgraphWireItem {
                            schematic_path: item.schematic_path.clone(),
                            start: item.start,
                            end: item.end,
                            is_bus: !item.is_bus_entry,
                            is_bus_entry: item.is_bus_entry,
                            start_is_wire_side: item.start_is_wire_side,
                            connection: Rc::new(RefCell::new(
                                bus_item_seed_connection.clone().into(),
                            )),
                            connected_bus_connection_handle: None,
                        }))
                    })
                    .collect(),
                wire_items: subgraph
                    .wire_items
                    .iter()
                    .map(|item| {
                        Rc::new(RefCell::new(LiveReducedSubgraphWireItem {
                            schematic_path: item.schematic_path.clone(),
                            start: item.start,
                            end: item.end,
                            is_bus: false,
                            is_bus_entry: item.is_bus_entry,
                            start_is_wire_side: item.start_is_wire_side,
                            connection: Rc::new(RefCell::new(
                                subgraph.driver_connection.clone().into(),
                            )),
                            connected_bus_connection_handle: None,
                        }))
                    })
                    .collect(),
                dirty: true,
            }))
        })
        .collect::<Vec<_>>();
    for (index, handle) in handles.iter().enumerate() {
        handle
            .borrow_mut()
            .attach_from_reduced(&reduced_subgraphs[index], &handles);
    }
    LiveReducedSubgraph::attach_connected_bus_items(&handles);
    handles
}

// Upstream parity: local bridge for item-owned connection refresh against the shared live
// subgraph owner. This still mutates reduced live item carriers instead of real `SCH_ITEM`
// pointers, but labels, sheet pins, hierarchy ports, and the exercised self-driven single-pin
// base-pin branch now all sit on shared live item owners under that subgraph graph instead of
// copied per-pass wrapper values. Base pins now always carry a live connection owner even before
// the fuller multi-pin pin-owned branch is ported, and item refresh now also preserves KiCad's
// exercised bus/net mismatch skip plus the `item != m_driver` guard by reading the already-chosen
// live strong-driver handle from the subgraph owner instead of rediscovering it from names after
// attachment.
pub(super) fn sync_live_reduced_item_connections_from_driver_handle(handle: &LiveReducedSubgraphHandle) {
    handle.borrow_mut().refresh_item_connections_from_driver();
}

pub(super) fn live_subgraph_link_index(
    live_subgraphs: &[LiveReducedSubgraphHandle],
    link: &LiveReducedSubgraphLinkHandle,
) -> usize {
    link.borrow().projection_index(live_subgraphs)
}

// Upstream parity: active live graph traversal should follow the attached live subgraph topology,
// not copied reduced indexes. This helper is now handle-only on the active path; copied reduced
// target indexes remain only in the test build and at projection boundaries.
pub(super) fn live_subgraph_handle_for_link(
    _live_subgraphs: &[LiveReducedSubgraphHandle],
    link: &LiveReducedSubgraphLinkHandle,
) -> Option<LiveReducedSubgraphHandle> {
    Weak::upgrade(&link.borrow().subgraph_handle)
}

pub(super) fn live_subgraph_parent_handle_from_handle(
    handle: &LiveReducedSubgraphHandle,
) -> Option<LiveReducedSubgraphHandle> {
    handle
        .borrow()
        .hier_parent_handle
        .as_ref()
        .and_then(Weak::upgrade)
}

// Upstream parity: `CONNECTION_GRAPH::propagateToNeighbors()` can discover additional parents for
// one child during the second hierarchy visit loop. The reduced topology still stores one primary
// parent handle, so the live walk reconstructs the admissible parent set by scanning shared live
// subgraphs that already reference the child in `hier_child_handles`.
pub(super) type LiveHierarchyParentMap = BTreeMap<usize, Vec<LiveReducedSubgraphHandle>>;

pub(super) fn live_hierarchy_parent_map(
    live_subgraphs: &[LiveReducedSubgraphHandle],
) -> LiveHierarchyParentMap {
    let mut parents_by_child: LiveHierarchyParentMap = BTreeMap::new();
    for candidate in live_subgraphs {
        let mut child_addrs = BTreeSet::new();
        for child in &candidate.borrow().hier_child_handles {
            if let Some(child_handle) = child.upgrade() {
                child_addrs.insert(Rc::as_ptr(&child_handle) as usize);
            }
        }
        for child_addr in child_addrs {
            parents_by_child
                .entry(child_addr)
                .or_default()
                .push(candidate.clone());
        }
    }
    parents_by_child
}

pub(super) fn live_subgraph_parent_handles_from_handle(
    live_subgraphs: &[LiveReducedSubgraphHandle],
    handle: &LiveReducedSubgraphHandle,
    parents_by_child: Option<&LiveHierarchyParentMap>,
) -> Vec<LiveReducedSubgraphHandle> {
    let mut parents = Vec::new();
    let mut seen = BTreeSet::new();

    if let Some(parent_handle) = live_subgraph_parent_handle_from_handle(handle) {
        seen.insert(live_subgraph_handle_id(&parent_handle));
        parents.push(parent_handle);
    }

    if let Some(parents_by_child) = parents_by_child.filter(|map| !map.is_empty()) {
        if let Some(candidates) = parents_by_child.get(&(Rc::as_ptr(handle) as usize)) {
            for candidate in candidates {
                if seen.insert(live_subgraph_handle_id(candidate)) {
                    parents.push(candidate.clone());
                }
            }
        }
        return parents;
    }

    for candidate in live_subgraphs {
        let candidate_id = live_subgraph_handle_id(candidate);

        if seen.contains(&candidate_id) {
            continue;
        }

        let is_parent = candidate.borrow().hier_child_handles.iter().any(|child| {
            child
                .upgrade()
                .is_some_and(|child_handle| Rc::ptr_eq(&child_handle, handle))
        });

        if is_parent {
            seen.insert(candidate_id);
            parents.push(candidate.clone());
        }
    }

    parents
}

pub(super) fn live_subgraph_child_handles_from_handle(
    handle: &LiveReducedSubgraphHandle,
) -> Vec<LiveReducedSubgraphHandle> {
    handle
        .borrow()
        .hier_child_handles
        .iter()
        .filter_map(Weak::upgrade)
        .collect()
}

// Upstream parity: live-subgraph analogue for the `GetNameForDriver()` equality checks in
// `CONNECTION_GRAPH::propagateToNeighbors()` hierarchy visits. The current topology still starts
// from reduced precomputed parent/child handles, so the active walk revalidates the current
// sheet-pin and hierarchical-label shown names before following that edge.
pub(super) fn live_subgraphs_have_matching_hierarchy_driver_names(
    parent: &LiveReducedSubgraphHandle,
    child: &LiveReducedSubgraphHandle,
) -> bool {
    let parent = parent.borrow();
    let child = child.borrow();

    let child_port_names: Vec<String> = child
        .hier_ports
        .iter()
        .map(|port| {
            let port = port.borrow();
            live_hierarchy_link_shown_text_local_name(
                &port.shown_text_local_name,
                &port.connection,
            )
        })
        .collect();

    parent.hier_sheet_pins.iter().any(|pin| {
        let pin = pin.borrow();
        let pin_name =
            live_hierarchy_link_shown_text_local_name(&pin.shown_text_local_name, &pin.connection);

        child_port_names.contains(&pin_name)
    })
}

// Upstream parity: active plain bus-parent traversal now follows shared live parent handles. The
// non-test live payload no longer needs copied reduced parent indexes; those are reconstructed
// only when projecting the live graph back into the reduced shared graph view.
pub(super) fn live_subgraph_bus_parent_handles(
    _live_subgraphs: &[LiveReducedSubgraphHandle],
    subgraph: &LiveReducedSubgraph,
) -> Vec<LiveReducedSubgraphHandle> {
    subgraph
        .bus_parent_handles
        .iter()
        .filter_map(Weak::upgrade)
        .collect()
}

pub(super) fn live_subgraph_bus_parent_handles_from_handle(
    handle: &LiveReducedSubgraphHandle,
) -> Vec<LiveReducedSubgraphHandle> {
    handle
        .borrow()
        .bus_parent_handles
        .iter()
        .filter_map(Weak::upgrade)
        .collect()
}

pub(super) fn live_subgraph_bus_neighbor_links_from_handle(
    handle: &LiveReducedSubgraphHandle,
) -> Vec<LiveReducedSubgraphLinkHandle> {
    handle.borrow().bus_neighbor_links.clone()
}

pub(super) fn live_subgraph_has_both_hierarchy_ports_and_pins_from_handle(
    handle: &LiveReducedSubgraphHandle,
) -> bool {
    let subgraph = handle.borrow();
    !subgraph.hier_ports.is_empty() && !subgraph.hier_sheet_pins.is_empty()
}

pub(super) fn reduced_project_bus_parent_indexes_from_live_subgraph(
    live_subgraphs: &[LiveReducedSubgraphHandle],
    subgraph: &LiveReducedSubgraph,
) -> Vec<usize> {
    let mut parent_indexes = live_subgraph_bus_parent_handles(live_subgraphs, subgraph)
        .into_iter()
        .map(|handle| live_subgraph_projection_index(live_subgraphs, &handle))
        .collect::<Vec<_>>();
    parent_indexes.sort_unstable();
    parent_indexes.dedup();
    parent_indexes
}

pub(super) fn reduced_project_hierarchy_indexes_from_live_subgraph(
    live_subgraphs: &[LiveReducedSubgraphHandle],
    subgraph_handle: &LiveReducedSubgraphHandle,
    parents_by_child: Option<&LiveHierarchyParentMap>,
) -> (Option<usize>, Vec<usize>) {
    let parent_index =
        live_subgraph_parent_handles_from_handle(live_subgraphs, subgraph_handle, parents_by_child)
        .into_iter()
        .map(|handle| live_subgraph_projection_index(live_subgraphs, &handle))
        .min();
    let mut child_indexes = live_subgraph_child_handles_from_handle(subgraph_handle)
        .into_iter()
        .map(|handle| live_subgraph_projection_index(live_subgraphs, &handle))
        .collect::<Vec<_>>();
    child_indexes.sort_unstable();
    child_indexes.dedup();
    (parent_index, child_indexes)
}

// Upstream parity: local bridge for projecting the active shared live subgraph owner back onto
// the reduced graph query surface. This still ends in a reduced projection because consumers do
// not yet keep live item/subgraph pointers, but the active recursive graph build now mutates one
// shared live subgraph object graph before that projection. Base-pin live connection owners now
// also project back onto the reduced subgraph payload directly, so the reduced graph boundary no
// longer drops exercised per-pin connection updates from the active live graph. Remaining
// divergence is that callers still consume reduced indices instead of live
// item/subgraph pointers, so this projection must collapse bus-entry attachment back to source
// indexes at the edge. Active live bus-entry items no longer carry a copied reduced bus index
// alongside that live owner, and those wire-item owners are now shared handles on the live graph
// instead of copied value wrappers. Reduced strong-driver snapshots now also refresh from the
// bound live owners here, and any already-seeded chosen-driver identity now stays attached to the
// chosen live owner instead of being left behind on the pre-live reduced subgraph. That keeps ERC
// and graph queries from reading stale reduced driver metadata after the active graph has already
// attached item owners.
pub(super) fn apply_live_reduced_driver_connections_from_handles(
    reduced_subgraphs: &mut [ReducedProjectSubgraphEntry],
    live_subgraphs: &[LiveReducedSubgraphHandle],
) {
    // First handle position per effective driver-connection identity,
    // for connected-bus index projection below (scan fallback only
    // for empty maps).
    let mut connection_positions: BTreeMap<usize, usize> = BTreeMap::new();
    for (position, handle) in live_subgraphs.iter().enumerate() {
        let connection = live_reduced_subgraph_effective_driver_connection_from_handle(handle);
        connection_positions
            .entry(Rc::as_ptr(&connection) as usize)
            .or_insert(position);
    }
    // Child -> parent handles (handle order) for hierarchy projection.
    let hierarchy_parents = live_hierarchy_parent_map(live_subgraphs);
    for (index, handle) in live_subgraphs.iter().enumerate() {
        let live = handle.borrow();
        let reduced = &mut reduced_subgraphs[index];
        live.project_onto_reduced(
            reduced,
            handle,
            live_subgraphs,
            &connection_positions,
            &hierarchy_parents,
        );
    }
}

// Upstream parity: local bridge for live graph name-cache ownership on shared subgraph handles.
// This still caches reduced connection names instead of full `CONNECTION_SUBGRAPH` objects, but
// it keeps same-name recache attached to the shared live subgraph graph build path.
#[cfg(test)]
pub(super) fn build_live_reduced_name_caches_from_handles(
    live_subgraphs: &[LiveReducedSubgraphHandle],
) -> (
    BTreeMap<String, Vec<usize>>,
    BTreeMap<String, BTreeMap<String, Vec<usize>>>,
) {
    let mut subgraphs_by_name = BTreeMap::<String, Vec<usize>>::new();
    let mut subgraphs_by_sheet_and_name = BTreeMap::<String, BTreeMap<String, Vec<usize>>>::new();

    for (index, handle) in live_subgraphs.iter().enumerate() {
        let subgraph = handle.borrow();
        subgraph.insert_into_index_name_caches(
            &mut subgraphs_by_name,
            &mut subgraphs_by_sheet_and_name,
            index,
        );
    }

    (subgraphs_by_name, subgraphs_by_sheet_and_name)
}

pub(super) fn build_live_reduced_name_handle_caches_from_handles(
    live_subgraphs: &[LiveReducedSubgraphHandle],
) -> (
    BTreeMap<String, Vec<LiveReducedSubgraphHandle>>,
    BTreeMap<String, BTreeMap<String, Vec<LiveReducedSubgraphHandle>>>,
) {
    let mut subgraphs_by_name = BTreeMap::<String, Vec<LiveReducedSubgraphHandle>>::new();
    let mut subgraphs_by_sheet_and_name =
        BTreeMap::<String, BTreeMap<String, Vec<LiveReducedSubgraphHandle>>>::new();

    for (_subgraph_seq, handle) in live_subgraphs.iter().enumerate() {
        let subgraph = handle.borrow();
        subgraph.insert_into_handle_name_caches(
            &mut subgraphs_by_name,
            &mut subgraphs_by_sheet_and_name,
            handle,
        );
    }

    (subgraphs_by_name, subgraphs_by_sheet_and_name)
}

pub(super) fn live_reduced_subgraphs_by_name(
    graph: &ReducedProjectNetGraph,
) -> std::borrow::Cow<'_, BTreeMap<String, Vec<LiveReducedSubgraphHandle>>> {
    // Manually built graphs may carry live handles without the cached
    // maps; build on demand for those (builder-built graphs hit cache).
    if graph.live_subgraphs_by_name.is_empty() && !graph.live_subgraphs.is_empty() {
        std::borrow::Cow::Owned(
            build_live_reduced_name_handle_caches_from_handles(&graph.live_subgraphs).0,
        )
    } else {
        std::borrow::Cow::Borrowed(&graph.live_subgraphs_by_name)
    }
}

pub(super) fn live_reduced_subgraphs_by_sheet_and_name(
    graph: &ReducedProjectNetGraph,
) -> std::borrow::Cow<
    '_, BTreeMap<String, BTreeMap<String, Vec<LiveReducedSubgraphHandle>>>,
> {
    if graph.live_subgraphs_by_sheet_and_name.is_empty() && !graph.live_subgraphs.is_empty() {
        std::borrow::Cow::Owned(
            build_live_reduced_name_handle_caches_from_handles(&graph.live_subgraphs).1,
        )
    } else {
        std::borrow::Cow::Borrowed(&graph.live_subgraphs_by_sheet_and_name)
    }
}

// Upstream parity: local bridge for same-name recache on the shared live subgraph owner. This
// still keys by reduced resolved names instead of full live `CONNECTION_SUBGRAPH` identity, but it
// keeps recache/update tied to the shared active graph object graph. Like KiCad's
// `recacheSubgraphName()`, this updates only the exact old-name/new-name buckets; prefix-only
// vector-bus aliases are initial lookup helpers, not maintained by this recache branch.
#[cfg(test)]
pub(super) fn recache_live_reduced_subgraph_name_from_handles(
    live_subgraphs: &[LiveReducedSubgraphHandle],
    subgraphs_by_name: &mut BTreeMap<String, Vec<usize>>,
    subgraphs_by_sheet_and_name: &mut BTreeMap<String, BTreeMap<String, Vec<usize>>>,
    subgraph_index: usize,
    old_name: &str,
) {
    if let Some(indexes) = subgraphs_by_name.get_mut(old_name) {
        indexes.retain(|index| *index != subgraph_index);
    }

    let sheet_path = live_subgraphs[subgraph_index]
        .borrow()
        .sheet_instance_path
        .clone();
    if let Some(indexes) = subgraphs_by_sheet_and_name
        .get_mut(sheet_path.as_str())
        .and_then(|by_name| by_name.get_mut(old_name))
    {
        indexes.retain(|index| *index != subgraph_index);
    }

    let subgraph = live_subgraphs[subgraph_index].borrow();
    let name = subgraph.cache_name();
    subgraphs_by_name
        .entry(name.clone())
        .or_default()
        .push(subgraph_index);
    subgraphs_by_sheet_and_name
        .entry(subgraph.sheet_instance_path.clone())
        .or_default()
        .entry(name)
        .or_default()
        .push(subgraph_index);
}

// Upstream parity: local bridge for handle-cache recache on the shared live subgraph owner. This
// mirrors `CONNECTION_GRAPH::recacheSubgraphName()` exact-bucket behavior; it intentionally does
// not update prefix-only vector-bus aliases after a rename.
pub(super) fn recache_live_reduced_subgraph_name_handle_cache_from_handles(
    subgraphs_by_name: &mut BTreeMap<String, Vec<LiveReducedSubgraphHandle>>,
    subgraphs_by_sheet_and_name: &mut BTreeMap<
        String,
        BTreeMap<String, Vec<LiveReducedSubgraphHandle>>,
    >,
    subgraph_handle: &LiveReducedSubgraphHandle,
    old_name: &str,
) {
    if let Some(handles) = subgraphs_by_name.get_mut(old_name) {
        handles.retain(|handle| !Rc::ptr_eq(handle, subgraph_handle));
    }

    let subgraph = subgraph_handle.borrow();
    if let Some(handles) = subgraphs_by_sheet_and_name
        .get_mut(subgraph.sheet_instance_path.as_str())
        .and_then(|by_name| by_name.get_mut(old_name))
    {
        handles.retain(|handle| !Rc::ptr_eq(handle, subgraph_handle));
    }

    let name = subgraph.cache_name();
    if !subgraphs_by_name.contains_key(name.as_str()) {
        subgraphs_by_name.insert(name.clone(), Vec::new());
    }
    subgraphs_by_name
        .get_mut(name.as_str())
        .expect("name bucket just ensured")
        .push(subgraph_handle.clone());
    if !subgraphs_by_sheet_and_name
        .get(subgraph.sheet_instance_path.as_str())
        .is_some_and(|by_name| by_name.contains_key(name.as_str()))
    {
        subgraphs_by_sheet_and_name
            .entry(subgraph.sheet_instance_path.clone())
            .or_default()
            .insert(name.clone(), Vec::new());
    }
    subgraphs_by_sheet_and_name
        .get_mut(subgraph.sheet_instance_path.as_str())
        .and_then(|by_name| by_name.get_mut(name.as_str()))
        .expect("sheet/name bucket just ensured")
        .push(subgraph_handle.clone());
}

// Upstream parity: local bridge for the hierarchy-chain portion of live graph propagation on the
// shared live subgraph owner. This still mutates reduced live carriers instead of full local
// `CONNECTION_SUBGRAPH` objects, but the active recursive graph build now walks shared subgraph
// handles and uses handle identity plus narrow live handle reads instead of cloning whole live
// subgraph wrappers for traversal.
pub(super) fn refresh_reduced_live_post_propagation_item_connections_on_handles(
    live_subgraphs: &[LiveReducedSubgraphHandle],
) {
    for handle in live_subgraphs {
        LiveReducedSubgraph::refresh_post_propagation_item_connections(handle);
    }
}

// Upstream parity: local bridge toward one shared live `propagateToNeighbors()` owner during
// graph build. This still runs on reduced live carriers instead of the final local
// `CONNECTION_SUBGRAPH` analogue, but it moves the active recursion, dirty-state, and stale-member
// replay onto shared subgraph handles rather than value-owned subgraphs. This is materially
// closer to upstream now that the recursive walk consumes one explicit dirty-handle subset before
// each pass and any in-pass mutation can immediately requeue the same live subgraph for another
// recursive visit without a whole-subgraph compatibility compare. Remaining divergence is the
// still-missing fuller local `CONNECTION_SUBGRAPH` / item-pointer topology.
// Upstream parity: reduced local bridge toward one live `propagateToNeighbors()` owner during
// graph build. This now follows KiCad's two-pass caller shape more closely by recursively
// traversing dirty live subgraphs with a shared stale-member bag per root before running the
// post-propagation multi-parent rename and item-update steps. This active graph-build path now
// runs on shared live subgraph handles. Hierarchy propagation consumes one explicit dirty-handle
// subset per recursive visit, while bus-link rematching stays in the final post-propagation pass.
// Remaining divergence is the still-missing fuller local `CONNECTION_SUBGRAPH` / item-pointer
// topology behind those handles.
#[cfg_attr(not(test), allow(dead_code))]
pub(super) fn refresh_reduced_live_graph_propagation(reduced_subgraphs: &mut [ReducedProjectSubgraphEntry]) {
    let _ = refresh_reduced_live_graph_propagation_with_handles(reduced_subgraphs);
}

pub(super) fn refresh_reduced_live_graph_propagation_with_handles(
    reduced_subgraphs: &mut [ReducedProjectSubgraphEntry],
) -> Vec<LiveReducedSubgraphHandle> {
    let live_subgraphs = build_live_reduced_subgraph_handles(reduced_subgraphs);
    LiveReducedSubgraph::run_dirty_roots(&live_subgraphs, false);
    LiveReducedSubgraph::run_dirty_roots(&live_subgraphs, true);

    LiveReducedSubgraph::refresh_multiple_bus_parent_names(&live_subgraphs);
    let component = live_subgraphs.clone();
    LiveReducedSubgraph::refresh_bus_link_members(&live_subgraphs, &component);
    refresh_reduced_live_post_propagation_item_connections_on_handles(&live_subgraphs);
    apply_live_reduced_driver_connections_from_handles(reduced_subgraphs, &live_subgraphs);
    live_subgraphs
}


// upstream: CONNECTION_GRAPH::Recalculate post-propagation netclass driver sweep
//   (checkNetclassDrivers) + NET_SETTINGS::AppendNetclassLabelAssignment /
//   GetEffectiveNetClass
// parity_status: partial
// local_kind: upstream-native
// divergence: assignments are recomputed into a local map instead of
//   persistent NET_SETTINGS storage with incremental change tracking; the
//   per-subgraph `class` string is a reduced projection of the assigned
//   effective class (upstream connections resolve it on demand); the
//   sweep map iteration order is simulated from reduced subgraph order
//   (upstream inserts in m_driver_subgraphs order), and cross-reference
//   pin nets resolve exact-sheet first, then first occurrence any-sheet
// local_only_reason: none
// replaced_by: none
// remove_when: none
pub(super) fn refresh_reduced_project_subgraph_classes_from_inputs(
    reduced_subgraphs: &mut [ReducedProjectSubgraphEntry],
    inputs: &ReducedProjectGraphInputs<'_>,
) {
    // Components/segments/junctions are schematic facts; reuse the
    // shared cached point inputs instead of a private per-call cache.
    // First-match indexes for the per-subgraph sheet/schematic
    // lookups below (or_insert keeps the find() first match).
    let mut sheet_path_index_by_instance: BTreeMap<String, usize> = BTreeMap::new();
    for (index, sheet_path) in inputs.sheet_paths.iter().enumerate() {
        sheet_path_index_by_instance
            .entry(sheet_path.instance_path.clone())
            .or_insert(index);
    }
    let mut schematic_index_by_path: BTreeMap<std::path::PathBuf, usize> = BTreeMap::new();
    for (index, schematic) in inputs.schematics.iter().enumerate() {
        schematic_index_by_path
            .entry(schematic.path.clone())
            .or_insert(index);
    }
    let net_settings = inputs
        .project
        .map(|settings| crate::net_settings::NetSettings::from_project_json(&settings.json))
        .unwrap_or_default();

    // upstream: CONNECTION_GRAPH::Recalculate builds
    //   m_net_name_to_subgraphs_map from m_driver_subgraphs (in subgraph
    //   order), clears the label assignments, then runs
    //   checkNetclassDrivers per map entry in unordered_map iteration
    //   order (upstream platform non-determinism, determinism.md #1,
    //   retired — ki2 sweeps in sorted driver-name order): collect every
    //   item's Netclass fields (NET_CLASS reads hit
    //   NET_SETTINGS' per-name effective-class cache, populated from the
    //   assignments appended so far), then append this net's assignments
    //   (incl. bus-member expansion). Append does not clear the cache,
    //   so a cache entry populated before its net's append stays stale
    //   patterns-only for later reads.
    // Cross-reference ${REF:NET_CLASS(pin)} sweep reads resolve through
    //   the referenced pin's net (any sheet); the pin->net map below is
    //   the reduced owner for that lookup (exact sheet first, then the
    //   first occurrence on any sheet).
    let mut pin_net_by_sheet: BTreeMap<(String, String, String), String> = BTreeMap::new();
    let mut pin_net_any_sheet: BTreeMap<(String, String), String> = BTreeMap::new();
    for subgraph in reduced_subgraphs.iter() {
        let driver_name =
            reduced_project_effective_driver_connection(subgraph).name.clone();
        if driver_name.is_empty() {
            continue;
        }
        for base_pin in &subgraph.base_pins {
            let (Some(reference), Some(number)) =
                (base_pin.reference.as_deref(), base_pin.number.as_deref())
            else {
                continue;
            };
            pin_net_by_sheet
                .entry((
                    subgraph.sheet_instance_path.clone(),
                    reference.to_ascii_uppercase(),
                    number.to_string(),
                ))
                .or_insert_with(|| driver_name.clone());
            pin_net_any_sheet
                .entry((reference.to_ascii_uppercase(), number.to_string()))
                .or_insert_with(|| driver_name.clone());
        }
    }

    struct NetclassSweepState {
        assignments: BTreeMap<String, BTreeSet<String>>,
        effective_cache: BTreeMap<String, String>,
    }
    let sweep_state = std::cell::RefCell::new(NetclassSweepState {
        assignments: BTreeMap::new(),
        effective_cache: BTreeMap::new(),
    });
    let read_effective_class =
        |state: &std::cell::RefCell<NetclassSweepState>,
         net_settings: &crate::net_settings::NetSettings,
         net_name: &str|
         -> String {
            let mut state = state.borrow_mut();
            if let Some(cached) = state.effective_cache.get(net_name) {
                return cached.clone();
            }
            let effective = net_settings
                .get_effective_net_class(net_name, &state.assignments)
                .name();
            state
                .effective_cache
                .insert(net_name.to_string(), effective.clone());
            effective
        };

    // Group driver-bearing subgraphs by driver name. Upstream runs the
    // checkNetclassDrivers sweep per m_net_name_to_subgraphs_map entry in
    // unordered_map iteration order — platform non-determinism
    // (determinism.md #1, retired); ki2 sweeps nets in deterministic
    // sorted driver-name (BTreeMap) order, keeping first-appearance
    // (reduced subgraph) order inside each net's subgraph list.
    let mut groups: BTreeMap<String, Vec<usize>> = BTreeMap::new();
    for (subgraph_index, subgraph) in reduced_subgraphs.iter().enumerate() {
        let driver_name =
            reduced_project_effective_driver_connection(subgraph).name.clone();
        if driver_name.is_empty() {
            continue;
        }
        groups.entry(driver_name).or_default().push(subgraph_index);
    }

    let mut collected_netclasses: Vec<BTreeSet<String>> =
        vec![BTreeSet::new(); reduced_subgraphs.len()];
    for (driver_name, group_indexes) in &groups {
        let mut group_netclasses: BTreeSet<String> = BTreeSet::new();
        for &subgraph_index in group_indexes {
            let subgraph = &reduced_subgraphs[subgraph_index];
        let Some(&sheet_path_index) =
            sheet_path_index_by_instance.get(&subgraph.sheet_instance_path)
        else {
            continue;
        };
        let sheet_path = &inputs.sheet_paths[sheet_path_index];
        let Some(&schematic_index) = schematic_index_by_path.get(&sheet_path.schematic_path)
        else {
            continue;
        };
        let schematic = &inputs.schematics[schematic_index];

        let cached_facts = cached_schematic_facts(schematic, Some(sheet_path));
        let has_netclass_fields = cached_facts.has_netclass_fields;
        let rule_area_cache = &cached_facts.rule_area_cache;
        // upstream: sweep-time NET_CLASS reads hit the sweep-state
        //   effective-class cache — direct reads for this net (the
        //   loader gates the root-sheet lookup), cross-reference reads
        //   for the referenced pin's net on any sheet.
        let subgraph_sheet = subgraph.sheet_instance_path.clone();
        let sweep_driver_name = driver_name.clone();
        let net_class_resolver = |nested: &str| -> Option<String> {
            if nested.eq_ignore_ascii_case("NET_CLASS") {
                return Some(read_effective_class(
                    &sweep_state,
                    &net_settings,
                    &sweep_driver_name,
                ));
            }
            let (reference, field) = nested.rsplit_once(':')?;
            let (kind, pin_number) =
                crate::loader::parse_symbol_pin_text_var(field)?;
            if kind != crate::loader::SymbolPinTextVarKind::NetClass {
                return None;
            }
            let reference_key = reference.to_ascii_uppercase();
            let target_net = pin_net_by_sheet
                .get(&(subgraph_sheet.clone(), reference_key.clone(), pin_number.to_string()))
                .or_else(|| {
                    pin_net_any_sheet.get(&(reference_key, pin_number.to_string()))
                })?;
            Some(read_effective_class(
                &sweep_state,
                &net_settings,
                target_net,
            ))
        };

        // upstream: CONNECTION_GRAPH::Recalculate netclass sweep
        //   (checkNetclassDrivers): for every item of every subgraph,
        //   GetNetclassesForDriver(item) — the item's rule-area cache
        //   directives plus its direct canonical "Netclass" child fields.
        let mut netclasses = BTreeSet::new();
        if has_netclass_fields {
            for item_index in subgraph.source_items.keys().copied().collect::<Vec<_>>() {
                match schematic.screen.items.get(item_index) {
                    Some(SchItem::Label(label)) => {
                        if label.kind == crate::model::LabelKind::Directive {
                            netclasses.extend(reduced_directive_netclass_values(
                                inputs,
                                sheet_path,
                                label,
                                Some(&net_class_resolver),
                            ));
                        } else {
                            netclasses.extend(
                                crate::loader::resolved_label_text_property_values_with_net_class(
                                    inputs.schematics,
                                    inputs.sheet_paths,
                                    sheet_path,
                                    inputs.project,
                                    inputs.current_variant,
                                    label,
                                    "Netclass",
                                    &net_class_resolver,
                                ),
                            );
                        }
                    }
                    // upstream: SCH_SYMBOL itself never enters
                    //   CONNECTION_GRAPH::m_items (updateSymbolConnectivity
                    //   emplaces only its SCH_PIN children), so a symbol's
                    //   own Netclass field is never read by
                    //   GetNetclassesForDriver. Verified against kicad-cli:
                    //   a symbol Netclass field leaves the net class Default.
                    Some(SchItem::Symbol(_)) => {}
                    // upstream: SCH_SHEET itself also never enters m_items
                    //   (updateItemConnectivity emplaces only its
                    //   SCH_SHEET_PIN children), so sheet child fields are
                    //   likewise never read by GetNetclassesForDriver. The
                    //   sheet item's rule-area cache is still read directly
                    //   by getSheetComponentClasses (component classes).
                    Some(SchItem::Sheet(_)) => {}
                    _ => {}
                }

                for rule_area_index in rule_area_cache.rule_areas_for_item(item_index) {
                    for directive_index in
                        rule_area_cache.directives_for_rule_area(rule_area_index)
                    {
                        if let Some(SchItem::Label(label)) =
                            schematic.screen.items.get(*directive_index)
                        {
                            netclasses.extend(reduced_directive_netclass_values(
                                inputs,
                                sheet_path,
                                label,
                                Some(&net_class_resolver),
                            ));
                        }
                    }
                }
            }
        }
            group_netclasses.extend(netclasses.iter().cloned());
            collected_netclasses[subgraph_index] = netclasses;
        }

        // upstream: AppendNetclassLabelAssignment for this net (incl.
        //   bus-member expansion) happens after collecting all of the
        //   net's subgraphs; appending does not clear the effective
        //   cache, so entries populated by this net's own token reads
        //   (or earlier nets' cross-reference reads) stay stale.
        {
            let mut state = sweep_state.borrow_mut();
            for &subgraph_index in group_indexes {
                let driver_connection = reduced_project_effective_driver_connection(
                    &reduced_subgraphs[subgraph_index],
                );
                if !reduced_connection_is_bus(driver_connection.connection_type) {
                    continue;
                }
                for member in &driver_connection.members {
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
                        state
                            .assignments
                            .entry(name)
                            .or_default()
                            .extend(group_netclasses.iter().cloned());
                    }
                }
            }
            state
                .assignments
                .entry(driver_name.clone())
                .or_default()
                .extend(group_netclasses);
        }
    }

    // upstream: SCH_CONNECTION::GetEffectiveNetClass() per connection —
    //   the sweep cache entry when populated, otherwise computed from
    //   the final assignments. The reduced `class` projection is that
    //   effective name; driverless (implicit bus-member) subgraphs keep
    //   it empty, matching the net-map rule that such entries carry no
    //   class.
    for (subgraph_index, subgraph) in reduced_subgraphs.iter_mut().enumerate() {
        subgraph.netclasses = std::mem::take(&mut collected_netclasses[subgraph_index]);
        let driver_name =
            reduced_project_effective_driver_connection(subgraph).name.clone();
        subgraph.class = if driver_name.is_empty() {
            String::new()
        } else {
            read_effective_class(&sweep_state, &net_settings, &driver_name)
        };
    }
}

// upstream: CONNECTION_GRAPH::Recalculate recache stage after live subgraph mutation or none
// parity_status: partial
// local_kind: local-only-transitional
// divergence: rebuilds reduced identity-key maps from projected reduced subgraphs instead of
// recaching KiCad's live item/subgraph pointer tables directly
// local_only_reason: current project graph still serves reduced identity-key lookups to callers
// that have not moved onto full live item ownership
// replaced_by: graph-owned live item/subgraph lookup tables keyed by fuller `SCH_ITEM` /
// `SCH_CONNECTION` analogues
// remove_when: symbol/point/label/no-connect/sheet-pin queries resolve directly from live owners
pub(super) fn rebuild_reduced_project_identity_caches(
    reduced_subgraphs: &[ReducedProjectSubgraphEntry],
) -> (
    BTreeMap<String, BTreeMap<Option<String>, BTreeMap<PointKey, BTreeMap<Option<String>, BTreeMap<Option<String>, usize>>>>>,
    BTreeMap<String, BTreeMap<Option<String>, BTreeMap<PointKey, BTreeMap<Option<String>, usize>>>>,
    BTreeMap<String, BTreeMap<PointKey, usize>>,
    BTreeMap<String, BTreeMap<PointKey, BTreeMap<u8, usize>>>,
    BTreeMap<String, BTreeMap<PointKey, usize>>,
    BTreeMap<String, BTreeMap<PointKey, BTreeMap<Option<String>, usize>>>,
) {
    let mut pin_subgraph_identities: BTreeMap<
        String,
        BTreeMap<
            Option<String>,
            BTreeMap<PointKey, BTreeMap<Option<String>, BTreeMap<Option<String>, usize>>>,
        >,
    > = BTreeMap::new();
    let mut pin_subgraph_identities_by_location: BTreeMap<
        String,
        BTreeMap<Option<String>, BTreeMap<PointKey, BTreeMap<Option<String>, usize>>>,
    > = BTreeMap::new();
    let mut point_subgraph_identities: BTreeMap<String, BTreeMap<PointKey, usize>> =
        BTreeMap::new();
    let mut label_subgraph_identities: BTreeMap<String, BTreeMap<PointKey, BTreeMap<u8, usize>>> =
        BTreeMap::new();
    let mut no_connect_subgraph_identities: BTreeMap<String, BTreeMap<PointKey, usize>> =
        BTreeMap::new();
    let mut sheet_pin_subgraph_identities: BTreeMap<
        String,
        BTreeMap<PointKey, BTreeMap<Option<String>, usize>>,
    > = BTreeMap::new();

    for (index, subgraph) in reduced_subgraphs.iter().enumerate() {
        // Sheet buckets are ensured once per subgraph (probed with
        // borrowed keys) instead of cloning the sheet path into an
        // entry key per pin/point/label; pin outer levels (sheet,
        // then symbol uuid) are likewise probed per pin, with
        // clones only on bucket creation. Innermost inserts keep
        // their former overwrite semantics.
        for base_pin in &subgraph.base_pins {
            if !pin_subgraph_identities
                .contains_key(base_pin.key.sheet_instance_path.as_str())
            {
                pin_subgraph_identities.insert(
                    base_pin.key.sheet_instance_path.clone(),
                    BTreeMap::new(),
                );
            }
            let by_uuid = pin_subgraph_identities
                .get_mut(base_pin.key.sheet_instance_path.as_str())
                .expect("pin identity sheet bucket just ensured");
            if !by_uuid.contains_key(&base_pin.key.symbol_uuid) {
                by_uuid.insert(base_pin.key.symbol_uuid.clone(), BTreeMap::new());
            }
            let by_at = by_uuid
                .get_mut(&base_pin.key.symbol_uuid)
                .expect("pin identity uuid bucket just ensured");
            by_at
                .entry(base_pin.key.at)
                .or_default()
                .entry(base_pin.key.name.clone())
                .or_default()
                .insert(base_pin.key.number.clone(), index);

            if !pin_subgraph_identities_by_location
                .contains_key(base_pin.key.sheet_instance_path.as_str())
            {
                pin_subgraph_identities_by_location.insert(
                    base_pin.key.sheet_instance_path.clone(),
                    BTreeMap::new(),
                );
            }
            let by_uuid = pin_subgraph_identities_by_location
                .get_mut(base_pin.key.sheet_instance_path.as_str())
                .expect("pin-by-location sheet bucket just ensured");
            if !by_uuid.contains_key(&base_pin.key.symbol_uuid) {
                by_uuid.insert(base_pin.key.symbol_uuid.clone(), BTreeMap::new());
            }
            let by_at = by_uuid
                .get_mut(&base_pin.key.symbol_uuid)
                .expect("pin-by-location uuid bucket just ensured");
            by_at
                .entry(base_pin.key.at)
                .or_default()
                .insert(base_pin.key.number.clone(), index);
        }

        if !point_subgraph_identities
            .contains_key(subgraph.sheet_instance_path.as_str())
        {
            point_subgraph_identities.insert(
                subgraph.sheet_instance_path.clone(),
                BTreeMap::new(),
            );
        }
        let point_map = point_subgraph_identities
            .get_mut(subgraph.sheet_instance_path.as_str())
            .expect("point sheet bucket just ensured");
        for point in &subgraph.points {
            point_map.insert(*point, index);
        }

        if !label_subgraph_identities
            .contains_key(subgraph.sheet_instance_path.as_str())
        {
            label_subgraph_identities.insert(
                subgraph.sheet_instance_path.clone(),
                BTreeMap::new(),
            );
        }
        let label_map = label_subgraph_identities
            .get_mut(subgraph.sheet_instance_path.as_str())
            .expect("label sheet bucket just ensured");
        for label in &subgraph.label_links {
            label_map
                .entry(label.at)
                .or_default()
                .insert(reduced_label_kind_sort_key(label.kind), index);
        }

        if !no_connect_subgraph_identities
            .contains_key(subgraph.sheet_instance_path.as_str())
        {
            no_connect_subgraph_identities.insert(
                subgraph.sheet_instance_path.clone(),
                BTreeMap::new(),
            );
        }
        let no_connect_map = no_connect_subgraph_identities
            .get_mut(subgraph.sheet_instance_path.as_str())
            .expect("no-connect sheet bucket just ensured");
        for point in &subgraph.no_connect_points {
            no_connect_map.insert(point.at, index);
        }

        if !sheet_pin_subgraph_identities
            .contains_key(subgraph.sheet_instance_path.as_str())
        {
            sheet_pin_subgraph_identities.insert(
                subgraph.sheet_instance_path.clone(),
                BTreeMap::new(),
            );
        }
        let sheet_pin_map = sheet_pin_subgraph_identities
            .get_mut(subgraph.sheet_instance_path.as_str())
            .expect("sheet-pin sheet bucket just ensured");
        for pin in &subgraph.hier_sheet_pins {
            sheet_pin_map
                .entry(pin.at)
                .or_default()
                .insert(pin.child_sheet_uuid.clone(), index);
        }
    }

    (
        pin_subgraph_identities,
        pin_subgraph_identities_by_location,
        point_subgraph_identities,
        label_subgraph_identities,
        no_connect_subgraph_identities,
        sheet_pin_subgraph_identities,
    )
}

// Upstream parity: reduced local analogue for the global-secondary-driver promotion branch in
// `CONNECTION_GRAPH::Recalculate()` immediately before `propagateToNeighbors()`. This still stops
// short of pointer-owned driver/item mutation, but it now mutates the shared live subgraph owner
// instead of promoting disconnected candidates on reduced snapshots before the live graph runs.
// Remaining divergence is the still-missing pointer-owned driver/item mutation on the promoted
// subgraph itself.
// Upstream parity: reduced local analogue for the shared graph-name recache KiCad performs through
// `recacheSubgraphName()` plus later netcode assignment. This is not a 1:1 cache owner because
// the Rust tree still rebuilds reduced lookup maps from snapshots instead of mutating live graph
// maps as names change, but it keeps the final shared `(name, sheet+name)` indexes and first-seen
// net codes aligned with the post-propagation reduced subgraph names instead of stale pre-rename
// values. Outward reduced `resolved_connection` state is now re-derived from the required reduced
// `driver_connection` owner through the reduced subgraph owner itself during this cache rebuild
// instead of assigning both in parallel, and production cache/code assignment now also reads the
// reduced subgraph name from that same owner instead of treating `subgraph.name` as a second
// source of truth. Remaining divergence is the still-missing live cache mutation on real subgraph
// objects.
pub(super) fn rebuild_reduced_project_graph_name_caches(
    reduced_subgraphs: &mut [ReducedProjectSubgraphEntry],
) -> (
    BTreeMap<String, Vec<usize>>,
    BTreeMap<String, BTreeMap<String, Vec<usize>>>,
) {
    let mut net_codes = BTreeMap::<String, usize>::new();
    let mut subgraphs_by_name = BTreeMap::<String, Vec<usize>>::new();
    let mut subgraphs_by_sheet_and_name = BTreeMap::<String, BTreeMap<String, Vec<usize>>>::new();

    for (index, subgraph) in reduced_subgraphs.iter_mut().enumerate() {
        let owner_name = reduced_project_effective_driver_connection(subgraph)
            .name
            .clone();

        if !owner_name.is_empty() {
            let code = match net_codes.get(owner_name.as_str()) {
                Some(&code) => code,
                None => {
                    let code = net_codes.len() + 1;
                    net_codes.insert(owner_name.clone(), code);
                    code
                }
            };
            subgraph.code = code;
            assign_reduced_connection_net_codes(
                reduced_project_effective_driver_connection_mut(subgraph),
                &mut net_codes,
            );
            subgraph.driver_connection =
                reduced_project_effective_driver_connection(subgraph).clone();
            subgraph.sync_boundary_state_from_driver_owner();

            for link in &mut subgraph.label_links {
                assign_reduced_connection_net_codes(&mut link.connection, &mut net_codes);
            }

            for pin in &mut subgraph.hier_sheet_pins {
                assign_reduced_connection_net_codes(&mut pin.connection, &mut net_codes);
            }

            for port in &mut subgraph.hier_ports {
                assign_reduced_connection_net_codes(&mut port.connection, &mut net_codes);
            }

            for base_pin in &mut subgraph.base_pins {
                assign_reduced_connection_net_codes(&mut base_pin.connection, &mut net_codes);
                assign_reduced_connection_net_codes(
                    &mut base_pin.driver_connection,
                    &mut net_codes,
                );
            }

            for driver in &mut subgraph.drivers {
                assign_reduced_connection_net_codes(&mut driver.connection, &mut net_codes);
            }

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
        } else {
            subgraph.name.clear();
            subgraph.code = 0;
        }
    }

    (subgraphs_by_name, subgraphs_by_sheet_and_name)
}


impl PartialEq for LiveReducedLabelLink {
    fn eq(&self, other: &Self) -> bool {
        self.schematic_path == other.schematic_path
            && self.source_item_index == other.source_item_index
            && self.label_uuid == other.label_uuid
            && self.at == other.at
            && self.kind == other.kind
            && self.dangling == other.dangling
            && self.non_endpoint_wire_segment_count == other.non_endpoint_wire_segment_count
            && self.shown_text_local_name == other.shown_text_local_name
            && live_connection_snapshot_eq(&self.connection, &other.connection)
            && live_connection_snapshot_eq(&self.driver_connection, &other.driver_connection)
            && live_optional_driver_snapshot_eq(&self.driver, &other.driver)
    }
}

// Upstream parity: reduced local analogue for `assignNewNetCode()` / `assignNetCodesToBus()`.
// This is not a 1:1 live `SCH_CONNECTION` mutation because the Rust tree still assigns onto
// reduced snapshot connections after propagation settles, but it moves netcode ownership onto the
// shared reduced connection objects and their non-bus bus members instead of keeping it only on
// detached whole-net entries. Bus members are walked in KiCad's queue order rather than recursive
// depth-first order so first-seen net-code assignment matches `assignNetCodesToBus()`. Remaining
// divergence is the still-missing in-place live clone/update timing on real connection objects
// during propagation.
pub(super) fn assign_reduced_connection_net_codes(
    connection: &mut ReducedProjectConnection,
    net_codes: &mut BTreeMap<String, usize>,
) {
    if !connection.name.is_empty() {
        connection.net_code = match net_codes.get(connection.name.as_str()) {
            Some(&code) => code,
            None => {
                let code = net_codes.len() + 1;
                net_codes.insert(connection.name.clone(), code);
                code
            }
        };
    } else {
        connection.net_code = 0;
    }

    assign_reduced_bus_member_net_codes(&mut connection.members, net_codes);
}

pub(super) fn assign_reduced_bus_member_net_codes(
    members: &mut [ReducedBusMember],
    net_codes: &mut BTreeMap<String, usize>,
) {
    fn member_at_path_mut<'a>(
        members: &'a mut [ReducedBusMember],
        path: &[usize],
    ) -> Option<&'a mut ReducedBusMember> {
        let (index, rest) = path.split_first()?;
        let member = members.get_mut(*index)?;

        if rest.is_empty() {
            Some(member)
        } else {
            member_at_path_mut(&mut member.members, rest)
        }
    }

    let mut queue = (0..members.len())
        .map(|index| vec![index])
        .collect::<Vec<_>>();
    let mut cursor = 0;

    while cursor < queue.len() {
        let path = queue[cursor].clone();
        cursor += 1;
        let Some(member) = member_at_path_mut(members, &path) else {
            continue;
        };

        if member.kind == ReducedBusMemberKind::Bus {
            member.net_code = 0;
            for index in 0..member.members.len() {
                let mut child_path = path.clone();
                child_path.push(index);
                queue.push(child_path);
            }
        } else if !member.full_local_name.is_empty() {
            member.net_code = match net_codes.get(member.full_local_name.as_str()) {
                Some(&code) => code,
                None => {
                    let code = net_codes.len() + 1;
                    net_codes.insert(member.full_local_name.clone(), code);
                    code
                }
            };
        } else {
            member.net_code = 0;
        }
    }
}

// Upstream parity: reduced instance-path depth helper for hierarchical
// subgraph ownership comparisons; upstream derives the same depth from live
// `SCH_SHEET_PATH` size rather than a parsed instance-path string.
pub(super) fn reduced_sheet_path_depth(sheet_instance_path: &str) -> usize {
    if sheet_instance_path.is_empty() {
        0
    } else {
        sheet_instance_path
            .split('/')
            .filter(|segment| !segment.is_empty())
            .count()
    }
}

// upstream: CONNECTION_GRAPH::buildConnectionGraph() layered subgraph
//   synthesis (updateItemConnectivity layered point copies + buildItemSubGraphs
//   grouping + processSubGraphs bus linking + the Absorb() survivor merge-back)
// parity_status: partial
// local_kind: local-only-transitional
// divergence: synthesizes layered ConnectionComponents from the occurrence
//   point snapshot instead of live CONNECTION_SUBGRAPH objects; bus entries
//   link to their bus via the occurrence's connected_bus_items map
//   (m_connected_bus_item) rather than live item state; unresolved
//   "${...}" driver names still gate the survivor merge-back
// local_only_reason: layered component synthesis remains the reduced carrier
//   until the LiveReducedSubgraph owner consumes the merge output directly
// replaced_by: live CONNECTION_SUBGRAPH construction in buildConnectionGraph
// remove_when: the project net graph builds LiveReducedSubgraph handles
//   straight from merge_inputs_from_cache output
fn synthesize_layered_connection_components(
    occurrence: &ConnectedItemsForOccurrence,
    schematic: &Schematic,
    sheet_path: &crate::loader::LoadedSheetPath,
    point_snapshot: Option<&BTreeMap<PointKey, ConnectionPointSnapshot>>,
    segments: Option<(&[[[f64; 2]; 2]], &[[[f64; 2]; 2]])>,
    merged_adapter: &[MergeSubgraph],
) -> Vec<ConnectionComponent> {
    let universe: BTreeSet<usize> = occurrence
    .item_order
    .iter()
    .map(|id| id.screen_item_index())
    .collect();
    let live_codes: BTreeSet<i32> = merged_adapter
            .iter()
            .filter(|sg| !sg.absorbed)
            .map(|sg| sg.code)
            .collect();
    let mut code_parent: BTreeMap<i32, i32> =
            live_codes.iter().map(|c| (*c, *c)).collect();
    fn find_code(map: &mut BTreeMap<i32, i32>, x: i32) -> i32 {
            let p = *map.get(&x).unwrap_or(&x);
            if p == x {
                x
            } else {
                let r = find_code(map, p);
                map.insert(x, r);
                r
            }
    }
    for sg in merged_adapter {
            if sg.absorbed {
                continue;
            }
            for links in sg.bus_neighbors.values().chain(sg.bus_parents.values()) {
                for other in links {
                    if !live_codes.contains(other) {
                        continue;
                    }
                    let ra = find_code(&mut code_parent, sg.code);
                    let rb = find_code(&mut code_parent, *other);
                    if ra != rb {
                        code_parent.insert(rb, ra);
                    }
                }
            }
    }
    let mut linked_by_root: BTreeMap<i32, BTreeSet<ConnectionItemIdentity>> = BTreeMap::new();
    for sg in merged_adapter {
            if sg.absorbed {
                continue;
            }
            let root = find_code(&mut code_parent, sg.code);
            linked_by_root
                .entry(root)
                .or_default()
                .extend(sg.items.iter().copied());
    }
    let linked_identities: Vec<BTreeSet<ConnectionItemIdentity>> = linked_by_root
            .into_values()
            .filter(|items| {
                items
                    .iter()
                    .any(|id| universe.contains(&id.screen_item_index()))
            })
            .collect();
    // Level C: layered synthesis from the occurrence snapshot.
    // Downstream bus derivation expects layered (split) components,
    // so split each bus-linked group's members by bus/wire layer
    // exactly as the DSU split does, then gate against the split
    // DSU constituents' parent partitions.
    let owned_snapshot;
    let snapshot = match point_snapshot {
            Some(snapshot) => snapshot,
            None => {
                owned_snapshot =
                    collect_connection_points_for_sheet(schematic, Some(sheet_path));
                &owned_snapshot
            }
    };
    let owned_segments;
    let (wire_segments, bus_segments) = match segments {
            Some((wire_segments, bus_segments)) => (wire_segments, bus_segments),
            None => {
                owned_segments = collect_reduced_wire_bus_segments(schematic);
                (&owned_segments.0[..], &owned_segments.1[..])
            }
    };
    let mut identity_group: BTreeMap<ConnectionItemIdentity, usize> = BTreeMap::new();
    for (gi, items) in linked_identities.iter().enumerate() {
            for item in items {
                identity_group.insert(*item, gi);
            }
    }
    // Layered components are connectivity components over member
    // copies (identity x layer): copies sharing a layered point are
    // unioned, as are copies joined by a cache edge within the layer.
    // This mirrors the DSU split's segment/point grouping while
    // sourcing membership from the cache snapshot.
    let mut uf: BTreeMap<
            (ConnectionItemIdentity, bool),
            (ConnectionItemIdentity, bool),
    > = BTreeMap::new();
    fn find_copy(
            uf: &mut BTreeMap<(ConnectionItemIdentity, bool), (ConnectionItemIdentity, bool)>,
            x: (ConnectionItemIdentity, bool),
    ) -> (ConnectionItemIdentity, bool) {
            let parent = *uf.get(&x).unwrap_or(&x);
            if parent == x {
                x
            } else {
                let root = find_copy(uf, parent);
                uf.insert(x, root);
                root
            }
    }
    let mut node_members: BTreeMap<(ConnectionItemIdentity, bool), Vec<ConnectionMember>> =
            BTreeMap::new();
    let mut node_anchor: BTreeMap<(ConnectionItemIdentity, bool), [f64; 2]> = BTreeMap::new();
    for point in snapshot.values() {
            let hits_wire = wire_segments
                .iter()
                .any(|s| point_on_kicad_segment(point.at, s[0], s[1]));
            let hits_bus = bus_segments
                .iter()
                .any(|s| point_on_kicad_segment(point.at, s[0], s[1]));
            let mut copies: Vec<(bool, Vec<ConnectionMember>)> = Vec::new();
            if hits_wire && hits_bus {
                let mut bus_copy: Vec<ConnectionMember> = Vec::new();
                let mut wire_copy: Vec<ConnectionMember> = Vec::new();
                for member in &point.members {
                    match member.kind {
                        ConnectionMemberKind::Bus | ConnectionMemberKind::BusEntry => {
                            bus_copy.push(member.clone());
                        }
                        ConnectionMemberKind::Junction => {
                            bus_copy.push(member.clone());
                            wire_copy.push(member.clone());
                        }
                        _ => wire_copy.push(member.clone()),
                    }
                }
                if !wire_copy.is_empty() {
                    copies.push((false, wire_copy));
                }
                if !bus_copy.is_empty() {
                    copies.push((true, bus_copy));
                }
            } else {
                copies.push((hits_bus && !hits_wire, point.members.clone()));
            }
            for (is_bus_layer, members) in copies {
                // Mirror upstream's per-point pairwise loop: copies at
                // a point union only when both-direction propagation
                // and bus_connection_ok pass (a bus entry at a point
                // with a bus does not pairing-connect to non-bus items;
                // its bus link comes from the m_connected_bus_item
                // union below instead).
                let mut point_nodes: Vec<((ConnectionItemIdentity, bool), &ConnectionMember)> =
                    Vec::new();
                for member in &members {
                    if !identity_group.contains_key(&member.source_item) {
                        continue;
                    }
                    let node = (member.source_item, is_bus_layer);
                    uf.entry(node).or_insert(node);
                    node_anchor.entry(node).or_insert(point.at);
                    node_members.entry(node).or_default().push(member.clone());
                    point_nodes.push((node, member));
                }
                for i in 0..point_nodes.len() {
                    for j in (i + 1)..point_nodes.len() {
                        let (left_node, left) = point_nodes[i];
                        let (right_node, right) = point_nodes[j];
                        if left.source_item == right.source_item {
                            continue;
                        }
                        let bus_connection_ok = !(left.kind == ConnectionMemberKind::BusEntry
                            && hits_bus
                            && right.kind != ConnectionMemberKind::Bus)
                            && !(right.kind == ConnectionMemberKind::BusEntry
                                && hits_bus
                                && left.kind != ConnectionMemberKind::Bus);
                        if !bus_connection_ok
                            || !connection_member_propagates_to(left, right, hits_bus)
                            || !connection_member_propagates_to(right, left, hits_bus)
                        {
                            continue;
                        }
                        let ra = find_copy(&mut uf, left_node);
                        let rb = find_copy(&mut uf, right_node);
                        if ra != rb {
                            uf.insert(rb, ra);
                        }
                    }
                }
            }
    }
    for (a, neighbors) in &occurrence.by_item {
            for b in neighbors {
                for layer in [false, true] {
                    let na = (*a, layer);
                    let nb = (*b, layer);
                    if uf.contains_key(&na) && uf.contains_key(&nb) {
                        let ra = find_copy(&mut uf, na);
                        let rb = find_copy(&mut uf, nb);
                        if ra != rb {
                            uf.insert(rb, ra);
                        }
                    }
                }
            }
    }
    // Bus entries landing at a bus segment midpoint have no cache
    // edge to the bus item (the bus link is m_connected_bus_item,
    // not a ConnectedItems edge); union bus-layer copies along the
    // occurrence's connected_bus_items map, mirroring the
    // m_connected_bus_item links updateItemConnectivity() records.
    for (entry_item, bus_item) in &occurrence.connected_bus_items {
            let entry_node = (*entry_item, true);
            if !uf.contains_key(&entry_node) {
                continue;
            }
            let bus_node = (*bus_item, true);
            if uf.contains_key(&bus_node) {
                let ra = find_copy(&mut uf, entry_node);
                let rb = find_copy(&mut uf, bus_node);
                if ra != rb {
                    uf.insert(rb, ra);
                }
            }
    }
    let mut layered: BTreeMap<(ConnectionItemIdentity, bool), ConnectionComponent> =
            BTreeMap::new();
    for (node, members) in &node_members {
            let root = find_copy(&mut uf, *node);
            // Preserve first-encounter anchor/member order by iterating
            // nodes in BTreeMap order within each root via node_anchor.
            let _ = root;
            let _ = node_anchor.get(node);
            let entry = layered.entry(root).or_insert_with(|| ConnectionComponent {
                anchor: node_anchor[node],
                members: Vec::new(),
                source_items: BTreeMap::new(),
            });
            for member in members {
                entry
                    .source_items
                    .entry(member.source_item.screen_item_index())
                    .or_default()
                    .insert(member.kind);
                entry.members.push(member.clone());
            }
    }
    // True absorptions (survivor + absorbed_by) are single upstream
    // subgraphs; layered synthesis above splits them by layer, so
    // merge layered components back together per survivor when an
    // absorption actually occurred. Bus-neighbor-linked (non-
    // absorbed) groups stay layered. Gate then compares against
    // the adapter survivor parent partition instead of DSU splits.
    let absorbed_by_code: BTreeMap<i32, i32> = merged_adapter
        .iter()
        .filter_map(|sg| sg.absorbed_by.map(|root| (sg.code, root)))
        .collect();
    let resolve_root = |mut code: i32| {
        while let Some(parent) = absorbed_by_code.get(&code).copied() {
            code = parent;
        }
        code
    };
    let (survivor_by_identity, absorbed_survivors): (
        BTreeMap<ConnectionItemIdentity, i32>,
        BTreeSet<i32>,
    ) = (
        merged_adapter
            .iter()
            .flat_map(|sg| {
                let root = resolve_root(sg.code);
                sg.items.iter().map(move |item| (*item, root))
            })
            .collect(),
        merged_adapter
            .iter()
            .filter(|sg| sg.absorbed)
            .map(|sg| resolve_root(sg.code))
            .collect(),
    );
    let layered: BTreeMap<(ConnectionItemIdentity, usize), ConnectionComponent> =
        if absorbed_survivors.is_empty() {
            layered
                .into_iter()
                .enumerate()
                .map(|(index, ((identity, _layer), component))| {
                    ((identity, index), component)
                })
                .collect()
        } else {
            let mut merged_layered: BTreeMap<
                (i32, usize),
                ConnectionComponent,
            > = BTreeMap::new();
            let mut survivor_component_counts: BTreeMap<i32, usize> =
                BTreeMap::new();
            let mut fallback_index = 0usize;
            for (root_node, component) in layered {
                // Bus-layer components carry bus-entry copies
                // from many survivor groups; determine the
                // survivor from substantive members first.
                let survivor = component
                    .members
                    .iter()
                    .filter(|m| {
                        !matches!(
                            m.kind,
                            ConnectionMemberKind::BusEntry
                                | ConnectionMemberKind::Junction
                        )
                    })
                    .find_map(|m| survivor_by_identity.get(&m.source_item).copied())
                    .or_else(|| {
                        component.members.iter().find_map(|m| {
                            survivor_by_identity.get(&m.source_item).copied()
                        })
                    });
                let key = match survivor {
                    Some(code) if absorbed_survivors.contains(&code) => {
                        *survivor_component_counts.entry(code).or_insert(0) += 1;
                        (code, 0usize)
                    }
                    _ => {
                        fallback_index += 1;
                        (
                            i32::MIN + root_node.0.screen_item_index() as i32,
                            fallback_index,
                        )
                    }
                };
                let entry =
                    merged_layered.entry(key).or_insert_with(|| ConnectionComponent {
                        anchor: component.anchor,
                        members: Vec::new(),
                        source_items: BTreeMap::new(),
                    });
                for (parent, kinds) in &component.source_items {
                    entry
                        .source_items
                        .entry(*parent)
                        .or_default()
                        .extend(kinds.iter().copied());
                }
                for member in component.members {
                    if !entry.members.iter().any(|existing| {
                        existing.source_item == member.source_item
                            && existing.kind == member.kind
                            && points_equal(existing.at, member.at)
                    }) {
                        entry.members.push(member);
                    }
                }
            }
            merged_layered
                .into_iter()
                .enumerate()
                .map(|(index, (_, component))| {
                    (
                        (
                            component
                                .members
                                .first()
                                .map(|m| m.source_item)
                                .unwrap_or(ConnectionItemIdentity::ScreenItem {
                                    screen_item_index: 0,
                                }),
                            index,
                        ),
                        component,
                    )
                })
                .collect()
            };
    layered.into_values().collect()
}


// upstream: CONNECTION_GRAPH::buildItemSubGraphs() + processSubGraphs() — the
//   per-occurrence component source for production subgraph construction
// parity_status: partial
// local_kind: upstream-native
// divergence: layered components are synthesized from the occurrence
//   snapshot members and cache edges (level C), split by bus/wire layer
//   at shared points (see synthesize_layered_connection_components); the
//   DSU oracle lives on in src/connectivity/tests/dsu_oracle.rs for
//   differential tests. Same-name absorption happens on the live subgraph
//   merge output (merge_inputs_from_cache above), not on a downstream
//   reduced pass.
// local_only_reason: none
// replaced_by: none
// remove_when: none
pub(super) fn build_occurrence_connection_components(
    occurrence: &ConnectedItemsForOccurrence,
    schematic: &Schematic,
    sheet_path: &crate::loader::LoadedSheetPath,
    point_snapshot: Option<&BTreeMap<PointKey, ConnectionPointSnapshot>>,
    segments: Option<(&[[[f64; 2]; 2]], &[[[f64; 2]; 2]])>,
    graph_inputs: &ReducedProjectGraphInputs<'_>,
) -> (Vec<ConnectionComponent>, Vec<MergeSubgraph>) {
    let is_driver = |item: &ConnectionItemIdentity| {
        matches!(
            item,
            ConnectionItemIdentity::SymbolPin { .. } | ConnectionItemIdentity::SheetPin { .. }
        ) || matches!(item, ConnectionItemIdentity::ScreenItem { screen_item_index }
            if matches!(
                schematic.screen.items.get(*screen_item_index),
                Some(SchItem::Label(label)) if label.kind != crate::model::LabelKind::Directive
            ))
    };
    let is_no_connect = |item: &ConnectionItemIdentity| {
        matches!(item, ConnectionItemIdentity::ScreenItem { screen_item_index }
            if matches!(schematic.screen.items.get(*screen_item_index), Some(SchItem::NoConnect(_))))
    };
    let built = build_item_subgraphs(occurrence, &is_driver, &is_no_connect);
    let merged_adapter =
        merge_inputs_from_cache(occurrence, &built, schematic, sheet_path, graph_inputs);
    let components = synthesize_layered_connection_components(
        occurrence,
        schematic,
        sheet_path,
        point_snapshot,
        segments,
        &merged_adapter,
    );
    (components, merged_adapter)
}
