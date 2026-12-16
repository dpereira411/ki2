// Transitional reduced-connectivity scaffolding (DSU, point snapshots, naming fallbacks).
// Quarantined here so retirement toward live CONNECTION_GRAPH/CONNECTION_SUBGRAPH ownership stays visible.

#[allow(unused_imports)]
use super::*;

pub(crate) struct ReducedProjectGraphInputs<'a> {
    pub(crate) schematics: &'a [Schematic],
    pub(crate) sheet_paths: &'a [LoadedSheetPath],
    pub(crate) project: Option<&'a LoadedProjectSettings>,
    pub(crate) current_variant: Option<&'a str>,
}

pub(super) fn point_key_matches(key: PointKey, at: [f64; 2]) -> bool {
    points_equal([f64::from_bits(key.0), f64::from_bits(key.1)], at)
}

pub(super) fn point_key_set_contains(points: &BTreeSet<PointKey>, at: [f64; 2]) -> bool {
    points.iter().copied().any(|key| point_key_matches(key, at))
}

// upstream: CONNECTION_GRAPH::updateItemConnectivity() bus-entry endpoint attachment branch
// parity_status: partial
// local_kind: local-only-transitional
// divergence: selects from projected point and segment ownership, not native connected-item links
// local_only_reason: bridges the parsed model to current reduced graph construction
// replaced_by: direct SCH_BUS_WIRE_ENTRY connection ownership
// remove_when: graph construction consumes live connected-item links
pub(super) fn bus_entry_preferred_wire_endpoint(
    point_snapshot: &BTreeMap<PointKey, ConnectionPointSnapshot>,
    entry: &crate::model::BusEntry,
    wire_overlap_segments: &[[[f64; 2]; 2]],
    bus_overlap_segments: &[[[f64; 2]; 2]],
) -> [f64; 2] {
    let end = bus_entry_end_point(entry);
    let endpoint_members = |at| {
        point_snapshot
            .values()
            .find(|point| points_equal(point.at, at))
            .map(|point| point.members.as_slice())
            .unwrap_or(&[])
    };
    // Segment lists precomputed once per schematic by the graph builder
    // (all windows, including zero-length, as the scans did).
    let has_wire = |at| {
        wire_overlap_segments
            .iter()
            .any(|segment| point_on_kicad_segment(at, segment[0], segment[1]))
    };
    let has_bus = |at| {
        bus_overlap_segments
            .iter()
            .any(|segment| point_on_kicad_segment(at, segment[0], segment[1]))
    };
    let has_non_bus_owner = |at| {
        endpoint_members(at).iter().any(|member| {
            matches!(
                member.kind,
                ConnectionMemberKind::Wire
                    | ConnectionMemberKind::SymbolPin
                    | ConnectionMemberKind::SheetPin
                    | ConnectionMemberKind::Label
                    | ConnectionMemberKind::NoConnectMarker
            )
        })
    };

    match (has_non_bus_owner(entry.at), has_non_bus_owner(end)) {
        (true, false) => entry.at,
        (false, true) => end,
        _ => match (has_bus(entry.at), has_bus(end)) {
            (true, false) => end,
            (false, true) => entry.at,
            _ => match (has_wire(entry.at), has_wire(end)) {
                (true, false) => entry.at,
                (false, true) => end,
                _ => entry.at,
            },
        },
    }
}

// upstream: SCH_BUS_ENTRY_BASE::GetEnd()
// parity_status: partial
// local_kind: upstream-native
// divergence: input coordinates are millimeter projections, converted back to IU before addition
// local_only_reason: preserves KiCad integer endpoint arithmetic with the current reduced model
// replaced_by: integer-IU position and size fields on the native bus-entry owner
// remove_when: BusEntry stores KiCad IU coordinates directly
pub(crate) fn bus_entry_end_point(entry: &crate::model::BusEntry) -> [f64; 2] {
    // KiCad parses position and size into integer IU, then adds the vectors.
    // Preserve that order instead of adding their millimeter projections.
    let start = [
        (entry.at[0] * IU_PER_MM).round() as i32,
        (entry.at[1] * IU_PER_MM).round() as i32,
    ];
    let size = [
        (entry.size[0] * IU_PER_MM).round() as i32,
        (entry.size[1] * IU_PER_MM).round() as i32,
    ];
    [
        f64::from(start[0] + size[0]) / IU_PER_MM,
        f64::from(start[1] + size[1]) / IU_PER_MM,
    ]
}

#[cfg_attr(not(test), allow(dead_code))]
pub(super) fn connection_component_at(schematic: &Schematic, at: [f64; 2]) -> Option<ConnectionComponent> {
    connection_component_at_for_sheet(schematic, at, None)
}

// Process-local DSU component cache for at-point lookups
// (connection_component_at_for_sheet / _for_symbol_pin). Upstream owns
// this cache on the CONNECTION_GRAPH; the loader at-point fallbacks
// have no graph instance to own it, so it is keyed by
// (schematic path, sheet instance path, content fingerprint) and
// self-invalidates on any item/lib-symbol content change. Capped;
// cleared wholesale when full.
thread_local! {
    static REDUCED_COMPONENT_CACHE: std::cell::RefCell<
        BTreeMap<
            (std::path::PathBuf, String, u64),
            std::rc::Rc<ReducedSchematicPointInputs>,
        >,
    > = const { std::cell::RefCell::new(BTreeMap::new()) };
}

#[derive(Clone)]
pub(super) struct ReducedSchematicPointInputs {
    pub(super) components: Vec<ConnectionComponent>,
    pub(super) component_by_point: BTreeMap<PointKey, usize>,
    pub(super) wire_segments: Vec<[[f64; 2]; 2]>,
    pub(super) junctions: Vec<[f64; 2]>,
    pub(super) directive_label_indices: Vec<usize>,
    pub(super) rule_area_indices: Vec<usize>,
    pub(super) has_netclass_fields: bool,
    pub(super) rule_area_cache: std::rc::Rc<crate::rule_area::ScreenRuleAreaCache>,
}

pub(super) fn schematic_content_fingerprint(schematic: &Schematic) -> u64 {
    // Structured hashing of every DSU-relevant field (allocation-free;
    // the previous Debug-format version allocated per item per call).
    use std::hash::{Hash, Hasher};
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    fn hash_point(hasher: &mut std::collections::hash_map::DefaultHasher, point: [f64; 2]) {
        point[0].to_bits().hash(hasher);
        point[1].to_bits().hash(hasher);
    }
    schematic.screen.items.len().hash(&mut hasher);
    for alias in &schematic.screen.bus_aliases {
        alias.name.hash(&mut hasher);
        for member in &alias.members {
            member.hash(&mut hasher);
        }
    }
    for item in &schematic.screen.items {
        match item {
            SchItem::Junction(junction) => {
                1u8.hash(&mut hasher);
                hash_point(&mut hasher, junction.at);
                junction.uuid.hash(&mut hasher);
            }
            SchItem::NoConnect(no_connect) => {
                2u8.hash(&mut hasher);
                hash_point(&mut hasher, no_connect.at);
                no_connect.uuid.hash(&mut hasher);
            }
            SchItem::BusEntry(entry) => {
                3u8.hash(&mut hasher);
                hash_point(&mut hasher, entry.at);
                hash_point(&mut hasher, entry.size);
                entry.uuid.hash(&mut hasher);
            }
            SchItem::Wire(line) => {
                4u8.hash(&mut hasher);
                for point in &line.points {
                    hash_point(&mut hasher, *point);
                }
            }
            SchItem::Bus(line) => {
                5u8.hash(&mut hasher);
                for point in &line.points {
                    hash_point(&mut hasher, *point);
                }
            }
            SchItem::Polyline(line) => {
                6u8.hash(&mut hasher);
                for point in &line.points {
                    hash_point(&mut hasher, *point);
                }
            }
            SchItem::Label(label) => {
                7u8.hash(&mut hasher);
                (match label.kind {
                    LabelKind::Local => 0u8,
                    LabelKind::Global => 1u8,
                    LabelKind::Hierarchical => 2u8,
                    LabelKind::Directive => 3u8,
                })
                .hash(&mut hasher);
                label.text.hash(&mut hasher);
                hash_point(&mut hasher, label.at);
                label.uuid.hash(&mut hasher);
            }
            SchItem::Text(text) => {
                8u8.hash(&mut hasher);
                text.text.hash(&mut hasher);
                for coord in text.at {
                    coord.to_bits().hash(&mut hasher);
                }
                text.uuid.hash(&mut hasher);
            }
            SchItem::Shape(shape) => {
                9u8.hash(&mut hasher);
                (match shape.kind {
                    ShapeKind::Polyline => 0u8,
                    ShapeKind::Arc => 1u8,
                    ShapeKind::Circle => 2u8,
                    ShapeKind::Rectangle => 3u8,
                    ShapeKind::Bezier => 4u8,
                    ShapeKind::RuleArea => 5u8,
                })
                .hash(&mut hasher);
                for point in &shape.points {
                    hash_point(&mut hasher, *point);
                }
            }
            SchItem::Symbol(symbol) => {
                10u8.hash(&mut hasher);
                symbol.uuid.hash(&mut hasher);
                hash_point(&mut hasher, symbol.at);
                symbol.angle.to_bits().hash(&mut hasher);
                (match symbol.mirror {
                    Some(crate::model::MirrorAxis::X) => 1u8,
                    Some(crate::model::MirrorAxis::Y) => 2u8,
                    None => 0u8,
                })
                .hash(&mut hasher);
                symbol.unit.hash(&mut hasher);
                symbol.lib_id.hash(&mut hasher);
                if let Some(lib_symbol) = &symbol.lib_symbol {
                    lib_symbol.power.hash(&mut hasher);
                    lib_symbol.local_power.hash(&mut hasher);
                    lib_symbol
                        .duplicate_pin_numbers_are_jumpers
                        .hash(&mut hasher);
                    for group in &lib_symbol.jumper_pin_groups {
                        for number in group {
                            number.hash(&mut hasher);
                        }
                    }
                    for unit in &lib_symbol.units {
                        unit.unit_number.hash(&mut hasher);
                        unit.body_style.hash(&mut hasher);
                        for draw_item in &unit.draw_items {
                            if draw_item.kind == "pin" {
                                draw_item.visible.hash(&mut hasher);
                                draw_item.number.hash(&mut hasher);
                                draw_item.name.hash(&mut hasher);
                                draw_item.electrical_type.hash(&mut hasher);
                                match draw_item.at {
                                    Some(point) => hash_point(&mut hasher, point),
                                    None => 0u8.hash(&mut hasher),
                                }
                            }
                        }
                    }
                }
            }
            SchItem::Sheet(sheet) => {
                11u8.hash(&mut hasher);
                sheet.uuid.hash(&mut hasher);
                for pin in &sheet.pins {
                    pin.name.hash(&mut hasher);
                    hash_point(&mut hasher, pin.at);
                    pin.uuid.hash(&mut hasher);
                }
            }
            SchItem::TextBox(_) => {
                12u8.hash(&mut hasher);
                hasher.write(format!("{item:?}|").as_bytes());
            }
            SchItem::Table(_) => {
                13u8.hash(&mut hasher);
                hasher.write(format!("{item:?}|").as_bytes());
            }
            SchItem::Image(_) => {
                14u8.hash(&mut hasher);
                hasher.write(format!("{item:?}|").as_bytes());
            }
            SchItem::Group(_) => {
                15u8.hash(&mut hasher);
                hasher.write(format!("{item:?}|").as_bytes());
            }
        }
    }
    hasher.finish()
}

pub(super) fn cached_point_inputs(
    schematic: &Schematic,
    sheet_path: Option<&LoadedSheetPath>,
) -> std::rc::Rc<ReducedSchematicPointInputs> {
    let key = (
        schematic.path.clone(),
        sheet_path
            .map(|path| path.instance_path.clone())
            .unwrap_or_default(),
        schematic_content_fingerprint(schematic),
    );
    REDUCED_COMPONENT_CACHE.with(|cache| {
        if let Some(inputs) = cache.borrow().get(&key) {
            return inputs.clone();
        }
        let components = collect_connection_components_with_options(
            schematic,
            true,
            sheet_path,
            None,
            None,
        )
        .0;
        let mut component_by_point: BTreeMap<PointKey, usize> = BTreeMap::new();
        for (index, component) in components.iter().enumerate() {
            for member in &component.members {
                component_by_point.entry(point_key(member.at)).or_insert(index);
            }
        }
        let screen_index = crate::screen_rtree::ScreenItemIndex::new(&schematic.screen);
        let rule_area_cache = std::rc::Rc::new(crate::rule_area::build_rule_area_cache(
            schematic,
            &screen_index,
            sheet_path.map(|path| path.instance_path.as_str()),
        ));
        let inputs = std::rc::Rc::new(ReducedSchematicPointInputs {
            components,
            component_by_point,
            wire_segments: collect_wire_segments(schematic),
            junctions: collect_reduced_junction_points(schematic),
            directive_label_indices: collect_reduced_directive_label_indices(schematic),
            rule_area_indices: collect_reduced_rule_area_indices(schematic),
            has_netclass_fields: schematic_has_netclass_fields(schematic),
            rule_area_cache,
        });
        let mut cache = cache.borrow_mut();
        if cache.len() >= 32 {
            cache.clear();
        }
        cache.insert(key, inputs.clone());
        inputs
    })
}

// Borrow-scoped cache access for pure component lookups: clones only
// the matching component instead of the whole cached component vec.
// The closure must be pure (no re-entrant cache access).
pub(super) fn with_cached_components<R>(
    schematic: &Schematic,
    sheet_path: Option<&LoadedSheetPath>,
    f: impl FnOnce(&[ConnectionComponent]) -> R,
) -> R {
    let inputs = cached_point_inputs(schematic, sheet_path);
    f(&inputs.components)
}

pub(super) fn connection_component_at_for_sheet(
    schematic: &Schematic,
    at: [f64; 2],
    sheet_path: Option<&LoadedSheetPath>,
) -> Option<ConnectionComponent> {
    with_cached_components(schematic, sheet_path, |components| {
        components
            .iter()
            .find(|component| {
                component
                    .members
                    .iter()
                    .any(|member| points_equal(member.at, at))
            })
            .cloned()
    })
}

pub(super) fn connection_component_for_symbol_pin(
    schematic: &Schematic,
    symbol: &Symbol,
    at: [f64; 2],
    pin_number: Option<&str>,
    sheet_path: Option<&LoadedSheetPath>,
) -> Option<ConnectionComponent> {
    // Upstream parity: reduced local analogue for the symbol-pin item lookup KiCad performs
    // through live `SCH_PIN*` identity. The Rust tree still resolves against reduced connection
    // members instead of real pin items, but the fallback owner path now includes projected pin
    // number so stacked pins do not alias one another just because they share `(symbol UUID, at)`.
    with_cached_components(schematic, sheet_path, |components| {
        components
            .iter()
            .find(|component| {
                component.members.iter().any(|member| {
                    member.kind == ConnectionMemberKind::SymbolPin
                        && member.symbol_uuid == symbol.uuid
                        && points_equal(member.at, at)
                        && (pin_number.is_none() || member.pin_number.as_deref() == pin_number)
                })
            })
            .cloned()
    })
}

// upstream: SCH_ITEM::GetPosition() integer-coordinate identity or none
// parity_status: partial
// local_kind: local-only-transitional
// divergence: local coordinates still travel as `f64`, so this helper snaps epsilon-equivalent
// values before graph keying instead of carrying KiCad's integer coordinate owner end-to-end
// local_only_reason: keeps graph point identity consistent with the existing `points_equal()`
// tolerance until schematic item coordinates move to an upstream-shaped integer carrier
// replaced_by: integer schematic coordinate ownership on loaded items and graph members
// remove_when: graph point keys can be formed directly from shared integer item coordinates
pub(super) fn normalized_point_coord(coord: f64) -> f64 {
    let snapped = (coord / 1e-9).round() * 1e-9;

    if snapped.abs() < 5e-10 { 0.0 } else { snapped }
}

// upstream: CONNECTION_GRAPH point-keyed owner identity or none
// parity_status: partial
// local_kind: local-only-transitional
// divergence: still hashes snapped `f64` coordinates instead of KiCad's integer positions
// local_only_reason: centralizes the reduced graph's point identity policy so epsilon-equal item
// projections do not split ownership buckets
// replaced_by: integer schematic coordinate ownership on loaded items and graph members
// remove_when: graph point keys can be formed directly from shared integer item coordinates
pub(super) fn point_key(at: [f64; 2]) -> PointKey {
    PointKey(
        normalized_point_coord(at[0]).to_bits(),
        normalized_point_coord(at[1]).to_bits(),
    )
}

pub(super) fn rotate_point(point: [f64; 2], angle_degrees: f64) -> [f64; 2] {
    let radians = angle_degrees.to_radians();
    let (sin, cos) = radians.sin_cos();
    [
        (point[0] * cos) - (point[1] * sin),
        (point[0] * sin) + (point[1] * cos),
    ]
}

// upstream: SCH_PIN::GetPosition() plus TRANSFORM::TransformCoordinate()
// parity_status: partial
// local_kind: local-only-transitional
// divergence: applies a floating-point rotation to projected library coordinates before snapping
// the result to schematic IU; the owning model still lacks KiCad's integer TRANSFORM and SCH_PIN
// local_only_reason: projects parsed library pins into the current reduced schematic model
// replaced_by: live SCH_PIN children using the placed symbol's integer TRANSFORM
// remove_when: connectivity consumes occurrence-owned SCH_PIN objects
pub(crate) fn project_symbol_pin_at(symbol: &Symbol, local_at: [f64; 2]) -> [f64; 2] {
    // KiCad composes the placed rotation with the mirror in schematic coordinates.
    // Library pin coordinates already have Y inverted by the parser.
    let mut at = rotate_point(local_at, -symbol.angle);
    match symbol.mirror {
        Some(MirrorAxis::X) => at[1] = -at[1],
        Some(MirrorAxis::Y) => at[0] = -at[0],
        None => {}
    }

    [
        ((symbol.at[0] + at[0]) * IU_PER_MM).round() / IU_PER_MM,
        ((symbol.at[1] + at[1]) * IU_PER_MM).round() / IU_PER_MM,
    ]
}

pub(super) fn is_auto_generated_net_name(net_name: &str) -> bool {
    net_name.starts_with("unconnected-(") || net_name.starts_with("Net-(")
}

pub(super) fn reduced_short_net_name(net_name: &str) -> String {
    net_name
        .rsplit(['.', '/'])
        .next()
        .unwrap_or(net_name)
        .to_string()
}

// upstream: CONNECTION_GRAPH::ercCheckBusToBusConflicts / ercCheckBusToBusEntryConflicts
// effective member-name matching or none
// parity_status: partial
// local_kind: local-only-transitional
// divergence: still derives reduced effective match names from reduced local/full-local strings
// instead of final SCH_CONNECTION member objects
// local_only_reason: keeps exercised bus-member equivalence on the shared reduced/live graph
// owner until ERC can compare final live connection members directly
// replaced_by: fuller live SCH_CONNECTION member ownership on the shared graph
// remove_when: conflict checks compare final live bus members directly
pub(super) fn reduced_bus_member_match_names(member: &ReducedBusMember) -> Vec<String> {
    let mut names = Vec::new();

    if !member.local_name.is_empty() {
        names.push(member.local_name.clone());
    }

    if !member.full_local_name.is_empty() {
        let short_name = reduced_short_net_name(&member.full_local_name);
        if !short_name.is_empty() && !names.iter().any(|existing| existing == &short_name) {
            names.push(short_name);
        }
    }

    if !member.name.is_empty() && !names.iter().any(|existing| existing == &member.name) {
        names.push(member.name.clone());
    }

    names
}

pub(super) fn reduced_bus_member_match_names_from_live(member: &LiveProjectBusMemberHandle) -> Vec<String> {
    reduced_bus_member_match_names(&live_bus_member_handle_snapshot(member))
}

