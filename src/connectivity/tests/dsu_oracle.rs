// Test-only DSU differential oracle for reduced connectivity components.
// The production path is build_occurrence_merge_subgraphs alone; this
// module pins its semantics until the live per-item cache (Gate 1) becomes
// the subgraph owner (see PARITY_BACKLOG.md Priority 2).
// upstream: none (differential test oracle)
// parity_status: local-only
// local_only_reason: test-only oracle moved out of reduced.rs so the reduced
//   carrier shrinks to production code
// replaced_by: buildItemSubGraphs()/AddItem() over native ConnectedItems
//   adjacency
// remove_when: Gate 2 cutover retires the reduced component carrier

use std::collections::{BTreeMap, BTreeSet};

use crate::connectivity::reduced::{
    bus_entry_end_point, collect_connection_points_for_sheet, collect_reduced_junction_points,
    point_key, point_on_kicad_segment,
};
use crate::connectivity::sch_connection::{
    projected_symbol_pin_info, projected_symbol_pin_info_for_sheet,
    projected_symbol_pin_info_all_units,
};
use crate::connectivity::{
    ConnectionComponent, ConnectionItemIdentity, ConnectionMember, ConnectionMemberKind,
    ConnectionPointSnapshot, PointKey,
};
use crate::loader::{LoadedSheetPath, points_equal};
use crate::model::{SchItem, Schematic};

// Symbol-pin members carry their owning symbol by identity; derive the
// uuid from the schematic item (the former ConnectionMember.symbol_uuid
// field stored exactly this value).
fn member_symbol_uuid(schematic: &Schematic, member: &ConnectionMember) -> Option<String> {
    match &member.source_item {
        ConnectionItemIdentity::SymbolPin {
            screen_item_index,
            ..
        } => schematic
            .screen
            .items
            .get(*screen_item_index)
            .and_then(|item| match item {
                SchItem::Symbol(symbol) => symbol.uuid.clone(),
                _ => None,
            }),
        _ => None,
    }
}

// Test-only segment view over the oracle's gathered geometry: wire/bus
// segments, their source-item indexes, junction points, and the
// bus-entry flag.
struct ReducedSchematicSegments<'a> {
    wire_segments: &'a [[[f64; 2]; 2]],
    bus_segments: &'a [[[f64; 2]; 2]],
    segment_source_items: &'a [usize],
    junctions: &'a [[f64; 2]],
    has_bus_entry: bool,
}

struct ReducedSchematicSegmentsOwned {
    wire_segments: Vec<[[f64; 2]; 2]>,
    bus_segments: Vec<[[f64; 2]; 2]>,
    segment_source_items: Vec<usize>,
    junctions: Vec<[f64; 2]>,
    has_bus_entry: bool,
}

impl ReducedSchematicSegmentsOwned {
    fn from_schematic(schematic: &Schematic) -> Self {
        let wire_segments = crate::loader::collect_wire_segments(schematic);
        let mut bus_segments = Vec::new();
        let mut segment_source_items = Vec::new();
        for (item_index, item) in schematic.screen.items.iter().enumerate() {
            match item {
                SchItem::Wire(line) => {
                    segment_source_items.extend(
                        line.points
                            .windows(2)
                            .filter(|pair| !crate::loader::points_equal(pair[0], pair[1]))
                            .map(|_| item_index),
                    );
                }
                SchItem::Bus(line) => {
                    for pair in line.points.windows(2) {
                        if !crate::loader::points_equal(pair[0], pair[1]) {
                            bus_segments.push([pair[0], pair[1]]);
                            segment_source_items.push(item_index);
                        }
                    }
                }
                _ => {}
            }
        }
        Self {
            wire_segments,
            bus_segments,
            segment_source_items,
            junctions: collect_reduced_junction_points(schematic),
            has_bus_entry: schematic
                .screen
                .items
                .iter()
                .any(|item| matches!(item, SchItem::BusEntry(_))),
        }
    }

    fn as_view(&self) -> ReducedSchematicSegments<'_> {
        ReducedSchematicSegments {
            wire_segments: &self.wire_segments,
            bus_segments: &self.bus_segments,
            segment_source_items: &self.segment_source_items,
            junctions: &self.junctions,
            has_bus_entry: self.has_bus_entry,
        }
    }
}

// upstream: CONNECTION_GRAPH::updateItemConnectivity source-item connection map
// parity_status: partial
// local_kind: upstream-native
// divergence: point member ownership is tracked, while segment-interior item links remain absent
// local_only_reason: none
// replaced_by: none
// remove_when: none
fn move_source_item_kind(
    source: &mut BTreeMap<usize, BTreeSet<ConnectionMemberKind>>,
    destination: &mut BTreeMap<usize, BTreeSet<ConnectionMemberKind>>,
    kind: ConnectionMemberKind,
) {
    let indexes = source
        .iter_mut()
        .filter_map(|(index, kinds)| kinds.remove(&kind).then_some(*index))
        .collect::<Vec<_>>();
    source.retain(|_, kinds| !kinds.is_empty());
    for index in indexes {
        destination.entry(index).or_default().insert(kind);
    }
}

// upstream: CONNECTION_GRAPH::updateItemConnectivity junction-on-bus connection branch
// parity_status: partial
// local_kind: upstream-native
// divergence: copies point ownership for layered junctions without the upstream item connection cache
// local_only_reason: none
// replaced_by: none
// remove_when: none
fn copy_source_item_kind(
    source: &BTreeMap<usize, BTreeSet<ConnectionMemberKind>>,
    destination: &mut BTreeMap<usize, BTreeSet<ConnectionMemberKind>>,
    kind: ConnectionMemberKind,
) {
    for index in source
        .iter()
        .filter_map(|(index, kinds)| kinds.contains(&kind).then_some(index))
    {
        destination.entry(*index).or_default().insert(kind);
    }
}

fn segment_components(
    segments: &[[[f64; 2]; 2]],
    junctions: &[[f64; 2]],
    bus_start: Option<usize>,
) -> Vec<Vec<usize>> {
    // Indexed equivalent of the previous full rescans: endpoint and
    // junction-containment maps built once; neighborhood expansion in
    // ascending candidate order preserves the original stack/pop
    // discovery order of each component.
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

    let layer_of = |index: usize| bus_start.is_some_and(|start| index >= start);
    let mut components = Vec::new();
    let mut seen = vec![false; segments.len()];

    for start in 0..segments.len() {
        if seen[start] {
            continue;
        }

        let mut stack = vec![start];
        let mut component = Vec::new();
        seen[start] = true;

        while let Some(current) = stack.pop() {
            component.push(current);
            let current_segment = segments[current];

            let mut neighbors = BTreeSet::new();
            if let Some(list) = by_endpoint.get(&point_key(current_segment[0])) {
                neighbors.extend(list.iter().copied());
            }
            if let Some(list) = by_endpoint.get(&point_key(current_segment[1])) {
                neighbors.extend(list.iter().copied());
            }
            for junction_index in &segment_junctions[current] {
                neighbors.extend(by_junction[*junction_index].iter().copied());
            }

            for candidate in neighbors {
                if seen[candidate] || layer_of(candidate) != layer_of(current) {
                    continue;
                }

                seen[candidate] = true;
                stack.push(candidate);
            }
        }

        components.push(component);
    }

    components
}

fn union_point_indexes(point_indexes: &[usize], dsu: &mut DisjointSet) {
    for pair in point_indexes.windows(2) {
        dsu.union(pair[0], pair[1]);
    }
}

struct DisjointSet {
    parent: Vec<usize>,
}

impl DisjointSet {
    fn new(size: usize) -> Self {
        Self {
            parent: (0..size).collect(),
        }
    }

    fn find(&mut self, index: usize) -> usize {
        if self.parent[index] != index {
            let root = self.find(self.parent[index]);
            self.parent[index] = root;
        }

        self.parent[index]
    }

    fn union(&mut self, lhs: usize, rhs: usize) {
        let lhs_root = self.find(lhs);
        let rhs_root = self.find(rhs);

        if lhs_root != rhs_root {
            self.parent[rhs_root] = lhs_root;
        }
    }
}