pub(super) fn reduced_bus_conflict_name_matches_member(name: &str, member: &str) -> bool {
    if name == member {
        return true;
    }

    let short_name = reduced_short_net_name(name);
    if short_name == member {
        return true;
    }

    let short_member = reduced_short_net_name(member);
    short_name == short_member || name == short_member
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

// Upstream parity: reduced local analogue for `SCH_PIN::GetEffectivePadNumber()`. This still
// uses reduced stacked-pin text instead of live `SCH_PIN` state, but it now applies the same
// exercised "smallest logical number" branch to default-net naming instead of always using the
// raw shown pin number. Remaining divergence is fuller stacked-pin parsing beyond the reduced
// bracketed notation helper.
pub(super) fn reduced_effective_pad_number(pin_number: &str) -> String {
    crate::string_utils::stacked_pin_notation_first(pin_number).into_owned()
}

// upstream: SCH_CONNECTION::IsBusLabel and ConfigureFromLabel bus syntax branches
// parity_status: partial
// local_kind: local-only-transitional
// divergence: uses reduced text and alias state rather than cached SCH_CONNECTION ownership
// local_only_reason: reduced graph construction needs bus-vs-net discrimination before live
//   item-owned connections exist
// replaced_by: live SCH_CONNECTION configured from its owning label item
// remove_when: graph construction configures label connections from final live item owners
pub(crate) fn reduced_text_is_bus(schematic: &Schematic, text: &str) -> bool {
    reduced_text_has_bus_syntax(text)
        || schematic
            .screen
            .bus_aliases
            .iter()
            .any(|alias| alias.name.eq_ignore_ascii_case(text))
}

// upstream: SCH_CONNECTION::IsBusLabel after UnescapeString
// parity_status: same
// local_kind: upstream-native
// divergence: none for vector/group recognition
// local_only_reason: none
// replaced_by: none
// remove_when: none
pub(super) fn reduced_text_has_bus_syntax(text: &str) -> bool {
    let unescaped = crate::string_utils::unescape_string_netname(text);
    crate::net_settings::NetSettings::parse_bus_vector(&unescaped).is_some()
        || crate::net_settings::NetSettings::parse_bus_group(&unescaped).is_some()
}

// upstream: SCH_CONNECTION::ConfigureFromLabel item-context alias branch or none
// parity_status: partial
// local_kind: local-only-transitional
// divergence: still infers item context from reduced connected-component members instead of final
// label-owned `SCH_ITEM` connection attachment, but now keeps plain alias names on wire-side label
// components net-typed instead of upgrading every alias-matching label to a bus
// local_only_reason: reduced graph build still needs component-local bus/net discrimination before
// the full live item-owned connection cache exists
// replaced_by: live `SCH_CONNECTION` label owner with full `ConfigureFromLabel()` semantics
// remove_when: graph build configures label connections from final live item owners
pub(super) fn reduced_text_is_bus_in_connected_component(
    schematic: &Schematic,
    connected_component: &ConnectionComponent,
    text: &str,
) -> bool {
    if reduced_text_has_bus_syntax(text) {
        return true;
    }

    schematic
        .screen
        .bus_aliases
        .iter()
        .any(|alias| alias.name.eq_ignore_ascii_case(text))
        && connected_component
            .members
            .iter()
            .any(|member| member.kind == ConnectionMemberKind::Bus)
}

pub(super) fn reduced_project_connection_type_from_text(
    text: &str,
    text_is_bus: bool,
) -> ReducedProjectConnectionType {
    if text.is_empty() {
        ReducedProjectConnectionType::None
    } else if !text_is_bus {
        ReducedProjectConnectionType::Net
    } else if text.contains('{') || text.contains('}') {
        ReducedProjectConnectionType::BusGroup
    } else {
        ReducedProjectConnectionType::Bus
    }
}

// Upstream parity: reduced local analogue for the connection-kind portion of
// `SCH_CONNECTION::Type()` after `ConfigureFromLabel()`. This is not a 1:1 connection-object
// query because the Rust tree still derives type from reduced text plus alias parsing instead of
// cached `SCH_CONNECTION` state, but it now centralizes the shared graph's reduced net/bus/group
// discrimination on the same owner that stores local/full-local/resolved names. Remaining
// divergence is fuller live connection-object caching beyond this reduced type carrier.
pub(super) fn reduced_project_connection_type(
    schematic: &Schematic,
    text: &str,
) -> ReducedProjectConnectionType {
    reduced_project_connection_type_from_text(text, reduced_text_is_bus(schematic, text))
}

// Upstream parity: reduced local helper for the `SCH_CONNECTION` name/type/member state the
// shared graph still lacks as a live object. This is not a 1:1 upstream routine because the Rust
// tree still stores cloned reduced data on the subgraph owner instead of live `SCH_CONNECTION`
// instances, but it now keeps the exercised resolved/local/full-local/member tuple together on one
// owner rather than spreading it across unrelated string fields. Remaining divergence is fuller
// clone/update behavior and parent-neighbor ownership on live connection objects.
pub(super) fn build_reduced_project_connection(
    schematic: &Schematic,
    sheet_instance_path: impl Into<String>,
    resolved_name: impl Into<String>,
    local_name: impl Into<String>,
    full_local_name: impl Into<String>,
    members: Vec<ReducedBusMember>,
) -> ReducedProjectConnection {
    let sheet_instance_path = sheet_instance_path.into();
    let resolved_name = resolved_name.into();
    let local_name = local_name.into();
    let full_local_name = full_local_name.into();
    let type_name = if !local_name.is_empty() {
        local_name.as_str()
    } else {
        resolved_name.as_str()
    };

    ReducedProjectConnection {
        net_code: 0,
        connection_type: reduced_project_connection_type(schematic, type_name),
        name: resolved_name,
        local_name,
        full_local_name,
        sheet_instance_path,
        members,
    }
}

pub(super) fn build_reduced_project_driver_connection(
    schematic: &Schematic,
    bus_aliases: &[crate::model::BusAlias],
    sheet_instance_path: impl Into<String>,
    local_name: impl Into<String>,
    full_name: impl Into<String>,
    member_sheet_prefix: &str,
) -> ReducedProjectConnection {
    let local_name = local_name.into();
    let mut full_name = full_name.into();
    // upstream: SCH_CONNECTION::recacheName caches "<NO NET>" for an
    //   empty connection name (e.g. a child-sheet ${NET_CLASS} global
    //   driver resolving empty); the path prefix already carried by
    //   full_name stays in front of it
    if local_name.is_empty() {
        full_name.push_str("<NO NET>");
    }
    let bus_text = crate::string_utils::unescape_string_netname(&local_name);
    let text_is_bus = reduced_text_is_bus(schematic, &bus_text);
    let members = if text_is_bus {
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

    build_reduced_project_connection(
        schematic,
        sheet_instance_path,
        full_name.clone(),
        local_name,
        full_name,
        members,
    )
}

pub(super) fn build_reduced_project_driver_connection_in_connected_component(
    schematic: &Schematic,
    bus_aliases: &[crate::model::BusAlias],
    connected_component: &ConnectionComponent,
    sheet_instance_path: impl Into<String>,
    local_name: impl Into<String>,
    full_name: impl Into<String>,
    member_sheet_prefix: &str,
) -> ReducedProjectConnection {
    let local_name = local_name.into();
    let mut full_name = full_name.into();
    if local_name.is_empty() {
        full_name.push_str("<NO NET>");
    }
    let bus_text = crate::string_utils::unescape_string_netname(&local_name);
    let text_is_bus =
        reduced_text_is_bus_in_connected_component(schematic, connected_component, &bus_text);
    let members = if text_is_bus {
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

    ReducedProjectConnection {
        net_code: 0,
        connection_type: reduced_project_connection_type_from_text(&local_name, text_is_bus),
        name: full_name.clone(),
        local_name,
        full_local_name: full_name,
        sheet_instance_path: sheet_instance_path.into(),
        members,
    }
}

pub(super) fn reduced_bus_members_inner(
    schematic: &Schematic,
    text: &str,
    active_aliases: &mut BTreeSet<String>,
) -> Vec<String> {
    reduced_bus_member_full_local_names(&collect_reduced_bus_member_objects_inner(
        schematic,
        text,
        "",
        "",
        active_aliases,
    ))
}

pub(super) fn split_reduced_bus_group_members(inner: &str) -> Vec<String> {
    let mut members = Vec::new();
    let mut current = String::new();
    let mut depth = 0usize;
    let mut escaped = false;

    for ch in inner.chars() {
        if escaped {
            current.push(ch);
            escaped = false;
            continue;
        }

        match ch {
            '\\' => {
                current.push(ch);
                escaped = true;
            }
            '{' => {
                depth += 1;
                current.push(ch);
            }
            '}' => {
                depth = depth.saturating_sub(1);
                current.push(ch);
            }
            _ if ch.is_whitespace() && depth == 0 => {
                if !current.is_empty() {
                    members.push(current);
                    current = String::new();
                }
            }
            _ => current.push(ch),
        }
    }

    if !current.is_empty() {
        members.push(current);
    }

    members
}

pub(super) fn reduced_bus_vector_members(text: &str) -> Option<Vec<String>> {
    let (prefix, suffix) = text.split_once('[')?;
    let range = suffix.strip_suffix(']')?;
    let (start, end) = range.split_once("..")?;
    let start = start.parse::<i32>().ok()?;
    let end = end.parse::<i32>().ok()?;
    // NET_SETTINGS::ParseBusVector normalizes descending ranges before assigning
    // member indices. This matters when buses of different widths meet.
    Some(
        (start.min(end)..=start.max(end))
            .map(|index| format!("{prefix}{index}"))
            .collect(),
    )
}

pub(crate) fn reduced_bus_member_full_local_names(members: &[ReducedBusMember]) -> Vec<String> {
    let mut names = Vec::new();

    fn collect(members: &[ReducedBusMember], names: &mut Vec<String>) {
        for member in members {
            if member.kind == ReducedBusMemberKind::Bus {
                collect(&member.members, names);
            } else {
                names.push(member.full_local_name.clone());
            }
        }
    }

    collect(members, &mut names);
    names
}

pub(super) fn reduced_bus_member_leaf_objects(members: &[ReducedBusMember]) -> Vec<ReducedBusMember> {
    let mut leaves = Vec::new();

    fn collect(members: &[ReducedBusMember], leaves: &mut Vec<ReducedBusMember>) {
        for member in members {
            if member.kind == ReducedBusMemberKind::Bus {
                collect(&member.members, leaves);
            } else {
                leaves.push(member.clone());
            }
        }
    }

    collect(members, &mut leaves);
    leaves
}

#[cfg_attr(not(test), allow(dead_code))]
// Upstream parity: reduced local analogue for `CONNECTION_GRAPH::matchBusMember()`. This is not a
// 1:1 KiCad live-connection remap because the Rust tree still matches reduced member snapshots
// instead of `SCH_CONNECTION*`, but it now preserves the same exercised rule split:
// - vector buses remap by vector index even if the visible member name changes
// - bus groups remap by local member name
// Remaining divergence is fuller live `SCH_CONNECTION*` member identity outside the exercised
// reduced snapshot matcher.
pub(super) fn match_reduced_bus_member<'a>(
    bus_members: &'a [ReducedBusMember],
    search: &ReducedBusMember,
) -> Option<&'a ReducedBusMember> {
    let search_has_vector_index = search.vector_index.is_some();

    for member in bus_members {
        if let Some(search_index) = search.vector_index {
            if member.vector_index == Some(search_index) {
                return Some(member);
            }
        }

        if member.kind == ReducedBusMemberKind::Bus {
            if let Some(found) = match_reduced_bus_member(&member.members, search) {
                return Some(found);
            }
        } else if !search_has_vector_index && member.local_name == search.local_name {
            return Some(member);
        }
    }

    None
}

pub(super) fn clone_live_bus_member_into_live_bus_member(
    target: &mut LiveProjectBusMember,
    source: &LiveProjectBusMember,
) {
    let existing_vector_index = target.vector_index;

    target.net_code = source.net_code;
    target.name = source.name.clone();
    if target.local_name.is_empty() {
        target.local_name = source.local_name.clone();
    }
    target.full_local_name = source.full_local_name.clone();
    target.kind = source.kind.clone();
    if existing_vector_index.is_some() {
        target.vector_index = existing_vector_index;
    } else {
        target.vector_index = source.vector_index;
    }

    if matches!(target.kind, ReducedBusMemberKind::Bus)
        && matches!(source.kind, ReducedBusMemberKind::Bus)
    {
        let existing_members = target.members.clone();
        if existing_members.is_empty() {
            target.members = source.members.clone();
        } else {
            target.members = existing_members;

            let clone_limit = target.members.len().min(source.members.len());
            for index in 0..clone_limit {
                if Rc::ptr_eq(&target.members[index], &source.members[index]) {
                    continue;
                }
                clone_live_bus_member_into_live_bus_member(
                    &mut target.members[index].borrow_mut(),
                    &source.members[index].borrow(),
                );
            }

            if target.members.len() > source.members.len() {
                target.members.truncate(source.members.len());
            } else if target.members.len() < source.members.len() {
                target
                    .members
                    .extend(source.members[target.members.len()..].iter().cloned());
            }
        }
    } else {
        target.members = source.members.clone();
    }
}

pub(super) fn clone_live_bus_member_handle_into_live_bus_member_handle(
    target: &LiveProjectBusMemberHandle,
    source: &LiveProjectBusMemberHandle,
) {
    if Rc::ptr_eq(target, source) {
        return;
    }

    // Upstream parity: local live member analogue for the recursive `SCH_CONNECTION::Clone()`
    // member path. Active clone now reads the shared live source member directly instead of
    // snapshotting it into a temporary reduced member first, which keeps recursive replay on the
    // same live owner graph through member refresh. Remaining divergence is fuller live
    // member/pointer ownership on the shared connection/subgraph graph.
    let source = source.borrow();
    clone_live_bus_member_into_live_bus_member(&mut target.borrow_mut(), &source);
}

pub(super) fn clone_live_bus_member_into_live_connection_owner(
    target: &mut LiveProjectConnection,
    source: &LiveProjectBusMember,
    sheet_instance_path: &str,
) {
    target.clone_from_live_bus_member(source, sheet_instance_path);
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

pub(super) fn reduced_subgraph_driver_connection(
    subgraph: &ReducedProjectSubgraphEntry,
) -> ReducedProjectConnection {
    subgraph.driver_connection.clone()
}


// upstream: CONNECTION_GRAPH::updateItemConnectivity() point-member snapshot surface
// parity_status: partial
// local_kind: local-only-transitional
// divergence: callers outside the graph still consume reduced point/member snapshots
// local_only_reason: preserves existing shared snapshot consumers during graph migration
// replaced_by: live graph item lookup and connected-item ownership
// remove_when: all snapshot consumers have moved to graph-owned items
#[cfg_attr(not(test), allow(dead_code))]
pub(crate) fn collect_connection_points(
    schematic: &Schematic,
) -> BTreeMap<PointKey, ConnectionPointSnapshot> {
    collect_connection_points_for_sheet(schematic, None)
}

// upstream: CONNECTION_GRAPH::updateItemConnectivity() connection-map point gathering
// parity_status: partial
// local_kind: local-only-transitional
// divergence: projects point members from the reduced S-expression model and omits the native
// screen R-tree, integer internal-unit keys, and item-specific GetConnectionPoints implementations
// local_only_reason: feeds existing snapshot consumers and the in-progress connected-item builder
// replaced_by: graph-owned native item point map
// remove_when: all snapshot consumers and the transitional cache builder are retired
pub(crate) fn collect_connection_points_for_sheet(
    schematic: &Schematic,
    sheet_path: Option<&LoadedSheetPath>,
) -> BTreeMap<PointKey, ConnectionPointSnapshot> {
    let mut snapshot = BTreeMap::new();

    for (source_item_index, item) in schematic.screen.items.iter().enumerate() {
        match item {
            SchItem::Symbol(symbol) => {
                for pin in projected_symbol_pins(symbol, source_item_index, sheet_path) {
                    push_connection_member(&mut snapshot, pin);
                }
            }
            SchItem::Sheet(sheet) => {
                for (pin_index, pin) in sheet.pins.iter().enumerate() {
                    push_connection_member(
                        &mut snapshot,
                        ConnectionMember {
                            kind: ConnectionMemberKind::SheetPin,
                            source_item: ConnectionItemIdentity::SheetPin {
                                screen_item_index: source_item_index,
                                pin_index,
                            },
                            at: pin.at,
                            symbol_uuid: None,
                            pin_number: None,
                            electrical_type: None,
                            is_bus_label: false,
                            visible: pin.visible,
                        },
                    );
                }
            }
            SchItem::Wire(line) => {
                for point in &line.points {
                    push_connection_member(
                        &mut snapshot,
                        screen_item_connection_member(
                            ConnectionMemberKind::Wire,
                            *point,
                            source_item_index,
                            None,
                            true,
                            false,
                        ),
                    );
                }
            }
            SchItem::Bus(line) => {
                for point in &line.points {
                    push_connection_member(
                        &mut snapshot,
                        screen_item_connection_member(
                            ConnectionMemberKind::Bus,
                            *point,
                            source_item_index,
                            None,
                            true,
                            false,
                        ),
                    );
                }
            }
            SchItem::BusEntry(entry) => {
                for point in [entry.at, bus_entry_end_point(entry)] {
                    push_connection_member(
                        &mut snapshot,
                        screen_item_connection_member(
                            ConnectionMemberKind::BusEntry,
                            point,
                            source_item_index,
                            None,
                            true,
                            false,
                        ),
                    );
                }
            }
            SchItem::Label(label) => {
                push_connection_member(
                    &mut snapshot,
                    screen_item_connection_member(
                        ConnectionMemberKind::Label,
                        label.at,
                        source_item_index,
                        None,
                        true,
                        reduced_text_has_bus_syntax(&label.text),
                    ),
                );
            }
            SchItem::Junction(junction) => {
                push_connection_member(
                    &mut snapshot,
                    screen_item_connection_member(
                        ConnectionMemberKind::Junction,
                        junction.at,
                        source_item_index,
                        None,
                        true,
                        false,
                    ),
                );
            }
            SchItem::NoConnect(no_connect) => {
                push_connection_member(
                    &mut snapshot,
                    screen_item_connection_member(
                        ConnectionMemberKind::NoConnectMarker,
                        no_connect.at,
                        source_item_index,
                        None,
                        true,
                        false,
                    ),
                );
            }
            _ => {}
        }
    }

    snapshot
}

// upstream: SCH_ITEM::ConnectionPropagatesTo() overrides for SCH_PIN, SCH_LINE,
// SCH_BUS_WIRE_ENTRY, and label bus types
// parity_status: partial
// local_kind: local-only-transitional
// divergence: bus-entry type and junction layer are inferred from reduced item kind and point
// occupancy; KiCad uses concrete item subclasses and their initialized layers
// local_only_reason: none
// replaced_by: concrete local schematic-item ConnectionPropagatesTo implementations
// remove_when: connected-item construction dispatches through the concrete item owners
pub(super) fn connection_member_propagates_to(
    source: &ConnectionMember,
    target: &ConnectionMember,
    bus_at_point: bool,
) -> bool {
    if source.kind == ConnectionMemberKind::SymbolPin
        && source.electrical_type.as_deref() == Some("no_connect")
    {
        return false;
    }

    match source.kind {
        ConnectionMemberKind::Wire
        | ConnectionMemberKind::Bus
        | ConnectionMemberKind::GraphicLine
            if matches!(
                target.kind,
                ConnectionMemberKind::Wire
                    | ConnectionMemberKind::Bus
                    | ConnectionMemberKind::GraphicLine
            ) =>
        {
            (source.kind == ConnectionMemberKind::Bus) == (target.kind == ConnectionMemberKind::Bus)
        }
        ConnectionMemberKind::BusEntry => {
            !matches!(
                target.kind,
                ConnectionMemberKind::Bus | ConnectionMemberKind::BusEntry
            ) && !(target.kind == ConnectionMemberKind::Junction && bus_at_point)
                && !(target.kind == ConnectionMemberKind::Label && target.is_bus_label)
        }
        _ => true,
    }
}

// upstream: SCH_PIN::IsGlobalPower()
// parity_status: partial
// local_kind: local-only-transitional
// divergence: uses reduced library-symbol power flags, base pin type, and pin visibility without
// live alternates or the actual placed SCH_PIN parent link
// local_only_reason: identifies global-power pin owners during the connection-cache prototype
// replaced_by: SCH_PIN::IsGlobalPower() on live per-occurrence pin children
// remove_when: graph item state is initialized from native pin objects
pub(super) fn connection_member_is_global_power_pin(symbol: &Symbol, pin: &ConnectionMember) -> bool {
    pin.kind == ConnectionMemberKind::SymbolPin
        && pin.electrical_type.as_deref() == Some("power_in")
        && symbol
            .lib_symbol
            .as_ref()
            .is_some_and(|lib_symbol| lib_symbol.power || (!lib_symbol.local_power && !pin.visible))
}

// upstream: SCH_PIN::GetDefaultNetName( aSheet )
// parity_status: partial
// local_kind: local-only-transitional
// divergence: uses reduced projected pin payloads and local default-name rules; effective alternate
// names/types are projected, but KiCad pin cache state, exact UUID/reference fallback, and
// instance-unit suffix behavior still need direct parity coverage
// local_only_reason: records the name initialized before connected-item processing
// replaced_by: live SCH_PIN::GetDefaultNetName() on the occurrence-owned pin object
// remove_when: graph initialization invokes the native-shaped pin owner
pub(super) fn projected_pin_default_net_name(
    inputs: &ReducedProjectGraphInputs<'_>,
    sheet_path: &LoadedSheetPath,
    symbol: &Symbol,
    pin: &ProjectedSymbolPin,
    unit_pins: &[ProjectedSymbolPin],
) -> Option<String> {
    let is_power_pin = pin.electrical_type.as_deref() == Some("power_in");
    let lib_symbol = symbol.lib_symbol.as_ref();
    if is_power_pin && lib_symbol.is_some_and(|library| library.power || library.local_power) {
        return resolved_symbol_text_property_value(
            inputs.schematics,
            inputs.sheet_paths,
            sheet_path,
            inputs.project,
            inputs.current_variant,
            symbol,
            "Value",
        )
        .map(|name| crate::string_utils::escape_string_netname(&name));
    }

    if is_power_pin
        && !pin.visible
        && lib_symbol.is_some_and(|library| !library.power && !library.local_power)
    {
        return Some(crate::string_utils::escape_string_netname(
            pin.base_name.as_deref().unwrap_or("??"),
        ));
    }

    let reference = resolved_symbol_text_property_value(
        inputs.schematics,
        inputs.sheet_paths,
        sheet_path,
        inputs.project,
        inputs.current_variant,
        symbol,
        "Reference",
    );
    let unit_number = symbol
        .instances
        .iter()
        .find(|instance| instance.path == sheet_path.instance_path)
        .and_then(|instance| instance.unit)
        .or(symbol.unit)
        .unwrap_or(1);
    reduced_symbol_pin_default_net_name_for_unit(
        symbol,
        pin,
        unit_pins,
        false,
        reference.as_deref(),
        Some(schematic_subreference(inputs.project, unit_number)),
    )
}

// upstream: SCHEMATIC_SETTINGS::SubReference()
// parity_status: partial
// local_kind: local-only-transitional
// divergence: reads the typed project settings slice rather than the live SCHEMATIC_SETTINGS
// local_only_reason: supplies the configured per-unit token while the loader remains a parsed tree
// replaced_by: live schematic settings owner when pin connections become native objects
// remove_when: graph pin naming reads GetRef(aPath, true) from the occurrence-owned symbol
pub(crate) fn schematic_subreference(
    project: Option<&crate::loader::LoadedProjectSettings>,
    unit_number: i32,
) -> String {
    schematic_subreference_with_separator(project, unit_number, true)
}

// upstream: SCHEMATIC_SETTINGS::SubReference( aUnit, aAddSeparator )
// parity_status: partial
// local_kind: local-only-transitional
// divergence: reads the typed project settings slice rather than the live SCHEMATIC_SETTINGS
// local_only_reason: supplies the configured per-unit token while the loader remains a parsed tree
// replaced_by: live schematic settings owner when pin connections become native objects
// remove_when: graph pin naming reads GetRef(aPath, true) from the occurrence-owned symbol
pub(crate) fn schematic_subreference_with_separator(
    project: Option<&crate::loader::LoadedProjectSettings>,
    unit_number: i32,
    add_separator: bool,
) -> String {
    if unit_number < 1 {
        return String::new();
    }

    let settings = project.map(|project| &project.schematic);
    let separator = settings.map_or(0, |settings| settings.subpart_id_separator);
    let first_id = settings.map_or(i32::from(b'A'), |settings| settings.subpart_first_id);
    let mut suffix = String::new();
    if add_separator && separator != 0 {
        if let Some(separator) = char::from_u32(separator as u32) {
            suffix.push(separator);
        }
    }

    if (i32::from(b'0')..=i32::from(b'9')).contains(&first_id) {
        suffix.push_str(&unit_number.to_string());
    } else if let Some(first_id) = char::from_u32(first_id as u32) {
        suffix.push_str(&crate::model::letter_sub_reference(unit_number, first_id));
    }
    suffix
}

// upstream: SCH_SCREEN::GetBusesAndWires() candidate membership used by CONNECTION_GRAPH
// parity_status: partial
// local_kind: local-only-transitional
// divergence: applies IsPointOnSegment's integer-IU math to projected endpoints instead of native
// line handles and screen query results
// local_only_reason: provides exact midpoint membership for the current modeled line items
// replaced_by: SCH_SCREEN::GetBusesAndWires() returning live SCH_LINE objects
// remove_when: CONNECTION_GRAPH cache uses occurrence screen item handles
pub(super) fn line_item_identity_at(
    item: &SchItem,
    screen_item_index: usize,
    at: [f64; 2],
) -> Option<ConnectionItemIdentity> {
    match item {
        SchItem::Wire(line) | SchItem::Bus(line)
            if line
                .points
                .windows(2)
                .any(|pair| point_on_kicad_segment(at, pair[0], pair[1])) =>
        {
            Some(ConnectionItemIdentity::ScreenItem { screen_item_index })
        }
        _ => None,
    }
}

// upstream: kimath::IsPointOnSegment used by SCH_SCREEN::GetBusesAndWires()
// parity_status: partial
// local_kind: local-only-transitional
// divergence: applies exact cross-product and dot-product checks to projected integer-IU points
// local_only_reason: keeps midpoint membership separate from tolerance-based SCH_LINE::HitTest
// replaced_by: direct IsPointOnSegment call on live SCH_LINE endpoints
// remove_when: connected-item construction uses native screen line objects
pub(super) fn point_on_kicad_segment(at: [f64; 2], start: [f64; 2], end: [f64; 2]) -> bool {
    let to_iu = |point: [f64; 2]| {
        [
            (point[0] * IU_PER_MM).round() as i64,
            (point[1] * IU_PER_MM).round() as i64,
        ]
    };
    let start = to_iu(start);
    let end = to_iu(end);
    let point = to_iu(at);
    let segment = [end[0] - start[0], end[1] - start[1]];
    let offset = [point[0] - start[0], point[1] - start[1]];
    let cross = i128::from(segment[0]) * i128::from(offset[1])
        - i128::from(segment[1]) * i128::from(offset[0]);
    if cross != 0 {
        return false;
    }

    let segment_dot_offset = i128::from(segment[0]) * i128::from(offset[0])
        + i128::from(segment[1]) * i128::from(offset[1]);
    let offset_norm = i128::from(offset[0]) * i128::from(offset[0])
        + i128::from(offset[1]) * i128::from(offset[1]);
    segment_dot_offset >= offset_norm
}

// upstream: SCH_LINE::HitTest( position, -1 ) used for overlapping-label connectivity
// parity_status: partial
// local_kind: local-only-transitional
// divergence: reproduces the integer segment-distance tolerance on projected coordinates, without
// native SCH_LINE pen-width or live coordinate state
// local_only_reason: keeps the label-overlap branch distinct from exact junction midpoint tests
// replaced_by: native SCH_LINE::HitTest on screen-owned candidates
// remove_when: updateItemConnectivity consumes live schematic line objects
pub(super) fn line_item_hit_test_at(item: &SchItem, at: [f64; 2]) -> bool {
    line_item_hit_test_with_accuracy(item, at, -1)
}

// upstream: SCH_LINE::HitTest( position, aAccuracy )
// parity_status: partial
// local_kind: local-only-transitional
// divergence: projects line widths and integer-IU segment distances instead of native line state;
//   `SCH_SCREEN::GetLine()` also raises zero search accuracy to 1 IU before this hit test
// local_only_reason: models GetBus()'s default search and pen-aware hit test while preserving the
// label's separate -1 mode
// replaced_by: native SCH_LINE::HitTest on screen-owned candidates
// remove_when: connected-item construction consumes native screen queries
pub(super) fn line_item_hit_test_with_accuracy(item: &SchItem, at: [f64; 2], accuracy: i32) -> bool {
    let segments = match item {
        SchItem::Wire(line) | SchItem::Bus(line) | SchItem::Polyline(line) => {
            line.points.windows(2)
        }
        _ => return false,
    };

    let to_iu = |point: [f64; 2]| {
        [
            (point[0] * IU_PER_MM).round() as i64,
            (point[1] * IU_PER_MM).round() as i64,
        ]
    };
    let point = to_iu(at);
    let accuracy = if accuracy >= 0 {
        let default_width = match item {
            SchItem::Bus(_) => 0.3048,
            _ => 0.1524,
        };
        let width = match item {
            SchItem::Wire(line) | SchItem::Bus(line) | SchItem::Polyline(line) => line
                .stroke
                .as_ref()
                .and_then(|stroke| stroke.width)
                .filter(|width| *width > 0.0)
                .unwrap_or(default_width),
            _ => default_width,
        };
        i64::from(accuracy) + ((width * IU_PER_MM).round() as i64) / 2
    } else {
        i64::from(accuracy.abs())
    };

    segments.into_iter().any(|segment| {
        let start = to_iu(segment[0]);
        let end = to_iu(segment[1]);
        if point == start || point == end {
            return true;
        }

        segment_hit_test_ius(point, start, end, accuracy)
    })
}

// upstream: kimath::TestSegmentHit() with SEG::SquaredDistance( VECTOR2I )
// parity_status: partial
// local_kind: upstream-native
// divergence: integer endpoints come from the millimeter projection, and this omits native screen
// candidate filtering before the hit test
// local_only_reason: keeps SCH_LINE::HitTest geometry exact while parsed items remain reduced
// replaced_by: native SCH_LINE::HitTest( position, accuracy ) on screen-owned integer items
// remove_when: graph candidate queries use native line handles
pub(super) fn segment_hit_test_ius(point: [i64; 2], start: [i64; 2], end: [i64; 2], accuracy: i64) -> bool {
    let min_x = start[0].min(end[0]);
    let max_x = start[0].max(end[0]);
    let min_y = start[1].min(end[1]);
    let max_y = start[1].max(end[1]);
    if point[0] < min_x - accuracy
        || point[0] > max_x + accuracy
        || point[1] < min_y - accuracy
        || point[1] > max_y + accuracy
    {
        return false;
    }

    if start[0] == end[0] && point[1] > min_y && point[1] < max_y {
        return (point[0] - start[0]).abs() <= accuracy;
    }
    if start[1] == end[1] && point[0] > min_x && point[0] < max_x {
        return (point[1] - start[1]).abs() <= accuracy;
    }

    let ab = [end[0] - start[0], end[1] - start[1]];
    let ap = [point[0] - start[0], point[1] - start[1]];
    let dot = |left: [i64; 2], right: [i64; 2]| {
        i128::from(left[0]) * i128::from(right[0]) + i128::from(left[1]) * i128::from(right[1])
    };
    let projection = dot(ap, ab);
    let point_norm = dot(ap, ap);
    if projection <= 0 {
        return point_norm < i128::from(accuracy + 1).pow(2);
    }

    let segment_norm = dot(ab, ab);
    if projection >= segment_norm {
        let bp = [point[0] - end[0], point[1] - end[1]];
        return dot(bp, bp) < i128::from(accuracy + 1).pow(2);
    }

    let distance_squared =
        point_norm as f64 - (projection as f64 * projection as f64) / segment_norm as f64;
    let distance_squared = if distance_squared < 0.0 || distance_squared > i64::MAX as f64 {
        0
    } else {
        distance_squared.round() as i64
    };
    i128::from(distance_squared) < i128::from(accuracy + 1).pow(2)
}

// upstream: std::map<VECTOR2I, std::vector<SCH_ITEM*>> keyed by integer internal-unit position
// parity_status: partial
// local_kind: local-only-transitional
// divergence: maps approximate floating positions to exact float-bit keys rather than integer IUs
// local_only_reason: reuses current point snapshot keys for the in-progress cache builder
// replaced_by: integer internal-unit point map
// remove_when: cache construction no longer uses reduced point snapshots
pub(super) fn connection_point_key_for_at(
    point_members: &BTreeMap<PointKey, Vec<ConnectionMember>>,
    at: [f64; 2],
) -> PointKey {
    point_members
        .keys()
        .copied()
        .find(|key| point_key_matches(*key, at))
        .unwrap_or_else(|| point_key(at))
}

// upstream: SCH_LINE item insertion into CONNECTION_GRAPH's connection map
// parity_status: partial
// local_kind: local-only-transitional
// divergence: reconstructs a member projection from an item index rather than retaining SCH_LINE
// local_only_reason: bridges reduced point snapshots and the per-item cache prototype
// replaced_by: direct screen-owned SCH_ITEM handles
// remove_when: cache construction owns concrete line identities
pub(super) fn connection_item_member_at(
    schematic: &Schematic,
    item_index: usize,
    at: [f64; 2],
) -> Option<ConnectionMember> {
    let item = schematic.screen.items.get(item_index)?;
    let kind = match item {
        SchItem::Wire(_) => ConnectionMemberKind::Wire,
        SchItem::Bus(_) => ConnectionMemberKind::Bus,
        SchItem::Polyline(_) => ConnectionMemberKind::GraphicLine,
        _ => return None,
    };
    Some(screen_item_connection_member(
        kind, at, item_index, None, true, false,
    ))
}

// upstream: CONNECTION_GRAPH::buildItemSubGraphs() + processSubGraphs()
//   (via merge_inputs_from_cache) as the component source for production
//   subgraph construction
// parity_status: partial
// local_kind: upstream-native
// divergence: cache-derived components regroup the DSU components' member
//   lists by the pre-merge cache build partition (level A) or, for bus-entry
//   interior membership, synthesize layered components from the occurrence
//   snapshot members (level C: copies split by bus/wire layer, unioned by
//   same-point and same-layer cache edges, mirroring the DSU split);
//   adopted only when the corresponding universe-restricted partitions
//   match the DSU oracle exactly, otherwise DSU components are kept.
//   Unioned post-merge regrouping was tried and reverted: it changed
//   legacy_power ERC outcomes and bus naming because downstream
//   pending-subgraph absorption by name is still the production authority.
// local_only_reason: none
// replaced_by: none
// remove_when: none
pub(super) fn cache_derived_connection_components(
    occurrence: &ConnectedItemsForOccurrence,
    schematic: &Schematic,
    sheet_path: &crate::loader::LoadedSheetPath,
    dsu_components: &[ConnectionComponent],
    oracle_components: &[ConnectionComponent],
    point_snapshot: Option<&BTreeMap<PointKey, ConnectionPointSnapshot>>,
    segments: Option<&ReducedSchematicSegments<'_>>,
) -> Option<(Vec<ConnectionComponent>, Vec<MergeSubgraph>, bool)> {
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
    let merged_adapter = merge_inputs_from_cache(occurrence, &built, schematic, sheet_path);
    // Adapter label names are raw texts without shown-text variable
    // resolution; an absorption matched on an unresolved "${...}" name
    // would merge distinct sheet-pin instances downstream resolves apart
    // (e.g. global labels "${NET_NAME}" on two sheet pins). In that case
    // synthesis falls back to the pre-merge build partition and downstream
    // absorption (with shown-text resolution) stays authoritative.
    let merged_on_variable_name = {
        let by_code: BTreeMap<i32, &MergeSubgraph> =
            merged_adapter.iter().map(|sg| (sg.code, sg)).collect();
        merged_adapter.iter().any(|sg| {
            sg.absorbed
                && sg.absorbed_by.is_some_and(|absorber_code| {
                    let absorber = by_code[&absorber_code];
                    sg.driver_connection.short_name.contains("${")
                        || absorber
                            .secondary_connections
                            .iter()
                            .any(|(_, c)| c.short_name.contains("${"))
                })
        })
    };

    let universe: BTreeSet<usize> = occurrence
        .item_order
        .iter()
        .map(|id| id.screen_item_index())
        .collect();
    let (merged_groups, merged_identities) = if merged_on_variable_name {
        (
            built
                .iter()
                .map(|sg| {
                    sg.items
                        .iter()
                        .map(|id| id.screen_item_index())
                        .filter(|parent| universe.contains(parent))
                        .collect()
                })
                .filter(|g: &BTreeSet<usize>| !g.is_empty())
                .collect::<Vec<_>>(),
            built
                .iter()
                .map(|sg| sg.items.clone())
                .filter(|items| {
                    items
                        .iter()
                        .any(|id| universe.contains(&id.screen_item_index()))
                })
                .collect::<Vec<_>>(),
        )
    } else {
        (
            merged_adapter
                .iter()
                .filter(|sg| !sg.absorbed)
                .map(|sg| {
                    sg.items
                        .iter()
                        .map(|id| id.screen_item_index())
                        .filter(|parent| universe.contains(parent))
                        .collect()
                })
                .filter(|g: &BTreeSet<usize>| !g.is_empty())
                .collect::<Vec<_>>(),
            merged_adapter
                .iter()
                .filter(|sg| !sg.absorbed)
                .map(|sg| sg.items.clone())
                .filter(|items| {
                    items
                        .iter()
                        .any(|id| universe.contains(&id.screen_item_index()))
                })
                .collect::<Vec<_>>(),
        )
    };
    // The gate oracle is the unsplit DSU partition: on split_bus_wires
    // screens the production DSU components are layered copies, while
    // synthesis below regroups those layered components by identity subset.
    let dsu_groups: BTreeSet<BTreeSet<usize>> = oracle_components
        .iter()
        .map(|c| {
            c.source_items
                .keys()
                .copied()
                .filter(|parent| universe.contains(parent))
                .collect()
        })
        .filter(|g: &BTreeSet<usize>| !g.is_empty())
        .collect();
    // Gate on the pre-merge build partitions: DSU components are the
    // pre-absorption oracle, while synthesized components below regroup
    // them by the post-merge (absorption) partition.
    let built_group_set: BTreeSet<BTreeSet<usize>> = built
        .iter()
        .map(|sg| {
            sg.items
                .iter()
                .map(|id| id.screen_item_index())
                .filter(|parent| universe.contains(parent))
                .collect()
        })
        .filter(|g: &BTreeSet<usize>| !g.is_empty())
        .collect();
    let constituent_groups: BTreeSet<BTreeSet<usize>> = dsu_components
        .iter()
        .map(|c| {
            c.source_items
                .keys()
                .copied()
                .filter(|parent| universe.contains(parent))
                .collect()
        })
        .filter(|g: &BTreeSet<usize>| !g.is_empty())
        .collect();
    let (mut merged_groups, mut merged_identities) = (merged_groups, merged_identities);
    if built_group_set != dsu_groups || constituent_groups != dsu_groups {
        // Level B gate: bus-entry interior membership joins entry and bus
        // subgraphs through m_connected_bus_item bus-neighbor links (not
        // raw ConnectedItems edges), so compare DSU against the post-merge
        // bus-linked union instead of the pre-merge build partition.
        let merged = merge_inputs_from_cache(occurrence, &built, schematic, sheet_path);
        let live_codes: BTreeSet<i32> = merged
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
        for sg in &merged {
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
        for sg in &merged {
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
        let linked_groups: BTreeSet<BTreeSet<usize>> = linked_identities
            .iter()
            .map(|items| {
                items
                    .iter()
                    .map(|id| id.screen_item_index())
                    .filter(|parent| universe.contains(parent))
                    .collect()
            })
            .filter(|g: &BTreeSet<usize>| !g.is_empty())
            .collect();
        if true {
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
            let owned_view;
            let segments_data = match segments {
                Some(segments) => segments,
                None => {
                    owned_segments = ReducedSchematicSegmentsOwned::from_schematic(schematic);
                    owned_view = owned_segments.as_view();
                    &owned_view
                }
            };
            let wire_segments = segments_data.wire_segments;
            let bus_segments = segments_data.bus_segments;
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
            // not a ConnectedItems edge); union bus-layer copies along
            // segment containment, mirroring DSU segment grouping.
            for (entry_index, item) in schematic.screen.items.iter().enumerate() {
                let SchItem::BusEntry(entry) = item else {
                    continue;
                };
                let entry_node = (
                    ConnectionItemIdentity::ScreenItem {
                        screen_item_index: entry_index,
                    },
                    true,
                );
                if !uf.contains_key(&entry_node) {
                    continue;
                }
                for endpoint in [entry.at, bus_entry_end_point(entry)] {
                    for (bus_index, bus_item) in schematic.screen.items.iter().enumerate() {
                        let SchItem::Bus(line) = bus_item else {
                            continue;
                        };
                        let on_bus = line.points.windows(2).any(|pair| {
                            !points_equal(pair[0], pair[1])
                                && point_on_kicad_segment(endpoint, pair[0], pair[1])
                        });
                        if !on_bus {
                            continue;
                        }
                        let bus_node = (
                            ConnectionItemIdentity::ScreenItem {
                                screen_item_index: bus_index,
                            },
                            true,
                        );
                        if uf.contains_key(&bus_node) {
                            let ra = find_copy(&mut uf, entry_node);
                            let rb = find_copy(&mut uf, bus_node);
                            if ra != rb {
                                uf.insert(rb, ra);
                            }
                        }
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
            let mut merged_any_absorption = false;
            let (survivor_by_identity, absorbed_survivors): (
                BTreeMap<ConnectionItemIdentity, i32>,
                BTreeSet<i32>,
            ) = if merged_on_variable_name {
                (BTreeMap::new(), BTreeSet::new())
            } else {
                let absorbed_by_code: BTreeMap<i32, i32> = merged
                    .iter()
                    .filter_map(|sg| sg.absorbed_by.map(|root| (sg.code, root)))
                    .collect();
                let resolve_root = |mut code: i32| {
                    while let Some(parent) = absorbed_by_code.get(&code).copied() {
                        code = parent;
                    }
                    code
                };
                (
                    merged
                        .iter()
                        .flat_map(|sg| {
                            let root = resolve_root(sg.code);
                            sg.items.iter().map(move |item| (*item, root))
                        })
                        .collect(),
                    merged
                        .iter()
                        .filter(|sg| sg.absorbed)
                        .map(|sg| resolve_root(sg.code))
                        .collect(),
                )
            };
            let layered: BTreeMap<(ConnectionItemIdentity, usize), ConnectionComponent> =
                if merged_on_variable_name {
                    layered
                        .into_iter()
                        .enumerate()
                        .map(|(index, ((identity, _layer), component))| {
                            ((identity, index), component)
                        })
                        .collect()
                } else {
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
                                    // Junction/bus-entry-only components:
                                    // identities carry no (or only their own
                                    // unabsorbed) survivor entry; map them
                                    // through
                                    // identities carry no survivor entry;
                                    // map them through a DSU constituent
                                    // containing the same member identity,
                                    // preferring constituents whose survivor
                                    // actually absorbed other groups (split
                                    // DSU copies of one junction can belong
                                    // to both a bus and a wire constituent).
                                    component.members.iter().find_map(|m| {
                                        let mut first_survivor: Option<i32> = None;
                                        for c in dsu_components.iter().filter(|c| {
                                            c.members
                                                .iter()
                                                .any(|dm| dm.source_item == m.source_item)
                                        }) {
                                            let survivor = c
                                                .members
                                                .iter()
                                                .filter(|dm| {
                                                    !matches!(
                                                        dm.kind,
                                                        ConnectionMemberKind::BusEntry
                                                            | ConnectionMemberKind::Junction
                                                    )
                                                })
                                                .find_map(|dm| {
                                                    survivor_by_identity
                                                        .get(&dm.source_item)
                                                        .copied()
                                                })
                                                .or_else(|| {
                                                    c.members.iter().find_map(|dm| {
                                                        survivor_by_identity
                                                            .get(&dm.source_item)
                                                            .copied()
                                                    })
                                                });
                                            match survivor {
                                                Some(code)
                                                    if absorbed_survivors.contains(&code) =>
                                                {
                                                    return Some(code);
                                                }
                                                Some(code) => {
                                                    if first_survivor.is_none() {
                                                        first_survivor = Some(code);
                                                    }
                                                }
                                                None => {}
                                            }
                                        }
                                        first_survivor
                                    })
                                })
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
                        merged_any_absorption =
                            survivor_component_counts.values().any(|count| *count > 1);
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
                    }
                };
            let layered_groups: BTreeSet<BTreeSet<usize>> = layered
                .values()
                .map(|c| {
                    c.source_items
                        .keys()
                        .copied()
                        .filter(|parent| universe.contains(parent))
                        .collect()
                })
                .filter(|g: &BTreeSet<usize>| !g.is_empty())
                .collect();
            let constituent_groups: BTreeSet<BTreeSet<usize>> = dsu_components
                .iter()
                .map(|c| {
                    c.source_items
                        .keys()
                        .copied()
                        .filter(|parent| universe.contains(parent))
                        .collect()
                })
                .filter(|g: &BTreeSet<usize>| !g.is_empty())
                .collect();
            // Expected: DSU constituents merged per absorbed survivor
            // (bus constituents legitimately carry bus-entry parents
            // that also appear in wire constituents).
            let expected_merged: BTreeSet<BTreeSet<usize>> = if merged_any_absorption {
                let mut by_survivor: BTreeMap<i32, BTreeSet<usize>> = BTreeMap::new();
                let mut sets: BTreeSet<BTreeSet<usize>> = BTreeSet::new();
                for comp in dsu_components {
                    let parents: BTreeSet<usize> = comp
                        .source_items
                        .keys()
                        .copied()
                        .filter(|parent| universe.contains(parent))
                        .collect();
                    if parents.is_empty() {
                        continue;
                    }
                    let survivor = comp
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
                            comp.members
                                .iter()
                                .find_map(|m| survivor_by_identity.get(&m.source_item).copied())
                        });
                    match survivor {
                        Some(code) if absorbed_survivors.contains(&code) => {
                            by_survivor.entry(code).or_default().extend(parents);
                        }
                        _ => {
                            sets.insert(parents);
                        }
                    }
                }
                sets.extend(by_survivor.into_values());
                sets
            } else {
                constituent_groups.clone()
            };
            let expected_groups: &BTreeSet<BTreeSet<usize>> = &expected_merged;
            if layered_groups != *expected_groups {
                // Level D: accept when the layered (cache-derived)
                // partition refines the DSU constituent partition at
                // identity level — DSU geometric assignment merges
                // interior-point pins into segment components that the
                // cache correctly keeps separate (upstream pairwise
                // bus_connection_ok / propagation rules). Refinement is
                // checked against unmerged DSU constituents; absorbed
                // survivor merges already handled by expected_groups.
                let constituent_identities: Vec<BTreeSet<ConnectionItemIdentity>> =
                    dsu_components
                        .iter()
                        .map(|c| {
                            c.members
                                .iter()
                                .map(|m| m.source_item)
                                .filter(|id| universe.contains(&id.screen_item_index()))
                                .collect()
                        })
                        .collect();
                let layered_refines = layered.values().all(|c| {
                    let identities: BTreeSet<ConnectionItemIdentity> = c
                        .members
                        .iter()
                        .map(|m| m.source_item)
                        .filter(|id| universe.contains(&id.screen_item_index()))
                        .collect();
                    !identities.is_empty()
                        && constituent_identities
                            .iter()
                            .any(|constituent| identities.is_subset(constituent))
                });
                if !layered_refines {
                    // Level D (merge direction): DSU layered constituents
                    // split a bus entry across copies (one per endpoint
                    // segment); the cache correctly merges them through
                    // the entry item. Accept when merging expected groups
                    // that share a bus-entry parent reproduces the layered
                    // partition exactly.
                    let expected_vec: Vec<&BTreeSet<usize>> = expected_groups.iter().collect();
                    let mut buslink_parent: Vec<usize> =
                        (0..expected_vec.len()).collect();
                    fn find_buslink(parent: &mut [usize], mut x: usize) -> usize {
                        while parent[x] != x {
                            let next = parent[x];
                            parent[x] = parent[next];
                            x = next;
                        }
                        x
                    }
                    for (ei, group) in expected_vec.iter().enumerate() {
                        for parent_index in group.iter().copied() {
                            let is_bus_entry = matches!(
                                schematic.screen.items.get(parent_index),
                                Some(SchItem::BusEntry(_))
                            );
                            if !is_bus_entry {
                                continue;
                            }
                            for (ej, other) in expected_vec.iter().enumerate() {
                                if other.contains(&parent_index) {
                                    let ra = find_buslink(&mut buslink_parent, ei);
                                    let rb = find_buslink(&mut buslink_parent, ej);
                                    if ra != rb {
                                        buslink_parent[rb] = ra;
                                    }
                                }
                            }
                        }
                    }
                    let mut merged_expected: BTreeSet<BTreeSet<usize>> = BTreeSet::new();
                    let mut by_root: BTreeMap<usize, BTreeSet<usize>> = BTreeMap::new();
                    for (ei, group) in expected_vec.iter().enumerate() {
                        let root = find_buslink(&mut buslink_parent, ei);
                        by_root.entry(root).or_default().extend(group.iter().copied());
                    }
                    merged_expected.extend(by_root.into_values());
                    if merged_expected != layered_groups {
                        return None;
                    }
                }
            }
            let mut synthesized: Vec<ConnectionComponent> =
                layered.into_values().collect();
            for component in dsu_components {
                let has_universe_parent = component
                    .source_items
                    .keys()
                    .any(|parent| universe.contains(parent));
                if !has_universe_parent {
                    synthesized.push(component.clone());
                }
            }
            return Some((synthesized, merged_adapter, merged_on_variable_name));
        }
        #[allow(unreachable_code)]
        {
            merged_groups = linked_groups.into_iter().collect();
            merged_identities = linked_identities;
        }
    }

    // Universe parents/identities per DSU component, computed once
    // instead of per merged group.
    let component_parents: Vec<BTreeSet<usize>> = dsu_components
        .iter()
        .map(|component| {
            component
                .source_items
                .keys()
                .copied()
                .filter(|parent| universe.contains(parent))
                .collect()
        })
        .collect();
    let component_universe_identities: Vec<BTreeSet<ConnectionItemIdentity>> = dsu_components
        .iter()
        .map(|component| {
            component
                .members
                .iter()
                .map(|member| member.source_item)
                .filter(|id| universe.contains(&id.screen_item_index()))
                .collect()
        })
        .collect();

    let mut synthesized: Vec<ConnectionComponent> = Vec::new();
    for (group, identities) in merged_groups.iter().zip(merged_identities.iter()) {
        let mut members: Vec<ConnectionMember> = Vec::new();
        let mut source_items: BTreeMap<usize, BTreeSet<ConnectionMemberKind>> = BTreeMap::new();
        let mut anchor: Option<[f64; 2]> = None;
        for ((component, parents), universe_identities) in dsu_components
            .iter()
            .zip(component_parents.iter())
            .zip(component_universe_identities.iter())
        {
            if parents.is_empty() || !group.is_superset(parents) {
                continue;
            }
            // Parent-level subset inclusion would wrongly pull a second
            // pin's singleton DSU component (same parent, different pin
            // identity) into this group; require identity-level subset for
            // members inside the cache universe.
            if !universe_identities.is_subset(identities) {
                continue;
            }
            if anchor.is_none() {
                anchor = Some(component.anchor);
            }
            members.extend(component.members.iter().cloned());
            for (parent, kinds) in &component.source_items {
                source_items.entry(*parent).or_default().extend(kinds.iter().copied());
            }
        }
        synthesized.push(ConnectionComponent {
            anchor: anchor.unwrap_or([0.0, 0.0]),
            members,
            source_items,
        });
    }
    // DSU components outside the cache universe keep their own entries.
    for (component, parents) in dsu_components.iter().zip(component_parents.iter()) {
        if parents.is_empty() {
            synthesized.push(component.clone());
        }
    }
    Some((synthesized, merged_adapter, merged_on_variable_name))
}

// upstream: CONNECTION_GRAPH::updateItemConnectivity() and SCH_ITEM::ConnectedItems(sheet)
// parity_status: partial
// local_kind: local-only-transitional
// divergence: models per-occurrence identities, projected pin names/global-power state, and
// adjacency membership; native pointer ordering, pointer-level sort/unique behavior,
// connection-object reset/dirty state, and live SCH_ITEM/SCH_PIN objects remain approximate or
// unported
// local_only_reason: source identities stand in for native addresses until a native item-level
// diagnostic can observe ConnectedItems() order
// replaced_by: live SCH_ITEM::ConnectedItems(sheet) cache on the connection graph
// remove_when: graph construction consumes these item edges and this reduced snapshot is retired
pub(super) fn update_item_connectivity(
    inputs: &ReducedProjectGraphInputs<'_>,
    schematic: &Schematic,
    sheet_path: &LoadedSheetPath,
    screen_index: &crate::screen_rtree::ScreenItemIndex,
    point_snapshot: Option<&BTreeMap<PointKey, ConnectionPointSnapshot>>,
) -> ConnectedItemsForOccurrence {
    let owned_snapshot;
    let point_snapshot = match point_snapshot {
        Some(snapshot) => snapshot,
        None => {
            owned_snapshot = collect_connection_points_for_sheet(schematic, Some(sheet_path));
            &owned_snapshot
        }
    };
    // Overlapping-line queries repeat per point across the label,
    // junction, and ordered-point passes below; cache by rounded IU
    // point (the same key overlapping_at rounds to).
    let mut overlapping_cache: BTreeMap<(i64, i64), std::rc::Rc<Vec<usize>>> = BTreeMap::new();
    let mut overlapping_at_60 = |at: [f64; 2]| -> std::rc::Rc<Vec<usize>> {
        let key = (
            (at[0] * IU_PER_MM).round() as i64,
            (at[1] * IU_PER_MM).round() as i64,
        );
        overlapping_cache
            .entry(key)
            .or_insert_with(|| std::rc::Rc::new(screen_index.overlapping_at(60, at)))
            .clone()
    };

    // connection_point_key_for_at linearly scans point keys;
    // labels/junctions at the same point repeat that scan, so cache
    // by exact coordinate bits within this call.
    let mut resolved_point_keys: BTreeMap<(u64, u64), PointKey> = BTreeMap::new();
    let mut point_members = point_snapshot
        .values()
        .map(|point| (point_key(point.at), point.members.clone()))
        .collect::<BTreeMap<_, _>>();
    let mut cache = ConnectedItemsForOccurrence::default();
    // Recalculate() supplies connectable items in SCH_SCREEN::Items() order. The screen index
    // traversal carries that order; symbols contribute their child pins in GetPins() order.
    for screen_item_index in screen_index.item_order().iter().copied() {
        let Some(item) = schematic.screen.items.get(screen_item_index) else {
            continue;
        };
        match item {
            SchItem::Symbol(symbol) => {
                let unit_pins = projected_symbol_pin_info_for_sheet(symbol, sheet_path);
                for projected_pin in &unit_pins {
                    let pin = ConnectionMember {
                        kind: ConnectionMemberKind::SymbolPin,
                        source_item: ConnectionItemIdentity::SymbolPin {
                            screen_item_index,
                            pin_index: projected_pin.pin_index,
                        },
                        at: projected_pin.at,
                        symbol_uuid: symbol.uuid.clone(),
                        pin_number: projected_pin.number.clone(),
                        electrical_type: projected_pin.electrical_type.clone(),
                        is_bus_label: false,
                        visible: projected_pin.visible,
                    };
                    let identity = pin.source_item;
                    cache.item_order.push(identity);
                    cache.by_item.entry(identity).or_default();
                    cache
                        .connection_types
                        .insert(identity, ReducedProjectConnectionType::Net);
                    let default_name = projected_pin_default_net_name(
                        inputs,
                        sheet_path,
                        symbol,
                        projected_pin,
                        &unit_pins,
                    );
                    cache
                        .default_net_names
                        .insert(identity, default_name.clone());
                    if connection_member_is_global_power_pin(symbol, &pin) {
                        cache.global_power_pins.insert(identity);
                        if let Some(name) = default_name {
                            cache.connection_names.insert(identity, name);
                        }
                    }
                }
            }
            SchItem::Sheet(sheet) => {
                for pin_index in 0..sheet.pins.len() {
                    let identity = ConnectionItemIdentity::SheetPin {
                        screen_item_index,
                        pin_index,
                    };
                    cache.item_order.push(identity);
                    cache.by_item.entry(identity).or_default();
                    cache
                        .connection_types
                        .insert(identity, ReducedProjectConnectionType::None);
                }
            }
            _ => {
                if !matches!(
                    item,
                    SchItem::Wire(_)
                        | SchItem::Bus(_)
                        | SchItem::BusEntry(_)
                        | SchItem::Label(_)
                        | SchItem::Junction(_)
                        | SchItem::NoConnect(_)
                ) {
                    continue;
                }
                let identity = ConnectionItemIdentity::ScreenItem { screen_item_index };
                cache.item_order.push(identity);
                cache.by_item.entry(identity).or_default();
                let connection_type = match item {
                    SchItem::Wire(_) => ReducedProjectConnectionType::Net,
                    SchItem::Bus(_) => ReducedProjectConnectionType::Bus,
                    SchItem::BusEntry(_) => ReducedProjectConnectionType::Net,
                    _ => ReducedProjectConnectionType::None,
                };
                cache.connection_types.insert(identity, connection_type);
            }
        }
    }

    // updateItemConnectivity() adds line items to a label's connection-map point only when at
    // least two lines overlap the label. This intentionally keeps the no-junction ERC condition
    // while making the overlapping lines connected through the label position.
    for item in &schematic.screen.items {
        let SchItem::Label(label) = item else {
            continue;
        };
        let line_candidates = overlapping_at_60(label.at);
        let hit_line_indexes: Vec<usize> = line_candidates
            .iter()
            .copied()
            .filter(|line_index| {
                schematic
                    .screen
                    .items
                    .get(*line_index)
                    .is_some_and(|item| line_item_hit_test_at(item, label.at))
            })
            .collect();
        if hit_line_indexes.len() < 2 {
            continue;
        }

        let key = *resolved_point_keys
            .entry((label.at[0].to_bits(), label.at[1].to_bits()))
            .or_insert_with(|| connection_point_key_for_at(&point_members, label.at));
        let members = point_members.entry(key).or_default();
        for line_index in hit_line_indexes {
            if let Some(member) = connection_item_member_at(schematic, line_index, label.at) {
                members.push(member);
            }
        }
    }

    // Junctions are virtual connection points for bus/wire items which pass through their
    // position without an endpoint, matching the explicit midpoint branch in the upstream pass.
    for item in &schematic.screen.items {
        let SchItem::Junction(junction) = item else {
            continue;
        };
        let key = *resolved_point_keys
            .entry((junction.at[0].to_bits(), junction.at[1].to_bits()))
            .or_insert_with(|| connection_point_key_for_at(&point_members, junction.at));
        let members = point_members.entry(key).or_default();
        for line_index in overlapping_at_60(junction.at).iter().copied() {
            let Some(item) = schematic.screen.items.get(line_index) else {
                continue;
            };
            if let Some(member) = line_item_identity_at(item, line_index, junction.at) {
                let member = ConnectionMember {
                    kind: member_kind_for_line(item),
                    source_item: member,
                    at: junction.at,
                    symbol_uuid: None,
                    pin_number: None,
                    electrical_type: None,
                    is_bus_label: false,
                    visible: true,
                };
                members.push(member);
            }
        }
    }

    let mut ordered_points = point_members.into_iter().collect::<Vec<_>>();
    ordered_points.sort_by_cached_key(|(key, _)| {
        // Bit transform preserving f64::total_cmp order on the
        // decoded point coordinates (including -0.0/NaNs).
        let ordered_bits = |bits: u64| {
            if bits >> 63 == 1 {
                !bits
            } else {
                bits | (1u64 << 63)
            }
        };
        (ordered_bits(key.0), ordered_bits(key.1))
    });

    for (key, mut members) in ordered_points {
        // upstream: connection_vec is sorted by SCH_ITEM* pointer
        // (std::sort + remove_duplicates). For fresh parses allocation
        // order follows file order, so pointer order is screen-index
        // order (pins of a symbol allocated with it, in pin order).
        members.sort_by_cached_key(|member| {
            let pin_index = match &member.source_item {
                ConnectionItemIdentity::SymbolPin { pin_index, .. }
                | ConnectionItemIdentity::SheetPin { pin_index, .. } => *pin_index,
                ConnectionItemIdentity::ScreenItem { .. } => usize::MAX,
            };
            (member.source_item.screen_item_index(), pin_index)
        });
        members.dedup_by_key(|member| member.source_item);
        let at = [f64::from_bits(key.0), f64::from_bits(key.1)];
        let point_line_candidates = overlapping_at_60(at);
        // upstream: SCH_LINE* busLine = screen->GetBus(point); GetBus forwards
        // to SCH_SCREEN::GetLine, which floors accuracy to 1 before
        // SCH_LINE::HitTest adds GetPenWidth()/2, so the threshold is pen/2 + 1.
        let first_bus_item = point_line_candidates.iter().find_map(|index| {
            let item = schematic.screen.items.get(*index)?;
            match item {
                SchItem::Bus(_) if line_item_hit_test_with_accuracy(item, at, 1) => {
                    Some(ConnectionItemIdentity::ScreenItem {
                        screen_item_index: *index,
                    })
                }
                _ => None,
            }
        });
        let bus_at_point = first_bus_item.is_some();

        for member in &members {
            if member.kind == ConnectionMemberKind::Junction && bus_at_point {
                cache.bus_junctions.insert(member.source_item);
            }
            if member.kind == ConnectionMemberKind::BusEntry {
                if let Some(bus_item) = first_bus_item {
                    cache
                        .connected_bus_items
                        .insert(member.source_item, bus_item);
                }
            }
        }

        for connected_item in &members {
            for test_item in &members {
                if connected_item.source_item == test_item.source_item {
                    continue;
                }
                let bus_connection_ok = !(connected_item.kind == ConnectionMemberKind::BusEntry
                    && bus_at_point
                    && test_item.kind != ConnectionMemberKind::Bus)
                    && !(test_item.kind == ConnectionMemberKind::BusEntry
                        && bus_at_point
                        && connected_item.kind != ConnectionMemberKind::Bus);
                if !bus_connection_ok
                    || !connection_member_propagates_to(connected_item, test_item, bus_at_point)
                    || !connection_member_propagates_to(test_item, connected_item, bus_at_point)
                {
                    continue;
                }

                add_connected_item(
                    &mut cache,
                    connected_item.source_item,
                    test_item.source_item,
                );
            }
        }
    }

    for (screen_item_index, item) in schematic.screen.items.iter().enumerate() {
        let SchItem::Symbol(symbol) = item else {
            continue;
        };
        let pins = projected_symbol_pins(symbol, screen_item_index, Some(sheet_path));
        let mut pin_groups = BTreeMap::<String, Vec<ConnectionItemIdentity>>::new();
        for pin in &pins {
            if let Some(number) = pin.pin_number.as_ref() {
                if !pin_groups.contains_key(number.as_str()) {
                    pin_groups.insert(number.clone(), Vec::new());
                }
                pin_groups
                    .get_mut(number.as_str())
                    .expect("pin group bucket just ensured")
                    .push(pin.source_item);
            }
        }
        let Some(lib_symbol) = symbol.lib_symbol.as_ref() else {
            continue;
        };
        let mut jumper_groups = Vec::<Vec<ConnectionItemIdentity>>::new();
        if lib_symbol.duplicate_pin_numbers_are_jumpers {
            jumper_groups.extend(pin_groups.values().cloned());
        }
        let all_unit_pins = projected_symbol_pin_info_all_units(symbol);
        let mut first_pin_by_number = BTreeMap::<String, ConnectionItemIdentity>::new();
        for pin in &all_unit_pins {
            if let Some(number) = pin.number.as_ref() {
                if !first_pin_by_number.contains_key(number.as_str()) {
                    first_pin_by_number.insert(
                        number.clone(),
                        ConnectionItemIdentity::SymbolPin {
                            screen_item_index,
                            pin_index: pin.pin_index,
                        },
                    );
                }
            }
        }
        for group in &lib_symbol.jumper_pin_groups {
            jumper_groups.push(
                group
                    .iter()
                    .filter_map(|number| first_pin_by_number.get(number))
                    .copied()
                    .collect(),
            );
        }
        for group in jumper_groups {
            for (index, left) in group.iter().enumerate() {
                for right in &group[index + 1..] {
                    cache.by_item.entry(*left).or_default();
                    cache.by_item.entry(*right).or_default();
                    add_connected_item(&mut cache, *left, *right);
                    add_connected_item(&mut cache, *right, *left);
                }
            }
        }
    }

    // upstream: SCH_LABEL_BASE::UpdateDanglingState() bus/wire segment branch,
    //   reached from SCH_SCREEN::TestDanglingEnds() after
    //   updateItemConnectivity() and before buildItemSubGraphs()
    // parity_status: partial
    // local_kind: upstream-native
    // divergence: upstream iterates the by-type dangling-end list in R-tree
    //   item order with single-segment SCH_LINE pairs; the local scan follows
    //   screen-index order and tests every window of multi-point local lines.
    //   The exact-position dangling test uses the occurrence point snapshot
    //   instead of DANGLING_END_ITEM lists.
    // local_only_reason: none
    // replaced_by: none
    // remove_when: none
    for (screen_item_index, item) in schematic.screen.items.iter().enumerate() {
        let SchItem::Label(label) = item else {
            continue;
        };
        let label_id = ConnectionItemIdentity::ScreenItem { screen_item_index };
        let dangling = point_snapshot
            .iter()
            .find(|(key, _)| point_key_matches(**key, label.at))
            .is_none_or(|(_, point)| {
                !point.members.iter().any(|member| {
                    member.source_item != label_id
                        && matches!(
                            member.kind,
                            ConnectionMemberKind::SymbolPin
                                | ConnectionMemberKind::SheetPin
                                | ConnectionMemberKind::Label
                                | ConnectionMemberKind::NoConnectMarker
                        )
                })
            });
        if !dangling {
            continue;
        }
        let to_iu = |point: [f64; 2]| {
            [
                (point[0] * IU_PER_MM).round() as i64,
                (point[1] * IU_PER_MM).round() as i64,
            ]
        };
        let point_iu = to_iu(label.at);
        let mut connected_line: Option<ConnectionItemIdentity> = None;
        for want_bus in [true, false] {
            for line_index in screen_index.item_order().iter().copied() {
                let Some(line_item) = schematic.screen.items.get(line_index) else {
                    continue;
                };
                let (line, is_bus) = match line_item {
                    SchItem::Wire(line) => (line, false),
                    SchItem::Bus(line) => (line, true),
                    _ => continue,
                };
                if is_bus != want_bus {
                    continue;
                }
                let hit = line.points.windows(2).any(|pair| {
                    segment_hit_test_ius(point_iu, to_iu(pair[0]), to_iu(pair[1]), 1)
                });
                if hit {
                    connected_line = Some(ConnectionItemIdentity::ScreenItem {
                        screen_item_index: line_index,
                    });
                    break;
                }
            }
            if connected_line.is_some() {
                break;
            }
        }
        if let Some(line_id) = connected_line {
            add_connected_item(&mut cache, label_id, line_id);
            add_connected_item(&mut cache, line_id, label_id);
        }
    }

    cache
}

// upstream: SCH_LINE::GetLayer() mapping to the connection item layer
// parity_status: partial
// local_kind: local-only-transitional
// divergence: infers layer from the reduced Wire/Bus enum variants
// local_only_reason: reconstructs a member projection when adding midpoint lines
// replaced_by: SCH_LINE layer on native screen items
// remove_when: midpoint gathering returns typed native line identities
pub(super) fn member_kind_for_line(item: &SchItem) -> ConnectionMemberKind {
    match item {
        SchItem::Wire(_) => ConnectionMemberKind::Wire,
        SchItem::Bus(_) => ConnectionMemberKind::Bus,
        _ => unreachable!("line member identity requires a wire or bus item"),
    }
}

// Upstream parity: reduced local analogue for the connectable-item counting branch in
// `ERC_TESTER::TestFourWayJunction()`. This is not a 1:1 marker/source-item pass because the Rust
// graph still uses reduced connection-point snapshots instead of live item sets, but it keeps the
// four-way item-kind filter on the connectivity owner instead of making ERC inspect connection
// snapshot internals. Remaining divergence is fuller live item ownership and exact marker
// attachment.
// Upstream parity: per-component analogue for the connectable-item
// counting branch in `ERC_TESTER::TestFourWayJunction()` (per sheet
// occurrence connMap over symbol pins, sheet pins, and wire/bus lines).
// Counts component members at each point over the graph builder's final
// per-occurrence components instead of a per-schematic snapshot scan.
pub(super) fn collect_reduced_subgraph_four_way_junction_points(
    schematic: &Schematic,
    connected_component: &ConnectionComponent,
) -> Vec<ReducedFourWayJunctionPoint> {
    let mut counts: BTreeMap<PointKey, usize> = BTreeMap::new();
    for member in &connected_component.members {
        if matches!(
            member.kind,
            ConnectionMemberKind::SymbolPin
                | ConnectionMemberKind::SheetPin
                | ConnectionMemberKind::Wire
        ) {
            *counts.entry(point_key(member.at)).or_default() += 1;
        }
    }
    counts
        .into_iter()
        .filter(|(_, count)| *count >= 4)
        .map(|(at, _)| ReducedFourWayJunctionPoint {
            schematic_path: schematic.path.clone(),
            at,
        })
        .collect()
}

// Junction members of a final graph-builder component, deduped by point
// (consumers are existence queries for wire-endpoint ownership).
pub(super) fn collect_reduced_subgraph_junction_endpoints(
    schematic: &Schematic,
    connected_component: &ConnectionComponent,
) -> Vec<ReducedJunctionEndpoint> {
    let mut seen = std::collections::BTreeSet::new();
    connected_component
        .members
        .iter()
        .filter(|member| member.kind == ConnectionMemberKind::Junction)
        .filter_map(|member| {
            let at = point_key(member.at);
            seen.insert(at).then_some(ReducedJunctionEndpoint {
                schematic_path: schematic.path.clone(),
                at,
            })
        })
        .collect()
}

pub(super) fn segment_components(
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

pub(super) fn union_point_indexes(point_indexes: &[usize], dsu: &mut DisjointSet) {
    for pair in point_indexes.windows(2) {
        dsu.union(pair[0], pair[1]);
    }
}

pub(super) struct DisjointSet {
    pub(super) parent: Vec<usize>,
}

impl DisjointSet {
    pub(super) fn new(size: usize) -> Self {
        Self {
            parent: (0..size).collect(),
        }
    }

    pub(super) fn find(&mut self, index: usize) -> usize {
        if self.parent[index] != index {
            let root = self.find(self.parent[index]);
            self.parent[index] = root;
        }

        self.parent[index]
    }

    pub(super) fn union(&mut self, lhs: usize, rhs: usize) {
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
// local_kind: local-only-transitional
// divergence: reduced DSU over point snapshots instead of native pointer-identity
//   adjacency; explicit jumper groups now select the first all-units child per
//   number (SCH_SYMBOL::GetPin(number)) while duplicate-number jumpers link all
//   selected-unit pins, matching updateSymbolConnectivity's two branches
// local_only_reason: shared grouped carrier for loader/ERC/export until the live
//   per-item cache (Gate 1) becomes the subgraph owner
// replaced_by: buildItemSubGraphs()/AddItem() over native ConnectedItems adjacency
// remove_when: Gate 2 cutover replaces DSU grouping with live subgraph membership
#[cfg_attr(not(test), allow(dead_code))]
pub(crate) fn collect_connection_components(schematic: &Schematic) -> Vec<ConnectionComponent> {
    collect_connection_components_with_options(schematic, true, None, None, None).0
}

pub(super) fn collect_reduced_graph_connection_components(
    schematic: &Schematic,
    sheet_path: Option<&LoadedSheetPath>,
    point_snapshot: Option<&BTreeMap<PointKey, ConnectionPointSnapshot>>,
    segments: Option<&ReducedSchematicSegments<'_>>,
) -> (Vec<ConnectionComponent>, bool) {
    collect_connection_components_with_options(
        schematic,
        false,
        sheet_path,
        point_snapshot,
        segments,
    )
}

pub(super) struct ReducedSchematicSegments<'a> {
    pub(super) wire_segments: &'a [[[f64; 2]; 2]],
    pub(super) bus_segments: &'a [[[f64; 2]; 2]],
    pub(super) segment_source_items: &'a [usize],
    pub(super) junctions: &'a [[f64; 2]],
    pub(super) has_bus_entry: bool,
}

pub(super) struct ReducedSchematicSegmentsOwned {
    pub(super) wire_segments: Vec<[[f64; 2]; 2]>,
    pub(super) bus_segments: Vec<[[f64; 2]; 2]>,
    pub(super) segment_source_items: Vec<usize>,
    pub(super) junctions: Vec<[f64; 2]>,
    pub(super) has_bus_entry: bool,
}

impl ReducedSchematicSegmentsOwned {
    pub(super) fn from_schematic(schematic: &Schematic) -> Self {
        let wire_segments = collect_wire_segments(schematic);
        let mut bus_segments = Vec::new();
        let mut segment_source_items = Vec::new();
        for (item_index, item) in schematic.screen.items.iter().enumerate() {
            match item {
                SchItem::Wire(line) => {
                    segment_source_items.extend(
                        line.points
                            .windows(2)
                            .filter(|pair| !points_equal(pair[0], pair[1]))
                            .map(|_| item_index),
                    );
                }
                SchItem::Bus(line) => {
                    for pair in line.points.windows(2) {
                        if !points_equal(pair[0], pair[1]) {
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

    pub(super) fn as_view(&self) -> ReducedSchematicSegments<'_> {
        ReducedSchematicSegments {
            wire_segments: &self.wire_segments,
            bus_segments: &self.bus_segments,
            segment_source_items: &self.segment_source_items,
            junctions: &self.junctions,
            has_bus_entry: self.has_bus_entry,
        }
    }
}

pub(super) fn collect_connection_components_with_options(
    schematic: &Schematic,
    include_bus_entry_segments: bool,
    sheet_path: Option<&LoadedSheetPath>,
    point_snapshot: Option<&BTreeMap<PointKey, ConnectionPointSnapshot>>,
    segments: Option<&ReducedSchematicSegments<'_>>,
) -> (Vec<ConnectionComponent>, bool) {
    // The DSU oracle must be occurrence-scoped like the cache it gates:
    // projected pins (unit selection) come from this sheet occurrence.
    let points = match point_snapshot {
        Some(snapshot) => snapshot.values().cloned().collect::<Vec<_>>(),
        None => collect_connection_points_for_sheet(schematic, sheet_path)
            .into_values()
            .collect::<Vec<_>>(),
    };
    let owned_segments;
    let owned_view;
    let segments_data = match segments {
        Some(segments) => segments,
        None => {
            owned_segments = ReducedSchematicSegmentsOwned::from_schematic(schematic);
            owned_view = owned_segments.as_view();
            &owned_view
        }
    };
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
                if !symbol_pin_points.contains_key(&member.symbol_uuid) {
                    symbol_pin_points.insert(member.symbol_uuid.clone(), BTreeMap::new());
                }
                let by_number = symbol_pin_points
                    .get_mut(&member.symbol_uuid)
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
                                    connection_member_matches_projected_symbol_pin(
                                        member, symbol, pin,
                                    )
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
                                            connection_member_matches_projected_symbol_pin(
                                                member,
                                                symbol,
                                                target_pin,
                                            )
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
            anchor: point.at,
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
            let (Some(uuid), Some(number)) = (&member.symbol_uuid, &member.pin_number) else {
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
                    && other.symbol_uuid.as_ref() == Some(uuid)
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
            .filter_map(|m| m.symbol_uuid.clone())
            .collect();
        group.members = kept;
        for member in drained {
            if let Some(uuid) = &member.symbol_uuid {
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
            if let Some(uuid) = &member.symbol_uuid {
                if let Some(symbol_index) = symbol_index_by_uuid.get(uuid) {
                    source_items
                        .entry(*symbol_index)
                        .or_default()
                        .insert(ConnectionMemberKind::SymbolPin);
                }
            }
            singletons.push(ConnectionComponent {
                anchor: member.at,
                members: vec![member],
                source_items,
            });
        }
    }
    components.extend(singletons);

    (components, split_bus_wires)
}

// upstream: CONNECTION_GRAPH::GetNetMap() shared consumer boundary
// parity_status: partial
// local_kind: local-only-transitional
// divergence: groups reduced components and pin snapshots instead of CONNECTION_SUBGRAPH objects;
// it has no live item connection state, graph-owned netcodes, driver item identities, or full
// Recalculate() lifecycle
// local_only_reason: keeps one shared net-map owner while ERC/export callers migrate off independent
// scans
// replaced_by: full CONNECTION_GRAPH::buildItemSubGraphs(), ResolveDrivers(), GetNetMap()
// remove_when: graph consumers read the authoritative live subgraph/net-map owner
// Nested by instance path, then schematic path, then screen
// item index, so lookups borrow both path keys instead of
// cloning them into a tuple key per pin.
pub(super) type ReducedNetMapSymbolCache = std::cell::RefCell<
    BTreeMap<
        String,
        BTreeMap<
            std::path::PathBuf,
            BTreeMap<
                usize,
                (
                    Option<String>,
                    Option<String>,
                    Option<String>,
                    Vec<ProjectedSymbolPin>,
                ),
            >,
        >,
    >,
>;

pub(crate) fn collect_reduced_net_map<FName, FAllow, FReference, FValue>(
    schematic: &Schematic,
    components: &[ConnectionComponent],
    sheet_path: Option<&LoadedSheetPath>,
    sheet_instance_path: &str,
    project: Option<&crate::loader::LoadedProjectSettings>,
    symbol_pin_cache: &ReducedNetMapSymbolCache,
    mut resolve_net_name: FName,
    mut allow_symbol: FAllow,
    mut symbol_reference: FReference,
    mut symbol_value: FValue,
) -> Vec<ReducedNetMapEntry>
where
    FName: FnMut(&ConnectionComponent) -> Option<String>,
    FAllow: FnMut(&Symbol) -> bool,
    FReference: FnMut(&Symbol) -> Option<String>,
    FValue: FnMut(&Symbol) -> Option<String>,
{
    let mut net_map = BTreeMap::<String, Vec<ReducedNetSubgraph>>::new();
    let mut net_name_order = Vec::<String>::new();
    // Per-symbol shown reference/value + occurrence-projected pins come
    // from the caller-owned cache shared across occurrences of this
    // graph build (upstream GetPins(&sheet) results are stable per
    // sheet path) instead of per component/per occurrence recompute.

    for (component_index, component) in components.iter().enumerate() {
        let Some(net_name) = resolve_net_name(component).filter(|name| !name.is_empty()) else {
            continue;
        };
        if !net_map.contains_key(&net_name) {
            net_name_order.push(net_name.clone());
        }

        // Nested by reference, then pin number: same lexicographic
        // (reference, pin) iteration order as the former tuple key,
        // with borrowed lookups instead of per-pin key clones.
        let mut nodes =
            BTreeMap::<String, BTreeMap<String, ReducedNetNode>>::new();
        let mut base_pins = Vec::new();

        // upstream: subgraph pin enumeration from the component's own
        // SCH_PIN members (screen order, then pin order), not a
        // per-component screen scan matched back against members.
        let mut pin_members: Vec<(&ConnectionMember, usize, usize)> = component
            .members
            .iter()
            .filter_map(|member| match member.source_item {
                ConnectionItemIdentity::SymbolPin {
                    screen_item_index,
                    pin_index,
                } => Some((member, screen_item_index, pin_index)),
                _ => None,
            })
            .collect();
        pin_members.sort_by_key(|(_, index, pin_index)| (*index, *pin_index));
        pin_members.dedup_by_key(|(_, index, pin_index)| (*index, *pin_index));

        for (member, symbol_index, pin_index) in pin_members {
            let Some(SchItem::Symbol(symbol)) = schematic.screen.items.get(symbol_index) else {
                continue;
            };

            if !allow_symbol(symbol) {
                continue;
            }

            let entry_owned = {
                let cache = symbol_pin_cache.borrow();
                cache
                    .get(sheet_instance_path)
                    .and_then(|by_path| by_path.get(schematic.path.as_path()))
                    .and_then(|by_index| by_index.get(&symbol_index))
                    .cloned()
            };
            let entry_owned = match entry_owned {
                Some(entry) => entry,
                None => {
                    let shown_reference = symbol_reference(symbol);
                    let shown_value = symbol_value(symbol);
                    let reference =
                        symbol.in_netlist.then(|| shown_reference.clone()).flatten();
                    // upstream: SCH_SYMBOL::GetPins( &sheet ) per occurrence.
                    let unit_pins = sheet_path.map_or_else(
                        || projected_symbol_pin_info(symbol),
                        |sheet_path| projected_symbol_pin_info_for_sheet(symbol, sheet_path),
                    );
                    let entry = (shown_reference, shown_value, reference, unit_pins);
                    symbol_pin_cache
                        .borrow_mut()
                        .entry(sheet_instance_path.to_string())
                        .or_default()
                        .entry(schematic.path.clone())
                        .or_default()
                        .insert(symbol_index, entry.clone());
                    entry
                }
            };
            let (shown_reference, shown_value, reference, unit_pins) = &entry_owned;

            let Some(pin) = projected_pin_by_index(&unit_pins, pin_index) else {
                continue;
            };
            let Some(base_pin_number) = pin.number.clone() else {
                continue;
            };

            if !connection_member_matches_projected_symbol_pin(member, symbol, pin) {
                continue;
            }

                let pinfunction_base = pin.name.clone().and_then(|name| {
                    let trimmed = name.trim();
                    (!trimmed.is_empty()).then_some(name)
                });
                let base_pin = ReducedProjectBasePin {
                    schematic_path: schematic.path.clone(),
                    key: ReducedNetBasePinKey {
                        sheet_instance_path: sheet_instance_path.to_string(),
                        symbol_uuid: symbol.uuid.clone(),
                        at: point_key(pin.at),
                        name: pin.name.clone(),
                        number: pin.number.clone(),
                    },
                    reference: shown_reference.clone(),
                    number: pin.number.clone(),
                    electrical_type: pin.electrical_type.clone(),
                    visible: pin.visible,
                    is_power_symbol: symbol
                        .lib_symbol
                        .as_ref()
                        .is_some_and(|lib_symbol| lib_symbol.power),
                    connection: reduced_initialized_symbol_pin_connection(
                        symbol,
                        pin,
                        sheet_instance_path,
                        shown_value.as_deref(),
                    ),
                    driver_connection: reduced_seeded_symbol_pin_connection(
                        symbol,
                        pin,
                        &unit_pins,
                        sheet_instance_path,
                        shown_reference.as_deref(),
                        project,
                    ),
                    preserve_local_name_on_refresh: reduced_power_pin_driver_priority(symbol, pin)
                        .is_some()
                        && reduced_power_pin_driver_text(symbol, pin).is_some(),
                };
                base_pins.push(base_pin);

                let Some(reference) = reference.as_ref() else {
                    continue;
                };

                // Short-circuited like the former expanded-length
                // check; nth(1) stops after the second value
                // instead of materializing every expanded string.
                let emits_expanded_pinfunction = pinfunction_base.is_some()
                    || crate::string_utils::stacked_pin_notation_values(&base_pin_number)
                        .nth(1)
                        .is_some();

                for pin_number in crate::string_utils::stacked_pin_notation_values(&base_pin_number)
                {
                    let pin_number = pin_number.into_owned();
                    let pinfunction = if emits_expanded_pinfunction {
                        match pinfunction_base.as_ref() {
                            Some(base_name) => Some(format!("{base_name}_{pin_number}")),
                            None => Some(pin_number.clone()),
                        }
                    } else {
                        None
                    };

                    let node_exists = nodes
                        .get(reference.as_str())
                        .is_some_and(|by_pin| by_pin.contains_key(pin_number.as_str()));
                    if !node_exists {
                        nodes
                            .entry(reference.clone())
                            .or_default()
                            .insert(
                                pin_number.clone(),
                                ReducedNetNode {
                                    reference: reference.clone(),
                                    pin: pin_number,
                                    pinfunction,
                                    pintype: pin.electrical_type.clone().unwrap_or_default(),
                                },
                            );
                    }
                }
        }

        net_map
            .entry(net_name)
            .or_default()
            .push(ReducedNetSubgraph {
                component_index,
                anchor: component.anchor,
                has_no_connect: component
                    .members
                    .iter()
                    .any(|member| member.kind == ConnectionMemberKind::NoConnectMarker),
                points: {
                    let mut points: Vec<PointKey> = component
                        .members
                        .iter()
                        .map(|member| point_key(member.at))
                        .collect();
                    points.sort_unstable();
                    points.dedup();
                    points
                },
                nodes: nodes
                    .into_values()
                    .flat_map(|by_pin| by_pin.into_values())
                    .collect(),
                base_pins,
            });
    }

    net_name_order
        .into_iter()
        .filter_map(|name| {
            net_map
                .remove(&name)
                .map(|subgraphs| ReducedNetMapEntry { name, subgraphs })
        })
        .collect()
}

// Upstream parity: reduced local analogue for the project-wide `CONNECTION_GRAPH` owner behind
// `Recalculate()`, `GetNetMap()`, and `GetSubgraphForItem()`. This is not a 1:1 graph owner
// because the Rust tree still lacks real `CONNECTION_SUBGRAPH` objects, live item pointers,
// full `updateItemConnectivity()` / `ResolveDrivers()` mutation flow, and the broader dirty/recache
// lifecycle KiCad runs through `Recalculate()`. It does now own one shared reduced project net map
// plus item lookup indexes instead of making ERC and export rebuild those facts independently.
// Remaining divergence is the missing full subgraph object model and graph-owned resolved-name
// caches beyond this reduced project graph; candidate ownership is now widened to
// `(sheet instance path, reference, pin)` so reused-sheet symbol-pin identity is not collapsed
// before pin net/class ownership is assigned, item-to-net facts now derive through the shared
// subgraph owner instead of duplicate item-to-whole-net side maps, outward reduced
// `resolved_connection` state is now also derived from the required reduced `driver_connection`
// owner through the reduced subgraph owner instead of being rebuilt from parallel raw fields
// during final graph assembly, whole-net views are derived from the shared subgraph owner instead
// of a second stored flattened carrier, reduced label/sheet-pin/no-connect membership now rides on
// the shared subgraph owner for graph-side ERC rules instead of per-sheet component rescans,
// reduced driver identity now rides on that same owner so `RunERC()`-style reused-screen
// de-duplication can happen above the shared graph boundary, and final reduced subgraph names now
// also derive from the required reduced `driver_connection` owner instead of treating `name` as an
// independent production owner. Pending reduced subgraph assembly now also keys its pending
// net/base-pin/node side maps through that pending driver owner instead of carrying a second
// pending `name` field beside it. The outward reduced node carrier is still narrower than a real
// `CONNECTION_SUBGRAPH` item owner.
// upstream: CONNECTION_SUBGRAPH::GetNameForDriver() identity join between
//   the adapter's cache identities and reduced strong-driver snapshots
// parity_status: partial
// local_kind: upstream-native
// divergence: matches by symbol UUID + pin point/number (or label/sheet-pin
//   point) instead of live item pointer identity; exact-point match is
//   tried first, falling back to UUID + pin number
// local_only_reason: none
// replaced_by: none
// remove_when: none
#[allow(clippy::too_many_arguments)]
pub(super) type ReducedSymbolPinProjectionCache = std::cell::RefCell<
    BTreeMap<
        String,
        BTreeMap<
            std::path::PathBuf,
            BTreeMap<usize, std::rc::Rc<Vec<ProjectedSymbolPin>>>,
        >,
    >,
>;

pub(super) enum StrongDriverTarget {
    SymbolPin {
        symbol_uuid: Option<String>,
        pin_number: Option<String>,
        at: PointKey,
    },
    SheetPin {
        at: PointKey,
    },
    Label {
        at: PointKey,
    },
}

pub(super) fn strong_driver_target_for_identity(
    identity: ConnectionItemIdentity,
    schematic: &Schematic,
    sheet_path: &crate::loader::LoadedSheetPath,
    pin_projection_cache: &ReducedSymbolPinProjectionCache,
) -> Option<StrongDriverTarget> {
    match identity {
        ConnectionItemIdentity::SymbolPin {
            screen_item_index,
            pin_index,
        } => {
            let Some(SchItem::Symbol(symbol)) = schematic.screen.items.get(screen_item_index)
            else {
                return None;
            };
            let pins = {
                let cache = pin_projection_cache.borrow();
                cache
                    .get(sheet_path.instance_path.as_str())
                    .and_then(|by_path| by_path.get(schematic.path.as_path()))
                    .and_then(|by_index| by_index.get(&screen_item_index))
                    .cloned()
            };
            let pins = match pins {
                Some(pins) => pins,
                None => {
                    let pins = std::rc::Rc::new(projected_symbol_pin_info_for_sheet(
                        symbol,
                        sheet_path,
                    ));
                    pin_projection_cache
                        .borrow_mut()
                        .entry(sheet_path.instance_path.clone())
                        .or_default()
                        .entry(schematic.path.clone())
                        .or_default()
                        .insert(screen_item_index, pins.clone());
                    pins
                }
            };
            let pin = projected_pin_by_index(&pins, pin_index)?;
            Some(StrongDriverTarget::SymbolPin {
                symbol_uuid: symbol.uuid.clone(),
                pin_number: pin.number.clone(),
                at: point_key(pin.at),
            })
        }
        ConnectionItemIdentity::SheetPin {
            screen_item_index,
            pin_index,
        } => {
            let Some(SchItem::Sheet(sheet)) = schematic.screen.items.get(screen_item_index)
            else {
                return None;
            };
            let pin = sheet.pins.get(pin_index)?;
            Some(StrongDriverTarget::SheetPin {
                at: point_key(pin.at),
            })
        }
        ConnectionItemIdentity::ScreenItem {
            screen_item_index,
        } => {
            let Some(SchItem::Label(label)) = schematic.screen.items.get(screen_item_index)
            else {
                return None;
            };
            Some(StrongDriverTarget::Label {
                at: point_key(label.at),
            })
        }
    }
}

pub(super) fn strong_driver_matches_target(
    driver: &ReducedProjectStrongDriver,
    target: &StrongDriverTarget,
    exact_at: bool,
) -> bool {
    match target {
        StrongDriverTarget::SymbolPin {
            symbol_uuid,
            pin_number,
            at,
        } => matches!(
            &driver.identity,
            Some(ReducedProjectDriverIdentity::SymbolPin {
                symbol_uuid: driver_uuid,
                at: driver_at,
                pin_number: driver_pin_number,
                ..
            }) if driver_uuid == symbol_uuid
                && driver_pin_number == pin_number
                && (!exact_at || driver_at == at)
        ),
        StrongDriverTarget::SheetPin { at } => matches!(
            &driver.identity,
            Some(ReducedProjectDriverIdentity::SheetPin { at: driver_at, .. })
                if driver_at == at
        ),
        StrongDriverTarget::Label { at } => match &driver.identity {
            Some(
                ReducedProjectDriverIdentity::Label { at: driver_at, .. }
                | ReducedProjectDriverIdentity::LabelOccurrence { at: driver_at, .. },
            ) => driver_at == at,
            _ => false,
        },
    }
}

pub(super) fn build_adapter_item_index(
    adapter_sgs: &[MergeSubgraph],
) -> BTreeMap<ConnectionItemIdentity, Vec<usize>> {
    let mut index: BTreeMap<ConnectionItemIdentity, Vec<usize>> = BTreeMap::new();
    for (sg_index, sg) in adapter_sgs.iter().enumerate() {
        for item in &sg.items {
            index.entry(item.clone()).or_default().push(sg_index);
        }
    }
    index
}

// First unabsorbed adapter subgraph (in slice order) containing any of
// the component's member items; the indexed form of the former
// per-component scan over adapter_sgs.
pub(super) fn adapter_sg_for_component<'a>(
    adapter_sgs: &'a [MergeSubgraph],
    adapter_item_index: &BTreeMap<ConnectionItemIdentity, Vec<usize>>,
    members: &[ConnectionMember],
) -> Option<&'a MergeSubgraph> {
    members
        .iter()
        .flat_map(|member| {
            adapter_item_index
                .get(&member.source_item)
                .into_iter()
                .flatten()
        })
        .copied()
        .filter(|sg_index| !adapter_sgs[*sg_index].absorbed)
        .min()
        .map(|sg_index| &adapter_sgs[sg_index])
}

pub(super) fn adapter_seed_index_for(
    adapter_sgs: &[MergeSubgraph],
    adapter_item_index: &BTreeMap<ConnectionItemIdentity, Vec<usize>>,
    component: &ConnectionComponent,
    strong_drivers: &[ReducedProjectStrongDriver],
    schematic: &Schematic,
    sheet_path: &crate::loader::LoadedSheetPath,
    pin_projection_cache: &ReducedSymbolPinProjectionCache,
) -> Option<usize> {
    let sg = adapter_sg_for_component(adapter_sgs, adapter_item_index, &component.members)?;
    // Adapter names are raw short names without shown-text resolution; when
    // the chosen name still contains an unresolved variable, downstream
    // ranking (shown names) stays authoritative.
    if sg.driver_connection.short_name.contains("${") {
        return None;
    }
    let chosen = sg.chosen_driver?;
    let target =
        strong_driver_target_for_identity(chosen, schematic, sheet_path, pin_projection_cache)?;
    strong_drivers
        .iter()
        .position(|d| strong_driver_matches_target(d, &target, true))
        .or_else(|| {
            strong_drivers
                .iter()
                .position(|d| strong_driver_matches_target(d, &target, false))
        })
}

pub(crate) fn collect_reduced_project_net_graph_from_inputs(
    inputs: ReducedProjectGraphInputs<'_>,
    for_board: bool,
) -> ReducedProjectNetGraph {
    // CONNECTION_GRAPH::buildItemSubGraphs caches aliases from the whole schematic.
    let bus_aliases = inputs
        .schematics
        .iter()
        .flat_map(|schematic| schematic.screen.bus_aliases.iter().cloned())
        .collect::<Vec<_>>();
    struct PendingProjectSubgraph {
        driver_connection: ReducedProjectConnection,
        chosen_driver_index: Option<usize>,
        drivers: Vec<ReducedProjectStrongDriver>,
        class: String,
        has_no_connect: bool,
        sheet_instance_path: String,
        anchor: PointKey,
        points: Vec<PointKey>,
        source_items: BTreeMap<usize, BTreeSet<ConnectionMemberKind>>,
        nodes: Vec<ReducedNetNode>,
        base_pins: Vec<ReducedProjectBasePin>,
        label_links: Vec<ReducedLabelLink>,
        no_connect_points: Vec<ReducedNoConnectPoint>,
        hier_sheet_pins: Vec<ReducedHierSheetPinLink>,
        hier_ports: Vec<ReducedHierPortLink>,
        bus_members: Vec<ReducedBusMember>,
        bus_items: Vec<ReducedSubgraphWireItem>,
        wire_items: Vec<ReducedSubgraphWireItem>,
    }

    let mut pending_subgraphs = Vec::<PendingProjectSubgraph>::new();
    // Nested by sheet instance path, reference, then pin number
    // (same lexicographic order as the former tuple key), so
    // candidate lookups borrow &str keys instead of cloning a
    // three-string tuple key per node.
    let mut candidates = BTreeMap::<
        String,
        BTreeMap<
            String,
            BTreeMap<String, (String, String, bool)>,
        >,
    >::new();
    let mut dangling_directive_label_links = Vec::new();
    let mut four_way_junction_points = Vec::new();
    let mut junction_endpoints: BTreeMap<std::path::PathBuf, BTreeSet<PointKey>> =
        BTreeMap::new();
    let mut nc_pin_connected_points: BTreeMap<String, BTreeSet<PointKey>> = BTreeMap::new();
    let mut connected_items = ConnectedItemsCache::default();
    // Sheet occurrences whose components came from the adapter's
    // post-merge partition (without the variable-name fallback):
    // downstream same-name absorption is skipped for them.
    let mut cache_adopted_sheets: BTreeSet<String> = BTreeSet::new();
    let mut screen_indexes = BTreeMap::new();
    let net_map_symbol_cache = ReducedNetMapSymbolCache::default();
    let strong_driver_symbol_cache = ReducedStrongDriverSymbolCache::default();
    let candidate_symbol_cache = ReducedStrongDriverSymbolCache::default();
    // Nested by parent instance path, then child sheet uuid, so
    // lookups borrow both keys instead of cloning them per call.
    let child_sheet_path_cache: std::cell::RefCell<
        BTreeMap<String, BTreeMap<Option<String>, Option<usize>>>,
    > = std::cell::RefCell::new(BTreeMap::new());
    let pin_projection_cache = ReducedSymbolPinProjectionCache::default();
    // Schematic-level line facts shared across occurrences of the same
    // schematic (segments, rule polygons, wire/bus candidates, flag).
    let mut schematic_line_cache: BTreeMap<
        std::path::PathBuf,
        (
            Vec<[[f64; 2]; 2]>,
            Vec<[[f64; 2]; 2]>,
            Vec<(usize, [f64; 2], [f64; 2])>,
            Vec<(usize, [f64; 2], [f64; 2])>,
            Vec<[[f64; 2]; 2]>,
            Vec<[[f64; 2]; 2]>,
            Vec<[[f64; 2]; 2]>,
            Vec<usize>,
            Vec<[f64; 2]>,
            bool,
        ),
    > = BTreeMap::new();
    // Only class/has_no_connect are ever read from nets (by the
    // pending-loop net identity destructure below); the former
    // node-map and base-pin-key fields were write-only and their
    // collection machinery (all_base_pins_by_net seeding,
    // net_base_pin_keys dedup) has been removed with them.
    let mut nets = BTreeMap::<String, (String, bool)>::new();
    // First-match schematic index for the per-occurrence lookup
    // below (or_insert keeps the find() first match on duplicates).
    let mut schematic_index_by_path: BTreeMap<std::path::PathBuf, usize> = BTreeMap::new();
    for (index, schematic) in inputs.schematics.iter().enumerate() {
        schematic_index_by_path
            .entry(schematic.path.clone())
            .or_insert(index);
    }

    for sheet_path in inputs.sheet_paths {
        if for_board
            && !crate::loader::resolved_sheet_on_board(
                inputs.schematics,
                inputs.sheet_paths,
                sheet_path,
                inputs.current_variant,
            )
            .unwrap_or(true)
        {
            continue;
        }

        let Some(&schematic_index) = schematic_index_by_path.get(&sheet_path.schematic_path)
        else {
            continue;
        };
        let schematic = &inputs.schematics[schematic_index];
        if !screen_indexes.contains_key(schematic.path.as_path()) {
            screen_indexes.insert(
                schematic.path.clone(),
                crate::screen_rtree::ScreenItemIndex::new(&schematic.screen),
            );
        }
        let screen_index = screen_indexes
            .get_mut(schematic.path.as_path())
            .expect("screen index just ensured");
        // One occurrence point snapshot shared by the cache builder, DSU
        // oracle, gate synthesis, and bus-entry wire-side selection.
        let point_snapshot = collect_connection_points_for_sheet(schematic, Some(sheet_path));
        connected_items.by_occurrence.insert(
            sheet_path.instance_path.clone(),
            update_item_connectivity(&inputs, schematic, sheet_path, screen_index, Some(&point_snapshot)),
        );
        let sheet_path_prefix = reduced_net_name_sheet_path_prefix(
            inputs.schematics,
            inputs.sheet_paths,
            sheet_path,
            inputs.project,
            inputs.current_variant,
        );
        // Line segments are schematic facts computed once per schematic
        // (shared across its occurrences) instead of per occurrence or
        // per component/label rescans in local membership/dangling checks.
        if !schematic_line_cache.contains_key(schematic.path.as_path()) {
            schematic_line_cache.insert(
                schematic.path.clone(),
            (
                collect_wire_segments(schematic),
                collect_line_overlap_segments(schematic),
                schematic
                    .screen
                    .items
                    .iter()
                    .enumerate()
                    .filter_map(|(index, item)| match item {
                        SchItem::Wire(line) => Some((
                            index,
                            line.points.first().copied()?,
                            line.points.last().copied()?,
                        )),
                        _ => None,
                    })
                    .collect(),
                schematic
                    .screen
                    .items
                    .iter()
                    .enumerate()
                    .filter_map(|(index, item)| match item {
                        SchItem::Bus(line) => Some((
                            index,
                            line.points.first().copied()?,
                            line.points.last().copied()?,
                        )),
                        _ => None,
                    })
                    .collect(),
                schematic
                    .screen
                    .items
                    .iter()
                    .filter_map(|item| match item {
                        SchItem::Wire(line) => Some(&line.points),
                        _ => None,
                    })
                    .flat_map(|points| points.windows(2).map(|pair| [pair[0], pair[1]]))
                    .collect(),
                schematic
                    .screen
                    .items
                    .iter()
                    .filter_map(|item| match item {
                        SchItem::Bus(line) => Some(&line.points),
                        _ => None,
                    })
                    .flat_map(|points| points.windows(2).map(|pair| [pair[0], pair[1]]))
                    .collect(),
                schematic
                    .screen
                    .items
                    .iter()
                    .filter_map(|item| match item {
                        SchItem::Bus(line) => Some(
                            line.points
                                .windows(2)
                                .filter_map(|pair| {
                                    (!points_equal(pair[0], pair[1]))
                                        .then_some([pair[0], pair[1]])
                                })
                                .collect::<Vec<_>>(),
                        ),
                        _ => None,
                    })
                    .flatten()
                    .collect(),
                schematic
                    .screen
                    .items
                    .iter()
                    .enumerate()
                    .flat_map(|(index, item)| match item {
                        SchItem::Wire(line) => line
                            .points
                            .windows(2)
                            .filter(|pair| !points_equal(pair[0], pair[1]))
                            .map(|_| index)
                            .collect::<Vec<_>>(),
                        SchItem::Bus(line) => line
                            .points
                            .windows(2)
                            .filter(|pair| !points_equal(pair[0], pair[1]))
                            .map(|_| index)
                            .collect::<Vec<_>>(),
                        _ => Vec::new(),
                    })
                    .collect(),
                collect_reduced_junction_points(schematic),
                schematic
                    .screen
                    .items
                    .iter()
                    .any(|item| matches!(item, SchItem::BusEntry(_))),
            )
            );
        }
        let (
            wire_segments,
            line_overlap_segments,
            wire_candidates_cached,
            bus_candidates_cached,
            wire_overlap_segments,
            bus_overlap_segments,
            bus_segments_cached,
            segment_source_items_cached,
            junctions_cached,
            has_bus_entry_cached,
        ) = schematic_line_cache
            .get_mut(schematic.path.as_path())
            .expect("schematic line cache entry just ensured");
        // four-way junction points are aggregated per final component
        // below via collect_reduced_subgraph_four_way_junction_points.
        // junction endpoints are aggregated per final component below
        // via collect_reduced_subgraph_junction_endpoints.
        // dangling directive links are aggregated per final component
        // below via collect_reduced_subgraph_directive_label_links.

        let segments_view = ReducedSchematicSegments {
            wire_segments,
            bus_segments: bus_segments_cached,
            segment_source_items: segment_source_items_cached,
            junctions: junctions_cached,
            has_bus_entry: *has_bus_entry_cached,
        };
        let (dsu_components, split_bus_wires) = collect_reduced_graph_connection_components(
            schematic,
            Some(sheet_path),
            Some(&point_snapshot),
            Some(&segments_view),
        );
        // Gate 2 cutover seam: when the cache-derived (build + merge)
        // partition over this occurrence's universe exactly matches the DSU
        // partition, production components come from the cache path;
        // otherwise the DSU components are kept unchanged.
        // Production adoption: level A (pre-merge build vs reduced DSU) on
        // unsplit screens; on split_bus_wires screens the helper gates
        // against the unsplit oracle and synthesizes layered components
        // (level C) from the split DSU constituents. Any mismatch falls
        // back to the DSU components unchanged.
        let (components, adapter_merged) = match connected_items
            .by_occurrence
            .get(&sheet_path.instance_path)
        {
            Some(occurrence) => {
                // Occurrence-scoped unsplit oracle (projected pins),
                // matching the gate's occurrence universe; the shared
                // cached inputs compute the identical DSU components.
                let cached_oracle_inputs;
                let oracle: &[ConnectionComponent] = if split_bus_wires {
                    cached_oracle_inputs = cached_point_inputs(schematic, Some(sheet_path));
                    &cached_oracle_inputs.components
                } else {
                    &dsu_components
                };
                match cache_derived_connection_components(
                    occurrence,
                    schematic,
                    sheet_path,
                    &dsu_components,
                    oracle,
                    Some(&point_snapshot),
                    Some(&segments_view),
                ) {
                    Some((derived, merged, variable_name_fallback)) => {
                        if !variable_name_fallback {
                            cache_adopted_sheets.insert(sheet_path.instance_path.clone());
                        }
                        (derived, Some(merged))
                    }
                    None => {
                        (dsu_components, None)
                    }
                }
            }
            None => (dsu_components, None),
        };
        let adapter_item_index = adapter_merged
            .as_ref()
            .map(|sgs| build_adapter_item_index(sgs))
            .unwrap_or_default();
        // upstream: CONNECTION_GRAPH::ercCheckDirectiveLabels gates on
        // SCH_DIRECTIVE_LABEL::IsDangling() (dangling state, no connected
        // rule area) over every component of this occurrence, including
        // label-only components the net-map pass never visits.
        // TestNoConnectPins qualification groups by point across the
        // occurrence (NC pins are drained into their own components, so
        // co-location must be evaluated across components, not within).
        let mut nc_by_point: BTreeMap<PointKey, (bool, bool)> = BTreeMap::new();
        let directive_rule_area_cache =
            cached_point_inputs(schematic, Some(sheet_path)).rule_area_cache.clone();
        for component in &components {
            dangling_directive_label_links
                .extend(collect_reduced_subgraph_directive_label_links(
                    schematic,
                    component,
                    &wire_segments,
                    &line_overlap_segments,
                    &directive_rule_area_cache,
                ));
            four_way_junction_points
                .extend(collect_reduced_subgraph_four_way_junction_points(
                    schematic, component,
                ));
            for junction_endpoint in
                collect_reduced_subgraph_junction_endpoints(schematic, component)
            {
                junction_endpoints
                    .entry(junction_endpoint.schematic_path)
                    .or_default()
                    .insert(junction_endpoint.at);
            }
            // upstream: TestNoConnectPins point qualification — NC pin
            // plus any other non-NC, non-marker member at the point.
            for member in &component.members {
                let entry = nc_by_point.entry(point_key(member.at)).or_default();
                if member.kind == ConnectionMemberKind::SymbolPin
                    && member.electrical_type.as_deref() == Some("no_connect")
                {
                    entry.0 = true;
                } else if member.kind != ConnectionMemberKind::NoConnectMarker {
                    entry.1 = true;
                }
            }
        }
        for (at, (has_nc_pin, has_other)) in nc_by_point {
            if has_nc_pin && has_other {
                nc_pin_connected_points
                    .entry(sheet_path.instance_path.clone())
                    .or_default()
                    .insert(at);
            }
        }
        // Naming fallback component lookup runs over this occurrence's
        // final components (projected pins), not an unprojected
        // recompute; split-bus screens keep the source component.
        let name_components: Vec<&ConnectionComponent> = if split_bus_wires {
            Vec::new()
        } else {
            components.iter().collect()
        };
        // Bus-entry wire-side snapshot is the shared occurrence snapshot
        // computed above (projected pins).
        let bus_entry_wire_sides = schematic
            .screen
            .items
            .iter()
            .enumerate()
            .filter_map(|(index, item)| match item {
                SchItem::BusEntry(entry) => Some((
                    index,
                    bus_entry_preferred_wire_endpoint(
                        &point_snapshot,
                        entry,
                        wire_overlap_segments,
                        bus_overlap_segments,
                    ),
                )),
                _ => None,
            })
            .collect::<BTreeMap<_, _>>();
        // Wire/bus/bus-entry candidates for subgraph membership, computed
        // once per occurrence in screen order instead of per-component
        // screen scans in local membership.
        let line_candidates = ReducedSubgraphLineCandidates {
            wires: wire_candidates_cached,
            buses: bus_candidates_cached,
            bus_entries: schematic
                .screen
                .items
                .iter()
                .enumerate()
                .filter_map(|(index, item)| match item {
                    SchItem::BusEntry(entry) => {
                        let wire_side = bus_entry_wire_sides[&index];
                        let end = bus_entry_end_point(entry);
                        let bus_side = if points_equal(wire_side, entry.at) {
                            end
                        } else {
                            entry.at
                        };
                        Some((index, wire_side, bus_side))
                    }
                    _ => None,
                })
                .collect(),
        };
        let mut mapped_components = BTreeSet::new();

        for entry in collect_reduced_net_map(
            schematic,
            &components,
            Some(sheet_path),
            &sheet_path.instance_path,
            inputs.project,
            &net_map_symbol_cache,
            |source_component| {
                // Cache-adopted components are named from the adapter's
                // chosen driver (upstream driver-connection ownership);
                // unresolved-variable names fall through to the shown-text
                // resolver below.
                if let Some(adapter_sgs) = &adapter_merged {
                    if let Some(sg) = adapter_sg_for_component(
                        adapter_sgs,
                        &adapter_item_index,
                        &source_component.members,
                    ) {
                        let short_name = &sg.driver_connection.short_name;
                        if !short_name.is_empty() && !short_name.contains("${") {
                            let source = match sg.chosen_driver {
                                Some(ConnectionItemIdentity::ScreenItem {
                                    screen_item_index,
                                }) => match schematic.screen.items.get(screen_item_index) {
                                    Some(SchItem::Label(label)) => match label.kind {
                                        crate::model::LabelKind::Global => {
                                            ReducedNetNameSource::GlobalLabel
                                        }
                                        crate::model::LabelKind::Local => {
                                            ReducedNetNameSource::LocalLabel
                                        }
                                        crate::model::LabelKind::Hierarchical => {
                                            ReducedNetNameSource::HierarchicalLabel
                                        }
                                        crate::model::LabelKind::Directive => {
                                            ReducedNetNameSource::SymbolPinDefault
                                        }
                                    },
                                    _ => ReducedNetNameSource::SymbolPinDefault,
                                },
                                Some(ConnectionItemIdentity::SheetPin { .. }) => {
                                    ReducedNetNameSource::SheetPin
                                }
                                Some(chosen @ ConnectionItemIdentity::SymbolPin { .. }) => {
                                    let occurrence = connected_items
                                        .by_occurrence
                                        .get(&sheet_path.instance_path);
                                    if occurrence.map_or(false, |occ| {
                                        occ.global_power_pins.contains(&chosen)
                                    }) {
                                        ReducedNetNameSource::GlobalPowerPin
                                    } else {
                                        match schematic
                                            .screen
                                            .items
                                            .get(chosen.screen_item_index())
                                        {
                                            Some(SchItem::Symbol(symbol))
                                                if symbol.lib_symbol.as_ref().is_some_and(|lib| {
                                                    lib.local_power
                                                }) =>
                                            {
                                                ReducedNetNameSource::LocalPowerPin
                                            }
                                            _ => ReducedNetNameSource::SymbolPinDefault,
                                        }
                                    }
                                }
                                None => ReducedNetNameSource::SymbolPinDefault,
                            };
                            // Hierarchical-label and sheet-pin drivers are
                            // promoted by the downstream shown-text resolver
                            // (parent sheet-pin names), not by local prefixing.
                            if source != ReducedNetNameSource::HierarchicalLabel
                                && source != ReducedNetNameSource::SheetPin
                            {
                                return Some(reduced_driver_full_name(
                                    short_name,
                                    source,
                                    &sheet_path_prefix,
                                ));
                            }
                        }
                    }
                }
                let component = name_components
                    .iter()
                    .find(|component| {
                        component
                            .members
                            .iter()
                            .any(|member| points_equal(member.at, source_component.anchor))
                    })
                    .copied()
                    .unwrap_or(source_component);
                let resolved = resolve_reduced_net_name_on_component(
                    schematic,
                    component,
                    Some(sheet_path),
                    &candidate_symbol_cache,
                    Some(&sheet_path_prefix),
                    inputs.project,
                    |label| {
                        crate::string_utils::escape_string_netname(
                            &shown_label_text_without_connectivity(
                                inputs.schematics,
                                inputs.sheet_paths,
                                sheet_path,
                                inputs.project,
                                inputs.current_variant,
                                label,
                            ),
                        )
                    },
                    |sheet, pin| {
                        reduced_shown_sheet_pin_text(
                            inputs.schematics,
                            inputs.sheet_paths,
                            sheet_path,
                            sheet,
                            inputs.project,
                            inputs.current_variant,
                            None,
                            pin,
                        )
                    },
                );
                // NC-pin singleton components have no driver and no
                // resolvable name, but upstream buildItemSubGraphs still
                // builds their subgraph (pin inventory/owner queries need
                // it); give them a unique placeholder name so the normal
                // collect path builds base pins. Net-map export still
                // excludes them via driver eligibility.
                if resolved.is_none() {
                    if let Some(member) = source_component.members.iter().find(|member| {
                        member.kind == ConnectionMemberKind::SymbolPin
                            && member.electrical_type.as_deref() == Some("no_connect")
                    }) {
                        return Some(format!(
                            "Net-(NC-{}-{}-{:?})",
                            sheet_path.instance_path,
                            member.pin_number.as_deref().unwrap_or(""),
                            member.at
                        ));
                    }
                }
                resolved            },
            |symbol| !for_board || symbol.on_board,
            |symbol| {
                resolved_symbol_text_property_value(
                    inputs.schematics,
                    inputs.sheet_paths,
                    sheet_path,
                    inputs.project,
                    inputs.current_variant,
                    symbol,
                    "Reference",
                )
            },
            |symbol| {
                resolved_symbol_text_property_value(
                    inputs.schematics,
                    inputs.sheet_paths,
                    sheet_path,
                    inputs.project,
                    inputs.current_variant,
                    symbol,
                    "Value",
                )
            },
        ) {
            for subgraph in entry.subgraphs {
                let ReducedNetSubgraph {
                    component_index,
                    has_no_connect,
                    points,
                    nodes,
                    mut base_pins,
                    ..
                } = subgraph;
                // upstream: no per-subgraph class snapshot exists; the
                //   effective class is assigned by the Recalculate sweep
                //   after pending conversion (refresh pass).
                let class = String::new();

                mapped_components.insert(component_index);
                let connected_component = &components[component_index];

                let mut strong_drivers = collect_reduced_strong_drivers(
                    schematic,
                    &bus_aliases,
                    &sheet_path.schematic_path,
                    &sheet_path.instance_path,
                    Some(sheet_path),
                    &strong_driver_symbol_cache,
                    &connected_component,
                    &sheet_path_prefix,
                    |label| {
                        shown_label_text_without_connectivity(
                            inputs.schematics,
                            inputs.sheet_paths,
                            sheet_path,
                            inputs.project,
                            inputs.current_variant,
                            label,
                        )
                    },
                    |sheet, pin| {
                        let Some(child_sheet_path) = child_sheet_path_cached(
                            &child_sheet_path_cache,
                            inputs.sheet_paths,
                            sheet_path,
                            sheet,
                        )
                        else {
                            return pin.name.clone();
                        };

                        shown_sheet_pin_text(
                            inputs.schematics,
                            inputs.sheet_paths,
                            sheet_path,
                            child_sheet_path,
                            inputs.project,
                            inputs.current_variant,
                            None,
                            pin,
                        )
                    },
                    |symbol| !for_board || symbol.on_board,
                    |name| {
                        resolve_text_variables(
                            name,
                            &|token| {
                                resolve_sheet_text_var(
                                    inputs.schematics,
                                    inputs.sheet_paths,
                                    sheet_path,
                                    inputs.project,
                                    inputs.current_variant,
                                    token,
                                    0,
                                )
                                .or_else(|| {
                                    resolve_schematic_text_var(
                                        inputs.schematics,
                                        sheet_path,
                                        inputs.project,
                                        inputs.current_variant,
                                        token,
                                    )
                                })
                            },
                            0,
                        )
                    },
                    |symbol| {
                        resolved_symbol_text_property_value(
                            inputs.schematics,
                            inputs.sheet_paths,
                            sheet_path,
                            inputs.project,
                            inputs.current_variant,
                            symbol,
                            "Reference",
                        )
                    },
                    inputs.project,
                );
                // Adapter-driven chosen-driver seed (identity only;
                // downstream name derivation for that driver is unchanged).
                let adapter_seed_index = adapter_merged.as_ref().and_then(|sgs| {
                    adapter_seed_index_for(
                        sgs,
                        &adapter_item_index,
                        connected_component,
                        &strong_drivers,
                        schematic,
                        sheet_path,
                        &pin_projection_cache,
                    )
                });
                // Seed the pin owner with the occurrence-specific connection before
                // the live graph binds the corresponding strong driver to it.
                for driver in strong_drivers.iter().filter(|driver| {
                    driver.kind == ReducedProjectDriverKind::PowerPin
                        || (has_no_connect && driver.kind == ReducedProjectDriverKind::Pin)
                }) {
                    seed_project_pin_driver(&mut base_pins, driver);
                }
                let (label_links, no_connect_points, bus_items, wire_items) =
                    collect_reduced_subgraph_local_membership(
                    &bus_aliases,
                    inputs.schematics,
                    inputs.sheet_paths,
                    sheet_path,
                    schematic,
                    inputs.project,
                    inputs.current_variant,
                    connected_component,
                    split_bus_wires,
                    &line_candidates,
                    &wire_segments,
                    &line_overlap_segments,
                    &sheet_path_prefix,
                );
                let (hier_sheet_pins, hier_ports) = collect_reduced_subgraph_hierarchy_membership(
                    &bus_aliases,
                    inputs.schematics,
                    inputs.sheet_paths,
                    sheet_path,
                    schematic,
                    inputs.project,
                    inputs.current_variant,
                    connected_component,
                    &sheet_path_prefix,
                );
                let mut bus_members = label_links
                    .iter()
                    .filter(|link| {
                        matches!(
                            link.connection.connection_type,
                            ReducedProjectConnectionType::Bus
                                | ReducedProjectConnectionType::BusGroup
                        )
                    })
                    .flat_map(|link| link.connection.members.clone())
                    .collect::<Vec<_>>();
                bus_members.extend(
                    hier_sheet_pins
                        .iter()
                        .filter(|pin| {
                            matches!(
                                pin.connection.connection_type,
                                ReducedProjectConnectionType::Bus
                                    | ReducedProjectConnectionType::BusGroup
                            )
                        })
                        .flat_map(|pin| pin.connection.members.clone()),
                );
                bus_members.extend(
                    hier_ports
                        .iter()
                        .filter(|port| {
                            matches!(
                                port.connection.connection_type,
                                ReducedProjectConnectionType::Bus
                                    | ReducedProjectConnectionType::BusGroup
                            )
                        })
                        .flat_map(|port| port.connection.members.clone()),
                );
                bus_members.sort();
                bus_members.dedup();
                let mut driver_connection = build_pending_reduced_subgraph_driver_connection(
                    schematic,
                    &sheet_path.instance_path,
                    &entry.name,
                    adapter_seed_index
                        .and_then(|i| strong_drivers.get(i))
                        .or_else(|| strong_drivers.first()),
                    &bus_members,
                    &label_links,
                    &hier_sheet_pins,
                    &hier_ports,
                );
                // Adapter weak-rename adoption (PIN drivers only): when
                // the adapter merge suffixed this group's short name for
                // a same-occurrence weak collision, adopt the renamed
                // entry name on the pending driver connection and on the
                // chosen strong driver snapshot, mirroring downstream
                // weak-rename suffix application to name/local/full.
                if entry.name.contains("${") == false {
                    let seed_index = adapter_seed_index
                        .or_else(|| (!strong_drivers.is_empty()).then_some(0));
                    if let Some(seed) = seed_index {
                        let is_pin_driver = strong_drivers
                            .get(seed)
                            .is_some_and(|d| d.kind == ReducedProjectDriverKind::Pin);
                        if is_pin_driver {
                            if let Some(sg) = adapter_merged.as_ref().and_then(|sgs| {
                                adapter_sg_for_component(
                                    sgs,
                                    &adapter_item_index,
                                    &connected_component.members,
                                )
                            }) {
                                let adapter_short = sg.driver_connection.short_name.clone();
                                let local = strong_drivers[seed].connection.local_name.clone();
                                let renamed = adapter_short.strip_prefix(&local).is_some_and(|suffix| {
                                    suffix.len() > 1
                                        && suffix.starts_with('_')
                                        && suffix[1..].bytes().all(|b| b.is_ascii_digit())
                                });
                                if renamed && entry.name == adapter_short {
                                    driver_connection.name = entry.name.clone();
                                    driver_connection.full_local_name = entry.name.clone();
                                    strong_drivers[seed].connection.name = entry.name.clone();
                                    strong_drivers[seed].connection.full_local_name =
                                        entry.name.clone();
                                    strong_drivers[seed].connection.local_name =
                                        adapter_short.clone();
                                    // Mirror downstream weak rename: reseed the
                                    // base pin from the suffixed driver snapshot.
                                    let seeded_driver = strong_drivers[seed].clone();
                                    seed_project_pin_driver(&mut base_pins, &seeded_driver);
                                }
                            }
                        }
                    }
                }
                let chosen_driver_index =
                    adapter_seed_index.or_else(|| (!strong_drivers.is_empty()).then_some(0));
                let pending_name = driver_connection.name.clone();

                pending_subgraphs.push(PendingProjectSubgraph {
                    driver_connection,
                    chosen_driver_index,
                    drivers: strong_drivers,
                    class: class.clone(),
                    has_no_connect,
                    sheet_instance_path: sheet_path.instance_path.clone(),
                    anchor: point_key(connected_component.anchor),
                    points,
                    source_items: connected_component.source_items.clone(),
                    nodes: nodes.clone(),
                    base_pins,
                    label_links,
                    no_connect_points,
                    hier_sheet_pins,
                    hier_ports,
                    bus_members,
                    bus_items,
                    wire_items,
                });

                nets.entry(pending_name.clone())
                    .or_insert_with(|| (class.clone(), has_no_connect));

                let pushed_base_pins = &pending_subgraphs
                    .last()
                    .expect("pending subgraph just pushed")
                    .base_pins;
                for node in nodes {
                    // The former per-node base-pin-key find fed only
                    // the write-only nets cluster removed in ddccf84;
                    // its fallback panicked iff no pushed pin existed,
                    // which this assertion preserves exactly.
                    assert!(
                        !pushed_base_pins.is_empty(),
                        "shared reduced net map must keep base pin identity"
                    );

                    let candidate = (
                        pending_name.clone(),
                        class.clone(),
                        has_no_connect,
                    );

                    let (existing_present, existing_auto_generated) = candidates
                        .get(sheet_path.instance_path.as_str())
                        .and_then(|by_reference| {
                            by_reference.get(node.reference.as_str())
                        })
                        .and_then(|by_pin| by_pin.get(node.pin.as_str()))
                        .map(|existing| {
                            (true, is_auto_generated_net_name(&existing.0))
                        })
                        .unwrap_or((false, false));
                    if !existing_present
                        || (existing_auto_generated
                            && !is_auto_generated_net_name(&candidate.0))
                    {
                        candidates
                            .entry(sheet_path.instance_path.clone())
                            .or_default()
                            .entry(node.reference.clone())
                            .or_default()
                            .insert(node.pin.clone(), candidate);
                    }
                }
            }
        }

        for (component_index, connected_component) in components.into_iter().enumerate() {
            if mapped_components.contains(&component_index) {
                continue;
            }
            let component_points = {
                let mut points: Vec<PointKey> = connected_component
                    .members
                    .iter()
                    .map(|member| point_key(member.at))
                    .collect();
                points.sort_unstable();
                points.dedup();
                points
            };
            let net_name = resolve_reduced_net_name_on_component(
                schematic,
                &connected_component,
                Some(sheet_path),
                &candidate_symbol_cache,
                Some(&sheet_path_prefix),
                inputs.project,
                |label| {
                    shown_label_text_without_connectivity(
                        inputs.schematics,
                        inputs.sheet_paths,
                        sheet_path,
                        inputs.project,
                        inputs.current_variant,
                        label,
                    )
                },
                |sheet, pin| {
                    let Some(child_sheet_path) = child_sheet_path_cached(
                        &child_sheet_path_cache,
                        inputs.sheet_paths,
                        sheet_path,
                        sheet,
                    )
                    else {
                        return pin.name.clone();
                    };

                    shown_sheet_pin_text(
                        inputs.schematics,
                        inputs.sheet_paths,
                        sheet_path,
                        child_sheet_path,
                        inputs.project,
                        inputs.current_variant,
                        None,
                        pin,
                    )
                },
            )
            .unwrap_or_default();

            if !net_name.is_empty() {
                continue;
            }

            // KiCad builds subgraphs from every connected item component, including
            // driverless bus-only components. Retaining those here is required for
            // bus-entry attachment and dangling-endpoint ownership even when the bus
            // has no label, alias, or symbol pin.
            let keeps_local_subgraph = connected_component.members.iter().any(|member| {
                matches!(
                    member.kind,
                    ConnectionMemberKind::Wire
                        | ConnectionMemberKind::Bus
                        | ConnectionMemberKind::BusEntry
                        | ConnectionMemberKind::NoConnectMarker
                )
            });

            if !keeps_local_subgraph {
                continue;
            }

            let (label_links, no_connect_points, bus_items, wire_items) =
                collect_reduced_subgraph_local_membership(
                    &bus_aliases,
                    inputs.schematics,
                    inputs.sheet_paths,
                    sheet_path,
                    schematic,
                    inputs.project,
                    inputs.current_variant,
                    &connected_component,
                    split_bus_wires,
                    &line_candidates,
                    &wire_segments,
                    &line_overlap_segments,
                    &sheet_path_prefix,
                );
            let (hier_sheet_pins, hier_ports) = collect_reduced_subgraph_hierarchy_membership(
                &bus_aliases,
                inputs.schematics,
                inputs.sheet_paths,
                sheet_path,
                schematic,
                inputs.project,
                inputs.current_variant,
                &connected_component,
                &sheet_path_prefix,
            );

            let driver_connection = build_pending_reduced_subgraph_driver_connection(
                schematic,
                &sheet_path.instance_path,
                "",
                None,
                &[],
                &label_links,
                &hier_sheet_pins,
                &hier_ports,
            );

            pending_subgraphs.push(PendingProjectSubgraph {
                driver_connection,
                chosen_driver_index: None,
                drivers: Vec::new(),
                class: String::new(),
                has_no_connect: true,
                sheet_instance_path: sheet_path.instance_path.clone(),
                anchor: point_key(connected_component.anchor),
                points: component_points,
                source_items: connected_component.source_items.clone(),
                nodes: Vec::new(),
                base_pins: Vec::new(),
                label_links,
                no_connect_points,
                hier_sheet_pins,
                hier_ports,
                bus_members: Vec::new(),
                bus_items,
                wire_items,
            });
        }
    }

    // CONNECTION_GRAPH::generateBusAliasMembers creates net subgraphs for
    // direct bus-label members even when there is no wire carrying that name.
    // In the reduced graph, share one empty carrier per sheet and member name.
    let mut existing_member_nets = pending_subgraphs
        .iter()
        .filter(|subgraph| {
            subgraph.driver_connection.connection_type == ReducedProjectConnectionType::Net
                && subgraph
                    .drivers
                    .iter()
                    .any(|driver| driver.priority >= reduced_hierarchical_label_driver_priority())
        })
        .map(|subgraph| {
            (
                subgraph.sheet_instance_path.clone(),
                subgraph.driver_connection.full_local_name.clone(),
            )
        })
        .collect::<BTreeSet<_>>();
    let mut implicit_members = Vec::new();
    for subgraph in &pending_subgraphs {
        for label in &subgraph.label_links {
            // Upstream `CONNECTION_SUBGRAPH::GetAllBusLabels()` reads only bus-typed label
            // items in the subgraph's driver set. Local membership also retains labels that are
            // attached to the component but did not become graph drivers, so intersect it with
            // the owned driver identities before projecting implicit member subgraphs.
            let is_bus_driver = matches!(
                label.connection.connection_type,
                ReducedProjectConnectionType::Bus | ReducedProjectConnectionType::BusGroup
            ) && subgraph.drivers.iter().any(|driver| {
                driver.kind == ReducedProjectDriverKind::Label
                    && matches!(
                        driver.identity.as_ref(),
                        Some(ReducedProjectDriverIdentity::Label {
                            schematic_path,
                            at,
                            kind,
                        }) if schematic_path == &label.schematic_path
                            && at == &label.at
                            && *kind == reduced_label_kind_sort_key(label.kind)
                    )
            });
            if !is_bus_driver {
                continue;
            }

            for member in &label.connection.members {
                if member.kind != ReducedBusMemberKind::Net
                    || !existing_member_nets.insert((
                        subgraph.sheet_instance_path.clone(),
                        member.full_local_name.clone(),
                    ))
                {
                    continue;
                }
                let connection = ReducedProjectConnection {
                    net_code: 0,
                    connection_type: ReducedProjectConnectionType::Net,
                    name: member.full_local_name.clone(),
                    local_name: member.local_name.clone(),
                    full_local_name: member.full_local_name.clone(),
                    sheet_instance_path: subgraph.sheet_instance_path.clone(),
                    members: Vec::new(),
                };
                implicit_members.push(PendingProjectSubgraph {
                    driver_connection: connection.clone(),
                    chosen_driver_index: Some(0),
                    drivers: vec![ReducedProjectStrongDriver {
                        kind: ReducedProjectDriverKind::ImplicitBusMember,
                        priority: reduced_hierarchical_label_driver_priority(),
                        connection,
                        identity: None,
                    }],
                    class: String::new(),
                    has_no_connect: false,
                    sheet_instance_path: subgraph.sheet_instance_path.clone(),
                    anchor: label.at,
                    points: Vec::new(),
                    source_items: BTreeMap::new(),
                    nodes: Vec::new(),
                    base_pins: Vec::new(),
                    label_links: Vec::new(),
                    no_connect_points: Vec::new(),
                    hier_sheet_pins: Vec::new(),
                    hier_ports: Vec::new(),
                    bus_members: Vec::new(),
                    bus_items: Vec::new(),
                    wire_items: Vec::new(),
                });
            }
        }
    }
    pending_subgraphs.extend(implicit_members);

    for (_sheet_instance_path, by_reference) in candidates {
        for (_reference, by_pin) in by_reference {
            for (_pin_number, (net_name, net_class, has_no_connect)) in by_pin
            {
                let net_nodes = nets
                    .entry(net_name.clone())
                    .or_insert_with(|| (net_class.clone(), false));
                if net_nodes.0.is_empty() && !net_class.is_empty() {
                    net_nodes.0 = net_class.clone();
                }
                net_nodes.1 |= has_no_connect;
            }
        }
    }

    let mut reduced_subgraphs = Vec::new();
    let mut subgraphs_by_name = BTreeMap::<String, Vec<usize>>::new();
    let mut subgraphs_by_sheet_and_name = BTreeMap::<String, BTreeMap<String, Vec<usize>>>::new();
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
    let mut net_identities_by_name = BTreeMap::<String, ReducedProjectNetIdentity>::new();

    for (subgraph_index, pending) in pending_subgraphs.into_iter().enumerate() {
        let pending_name = pending.driver_connection.name.clone();
        if !pending_name.is_empty() && !net_identities_by_name.contains_key(&pending_name) {
            let (class, has_no_connect) =
                nets.get(&pending_name).cloned().unwrap_or_default();
            let code = net_identities_by_name.len() + 1;
            net_identities_by_name.insert(
                pending_name.clone(),
                ReducedProjectNetIdentity {
                    code,
                    name: pending_name.clone(),
                    class,
                    has_no_connect,
                },
            );
        }
        let net_identity = net_identities_by_name.get(&pending_name);
        let resolved_name = net_identity
            .map(|net| net.name.clone())
            .unwrap_or_else(|| pending_name.clone());
        let mut subgraph = ReducedProjectSubgraphEntry {
            subgraph_code: subgraph_index + 1,
            code: net_identity.map(|net| net.code).unwrap_or_default(),
            name: String::new(),
            resolved_connection: ReducedProjectConnection {
                net_code: 0,
                connection_type: ReducedProjectConnectionType::None,
                name: String::new(),
                local_name: String::new(),
                full_local_name: String::new(),
                sheet_instance_path: String::new(),
                members: Vec::new(),
            },
            driver_connection: pending.driver_connection,
            chosen_driver_index: pending.chosen_driver_index,
            drivers: pending.drivers,
            class: if pending.class.is_empty() {
                net_identity
                    .map(|net| net.class.clone())
                    .unwrap_or_default()
            } else {
                pending.class
            },
            netclasses: Default::default(),
            source_items: pending.source_items,
            has_no_connect: pending.has_no_connect,
            sheet_instance_path: pending.sheet_instance_path,
            anchor: pending.anchor,
            points: pending.points,
            nodes: pending.nodes,
            base_pins: pending.base_pins,
            label_links: pending.label_links,
            no_connect_points: pending.no_connect_points,
            hier_sheet_pins: pending.hier_sheet_pins,
            hier_ports: pending.hier_ports,
            bus_members: pending.bus_members,
            bus_items: pending.bus_items,
            wire_items: pending.wire_items,
            bus_neighbor_links: Vec::new(),
            bus_parent_links: Vec::new(),
            bus_parent_indexes: Vec::new(),
            hier_parent_index: None,
            hier_child_indexes: Vec::new(),
        };
        reduced_project_effective_driver_connection_mut(&mut subgraph).name = resolved_name;
        subgraph.driver_connection = reduced_project_effective_driver_connection(&subgraph).clone();
        subgraph.sync_boundary_state_from_driver_owner();
        let owner_name = subgraph.name.clone();

        let index = reduced_subgraphs.len();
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
        for base_pin in &subgraph.base_pins {
            pin_subgraph_identities
                .entry(base_pin.key.sheet_instance_path.clone())
                .or_default()
                .entry(base_pin.key.symbol_uuid.clone())
                .or_default()
                .entry(base_pin.key.at)
                .or_default()
                .entry(base_pin.key.name.clone())
                .or_default()
                .insert(base_pin.key.number.clone(), index);
            pin_subgraph_identities_by_location
                .entry(base_pin.key.sheet_instance_path.clone())
                .or_default()
                .entry(base_pin.key.symbol_uuid.clone())
                .or_default()
                .entry(base_pin.key.at)
                .or_default()
                .insert(base_pin.key.number.clone(), index);
        }
        for point in &subgraph.points {
            point_subgraph_identities
                .entry(subgraph.sheet_instance_path.clone())
                .or_default()
                .insert(*point, index);
        }
        for label in &subgraph.label_links {
            label_subgraph_identities
                .entry(subgraph.sheet_instance_path.clone())
                .or_default()
                .entry(label.at)
                .or_default()
                .insert(reduced_label_kind_sort_key(label.kind), index);
        }
        for point in &subgraph.no_connect_points {
            no_connect_subgraph_identities
                .entry(subgraph.sheet_instance_path.clone())
                .or_default()
                .insert(point.at, index);
        }
        for pin in &subgraph.hier_sheet_pins {
            sheet_pin_subgraph_identities
                .entry(subgraph.sheet_instance_path.clone())
                .or_default()
                .entry(pin.at)
                .or_default()
                .insert(pin.child_sheet_uuid.clone(), index);
        }
        reduced_subgraphs.push(subgraph);
    }

    reduced_project_rename_weak_conflict_subgraphs(
        &mut reduced_subgraphs,
        &mut subgraphs_by_name,
        &mut subgraphs_by_sheet_and_name,
        &cache_adopted_sheets,
    );
    reduced_project_absorb_primary_same_name_subgraphs(
        &mut reduced_subgraphs,
        &cache_adopted_sheets,
    );
    assign_reduced_connected_bus_subgraph_indexes(&mut reduced_subgraphs);
    subgraphs_by_sheet_and_name =
        reduced_project_rebuild_process_name_indexes(&reduced_subgraphs).1;

    let subgraphs_by_sheet = reduced_subgraphs.iter().enumerate().fold(
        BTreeMap::<String, Vec<usize>>::new(),
        |mut acc, (index, subgraph)| {
            acc.entry(subgraph.sheet_instance_path.clone())
                .or_default()
                .push(index);
            acc
        },
    );
    let mut child_sheet_by_parent_and_uuid: BTreeMap<String, BTreeMap<String, String>> =
        BTreeMap::new();
    for sheet_path in inputs.sheet_paths.iter() {
        let Some(sheet_uuid) = sheet_path.sheet_uuid.as_ref() else {
            continue;
        };
        let parent_instance_path = crate::loader::parent_loaded_sheet_path(
            inputs.sheet_paths,
            sheet_path,
        )
        .map(|candidate| candidate.instance_path.clone())
        .unwrap_or_default();

        child_sheet_by_parent_and_uuid
            .entry(parent_instance_path)
            .or_default()
            .insert(sheet_uuid.clone(), sheet_path.instance_path.clone());
    }
    let mut hier_parent_indexes = vec![None; reduced_subgraphs.len()];
    let mut hier_child_indexes = vec![BTreeSet::<usize>::new(); reduced_subgraphs.len()];
    let mut bus_parent_indexes = vec![BTreeSet::<usize>::new(); reduced_subgraphs.len()];
    let mut bus_neighbor_links =
        vec![BTreeSet::<ReducedProjectBusNeighborLink>::new(); reduced_subgraphs.len()];
    let mut bus_parent_links =
        vec![BTreeSet::<ReducedProjectBusNeighborLink>::new(); reduced_subgraphs.len()];

    for (parent_index, subgraph) in reduced_subgraphs.iter().enumerate() {
        for hier_pin in &subgraph.hier_sheet_pins {
            let Some(child_sheet_uuid) = hier_pin.child_sheet_uuid.as_ref() else {
                continue;
            };
            let Some(child_sheet_instance_path) = child_sheet_by_parent_and_uuid
                .get(subgraph.sheet_instance_path.as_str())
                .and_then(|by_uuid| by_uuid.get(child_sheet_uuid.as_str()))
            else {
                continue;
            };
            let Some(child_indexes) = subgraphs_by_sheet.get(child_sheet_instance_path) else {
                continue;
            };

            for child_index in child_indexes {
                let child = &reduced_subgraphs[*child_index];

                if !child.hier_ports.iter().any(|port| {
                    port.connection.local_name == hier_pin.connection.local_name
                        && port.connection.connection_type == hier_pin.connection.connection_type
                }) {
                    continue;
                }

                hier_parent_indexes[*child_index].get_or_insert(parent_index);
                hier_child_indexes[parent_index].insert(*child_index);
            }
        }
    }

    for (parent_index, subgraph) in reduced_subgraphs.iter().enumerate() {
        if subgraph.bus_members.is_empty() {
            continue;
        }

        if !reduced_project_subgraph_has_process_strong_driver(
            &reduced_subgraphs,
            &subgraphs_by_sheet_and_name,
            parent_index,
        ) {
            continue;
        }

        let Some(same_sheet_indexes) = subgraphs_by_sheet.get(&subgraph.sheet_instance_path) else {
            continue;
        };
        let member_leaves = reduced_bus_member_leaf_objects(&subgraph.bus_members);

        for child_index in same_sheet_indexes {
            if *child_index == parent_index {
                continue;
            }

            let child = &reduced_subgraphs[*child_index];
            let child_driver_connection = reduced_project_effective_driver_connection(child);
            if child_driver_connection.connection_type != ReducedProjectConnectionType::Net {
                continue;
            }

            if !reduced_project_subgraph_has_process_strong_driver(
                &reduced_subgraphs,
                &subgraphs_by_sheet_and_name,
                *child_index,
            ) {
                continue;
            }

            let mut child_names = child
                .label_links
                .iter()
                .map(|link| &link.connection)
                .chain(child.hier_sheet_pins.iter().map(|pin| &pin.connection))
                .chain(child.hier_ports.iter().map(|port| &port.connection))
                .filter(|connection| {
                    connection.connection_type == ReducedProjectConnectionType::Net
                })
                .map(|connection| connection.full_local_name.clone())
                .collect::<Vec<_>>();

            if !child_driver_connection.full_local_name.is_empty() {
                child_names.push(child_driver_connection.full_local_name.clone());
            } else if !child_driver_connection.name.is_empty() {
                child_names.push(child_driver_connection.name.clone());
            }
            if reduced_project_subgraph_has_multiple_drivers(child) {
                for driver in &child.drivers {
                    if !matches!(
                        driver.kind,
                        ReducedProjectDriverKind::Label | ReducedProjectDriverKind::PowerPin
                    ) {
                        continue;
                    }
                    if driver.connection.connection_type != child_driver_connection.connection_type
                    {
                        continue;
                    }
                    if driver.connection.full_local_name == child_driver_connection.full_local_name
                    {
                        continue;
                    }
                    if !driver.connection.full_local_name.is_empty() {
                        child_names.push(driver.connection.full_local_name.clone());
                    } else if !driver.connection.name.is_empty() {
                        child_names.push(driver.connection.name.clone());
                    }
                }
            }

            for member in &member_leaves {
                if child_names
                    .iter()
                    .any(|name| name == &member.full_local_name)
                {
                    bus_parent_indexes[*child_index].insert(parent_index);
                    bus_neighbor_links[parent_index].insert(ReducedProjectBusNeighborLink {
                        member: member.clone(),
                        subgraph_index: *child_index,
                    });
                    bus_parent_links[*child_index].insert(ReducedProjectBusNeighborLink {
                        member: member.clone(),
                        subgraph_index: parent_index,
                    });
                }
            }
        }
    }

    for (index, subgraph) in reduced_subgraphs.iter_mut().enumerate() {
        subgraph.hier_parent_index = hier_parent_indexes[index];
        subgraph.hier_child_indexes =
            std::mem::take(&mut hier_child_indexes[index]).into_iter().collect();
        subgraph.bus_neighbor_links =
            std::mem::take(&mut bus_neighbor_links[index]).into_iter().collect();
        subgraph.bus_parent_links =
            std::mem::take(&mut bus_parent_links[index]).into_iter().collect();
        subgraph.bus_parent_indexes =
            std::mem::take(&mut bus_parent_indexes[index]).into_iter().collect();
    }

    let live_subgraphs =
        refresh_reduced_live_graph_propagation_with_handles(&mut reduced_subgraphs);
    refresh_reduced_project_subgraph_classes_from_inputs(&mut reduced_subgraphs, &inputs);
    (
        pin_subgraph_identities,
        pin_subgraph_identities_by_location,
        point_subgraph_identities,
        label_subgraph_identities,
        no_connect_subgraph_identities,
        sheet_pin_subgraph_identities,
    ) = rebuild_reduced_project_identity_caches(&reduced_subgraphs);
    let (subgraphs_by_name, subgraphs_by_sheet_and_name) =
        rebuild_reduced_project_graph_name_caches(&mut reduced_subgraphs);
    // Net codes and classes are assigned on the reduced slice after
    // live propagation; sync them back so the live owners carry the
    // final values (live handle order matches the reduced slice here).
    for (index, reduced) in reduced_subgraphs.iter().enumerate() {
        if let Some(handle) = live_subgraphs.get(index) {
            let mut live = handle.borrow_mut();
            if live.source_index == index {
                live.code = reduced.code;
                live.class = reduced.class.clone();
            }
        }
    }
    let symbol_pins_by_symbol =
        build_reduced_project_symbol_pin_inventory(&inputs, &pin_subgraph_identities_by_location);
    // upstream: ercCheckDirectiveLabels / TestFourWayJunction iterate
    // m_sheetList in sheet order (per-sheet builders above already
    // produce their internal order); do not re-sort across sheets by
    // (path, point). junction_endpoints consumers are existence
    // queries; keep screen build order for consistency.

    // First-wins live point index (live handle order); lookups fall
    // back to the epsilon scan on exact-key miss.
    let mut live_point_subgraph_identities: BTreeMap<String, BTreeMap<PointKey, usize>> =
        BTreeMap::new();
    let mut live_sheet_pin_subgraph_identities: BTreeMap<
        String,
        BTreeMap<PointKey, BTreeMap<Option<String>, usize>>,
    > = BTreeMap::new();
    let mut live_item_subgraph_identities: BTreeMap<String, BTreeMap<usize, usize>> =
        BTreeMap::new();
    let mut live_handle_positions = BTreeMap::new();
    let mut live_label_subgraph_identities: BTreeMap<
        String,
        BTreeMap<String, Vec<(usize, u8, PointKey)>>,
    > = BTreeMap::new();
    let mut live_no_connect_subgraph_identities: BTreeMap<String, BTreeMap<PointKey, usize>> =
        BTreeMap::new();
    let mut live_symbol_pin_identities = LiveSymbolPinIdentities::default();
    let mut live_bus_entry_identities = LiveBusEntryIdentities::default();
    let mut live_bus_connection_owners_by_ptr: BTreeMap<usize, (usize, usize)> = BTreeMap::new();
    let mut live_base_pin_points: BTreeMap<
        std::path::PathBuf,
        std::collections::BTreeSet<PointKey>,
    > = BTreeMap::new();
    for (position, handle) in live_subgraphs.iter().enumerate() {
        let subgraph = handle.borrow();
        live_handle_positions
            .entry(subgraph.source_index)
            .or_insert(position);
        for point in &subgraph.points {
            live_point_subgraph_identities
                .entry(subgraph.sheet_instance_path.clone())
                .or_default()
                .entry(*point)
                .or_insert(subgraph.source_index);
        }
        for (item_index, wire_item) in subgraph.wire_items.iter().enumerate() {
            let wire_item = wire_item.borrow();
            if wire_item.is_bus_entry {
                live_bus_entry_identities
                    .wire_owner
                    .entry(subgraph.sheet_instance_path.clone())
                    .or_default()
                    .entry(wire_item.schematic_path.clone())
                    .or_default()
                    .entry((
                        wire_item.start,
                        wire_item.end,
                        wire_item.start_is_wire_side,
                    ))
                    .or_insert((position, subgraph.source_index, item_index));
            }
        }
        if !subgraph.bus_items.is_empty() {
            let connection = live_reduced_subgraph_effective_driver_connection(&subgraph);
            live_bus_entry_identities
                .bus_connection_owner
                .entry(subgraph.sheet_instance_path.clone())
                .or_default()
                .entry(Rc::as_ptr(&connection) as usize)
                .or_insert((position, subgraph.source_index));
            live_bus_connection_owners_by_ptr
                .entry(Rc::as_ptr(&connection) as usize)
                .or_insert((position, subgraph.source_index));
        }
        for base_pin in &subgraph.base_pins {
            let candidate = base_pin.borrow();
            live_base_pin_points
                .entry(candidate.pin.schematic_path.clone())
                .or_default()
                .insert(candidate.pin.key.at);
            let key = &candidate.pin.key;
            live_symbol_pin_identities
                .strict
                .entry(key.sheet_instance_path.clone())
                .or_default()
                .entry(key.symbol_uuid.clone())
                .or_default()
                .entry(key.at)
                .or_default()
                .entry(key.number.clone())
                .or_default()
                .entry(key.name.clone())
                .or_default()
                .entry(candidate.pin.reference.clone())
                .or_default()
                .entry(candidate.pin.electrical_type.clone())
                .or_insert((position, subgraph.source_index));
            live_symbol_pin_identities
                .loose
                .entry(key.sheet_instance_path.clone())
                .or_default()
                .entry(key.symbol_uuid.clone())
                .or_default()
                .entry(key.at)
                .or_default()
                .entry(key.number.clone())
                .or_insert((position, subgraph.source_index));
            live_symbol_pin_identities
                .by_name
                .entry(key.sheet_instance_path.clone())
                .or_default()
                .entry(key.symbol_uuid.clone())
                .or_default()
                .entry(key.at)
                .or_default()
                .entry(key.number.clone())
                .or_default()
                .entry(key.name.clone())
                .or_insert(subgraph.source_index);
            live_symbol_pin_identities
                .by_number
                .entry(key.sheet_instance_path.clone())
                .or_default()
                .entry(key.symbol_uuid.clone())
                .or_default()
                .entry(key.at)
                .or_default()
                .entry(key.number.clone())
                .or_insert(subgraph.source_index);
        }
        for point in &subgraph.no_connect_points {
            live_no_connect_subgraph_identities
                .entry(subgraph.sheet_instance_path.clone())
                .or_default()
                .entry(point.at)
                .or_insert(subgraph.source_index);
        }
        for link in &subgraph.label_links {
            let link = link.borrow();
            if let Some(uuid) = &link.label_uuid {
                live_label_subgraph_identities
                    .entry(subgraph.sheet_instance_path.clone())
                    .or_default()
                    .entry(uuid.clone())
                    .or_default()
                    .push((
                        link.source_item_index,
                        reduced_label_kind_sort_key(link.kind),
                        link.at,
                    ));
            }
        }
        for item_index in subgraph.source_items.keys() {
            live_item_subgraph_identities
                .entry(subgraph.sheet_instance_path.clone())
                .or_default()
                .entry(*item_index)
                .or_insert(subgraph.source_index);
        }
        for pin in &subgraph.hier_sheet_pins {
            let pin = pin.borrow();
            live_sheet_pin_subgraph_identities
                .entry(subgraph.sheet_instance_path.clone())
                .or_default()
                .entry(pin.at)
                .or_default()
                .entry(pin.child_sheet_uuid.clone())
                .or_insert(subgraph.source_index);
        }
    }

    let live_hierarchy_parents = live_hierarchy_parent_map(&live_subgraphs);
    let mut reduced_hier_child_index_map: BTreeMap<usize, Vec<usize>> = BTreeMap::new();
    let mut reduced_base_pin_points: BTreeMap<
        std::path::PathBuf,
        std::collections::BTreeSet<PointKey>,
    > = BTreeMap::new();
    for (candidate_index, candidate) in reduced_subgraphs.iter().enumerate() {
        for child_index in &candidate.hier_child_indexes {
            reduced_hier_child_index_map
                .entry(*child_index)
                .or_default()
                .push(candidate_index);
        }
        for pin in &candidate.base_pins {
            reduced_base_pin_points
                .entry(pin.schematic_path.clone())
                .or_default()
                .insert(pin.key.at);
        }
    }
    let mut live_handles_by_instance: BTreeMap<String, Vec<LiveReducedSubgraphHandle>> =
        BTreeMap::new();
    for handle in &live_subgraphs {
        live_handles_by_instance
            .entry(handle.borrow().sheet_instance_path.clone())
            .or_default()
            .push(handle.clone());
    }
    let live_run_erc_handles = build_live_reduced_project_run_erc_handles(&live_subgraphs);
    let mut live_creation_ranks = BTreeMap::new();
    // Per-occurrence first-rank map over item_order screen indexes:
    // a subgraph's creation rank is the minimum first-occurrence
    // rank among its source items, matching the former per-subgraph
    // position scan's first-match index.
    let mut creation_rank_maps: BTreeMap<String, BTreeMap<usize, usize>> = BTreeMap::new();
    for handle in &live_subgraphs {
        let subgraph = handle.borrow();
        if let Some(cache) = connected_items
            .by_occurrence
            .get(&subgraph.sheet_instance_path)
        {
            let rank_map = creation_rank_maps
                .entry(subgraph.sheet_instance_path.clone())
                .or_insert_with(|| {
                    let mut rank_map = BTreeMap::new();
                    for (rank, identity) in cache.item_order.iter().enumerate() {
                        rank_map.entry(identity.screen_item_index()).or_insert(rank);
                    }
                    rank_map
                });
            let rank = subgraph
                .source_items
                .keys()
                .filter_map(|item_index| rank_map.get(item_index).copied())
                .min()
                .unwrap_or(usize::MAX);
            live_creation_ranks.insert(subgraph.source_index, rank);
        }
    }
    let (live_subgraphs_by_name, live_subgraphs_by_sheet_and_name) =
        build_live_reduced_name_handle_caches_from_handles(&live_subgraphs);
    let named_label_entries =
        live_reduced_project_named_label_entries_from_handles(&live_subgraphs);
    let mut live_wire_items_by_path: BTreeMap<std::path::PathBuf, Vec<(PointKey, PointKey)>> =
        BTreeMap::new();
    let mut live_bus_items_by_path: BTreeMap<std::path::PathBuf, Vec<(PointKey, PointKey)>> =
        BTreeMap::new();
    for handle in &live_subgraphs {
        let subgraph = handle.borrow();
        for item in &subgraph.wire_items {
            let item = item.borrow();
            if !item.is_bus_entry {
                live_wire_items_by_path
                    .entry(item.schematic_path.clone())
                    .or_default()
                    .push((item.start, item.end));
            }
        }
        for item in &subgraph.bus_items {
            let item = item.borrow();
            if !item.is_bus_entry {
                live_bus_items_by_path
                    .entry(item.schematic_path.clone())
                    .or_default()
                    .push((item.start, item.end));
            }
        }
    }
    let label_name_caches = build_reduced_project_label_name_caches(&named_label_entries);
    let projected_symbol_pin_inventories: Vec<ReducedProjectSymbolPinInventory> =
        symbol_pins_by_symbol
            .iter()
            .flat_map(|(_path, by_uuid)| by_uuid.iter())
            .map(|(uuid, inventory)| {
                project_reduced_project_symbol_pin_inventory(
                    &live_subgraphs,
                    &live_handle_positions,
                    &live_symbol_pin_identities.by_number,
                    uuid,
                    inventory,
                )
            })
            .collect();

    ReducedProjectNetGraph {
        subgraphs: reduced_subgraphs,
        live_subgraphs,
        dangling_directive_label_links,
        four_way_junction_points,
        junction_endpoints,
        nc_pin_connected_points,
        named_label_entries,
        live_wire_items_by_path,
        live_bus_items_by_path,
        label_name_caches,
        live_point_subgraph_identities,
        live_sheet_pin_subgraph_identities,
        live_item_subgraph_identities,
        live_handle_positions,
        live_label_subgraph_identities,
        live_no_connect_subgraph_identities,
        live_symbol_pin_identities,
        live_bus_entry_identities,
        live_bus_connection_owners_by_ptr,
        live_base_pin_points,
        live_hierarchy_parents,
        reduced_hier_child_index_map,
        reduced_base_pin_points,
        live_subgraphs_by_name,
        live_subgraphs_by_sheet_and_name,
        live_run_erc_handles,
        live_creation_ranks,
        live_handles_by_instance,
        subgraphs_by_name,
        subgraphs_by_sheet_and_name,
        symbol_pins_by_symbol,
        projected_symbol_pin_inventories,
        pin_subgraph_identities,
        pin_subgraph_identities_by_location,
        point_subgraph_identities,
        label_subgraph_identities,
        no_connect_subgraph_identities,
        sheet_pin_subgraph_identities,
        connected_items,
    }
}


#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum ReducedNetNameSource {
    GlobalLabel,
    LocalLabel,
    HierarchicalLabel,
    SheetPin,
    GlobalPowerPin,
    LocalPowerPin,
    SymbolPinDefault,
}

pub(super) fn reduced_driver_candidate_full_name(
    candidate: &ReducedDriverNameCandidate,
    sheet_path_prefix: &str,
) -> String {
    reduced_driver_full_name(&candidate.text, candidate.source, sheet_path_prefix)
}

pub(super) fn reduced_driver_full_name(
    text: &str,
    source: ReducedNetNameSource,
    sheet_path_prefix: &str,
) -> String {
    let prepend_path = matches!(
        source,
        ReducedNetNameSource::LocalLabel
            | ReducedNetNameSource::HierarchicalLabel
            | ReducedNetNameSource::SheetPin
            | ReducedNetNameSource::LocalPowerPin
    );

    if prepend_path {
        if text.starts_with('/') && !matches!(source, ReducedNetNameSource::LocalLabel) {
            text.to_string()
        } else {
            format!("{sheet_path_prefix}{text}")
        }
    } else {
        text.to_string()
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum ReducedLocalDriverIdentity {
    Label {
        at: PointKey,
        kind: u8,
    },
    SheetPin {
        at: PointKey,
    },
    SymbolPin {
        symbol_uuid: Option<String>,
        at: PointKey,
        pin_number: Option<String>,
    },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct ReducedDriverNameCandidate {
    pub(super) priority: i32,
    pub(super) sheet_pin_rank: i32,
    pub(super) text: String,
    pub(super) source: ReducedNetNameSource,
    pub(super) identity: Option<ReducedLocalDriverIdentity>,
}

// Upstream parity: reduced local bridge for the pending subgraph driver connection KiCad keeps on
// the owning graph object while building one connection subgraph. The Rust tree still assembles a
// reduced driver connection before the fuller live object graph exists, but pending reduced graph
// build now materializes that owner directly instead of carrying an optional driver connection and
// reconstructing fallback local/full-local names later. A chosen driver always names the
// subgraph from its own connection, as CONNECTION_SUBGRAPH::ResolveDrivers does; the pre-pass
// net-map name is only used when no driver exists.
pub(super) fn build_pending_reduced_subgraph_driver_connection(
    schematic: &Schematic,
    sheet_instance_path: &str,
    resolved_name: &str,
    chosen_driver: Option<&ReducedProjectStrongDriver>,
    bus_members: &[ReducedBusMember],
    label_links: &[ReducedLabelLink],
    hier_sheet_pins: &[ReducedHierSheetPinLink],
    hier_ports: &[ReducedHierPortLink],
) -> ReducedProjectConnection {
    if let Some(driver) = chosen_driver {
        let local_name = driver.connection.local_name.clone();
        let full_local_name = driver.connection.full_local_name.clone();
        // The fallback point lookup can reach a wire tapped off a bus or read
        // a reused screen's reference for the wrong occurrence.
        let is_bus = reduced_connection_is_bus(driver.connection.connection_type);
        return build_reduced_project_connection(
            schematic,
            sheet_instance_path.to_string(),
            driver.connection.name.clone(),
            local_name.clone(),
            full_local_name,
            if is_bus {
                bus_members.to_vec()
            } else {
                Vec::new()
            },
        );
    }

    if let Some(connection) = label_links
        .iter()
        .map(|link| &link.connection)
        .chain(hier_sheet_pins.iter().map(|pin| &pin.connection))
        .chain(hier_ports.iter().map(|port| &port.connection))
        .find(|connection| {
            matches!(
                connection.connection_type,
                ReducedProjectConnectionType::Bus | ReducedProjectConnectionType::BusGroup
            )
        })
    {
        return build_reduced_project_connection(
            schematic,
            sheet_instance_path.to_string(),
            resolved_name.to_string(),
            connection.local_name.clone(),
            connection.full_local_name.clone(),
            bus_members.to_vec(),
        );
    }

    let local_name = reduced_short_net_name(resolved_name);
    let full_local_name = if !resolved_name.is_empty() {
        resolved_name.to_string()
    } else {
        local_name.clone()
    };

    build_reduced_project_connection(
        schematic,
        sheet_instance_path.to_string(),
        resolved_name.to_string(),
        local_name,
        full_local_name,
        bus_members.to_vec(),
    )
}

// Upstream parity: reduced local analogue for the driver collection inside
// `CONNECTION_SUBGRAPH::ResolveDrivers()`. This is not a 1:1 KiCad driver cache because the Rust
// tree still lacks live `SCH_CONNECTION` objects and full subgraph ownership, but it now keeps
// the shared graph's strong-driver names on the same shown-text owner KiCad uses for labels and
// sheet pins instead of leaving sheet-pin drivers on raw parser text, and now also preserves the
// reduced driver kind the shared graph needs for `ercCheckMultipleDrivers()`-style filtering
// instead of collapsing every strong driver to bare names, and now also carries stable reduced
// driver identity plus a reduced connection owner so the later live graph can widen this payload
// into fuller driver-item ownership without keeping driver names as a parallel string-only cache.
// Connected symbol pins and sheet pins are now emitted one projected item at a time instead of
// collapsing each symbol or sheet to one local winner before ranking, which is closer to KiCad's
// per-item `m_drivers` collection, and symbol-pin driver identity now also carries pin number so
// upstream: CONNECTION_SUBGRAPH::ResolveDrivers(bool)
// parity_status: partial
// local_kind: local-only-transitional
// divergence: reduced collection still lacks KiCad's live SCH_CONNECTION objects and fuller
// power/bus-parent owner coverage; the board-filtered netlist path now passes an explicit symbol
// gate so off-board in-netlist pins still participate on general graphs without creating live
// owners the board graph intentionally omits
// local_only_reason: none
// replaced_by: none
// remove_when: none
pub(super) type ReducedStrongDriverSymbolCache = std::cell::RefCell<
    BTreeMap<
        (String, std::path::PathBuf, usize),
        (Option<String>, Vec<ProjectedSymbolPin>),
    >,
>;

pub(super) fn collect_reduced_strong_drivers<FLabel, FSheet, FSymbol>(
    schematic: &Schematic,
    bus_aliases: &[crate::model::BusAlias],
    schematic_path: &std::path::Path,
    sheet_instance_path: &str,
    sheet_path: Option<&LoadedSheetPath>,
    symbol_cache: &ReducedStrongDriverSymbolCache,
    connected_component: &ConnectionComponent,
    sheet_path_prefix: &str,
    mut shown_label_text: FLabel,
    mut shown_sheet_pin_text: FSheet,
    mut allow_symbol: FSymbol,
    mut shown_power_name: impl FnMut(&str) -> String,
    mut shown_symbol_reference: impl FnMut(&Symbol) -> Option<String>,
    project: Option<&crate::loader::LoadedProjectSettings>,
) -> Vec<ReducedProjectStrongDriver>
where
    FLabel: FnMut(&Label) -> String,
    FSheet: FnMut(&crate::model::Sheet, &crate::model::SheetPin) -> String,
    FSymbol: FnMut(&Symbol) -> bool,
{
    let mut drivers = Vec::<(ReducedProjectStrongDriver, i32)>::new();
    let force_no_connect = connected_component
        .members
        .iter()
        .any(|member| member.kind == ConnectionMemberKind::NoConnectMarker);
    let escape_netname = |text: &str| crate::string_utils::escape_string_netname(text);

    // upstream: ResolveDrivers iterates the subgraph's own driver items
    // (m_drivers in item order); enumerate from the component's label /
    // sheet-pin / symbol-pin members by source identity in screen/pin
    // order instead of a screen scan matched back by point.
    let mut driver_members: Vec<(&ConnectionMember, usize, usize)> = connected_component
        .members
        .iter()
        .filter_map(|member| match member.source_item {
            ConnectionItemIdentity::ScreenItem {
                screen_item_index,
            } if member.kind == ConnectionMemberKind::Label => {
                Some((member, screen_item_index, 0))
            }
            ConnectionItemIdentity::SheetPin {
                screen_item_index,
                pin_index,
            } => Some((member, screen_item_index, pin_index)),
            ConnectionItemIdentity::SymbolPin {
                screen_item_index,
                pin_index,
            } => Some((member, screen_item_index, pin_index)),
            _ => None,
        })
        .collect();
    driver_members.sort_by_key(|(_, index, pin_index)| (*index, *pin_index));
    driver_members.dedup_by_key(|(_, index, pin_index)| (*index, *pin_index));

    for (member, item_index, pin_index) in driver_members {
        match member.kind {
            ConnectionMemberKind::Label => {
                let Some(SchItem::Label(label)) = schematic.screen.items.get(item_index) else {
                    continue;
                };
                if label.kind == LabelKind::Directive
                    || label_uses_connectivity_dependent_text(label)
                    || !points_equal(member.at, label.at)
                {
                    continue;
                }
                let text = escape_netname(&shown_label_text(label));
                let source = match label.kind {
                    LabelKind::Global => ReducedNetNameSource::GlobalLabel,
                    LabelKind::Local => ReducedNetNameSource::LocalLabel,
                    LabelKind::Hierarchical => ReducedNetNameSource::HierarchicalLabel,
                    LabelKind::Directive => continue,
                };
                let full_name = reduced_driver_full_name(&text, source, sheet_path_prefix);

                drivers.push((
                    ReducedProjectStrongDriver {
                        kind: ReducedProjectDriverKind::Label,
                        priority: reduced_label_driver_priority(label),
                        connection: build_reduced_project_driver_connection_in_connected_component(
                            schematic,
                            bus_aliases,
                            connected_component,
                            sheet_instance_path,
                            text.clone(),
                            full_name,
                            if label.kind == LabelKind::Global {
                                ""
                            } else {
                                sheet_path_prefix
                            },
                        ),
                        identity: Some(ReducedProjectDriverIdentity::Label {
                            schematic_path: schematic_path.to_path_buf(),
                            at: point_key(label.at),
                            kind: reduced_label_kind_sort_key(label.kind),
                        }),
                    },
                    0,
                ));
            }
            ConnectionMemberKind::SheetPin => {
                let Some(SchItem::Sheet(sheet)) = schematic.screen.items.get(item_index) else {
                    continue;
                };
                let Some(pin) = sheet.pins.get(pin_index) else {
                    continue;
                };
                if !points_equal(member.at, pin.at) {
                    continue;
                }
                // Sheet-pin text can already contain a slash-delimited hierarchical path.
                // EscapeString(CTX_NETNAME) must apply to the displayed pin name only when
                // it is a net-name token, not to structural path separators in that text.
                let shown = shown_sheet_pin_text(sheet, pin);
                let full_name = reduced_driver_full_name(
                    &shown,
                    ReducedNetNameSource::SheetPin,
                    sheet_path_prefix,
                );

                drivers.push((
                    ReducedProjectStrongDriver {
                        kind: ReducedProjectDriverKind::SheetPin,
                        priority: reduced_sheet_pin_driver_priority(),
                        connection: build_reduced_project_driver_connection(
                            schematic,
                            bus_aliases,
                            sheet_instance_path,
                            shown.clone(),
                            full_name,
                            sheet_path_prefix,
                        ),
                        identity: Some(ReducedProjectDriverIdentity::SheetPin {
                            schematic_path: schematic_path.to_path_buf(),
                            at: point_key(pin.at),
                            child_sheet_uuid: sheet.uuid.clone(),
                            sheet_pin_rank: reduced_sheet_pin_driver_rank(pin.shape),
                        }),
                    },
                    reduced_sheet_pin_driver_rank(pin.shape),
                ));
            }
            ConnectionMemberKind::SymbolPin => {
                let Some(SchItem::Symbol(symbol)) = schematic.screen.items.get(item_index) else {
                    continue;
                };
                if !allow_symbol(symbol) {
                    continue;
                }
                let cache_key = (
                    sheet_instance_path.to_string(),
                    schematic.path.clone(),
                    item_index,
                );
                let entry_owned = {
                    let cache = symbol_cache.borrow();
                    cache.get(&cache_key).cloned()
                };
                let entry_owned = match entry_owned {
                    Some(entry) => entry,
                    None => {
                        // upstream: SCH_SYMBOL::GetPins( &sheet ) per occurrence.
                        let unit_pins = sheet_path.map_or_else(
                            || projected_symbol_pin_info(symbol),
                            |sheet_path| projected_symbol_pin_info_for_sheet(symbol, sheet_path),
                        );
                        let entry = (shown_symbol_reference(symbol), unit_pins);
                        symbol_cache.borrow_mut().insert(cache_key, entry.clone());
                        entry
                    }
                };
                let (shown_reference, unit_pins) = &entry_owned;
                let Some(pin) = projected_pin_by_index(&unit_pins, pin_index) else {
                    continue;
                };
                if !connection_member_matches_projected_symbol_pin(member, symbol, pin) {
                    continue;
                }
                if let Some(priority) = reduced_power_pin_driver_priority(symbol, pin) {
                    if let Some(raw_text) = reduced_power_pin_driver_text(symbol, pin) {
                        let text = escape_netname(&shown_power_name(&raw_text));
                        let local_power = symbol
                            .lib_symbol
                            .as_ref()
                            .is_some_and(|lib_symbol| lib_symbol.local_power);
                        let source = if local_power {
                            ReducedNetNameSource::LocalPowerPin
                        } else {
                            ReducedNetNameSource::GlobalPowerPin
                        };
                        let full_name =
                            reduced_driver_full_name(&text, source, sheet_path_prefix);

                        drivers.push((
                            ReducedProjectStrongDriver {
                                kind: ReducedProjectDriverKind::PowerPin,
                                priority,
                                connection: build_reduced_project_driver_connection(
                                    schematic,
                                    bus_aliases,
                                    sheet_instance_path,
                                    text.clone(),
                                    full_name,
                                    if local_power { sheet_path_prefix } else { "" },
                                ),
                                identity: Some(ReducedProjectDriverIdentity::SymbolPin {
                                    schematic_path: schematic_path.to_path_buf(),
                                    sheet_instance_path: sheet_instance_path.to_string(),
                                    symbol_uuid: symbol.uuid.clone(),
                                    at: point_key(pin.at),
                                    pin_number: pin.number.clone(),
                                }),
                            },
                            0,
                        ));
                    }
                } else if symbol.in_netlist
                    && !reduced_symbol_lib_reference_starts_with_hash(symbol)
                    // upstream: SCH_CONNECTION::IsDriver() admits a
                    // regular pin as driver only when its symbol is
                    // annotated for this sheet path (instance-based).
                    && symbol.instances.iter().any(|instance| {
                        instance.path == sheet_instance_path
                            && instance.reference.as_deref().is_some_and(|reference| {
                                !reference.is_empty() && !reference.ends_with('?')
                            })
                    })
                {
                    if let Some(text) = reduced_symbol_pin_default_net_name(
                        symbol,
                        pin,
                        unit_pins,
                        force_no_connect,
                        shown_reference.as_deref(),
                        project,
                    ) {
                        drivers.push((
                            ReducedProjectStrongDriver {
                                kind: ReducedProjectDriverKind::Pin,
                                priority: reduced_pin_driver_priority(),
                                connection: build_reduced_project_driver_connection(
                                    schematic,
                                    bus_aliases,
                                    sheet_instance_path,
                                    text.clone(),
                                    text,
                                    "",
                                ),
                                identity: Some(ReducedProjectDriverIdentity::SymbolPin {
                                    schematic_path: schematic_path.to_path_buf(),
                                    sheet_instance_path: sheet_instance_path.to_string(),
                                    symbol_uuid: symbol.uuid.clone(),
                                    at: point_key(pin.at),
                                    pin_number: pin.number.clone(),
                                }),
                            },
                            0,
                        ));
                    }
                }
            }
            _ => {}
        }
    }

    // upstream: ResolveDrivers keeps empty-name drivers (their connection
    //   Name() caches "<NO NET>", mapped into the full name at driver
    //   connection build); other '<'-prefixed placeholder names stay
    //   filtered, except the resolved cross-reference miss forms
    //   ("<Unresolved: ...>" / "<Unknown reference: ...>") which
    //   driverName() can legitimately return as the driver name
    drivers.retain(|(driver, _sheet_pin_rank)| {
        let local_name = reduced_project_strong_driver_name(driver);
        (!local_name.is_empty()
            && (!local_name.starts_with('<')
                || local_name.starts_with("<Unresolved: ")
                || local_name.starts_with("<Unknown reference: ")))
            || driver.connection.name.ends_with("<NO NET>")
    });

    if drivers.iter().any(|(driver, _sheet_pin_rank)| {
        driver.priority >= reduced_hierarchical_label_driver_priority()
    }) {
        drivers.retain(|(driver, _sheet_pin_rank)| {
            driver.priority >= reduced_hierarchical_label_driver_priority()
        });
    }

    let mut decorated_drivers: Vec<_> = drivers
        .into_iter()
        .map(|(driver, sheet_pin_rank)| {
            let name = reduced_project_strong_driver_name(&driver);
            let low_quality_name = name.contains("-Pad");
            let bus_key = reduced_bus_member_names_key(schematic, name);
            (driver, sheet_pin_rank, low_quality_name, bus_key)
        })
        .collect();
    decorated_drivers.sort_by(
        |(lhs, lhs_sheet_pin_rank, lhs_low_quality_name, lhs_bus_key),
         (rhs, rhs_sheet_pin_rank, rhs_low_quality_name, rhs_bus_key)| {
            rhs.priority
                .cmp(&lhs.priority)
                .then_with(|| {
                    reduced_bus_subset_cmp_keys(lhs_bus_key.as_deref(), rhs_bus_key.as_deref())
                })
                .then_with(|| rhs_sheet_pin_rank.cmp(lhs_sheet_pin_rank))
                .then_with(|| lhs_low_quality_name.cmp(rhs_low_quality_name))
                .then_with(|| {
                    reduced_project_strong_driver_name(lhs)
                        .cmp(reduced_project_strong_driver_name(rhs))
                })
        },
    );
    decorated_drivers
        .into_iter()
        .map(|(driver, _sheet_pin_rank, _low_quality_name, _bus_key)| driver)
        .collect()
}

// upstream: CONNECTION_SUBGRAPH::ResolveDrivers(bool) driverName()/GetNameForDriver()
// parity_status: partial
// local_kind: local-only-transitional
// divergence: reduced ranking still approximates live KiCad driver ownership because the Rust tree
// lacks full subgraphs, cached SCH_CONNECTION objects, and fuller power/bus-parent owner state
// local_only_reason: none
// replaced_by: none
// remove_when: none
pub(super) fn resolve_reduced_driver_name_candidate_on_component<FLabel, FSheet>(
    schematic: &Schematic,
    connected_component: &ConnectionComponent,
    sheet_path: Option<&LoadedSheetPath>,
    symbol_cache: &ReducedStrongDriverSymbolCache,
    mut shown_label_text: FLabel,
    mut shown_sheet_pin_text: FSheet,
    mut shown_symbol_reference: impl FnMut(&Symbol) -> Option<String>,
    project: Option<&crate::loader::LoadedProjectSettings>,
) -> Option<ReducedDriverNameCandidate>
where
    FLabel: FnMut(&Label) -> String,
    FSheet: FnMut(&crate::model::Sheet, &crate::model::SheetPin) -> String,
{
    let mut candidates = Vec::new();
    let force_no_connect = connected_component
        .members
        .iter()
        .any(|member| member.kind == ConnectionMemberKind::NoConnectMarker);

    // upstream: driver-name candidates derive from the component's own
    // label / sheet-pin / symbol-pin members in screen/pin order, not a
    // per-component screen scan matched back by point.
    let mut candidate_members: Vec<(&ConnectionMember, usize, usize)> = connected_component
        .members
        .iter()
        .filter_map(|member| match member.source_item {
            ConnectionItemIdentity::ScreenItem {
                screen_item_index,
            } if member.kind == ConnectionMemberKind::Label => {
                Some((member, screen_item_index, 0))
            }
            ConnectionItemIdentity::SheetPin {
                screen_item_index,
                pin_index,
            } => Some((member, screen_item_index, pin_index)),
            ConnectionItemIdentity::SymbolPin {
                screen_item_index,
                pin_index,
            } => Some((member, screen_item_index, pin_index)),
            _ => None,
        })
        .collect();
    candidate_members.sort_by_key(|(_, index, pin_index)| (*index, *pin_index));
    candidate_members.dedup_by_key(|(_, index, pin_index)| (*index, *pin_index));

    for (member, item_index, pin_index) in candidate_members {
        match member.kind {
            ConnectionMemberKind::Label => {
                let Some(SchItem::Label(label)) = schematic.screen.items.get(item_index) else {
                    continue;
                };
                if label.kind == LabelKind::Directive
                    || label_uses_connectivity_dependent_text(label)
                    || !points_equal(member.at, label.at)
                {
                    continue;
                }
                let text = shown_label_text(label);
                let source = match label.kind {
                    LabelKind::Global => ReducedNetNameSource::GlobalLabel,
                    LabelKind::Local => ReducedNetNameSource::LocalLabel,
                    LabelKind::Hierarchical => ReducedNetNameSource::HierarchicalLabel,
                    LabelKind::Directive => continue,
                };
                candidates.push(ReducedDriverNameCandidate {
                    priority: reduced_label_driver_priority(label),
                    sheet_pin_rank: 0,
                    text,
                    source,
                    identity: Some(ReducedLocalDriverIdentity::Label {
                        at: point_key(label.at),
                        kind: reduced_label_kind_sort_key(label.kind),
                    }),
                });
            }
            ConnectionMemberKind::SheetPin => {
                let Some(SchItem::Sheet(sheet)) = schematic.screen.items.get(item_index) else {
                    continue;
                };
                let Some(pin) = sheet.pins.get(pin_index) else {
                    continue;
                };
                if !points_equal(member.at, pin.at) {
                    continue;
                }
                candidates.push(ReducedDriverNameCandidate {
                    priority: reduced_sheet_pin_driver_priority(),
                    sheet_pin_rank: reduced_sheet_pin_driver_rank(pin.shape),
                    text: shown_sheet_pin_text(sheet, pin),
                    source: ReducedNetNameSource::SheetPin,
                    identity: Some(ReducedLocalDriverIdentity::SheetPin {
                        at: point_key(pin.at),
                    }),
                });
            }
            ConnectionMemberKind::SymbolPin => {
                let Some(SchItem::Symbol(symbol)) = schematic.screen.items.get(item_index) else {
                    continue;
                };
                let cache_key = (
                    sheet_path
                        .map(|path| path.instance_path.clone())
                        .unwrap_or_default(),
                    schematic.path.clone(),
                    item_index,
                );
                let entry_owned = {
                    let cache = symbol_cache.borrow();
                    cache.get(&cache_key).cloned()
                };
                let entry_owned = match entry_owned {
                    Some(entry) => entry,
                    None => {
                        // upstream: SCH_SYMBOL::GetPins( &sheet ) per occurrence.
                        let unit_pins = sheet_path.map_or_else(
                            || projected_symbol_pin_info(symbol),
                            |sheet_path| projected_symbol_pin_info_for_sheet(symbol, sheet_path),
                        );
                        let entry = (shown_symbol_reference(symbol), unit_pins);
                        symbol_cache.borrow_mut().insert(cache_key, entry.clone());
                        entry
                    }
                };
                let (shown_reference, unit_pins) = &entry_owned;
                let Some(pin) = projected_pin_by_index(&unit_pins, pin_index) else {
                    continue;
                };
                if !connection_member_matches_projected_symbol_pin(member, symbol, pin) {
                    continue;
                }
                let candidate = reduced_power_pin_driver_priority(symbol, pin)
                    .and_then(|priority| {
                        reduced_power_pin_driver_text(symbol, pin).map(|text| {
                            let source = if symbol
                                .lib_symbol
                                .as_ref()
                                .is_some_and(|lib_symbol| lib_symbol.local_power)
                            {
                                ReducedNetNameSource::LocalPowerPin
                            } else {
                                ReducedNetNameSource::GlobalPowerPin
                            };

                            ReducedDriverNameCandidate {
                                priority,
                                sheet_pin_rank: 0,
                                text,
                                source,
                                identity: Some(ReducedLocalDriverIdentity::SymbolPin {
                                    symbol_uuid: symbol.uuid.clone(),
                                    at: point_key(pin.at),
                                    pin_number: pin.number.clone(),
                                }),
                            }
                        })
                    })
                    .or_else(|| {
                        if !symbol.in_netlist
                            || reduced_symbol_lib_reference_starts_with_hash(symbol)
                        {
                            return None;
                        }

                        reduced_symbol_pin_default_net_name(
                            symbol,
                            pin,
                            unit_pins,
                            force_no_connect,
                            shown_reference.as_deref(),
                            project,
                        )
                        .map(|text| ReducedDriverNameCandidate {
                            priority: reduced_pin_driver_priority(),
                            sheet_pin_rank: 0,
                            text,
                            source: ReducedNetNameSource::SymbolPinDefault,
                            identity: Some(ReducedLocalDriverIdentity::SymbolPin {
                                symbol_uuid: symbol.uuid.clone(),
                                at: point_key(pin.at),
                                pin_number: pin.number.clone(),
                            }),
                        })
                    });

                if let Some(candidate) = candidate {
                    candidates.push(candidate);
                }
            }
            _ => {}
        }
    }

    // "<Unresolved: ...>" / "<Unknown reference: ...>" cross-reference
    // miss forms are legitimate ResolveDrivers driver names (verified
    // against kicad-cli); other '<'-prefixed placeholders stay filtered
    candidates.retain(|candidate| {
        !candidate.text.is_empty()
            && (!candidate.text.starts_with('<')
                || candidate.text.starts_with("<Unresolved: ")
                || candidate.text.starts_with("<Unknown reference: "))
    });

    let mut decorated_candidates: Vec<_> = candidates
        .into_iter()
        .map(|candidate| {
            let low_quality_name = candidate.text.contains("-Pad");
            let bus_key = reduced_bus_member_names_key(schematic, &candidate.text);
            (candidate, low_quality_name, bus_key)
        })
        .collect();
    decorated_candidates.sort_by(|(lhs, lhs_low_quality_name, lhs_bus_key), (rhs, rhs_low_quality_name, rhs_bus_key)| {
        rhs.priority
            .cmp(&lhs.priority)
            .then_with(|| reduced_bus_subset_cmp_keys(lhs_bus_key.as_deref(), rhs_bus_key.as_deref()))
            .then_with(|| rhs.sheet_pin_rank.cmp(&lhs.sheet_pin_rank))
            .then_with(|| lhs_low_quality_name.cmp(rhs_low_quality_name))
            .then_with(|| lhs.text.cmp(&rhs.text))
    });

    decorated_candidates
        .into_iter()
        .map(|(candidate, _low_quality_name, _bus_key)| candidate)
        .next()
}

pub(super) fn reduced_force_no_connect_net_name(
    name: &str,
    pin: Option<&LiveReducedBasePinPayload>,
) -> String {
    let mut name = name.replacen("Net-(", "unconnected-(", 1);
    if let Some(pin_number) = pin.and_then(|pin| pin.number.as_deref()) {
        // GetDefaultNetName(forceNoConnect=true): the named-pin branch
        //   (lib base name != number) always carries the pad suffix when
        //   unconnected; generated names from that branch are exactly
        //   the ones not already ending in "-Pad{effective}" (the pad
        //   and duplicate branches already carry the suffix). The
        //   emitted token is the lib base name, while key.name holds
        //   the shown (alternate-aware) name, so match on the suffix.
        let pad_suffix = format!("-Pad{})", reduced_effective_pad_number(pin_number));
        if name.contains("unconnected-(") && !name.contains(&pad_suffix) {
            if let Some(end) = name.rfind(')') {
                name.insert_str(end, &pad_suffix[..pad_suffix.len() - 1]);
            }
        }
    }
    name
}

// Upstream parity: reduced local analogue for the driver-owned naming side of
// `CONNECTION_SUBGRAPH::driverName()` / `SCH_CONNECTION::Name(false)`. This is not a 1:1 KiCad
// current-sheet name resolver because callers without hierarchy context still fall back to raw
// sheet-pin names, but it now routes the reduced driver choice through the same shared owner used
// by the project graph instead of re-deriving the first visible label locally. Remaining
// divergence is fuller sheet-pin shown-text context plus the still-missing live connection object.
pub(super) fn resolve_reduced_net_name_on_component<FLabel, FSheet>(
    schematic: &Schematic,
    connected_component: &ConnectionComponent,
    sheet_path: Option<&LoadedSheetPath>,
    symbol_cache: &ReducedStrongDriverSymbolCache,
    sheet_path_prefix: Option<&str>,
    project: Option<&crate::loader::LoadedProjectSettings>,
    shown_label_text: FLabel,
    shown_sheet_pin_text: FSheet,
) -> Option<String>
where
    FLabel: FnMut(&Label) -> String,
    FSheet: FnMut(&crate::model::Sheet, &crate::model::SheetPin) -> String,
{
    resolve_reduced_driver_name_candidate_on_component(
        schematic,
        connected_component,
        sheet_path,
        symbol_cache,
        shown_label_text,
        shown_sheet_pin_text,
        |symbol| symbol_reference_text(symbol),
        project,
    )
    .map(|candidate| {
        if let Some(prefix) = sheet_path_prefix {
            reduced_driver_candidate_full_name(&candidate, prefix)
        } else {
            candidate.text
        }
    })
}

// Upstream parity: reduced local analogue for the current-sheet `CONNECTION_GRAPH::GetSubgraphForItem()`
// + `SCH_CONNECTION::Name(false)` path used by label text, ERC, and exporters. This is not a 1:1
// KiCad owner because the Rust tree still lacks real `CONNECTION_SUBGRAPH` / `SCH_CONNECTION`
// objects, but the shared reduced owner now distinguishes path-qualified full net names from short
// driver names using the same driver-kind split KiCad applies in `SCH_CONNECTION::recacheName()`.
// Remaining divergence is fuller bus/subgraph/item identity beyond the current reduced component
// carrier.
pub(crate) fn resolve_reduced_net_name_at<FLabel, FSheet>(
    schematic: &Schematic,
    at: [f64; 2],
    sheet_path: Option<&LoadedSheetPath>,
    sheet_path_prefix: Option<&str>,
    shown_label_text: FLabel,
    shown_sheet_pin_text: FSheet,
) -> Option<String>
where
    FLabel: FnMut(&Label) -> String,
    FSheet: FnMut(&crate::model::Sheet, &crate::model::SheetPin) -> String,
{
    let connected_component = connection_component_at_for_sheet(schematic, at, sheet_path)?;
    resolve_reduced_net_name_on_component(
        schematic,
        &connected_component,
        sheet_path,
        &ReducedStrongDriverSymbolCache::default(),
        sheet_path_prefix,
        None,
        shown_label_text,
        shown_sheet_pin_text,
    )
}

// Upstream parity: reduced local analogue for the symbol-pin item lookup half of
// `CONNECTION_GRAPH::GetSubgraphForItem()` on the net-name path. This is not a 1:1 KiCad item map
// because the Rust tree still identifies a placed pin by reduced projected identity instead of a
// live `SCH_PIN*`, but it now includes projected pin number so stacked pins on one symbol point do
// not alias one another on the fallback owner path, and it lets pin-owned ERC/shown-text paths
// resolve against a symbol-pin component owner instead of a raw point query.
pub(crate) fn resolve_reduced_net_name_for_symbol_pin<FLabel, FSheet>(
    schematic: &Schematic,
    symbol: &Symbol,
    at: [f64; 2],
    pin_number: Option<&str>,
    sheet_path: Option<&LoadedSheetPath>,
    sheet_path_prefix: Option<&str>,
    shown_label_text: FLabel,
    shown_sheet_pin_text: FSheet,
) -> Option<String>
where
    FLabel: FnMut(&Label) -> String,
    FSheet: FnMut(&crate::model::Sheet, &crate::model::SheetPin) -> String,
{
    let connected_component =
        connection_component_for_symbol_pin(schematic, symbol, at, pin_number, sheet_path)?;
    resolve_reduced_net_name_on_component(
        schematic,
        &connected_component,
        sheet_path,
        &ReducedStrongDriverSymbolCache::default(),
        sheet_path_prefix,
        None,
        shown_label_text,
        shown_sheet_pin_text,
    )
}
// Shown "Netclass" fields of a directive label, as GetNetclassesForDriver reads it.
// upstream: SCH_RULE_AREA::GetResolvedNetclasses / GetNetclassesForDriver
//   child-field branch (canonical "Netclass", label-parent "Net Class" mapped,
//   every match, shown non-empty)
// parity_status: partial
// local_kind: upstream-native
// divergence: shown text resolves through the without-connectivity label
//   token path (loader owner)
// local_only_reason: none
// replaced_by: none
// remove_when: none
pub(super) fn reduced_directive_netclass_values(
    inputs: &ReducedProjectGraphInputs<'_>,
    sheet_path: &LoadedSheetPath,
    directive: &crate::model::Label,
    net_class_resolver: Option<&dyn Fn(&str) -> Option<String>>,
) -> Vec<String> {
    if directive.kind != crate::model::LabelKind::Directive {
        return Vec::new();
    }

    if let Some(resolver) = net_class_resolver {
        return crate::loader::resolved_label_text_property_values_with_net_class(
            inputs.schematics,
            inputs.sheet_paths,
            sheet_path,
            inputs.project,
            inputs.current_variant,
            directive,
            "Netclass",
            resolver,
        );
    }

    crate::loader::resolved_label_text_property_values_without_connectivity(
        inputs.schematics,
        inputs.sheet_paths,
        sheet_path,
        inputs.project,
        inputs.current_variant,
        directive,
        "Netclass",
    )
}

// upstream: CONNECTION_SUBGRAPH::GetNetclassesForDriver unioned over the items at one point
// parity_status: partial
// local_kind: local-only-transitional
// divergence: component membership comes from the reduced DSU/cache
//   components instead of live CONNECTION_SUBGRAPH::m_items; rule-area and
//   child-field ownership follow the upstream cache

pub(super) fn collect_reduced_junction_points(schematic: &Schematic) -> Vec<[f64; 2]> {
    schematic
        .screen
        .items
        .iter()
        .filter_map(|item| match item {
            SchItem::Junction(junction) => Some(junction.at),
            _ => None,
        })
        .collect()
}

pub(super) fn collect_reduced_directive_label_indices(schematic: &Schematic) -> Vec<usize> {
    schematic
        .screen
        .items
        .iter()
        .enumerate()
        .filter_map(|(index, item)| match item {
            SchItem::Label(label) if label.kind == LabelKind::Directive => Some(index),
            _ => None,
        })
        .collect()
}

pub(super) fn collect_reduced_rule_area_indices(schematic: &Schematic) -> Vec<usize> {
    schematic
        .screen
        .items
        .iter()
        .enumerate()
        .filter_map(|(index, item)| match item {
            SchItem::Shape(shape) if shape.kind == ShapeKind::RuleArea => Some(index),
            _ => None,
        })
        .collect()
}

pub(super) fn connection_component_in<'a>(
    components: &'a [ConnectionComponent],
    at: [f64; 2],
) -> Option<&'a ConnectionComponent> {
    components
        .iter()
        .find(|component| component.members.iter().any(|member| points_equal(member.at, at)))
}

// Exact snapped-key hit in the cached index first (first component
// per point, as built); epsilon-only matches fall back to the scan.
pub(super) fn connection_component_in_inputs<'a>(
    inputs: &'a ReducedSchematicPointInputs,
    at: [f64; 2],
) -> Option<&'a ConnectionComponent> {
    inputs
        .component_by_point
        .get(&point_key(at))
        .map(|index| &inputs.components[*index])
        .or_else(|| connection_component_in(&inputs.components, at))
}

// upstream: CONNECTION_SUBGRAPH::GetNetclassesForDriver( item ) unioned over
//   every item of the subgraph: rule-area cache directives
//   (SCH_RULE_AREA::GetResolvedNetclasses) plus direct canonical-field
//   children, all matches with non-empty shown text
// parity_status: partial
// local_kind: upstream-native
// divergence: iterates the reduced component's member items instead of live
//   CONNECTION_SUBGRAPH::m_items; symbol/sheet child fields are collected
//   by the refresh sweep, which owns the occurrence text states
// local_only_reason: none
// replaced_by: none
// remove_when: none

// upstream: SCH_ITEM::ResolveExcludedFromBOM/Board/Sim + ResolveDNP
//   rule-area half — any rule area in the item's rule-area cache whose own
//   exclusion flag is set (SCH_RULE_AREA flags live on the area item)
// parity_status: partial
// local_kind: upstream-native
// divergence: rule areas come from the reduced cache projection (symbol-pin
//   owner areas merged onto the symbol item, matching the netclass sweep
//   boundary); flag matching itself is exact
// local_only_reason: none
// replaced_by: none
// remove_when: none
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum ReducedRuleAreaExcludeFlag {
    Bom,
    Board,
    Sim,
    Dnp,
}

pub(crate) fn reduced_symbol_in_excluded_rule_area(
    schematic: &Schematic,
    sheet_path: &LoadedSheetPath,
    symbol_item_index: usize,
    flag: ReducedRuleAreaExcludeFlag,
) -> bool {
    let inputs = cached_point_inputs(schematic, Some(sheet_path));
    inputs
        .rule_area_cache
        .rule_areas_for_item(symbol_item_index)
        .iter()
        .any(|area_index| {
            let Some(SchItem::Shape(shape)) = schematic.screen.items.get(*area_index) else {
                return false;
            };
            match flag {
                ReducedRuleAreaExcludeFlag::Bom => !shape.in_bom,
                ReducedRuleAreaExcludeFlag::Board => !shape.on_board,
                ReducedRuleAreaExcludeFlag::Sim => shape.excluded_from_sim,
                ReducedRuleAreaExcludeFlag::Dnp => shape.dnp,
            }
        })
}

// Upstream parity: reduced local analogue for the driver-netclass lookup side of
// `CONNECTION_SUBGRAPH::GetNetclassesForDriver()`. This is not a 1:1 KiCad graph query because the
// Rust tree still lacks cached rule-area ownership, child-item traversal, and full subgraph
// drivers. It exists so loader shown-text and export paths query one shared reduced connectivity
// owner for current-sheet `NET_CLASS` instead of rebuilding directive/rule-area scans locally. The
// shared owner now also propagates bus-label netclass assignments down to included bus members
// instead of leaving that expansion loader-local. Remaining divergence is fuller rule-area and
// subgraph-owned netclass state.
pub(crate) fn resolve_reduced_netclass_at<F, G, H>(
    schematic: &Schematic,
    at: [f64; 2],
    sheet_path: Option<&LoadedSheetPath>,
    directive_netclass: F,
    shown_label_text: G,
    label_netclass: H,
) -> Option<String>
where
    F: FnMut(&Label) -> Vec<String>,
    G: FnMut(&Label) -> String,
    H: FnMut(&Label) -> Vec<String>,
{
    let inputs = cached_point_inputs(schematic, sheet_path);
    let connected_component = connection_component_in_inputs(&inputs, at);
    resolve_reduced_netclass_on_component(
        schematic,
        sheet_path,
        connected_component,
        &inputs.rule_area_cache,
        &inputs.directive_label_indices,
        &inputs.rule_area_indices,
        inputs.has_netclass_fields,
        directive_netclass,
        shown_label_text,
        label_netclass,
    )
}

pub(super) fn resolve_reduced_netclass_on_component<F, G, H>(
    schematic: &Schematic,
    sheet_path: Option<&LoadedSheetPath>,
    connected_component: Option<&ConnectionComponent>,
    rule_area_cache: &crate::rule_area::ScreenRuleAreaCache,
    directive_label_indices: &[usize],
    rule_area_indices: &[usize],
    has_netclass_fields: bool,
    mut directive_netclass: F,
    mut shown_label_text: G,
    mut label_netclass: H,
) -> Option<String>
where
    F: FnMut(&Label) -> Vec<String>,
    G: FnMut(&Label) -> String,
    H: FnMut(&Label) -> Vec<String>,
{
    if !has_netclass_fields {
        return None;
    }
    let component_net_name = connected_component.and_then(|component| {
        resolve_reduced_net_name_on_component(
            schematic,
            component,
            sheet_path,
            &ReducedStrongDriverSymbolCache::default(),
            None,
            None,
            |label| shown_label_text(label),
            |_sheet, pin| pin.name.clone(),
        )
    });
    let member_item_indexes: BTreeSet<usize> = connected_component
        .map(|component| {
            component
                .members
                .iter()
                .map(|member| member.source_item.screen_item_index())
                .collect()
        })
        .unwrap_or_default();
    let member_label_indexes: BTreeSet<usize> = connected_component
        .map(|component| {
            component
                .members
                .iter()
                .filter(|member| member.kind == ConnectionMemberKind::Label)
                .filter_map(|member| match member.source_item {
                    ConnectionItemIdentity::ScreenItem {
                        screen_item_index,
                    } => Some(screen_item_index),
                    _ => None,
                })
                .collect()
        })
        .unwrap_or_default();

    // Branch order preserved from the prior owner: member directive fields,
    // then rule-area cache directives, then member label fields, then
    // bus-member label fields. Attachment/membership now come from the
    // upstream rule-area cache and component membership, not point scans.
    directive_label_indices
        .iter()
        .filter(|index| member_label_indexes.contains(index))
        .filter_map(|index| match schematic.screen.items.get(*index) {
            Some(SchItem::Label(label)) => Some(label),
            _ => None,
        })
        .find_map(|label| directive_netclass(label).into_iter().next())
        .or_else(|| {
            rule_area_indices
                .iter()
                .copied()
                .filter(|rule_area_index| {
                    member_item_indexes
                        .iter()
                        .any(|item_index| rule_area_cache.has_rule_area(*item_index, *rule_area_index))
                })
                .find_map(|rule_area_index| {
                    rule_area_cache
                        .directives_for_rule_area(rule_area_index)
                        .iter()
                        .filter_map(|directive_index| match schematic.screen.items.get(*directive_index) {
                            Some(SchItem::Label(label)) => Some(label),
                            _ => None,
                        })
                        .find_map(|label| directive_netclass(label).into_iter().next())
                })
        })
        .or_else(|| {
            let connected_component = connected_component?;
            // Member-driven: component label members by source identity
            // instead of a screen scan matched back by point.
            let mut labels = connected_component
                .members
                .iter()
                .filter_map(|member| match member.source_item {
                    ConnectionItemIdentity::ScreenItem {
                        screen_item_index,
                    } if member.kind == ConnectionMemberKind::Label => {
                        match schematic.screen.items.get(screen_item_index) {
                            Some(SchItem::Label(label))
                                if label.kind != LabelKind::Directive
                                    && points_equal(member.at, label.at) =>
                            {
                                Some(label)
                            }
                            _ => None,
                        }
                    }
                    _ => None,
                })
                .collect::<Vec<_>>();
            let mut seen_labels = std::collections::BTreeSet::new();
            labels.retain(|label| {
                seen_labels.insert((label.uuid.clone(), point_key(label.at)))
            });

            labels.sort_by(|lhs, rhs| {
                reduced_label_driver_priority(rhs)
                    .cmp(&reduced_label_driver_priority(lhs))
                    .then_with(|| lhs.text.cmp(&rhs.text))
            });

            labels
                .into_iter()
                .find_map(|label| label_netclass(label).into_iter().next())
        })
        .or_else(|| {
            let net_name = component_net_name.as_ref()?;
            // Shown text + bus members computed once per label (the sort
            // comparator previously recomputed shown text per comparison).
            let mut labels: Vec<(&Label, String)> = schematic
                .screen
                .items
                .iter()
                .filter_map(|item| match item {
                    SchItem::Label(label) if label.kind != LabelKind::Directive => {
                        let shown = shown_label_text(label);
                        let members = reduced_bus_members(schematic, &shown);

                        (!members.is_empty() && members.iter().any(|member| member == net_name))
                            .then_some((label, shown))
                    }
                    _ => None,
                })
                .collect();

            labels.sort_by(|(lhs, lhs_shown), (rhs, rhs_shown)| {
                reduced_label_driver_priority(rhs)
                    .cmp(&reduced_label_driver_priority(lhs))
                    .then_with(|| lhs_shown.cmp(rhs_shown))
            });

            labels
                .into_iter()
                .find_map(|(label, _)| label_netclass(label).into_iter().next())
        })
}

// upstream: gate for the Recalculate netclass sweep — upstream always runs
//   GetNetclassesForDriver over every m_items item; this reduced gate only
//   skips schematics that cannot produce a canonical "Netclass" field on
//   any label child field (label-parent "Net Class" mapped).
//   Symbol/sheet fields are excluded: neither parent enters m_items
//   upstream (only their pins do).
// parity_status: partial
// local_kind: upstream-native
// divergence: broader than upstream need (case-insensitive label keys also
//   open the gate); the sweep itself filters by exact canonical name
// local_only_reason: none
// replaced_by: none
// remove_when: none
pub(super) fn schematic_has_netclass_fields(schematic: &Schematic) -> bool {
    schematic.screen.items.iter().any(|item| match item {
        SchItem::Label(label) => label.properties.iter().any(|property| {
            property.canonical_name(true) == "Netclass"
                || (label.kind == LabelKind::Directive
                    && ["NETCLASS", "NET CLASS", "NET_CLASS"]
                        .iter()
                        .any(|key| property.key.eq_ignore_ascii_case(key)))
        }),
        _ => false,
    })
}

// upstream: CONNECTION_GRAPH::Recalculate post-propagation netclass assignment sweep
// parity_status: partial
// local_kind: local-only-transitional
// divergence: computes reduced net-name assignments from reduced graph subgraph/driver owners and
// returns them to the caller instead of mutating KiCad NET_SETTINGS plus changed-item callbacks
// local_only_reason: current Rust project model lacks graph-owned persistent netclass assignment
// storage and changed-item callback routing
// replaced_by: graph-owned post-propagation netclass assignment storage on the fuller live graph
// remove_when: connectivity can mutate persistent project netclass assignments directly
#[cfg_attr(not(test), allow(dead_code))]
pub(crate) fn reduced_project_netclass_assignments<F>(
    graph: &ReducedProjectNetGraph,
    mut driver_netclasses: F,
) -> BTreeMap<String, BTreeSet<String>>
where
    F: FnMut(&ReducedProjectStrongDriver) -> Vec<String>,
{
    if !graph.live_subgraphs.is_empty() {
        return live_reduced_project_netclass_assignments(graph, driver_netclasses);
    }

    let mut assignments = BTreeMap::<String, BTreeSet<String>>::new();

    for (net_name, subgraph_indexes) in &graph.subgraphs_by_name {
        let mut netclasses = BTreeSet::<String>::new();
        for subgraph in subgraph_indexes
            .iter()
            .filter_map(|index| graph.subgraphs.get(*index))
        {
            for driver in &subgraph.drivers {
                netclasses.extend(
                    driver_netclasses(driver)
                        .into_iter()
                        .filter(|name| !name.is_empty()),
                );
            }
        }

        if netclasses.is_empty() {
            continue;
        }

        assignments.insert(net_name.clone(), netclasses.clone());

        for subgraph in subgraph_indexes
            .iter()
            .filter_map(|index| graph.subgraphs.get(*index))
        {
            let driver_connection = reduced_project_effective_driver_connection(subgraph);
            if !reduced_connection_is_bus(driver_connection.connection_type) {
                continue;
            }

            for member_name in reduced_bus_member_full_local_names(&driver_connection.members) {
                assignments
                    .entry(member_name)
                    .or_default()
                    .extend(netclasses.iter().cloned());
            }
        }
    }

    assignments
}

// upstream: CONNECTION_GRAPH::Recalculate post-propagation netclass assignment sweep
// parity_status: partial
// local_kind: local-only-transitional
// divergence: still snapshots reduced live drivers/connections instead of mutating KiCad
// NET_SETTINGS plus changed-item callbacks
// local_only_reason: moves production same-name netclass aggregation onto the active live subgraph
// owner while persistent graph-owned netclass storage is still missing
// replaced_by: graph-owned post-propagation netclass assignment storage on the fuller live graph
// remove_when: connectivity can mutate persistent project netclass assignments directly
pub(super) fn live_reduced_project_netclass_assignments<F>(
    graph: &ReducedProjectNetGraph,
    mut driver_netclasses: F,
) -> BTreeMap<String, BTreeSet<String>>
where
    F: FnMut(&ReducedProjectStrongDriver) -> Vec<String>,
{
    let mut assignments = BTreeMap::<String, BTreeSet<String>>::new();
    let subgraphs_by_name = live_reduced_subgraphs_by_name(graph);

    for (net_name, subgraph_handles) in subgraphs_by_name.iter() {
        if subgraph_handles.is_empty() {
            continue;
        }

        let mut netclasses = BTreeSet::<String>::new();

        for subgraph_handle in subgraph_handles {
            let subgraph = subgraph_handle.borrow();

            for driver in &subgraph.drivers {
                let snapshot = driver.borrow().snapshot();
                netclasses.extend(
                    driver_netclasses(&snapshot)
                        .into_iter()
                        .filter(|name| !name.is_empty()),
                );
            }
        }

        if netclasses.is_empty() {
            continue;
        }

        assignments.insert(net_name.clone(), netclasses.clone());

        for subgraph_handle in subgraph_handles {
            let subgraph = subgraph_handle.borrow();
            let driver_connection = live_reduced_subgraph_effective_driver_connection(&subgraph);
            let driver_connection = driver_connection.borrow().snapshot();

            if !reduced_connection_is_bus(driver_connection.connection_type) {
                continue;
            }

            for member_name in reduced_bus_member_full_local_names(&driver_connection.members) {
                assignments
                    .entry(member_name)
                    .or_default()
                    .extend(netclasses.iter().cloned());
            }
        }
    }

    assignments
}