// upstream: CONNECTION_GRAPH::updateSymbolConnectivity() jumper linking +
//   CONNECTION_GRAPH::buildItemSubGraphs() grouping analogue
// parity_status: partial
// local_kind: local-only-transitional (test-only differential oracle)
// divergence: reduced DSU over point snapshots instead of native pointer-identity
//   adjacency; explicit jumper groups now select the first all-units child per
//   number (SCH_SYMBOL::GetPin(number)) while duplicate-number jumpers link all
//   selected-unit pins, matching updateSymbolConnectivity's two branches
// local_only_reason: differential oracle pinning cache-derived component
//   semantics until the live per-item cache (Gate 1) becomes the subgraph owner
// replaced_by: buildItemSubGraphs()/AddItem() over native ConnectedItems adjacency
// remove_when: Gate 2 cutover retires the reduced component carrier
pub(crate) fn collect_connection_components(schematic: &Schematic) -> Vec<ConnectionComponent> {
    collect_connection_components_with_options(schematic, true, None).0
}

pub(crate) fn collect_reduced_graph_connection_components(
    schematic: &Schematic,
    sheet_path: Option<&LoadedSheetPath>,
) -> (Vec<ConnectionComponent>, bool) {
    collect_connection_components_with_options(schematic, false, sheet_path)
}

pub(crate) fn collect_connection_components_with_options(
    schematic: &Schematic,
    include_bus_entry_segments: bool,
    sheet_path: Option<&LoadedSheetPath>,
) -> (Vec<ConnectionComponent>, bool) {
    // The DSU oracle must be occurrence-scoped like the cache it gates:
    // projected pins (unit selection) come from this sheet occurrence.
    let points = collect_connection_points_for_sheet(schematic, sheet_path)
        .into_values()
        .collect::<Vec<_>>();
    let owned_segments = ReducedSchematicSegmentsOwned::from_schematic(schematic);
    let segments_data = owned_segments.as_view();
    let mut segments = segments_data.wire_segments.to_vec();
    let wire_count = segments.len();
    let mut segment_source_items = segments_data.segment_source_items.to_vec();
    segments.extend(segments_data.bus_segments.iter().copied());
    let bus_end = segments.len();
    // KiCad attaches a bus entry to its bus separately from its wire. Keep the
    // tapped bus in its own component where a wire overlaps that geometry.
    let split_bus_wires = !include_bus_entry_segments
        && segments_data.has_bus_entry
        && segments[..wire_count].iter().any(|wire| {
            segments[wire_count..].iter().any(|bus| {
                bus.iter()
                    .any(|point| point_on_kicad_segment(*point, wire[0], wire[1]))
                    || wire
                        .iter()
                        .any(|point| point_on_kicad_segment(*point, bus[0], bus[1]))
            })
        });
    if include_bus_entry_segments {
        segments.extend(schematic.screen.items.iter().filter_map(|item| match item {
            SchItem::BusEntry(entry) => Some([entry.at, bus_entry_end_point(entry)]),
            _ => None,
        }));
        segment_source_items.extend(schematic.screen.items.iter().enumerate().filter_map(
            |(item_index, item)| matches!(item, SchItem::BusEntry(_)).then_some(item_index),
        ));
    }
    let junctions = segments_data.junctions;
    let bus_start = split_bus_wires.then_some(wire_count);
    let segment_components = segment_components(&segments, junctions, bus_start);
    // Endpoint hits shortcut the per-point segment scans below
    // (endpoint-on-segment is always true for exact endpoints);
    // misses keep the full scan for interior containment.
    let wire_endpoint_points: std::collections::BTreeSet<PointKey> = segments[..wire_count]
        .iter()
        .flat_map(|segment| [point_key(segment[0]), point_key(segment[1])])
        .collect();
    let bus_endpoint_points: std::collections::BTreeSet<PointKey> = segments[wire_count..]
        .iter()
        .flat_map(|segment| [point_key(segment[0]), point_key(segment[1])])
        .collect();
    let mut layered_points = Vec::new();
    for mut point in points {
        if !split_bus_wires {
            layered_points.push((point, None));
            continue;
        }

        let point_key_at = point_key(point.at);
        let hits_wire = wire_endpoint_points.contains(&point_key_at)
            || segments[..wire_count]
                .iter()
                .any(|wire| point_on_kicad_segment(point.at, wire[0], wire[1]));
        let hits_bus = bus_endpoint_points.contains(&point_key_at)
            || segments[wire_count..]
                .iter()
                .any(|bus| point_on_kicad_segment(point.at, bus[0], bus[1]));
        if !hits_wire || !hits_bus {
            layered_points.push((point, Some(hits_bus)));
            continue;
        }

        let mut bus_point = ConnectionPointSnapshot {
            at: point.at,
            members: Vec::new(),
            source_items: BTreeMap::new(),
        };
        point.members.retain(|member| match member.kind {
            ConnectionMemberKind::Bus => {
                bus_point.members.push(member.clone());
                move_source_item_kind(
                    &mut point.source_items,
                    &mut bus_point.source_items,
                    ConnectionMemberKind::Bus,
                );
                false
            }
            // updateItemConnectivity() restricts a bus entry at a point with a
            // bus to bus-layer peers. Keep it on that layer so the component
            // projection cannot reconnect it to a coincident wire.
            ConnectionMemberKind::BusEntry => {
                bus_point.members.push(member.clone());
                move_source_item_kind(
                    &mut point.source_items,
                    &mut bus_point.source_items,
                    ConnectionMemberKind::BusEntry,
                );
                false
            }
            ConnectionMemberKind::Junction => {
                bus_point.members.push(member.clone());
                copy_source_item_kind(
                    &point.source_items,
                    &mut bus_point.source_items,
                    ConnectionMemberKind::Junction,
                );
                true
            }
            _ => true,
        });
        if !point.members.is_empty() {
            layered_points.push((point, Some(false)));
        }
        if !bus_point.members.is_empty() {
            layered_points.push((bus_point, Some(true)));
        }
    }

    let mut dsu = DisjointSet::new(layered_points.len());
    let mut component_points = BTreeMap::<usize, Vec<usize>>::new();
    {
        // Single pass per point: endpoint hits via exact PointKey map,
        // interior hits via one segment scan (skipping segments whose
        // component already hit). Per-component point order preserved
        // (points visited ascending); layer filtering as before.
        let mut component_of_segment = vec![0usize; segments.len()];
        for (component_index, component) in segment_components.iter().enumerate() {
            for segment_index in component {
                component_of_segment[*segment_index] = component_index;
            }
        }
        let mut by_endpoint: BTreeMap<PointKey, Vec<usize>> = BTreeMap::new();
        for (segment_index, segment) in segments.iter().enumerate() {
            by_endpoint
                .entry(point_key(segment[0]))
                .or_default()
                .push(segment_index);
            by_endpoint
                .entry(point_key(segment[1]))
                .or_default()
                .push(segment_index);
        }
        for (point_index, (point, on_bus)) in layered_points.iter().enumerate() {
            let layer_matches = |segment_index: usize| {
                on_bus.is_none_or(|on_bus| on_bus == (segment_index >= wire_count))
            };
            let mut hit_components = BTreeSet::new();
            if let Some(candidates) = by_endpoint.get(&point_key(point.at)) {
                for segment_index in candidates {
                    if layer_matches(*segment_index) {
                        hit_components.insert(component_of_segment[*segment_index]);
                    }
                }
            }
            let qualifies_interior = point.members.iter().any(|member| {
                !matches!(
                    member.kind,
                    ConnectionMemberKind::SymbolPin | ConnectionMemberKind::NoConnectMarker
                )
            });
            if qualifies_interior {
                for (segment_index, segment) in segments.iter().enumerate() {
                    let component_index = component_of_segment[segment_index];
                    if hit_components.contains(&component_index) || !layer_matches(segment_index) {
                        continue;
                    }
                    if point_on_kicad_segment(point.at, segment[0], segment[1]) {
                        hit_components.insert(component_index);
                    }
                }
            }
            for component_index in hit_components {
                component_points
                    .entry(component_index)
                    .or_default()
                    .push(point_index);
            }
        }
    }

    for point_indexes in component_points.values() {
        union_point_indexes(point_indexes, &mut dsu);
    }

    // Jumper grouping indexes layered points by pin identity instead of
    // rescanning all points per symbol pin.
    let mut symbol_pin_points: BTreeMap<
        Option<String>,
        BTreeMap<Option<String>, BTreeMap<PointKey, Vec<usize>>>,
    > = BTreeMap::new();
    for (point_index, (point, _)) in layered_points.iter().enumerate() {
        for member in &point.members {
            if member.kind == ConnectionMemberKind::SymbolPin {
                let member_uuid = member_symbol_uuid(schematic, member);
                if !symbol_pin_points.contains_key(&member_uuid) {
                    symbol_pin_points.insert(member_uuid.clone(), BTreeMap::new());
                }
                let by_number = symbol_pin_points
                    .get_mut(&member_uuid)
                    .expect("symbol-pin-points uuid bucket just ensured");
                if !by_number.contains_key(&member.pin_number) {
                    by_number.insert(member.pin_number.clone(), BTreeMap::new());
                }
                let by_point = by_number
                    .get_mut(&member.pin_number)
                    .expect("symbol-pin-points number bucket just ensured");
                by_point
                    .entry(point_key(member.at))
                    .or_default()
                    .push(point_index);
            }
        }
    }

    for item in &schematic.screen.items {
        let SchItem::Symbol(symbol) = item else {
            continue;
        };
        let Some(lib_symbol) = symbol.lib_symbol.as_ref() else {
            continue;
        };
        if !lib_symbol.duplicate_pin_numbers_are_jumpers && lib_symbol.jumper_pin_groups.is_empty() {
            continue;
        }
        // upstream: occurrence-projected pins (GetPins(&sheet)) when scoped.
        let projected_pins = sheet_path.map_or_else(
            || projected_symbol_pin_info(symbol),
            |sheet_path| projected_symbol_pin_info_for_sheet(symbol, sheet_path),
        );
        let mut point_indexes_by_number = BTreeMap::<String, Vec<usize>>::new();

        for pin in &projected_pins {
            let Some(pin_number) = pin.number.as_ref() else {
                continue;
            };
            let point_indexes = symbol_pin_points
                .get(&symbol.uuid)
                .and_then(|by_number| by_number.get(&pin.number))
                .and_then(|by_point| by_point.get(&point_key(pin.at)))
                .map(|candidates| {
                    candidates
                        .iter()
                        .copied()
                        .filter(|point_index| {
                            layered_points[*point_index]
                                .0
                                .members
                                .iter()
                                .any(|member| {
                                    member.kind == ConnectionMemberKind::SymbolPin
                                        && member_symbol_uuid(schematic, member) == symbol.uuid
                                        && member.pin_number == pin.number
                                        && points_equal(member.at, pin.at)
                                })
                        })
                        .collect::<Vec<_>>()
                })
                .unwrap_or_default();

            if point_indexes.is_empty() {
                continue;
            }

            if !point_indexes_by_number.contains_key(pin_number.as_str()) {
                point_indexes_by_number.insert(pin_number.clone(), Vec::new());
            }
            point_indexes_by_number
                .get_mut(pin_number.as_str())
                .expect("point-indexes-by-number bucket just ensured")
                .extend(point_indexes);
        }

        if lib_symbol.duplicate_pin_numbers_are_jumpers {
            for point_indexes in point_indexes_by_number.values() {
                union_point_indexes(point_indexes, &mut dsu);
            }
        }

        // upstream: explicit jumper groups resolve each number through
        //   SCH_SYMBOL::GetPin(number), which returns the first child in m_pins
        //   order across all units — not every selected-unit pin with that number
        let all_unit_pins = projected_symbol_pin_info_all_units(symbol);
        let mut first_pin_by_number = BTreeMap::<String, usize>::new();
        for (pin_index, pin) in all_unit_pins.iter().enumerate() {
            if let Some(number) = pin.number.as_ref() {
                if !first_pin_by_number.contains_key(number.as_str()) {
                    first_pin_by_number.insert(number.clone(), pin_index);
                }
            }
        }
        for group in &lib_symbol.jumper_pin_groups {
            let point_indexes = group
                .iter()
                .filter_map(|pin_number| first_pin_by_number.get(pin_number))
                .flat_map(|&all_pin_index| {
                    let target_pin = &all_unit_pins[all_pin_index];
                    symbol_pin_points
                        .get(&symbol.uuid)
                        .and_then(|by_number| by_number.get(&target_pin.number))
                        .and_then(|by_point| by_point.get(&point_key(target_pin.at)))
                        .map(|candidates| {
                            candidates
                                .iter()
                                .copied()
                                .filter(|point_index| {
                                    layered_points[*point_index]
                                        .0
                                        .members
                                        .iter()
                                        .any(|member| {
                                            member.kind == ConnectionMemberKind::SymbolPin
                                                && member_symbol_uuid(schematic, member)
                                                    == symbol.uuid
                                                && member.pin_number == target_pin.number
                                                && points_equal(member.at, target_pin.at)
                                        })
                                })
                                .collect::<Vec<_>>()
                        })
                        .unwrap_or_default()
                })
                .collect::<Vec<_>>();
            union_point_indexes(&point_indexes, &mut dsu);
        }
    }

    let mut segment_items_by_root =
        BTreeMap::<usize, BTreeSet<(usize, ConnectionMemberKind)>>::new();
    let mut merged_roots = BTreeSet::new();
    for (segment_component_index, segment_component) in segment_components.iter().enumerate() {
        let Some(point_indexes) = component_points.get(&segment_component_index) else {
            continue;
        };
        // Component segment items are point-independent; compute once
        // per component instead of per point.
        let component_items: BTreeSet<(usize, ConnectionMemberKind)> = segment_component
            .iter()
            .filter_map(|segment_index| {
                let source_item_index = segment_source_items.get(*segment_index).copied()?;
                let kind = if *segment_index < wire_count {
                    ConnectionMemberKind::Wire
                } else if *segment_index < bus_end {
                    ConnectionMemberKind::Bus
                } else {
                    ConnectionMemberKind::BusEntry
                };
                Some((source_item_index, kind))
            })
            .collect();
        for point_index in point_indexes {
            let root = dsu.find(*point_index);
            if !merged_roots.insert((root, segment_component_index)) {
                continue;
            }
            segment_items_by_root
                .entry(root)
                .or_default()
                .extend(component_items.iter().copied());
        }
    }

    let mut groups = BTreeMap::<usize, ConnectionComponent>::new();
    let mut applied_segment_roots = BTreeSet::new();

    for (index, (point, _)) in layered_points.into_iter().enumerate() {
        let root = dsu.find(index);
        let entry = groups.entry(root).or_insert_with(|| ConnectionComponent {
            members: Vec::new(),
            source_items: BTreeMap::new(),
        });
        // Segment items are root-constant; merge once per root.
        if applied_segment_roots.insert(root) {
            if let Some(source_items) = segment_items_by_root.get(&root) {
                for (source_item_index, kind) in source_items {
                    entry
                        .source_items
                        .entry(*source_item_index)
                        .or_default()
                        .insert(*kind);
                }
            }
        }
        for (source_item_index, kinds) in point.source_items {
            entry
                .source_items
                .entry(source_item_index)
                .or_default()
                .extend(kinds);
        }
        entry.members.extend(point.members);
    }

    // upstream: SCH_PIN::ConnectionPropagatesTo() is false for PT_NC pins
    // and updateItemConnectivity() requires propagation in both directions,
    // so an NC pin gains no point edges and forms its own subgraph even when
    // stacked at a point with other pins/wires. Jumper/duplicate linking in
    // updateSymbolConnectivity() uses AddConnectionTo directly and is exempt.
    let symbol_index_by_uuid: BTreeMap<String, usize> = schematic
        .screen
        .items
        .iter()
        .enumerate()
        .filter_map(|(index, item)| match item {
            SchItem::Symbol(symbol) => symbol.uuid.clone().map(|uuid| (uuid, index)),
            _ => None,
        })
        .collect();
    let mut components: Vec<ConnectionComponent> = groups.into_values().collect();
    let mut singletons: Vec<ConnectionComponent> = Vec::new();
    for group in components.iter_mut() {
        if group.members.len() <= 1 {
            continue;
        }
        let jumper_linked_nc = |members: &[ConnectionMember], index: usize| -> bool {
            let member = &members[index];
            let member_uuid = member_symbol_uuid(schematic, member);
            let (Some(uuid), Some(number)) = (&member_uuid, &member.pin_number) else {
                return false;
            };
            let Some(symbol_index) = symbol_index_by_uuid.get(uuid) else {
                return false;
            };
            let Some(SchItem::Symbol(symbol)) = schematic.screen.items.get(*symbol_index) else {
                return false;
            };
            let Some(lib) = symbol.lib_symbol.as_ref() else {
                return false;
            };
            members.iter().enumerate().any(|(other_index, other)| {
                other_index != index
                    && member_symbol_uuid(schematic, other).as_ref() == Some(uuid)
                    && match &other.pin_number {
                        Some(other_number) => {
                            (lib.duplicate_pin_numbers_are_jumpers && other_number == number)
                                || lib.jumper_pin_groups.iter().any(|group| {
                                    group.contains(number) && group.contains(other_number)
                                })
                        }
                        None => false,
                    }
            })
        };
        let nc_indexes: Vec<usize> = group
            .members
            .iter()
            .enumerate()
            .filter(|(index, member)| {
                member.kind == ConnectionMemberKind::SymbolPin
                    && member.electrical_type.as_deref() == Some("no_connect")
                    && !jumper_linked_nc(&group.members, *index)
            })
            .map(|(index, _)| index)
            .collect();
        if nc_indexes.is_empty() {
            continue;
        }
        let nc_set: BTreeSet<usize> = nc_indexes.into_iter().collect();
        let mut kept: Vec<ConnectionMember> = Vec::new();
        let mut drained: Vec<ConnectionMember> = Vec::new();
        for (index, member) in group.members.drain(..).enumerate() {
            if nc_set.contains(&index) {
                drained.push(member);
            } else {
                kept.push(member);
            }
        }
        // Some(uuid) membership in the former BTreeSet<Option<String>>
        // is string membership here; lookup below borrows instead of
        // cloning an Option<String> per drained member.
        let kept_symbol_uuids: BTreeSet<String> = kept
            .iter()
            .filter_map(|m| member_symbol_uuid(schematic, m))
            .collect();
        group.members = kept;
        for member in drained {
            let member_uuid = member_symbol_uuid(schematic, &member);
            if let Some(uuid) = &member_uuid {
                if !kept_symbol_uuids.contains(uuid.as_str()) {
                    if let Some(symbol_index) = symbol_index_by_uuid.get(uuid) {
                        if let Some(kinds) = group.source_items.get_mut(symbol_index) {
                            kinds.remove(&ConnectionMemberKind::SymbolPin);
                        }
                        if group
                            .source_items
                            .get(symbol_index)
                            .is_some_and(|kinds| kinds.is_empty())
                        {
                            group.source_items.remove(symbol_index);
                        }
                    }
                }
            }
            let mut source_items: BTreeMap<usize, BTreeSet<ConnectionMemberKind>> =
                BTreeMap::new();
            if let Some(uuid) = &member_uuid {
                if let Some(symbol_index) = symbol_index_by_uuid.get(uuid) {
                    source_items
                        .entry(*symbol_index)
                        .or_default()
                        .insert(ConnectionMemberKind::SymbolPin);
                }
            }
            singletons.push(ConnectionComponent {
                members: vec![member],
                source_items,
            });
        }
    }
    components.extend(singletons);

    (components, split_bus_wires)
}
