use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use crate::connectivity::collect_reduced_project_net_map;
use crate::core::SchematicProject;
use crate::loader::{
    resolve_schematic_text_var, resolve_sheet_text_var, resolve_text_variables,
    resolved_sheet_on_board, resolved_sheet_text_state,
    resolved_symbol_text_property_value_with_state,
    resolved_symbol_text_state,
};
use crate::model::{Property, SchItem, Symbol};
use crate::string_utils::unescape_string_netname;
use time::{OffsetDateTime, macros::format_description};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NetlistComponent {
    pub reference: String,
    pub unit_number: i32,
    pub value: String,
    pub footprint: String,
    pub datasheet: String,
    pub description: String,
    pub lib: String,
    pub part: String,
    pub libsource_description: String,
    pub path_names: String,
    pub path: String,
    pub tstamps: Vec<String>,
    pub units: Vec<NetlistComponentUnit>,
    pub duplicate_pin_numbers_are_jumpers: bool,
    pub jumper_pin_groups: Vec<Vec<String>>,
    pub component_classes: Vec<String>,
    pub variants: Vec<NetlistComponentVariant>,
    pub metadata_properties: Vec<(String, Option<String>)>,
    pub library_properties: Vec<(String, String)>,
    pub fields: Vec<(String, String)>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NetlistComponentUnit {
    pub name: String,
    pub pins: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NetlistComponentVariant {
    pub name: String,
    pub properties: Vec<(String, String)>,
    pub fields: Vec<(String, String)>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NetlistLibPart {
    pub lib: String,
    pub part: String,
    pub description: String,
    pub docs: String,
    pub fields: Vec<(String, String)>,
    pub footprints: Vec<String>,
    pub pins: Vec<NetlistLibPartPin>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NetlistLibPartPin {
    pub number: String,
    pub name: String,
    pub electrical_type: String,
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct NetlistNode {
    pub reference: String,
    pub pin: String,
    pub pinfunction: Option<String>,
    pub pintype: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NetlistNet {
    pub code: usize,
    pub name: String,
    pub class: String,
    pub nodes: Vec<NetlistNode>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NetlistSheetDesign {
    pub number: usize,
    pub name: String,
    pub tstamps: String,
    pub title: String,
    pub company: String,
    pub revision: String,
    pub date: String,
    pub source: String,
    pub comments: Vec<(usize, String)>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NetlistDesign {
    pub source: String,
    pub date: String,
    pub tool: String,
    pub text_vars: Vec<(String, String)>,
    pub sheets: Vec<NetlistSheetDesign>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NetlistGroup {
    pub name: String,
    pub uuid: String,
    pub lib_id: String,
    pub members: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NetlistVariant {
    pub name: String,
    pub description: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NetlistLibrary {
    pub logical: String,
    pub uri: Option<String>,
}

struct OrderedNetlistSymbol<'a> {
    sheet_path: &'a crate::loader::LoadedSheetPath,
    symbol: &'a Symbol,
    extra_symbols: Vec<&'a Symbol>,
}

fn resolved_property_value(properties: &[Property], token: &str) -> Option<String> {
    properties
        .iter()
        .find(|property| crate::loader::property_matches_upper_name(property, token))
        .map(|property| property.value.clone())
}

// upstream: getComponentClassFields lambda in
//   NETLIST_EXPORTER_XML::getSheetComponentClasses / SCH_SYMBOL::GetComponentClassNames
// parity_status: partial
// local_kind: upstream-native
// divergence: shown text resolves through the loader's without-connectivity
//   label token path; field ownership is the reduced label property list
// local_only_reason: none
// replaced_by: none
// remove_when: none
fn directive_component_classes(
    project: &SchematicProject,
    sheet_path: &crate::loader::LoadedSheetPath,
    directive: &crate::model::Label,
) -> Vec<String> {
    crate::loader::resolved_label_text_property_values_without_connectivity(
        &project.schematics,
        &project.sheet_paths,
        sheet_path,
        project.project.as_ref(),
        project.current_variant(),
        directive,
        "Component Class",
    )
}

// upstream: SCH_SYMBOL::GetComponentClassNames( aPath )
// parity_status: partial
// local_kind: upstream-native
// divergence: rule-area ownership reads the reduced per-occurrence cache;
//   symbol identity resolves through the cached uuid index
// local_only_reason: none
// replaced_by: none
// remove_when: none
fn symbol_component_class_names(
    project: &SchematicProject,
    sheet_path: &crate::loader::LoadedSheetPath,
    symbol: &Symbol,
) -> Vec<String> {
    let mut classes = crate::loader::resolved_symbol_text_property_values_with_state(
        &project.schematics,
        &project.sheet_paths,
        sheet_path,
        project.project.as_ref(),
        project.current_variant(),
        &project.cached_resolved_symbol_text_state(symbol, &sheet_path.instance_path),
        "Component Class",
    );

    let Some(schematic) = project.schematic(&sheet_path.schematic_path) else {
        return classes;
    };
    let Some(symbol_index) = symbol
        .uuid
        .as_deref()
        .and_then(|uuid| project.symbol_item_index_for_uuid(schematic, uuid))
    else {
        return classes;
    };
    let cache = project.cached_rule_area_cache(schematic, Some(&sheet_path.instance_path));
    for rule_area_index in cache.rule_areas_for_item(symbol_index) {
        for directive_index in cache.directives_for_rule_area(rule_area_index) {
            if let Some(SchItem::Label(label)) =
                schematic.screen.items.get(*directive_index)
            {
                classes.extend(directive_component_classes(project, sheet_path, label));
            }
        }
    }

    classes
}

// upstream: NETLIST_EXPORTER_XML::getSheetComponentClasses
// parity_status: partial
// local_kind: upstream-native
// divergence: builds the map from reduced loaded sheet paths (string keys)
//   instead of a live std::map<SCH_SHEET_PATH, ...>; rule areas read the
//   per-occurrence cache (sheet item GetRuleAreaCache)
// local_only_reason: none
// replaced_by: none
// remove_when: none
fn collect_sheet_component_classes(project: &SchematicProject) -> Vec<(String, Vec<String>)> {
    let mut result = Vec::new();

    for sheet_path in exporter_sheet_paths(project) {
        let Some(schematic) = project.schematic(&sheet_path.schematic_path) else {
            continue;
        };
        let cache = project.cached_rule_area_cache(schematic, Some(&sheet_path.instance_path));

        for (sheet_index, item) in schematic.screen.items.iter().enumerate() {
            let SchItem::Sheet(sheet_item) = item else {
                continue;
            };
            let Some(sheet_uuid) = sheet_item.uuid.as_deref() else {
                continue;
            };

            let mut classes = Vec::new();
            for rule_area_index in cache.rule_areas_for_item(sheet_index) {
                for directive_index in cache.directives_for_rule_area(rule_area_index) {
                    if let Some(SchItem::Label(label)) =
                        schematic.screen.items.get(*directive_index)
                    {
                        classes.extend(directive_component_classes(project, sheet_path, label));
                    }
                }
            }

            let child_instance_path = format!("{}/{}", sheet_path.symbol_path, sheet_uuid);
            result.push((child_instance_path, classes));
        }
    }

    result
}

// upstream: SCH_SHEET_PATH::IsContainedWithin
// parity_status: same
// local_kind: upstream-native
// divergence: compares reduced instance-path strings instead of live sheet UUID lists
// local_only_reason: none
// replaced_by: none
// remove_when: the hierarchy exposes live `SCH_SHEET_PATH` objects
fn sheet_path_is_contained_within(path: &str, container: &str) -> bool {
    path == container
        || path
            .strip_prefix(container)
            .is_some_and(|suffix| suffix.starts_with('/'))
}

// upstream: NETLIST_EXPORTER_XML::getComponentClassNamesForAllSymbolUnits
// parity_status: partial
// local_kind: upstream-native
// divergence: sheet list is the loaded project sheet paths and sheet-class
//   keys are instance-path strings; unit selection reads reduced instance
//   records (GetUnitSelection fallback m_unit preserved)
// local_only_reason: none
// replaced_by: none
// remove_when: none
fn collect_component_class_names_for_all_symbol_units(
    project: &SchematicProject,
    symbol: &Symbol,
    symbol_sheet: &crate::loader::LoadedSheetPath,
    reference: &str,
    sheet_component_classes: &[(String, Vec<String>)],
) -> Vec<String> {
    let mut comp_class_names = std::collections::BTreeSet::new();
    let mut symbol_sheets: Vec<String> = vec![symbol_sheet.instance_path.clone()];

    comp_class_names.extend(symbol_component_class_names(project, symbol_sheet, symbol));

    let primary_unit =
        crate::rule_area::symbol_unit_selection(symbol, Some(&symbol_sheet.instance_path));

    if crate::rule_area::symbol_unit_count(symbol) > 1 {
        for candidate_path in &project.sheet_paths {
            let Some(schematic) = project.schematic(&candidate_path.schematic_path) else {
                continue;
            };

            for item in &schematic.screen.items {
                let SchItem::Symbol(candidate_symbol) = item else {
                    continue;
                };

                let Some(candidate_reference) =
                    resolved_symbol_text_property_value_with_state(
                        &project.schematics,
                        &project.sheet_paths,
                        candidate_path,
                        project.project.as_ref(),
                        project.current_variant(),
                        candidate_symbol,
                        &project.cached_resolved_symbol_text_state(
                            candidate_symbol,
                            &candidate_path.instance_path,
                        ),
                        "Reference",
                        None,
                    )
                else {
                    continue;
                };

                if !candidate_reference.eq_ignore_ascii_case(reference) {
                    continue;
                }

                let other_unit = crate::rule_area::symbol_unit_selection(
                    candidate_symbol,
                    Some(&candidate_path.instance_path),
                );
                if other_unit == primary_unit {
                    continue;
                }

                symbol_sheets.push(candidate_path.instance_path.clone());
                comp_class_names.extend(symbol_component_class_names(
                    project,
                    candidate_path,
                    candidate_symbol,
                ));
            }
        }
    }

    // Add sheet-level component classes (after candidate collection).
    for (sheet_path, classes) in sheet_component_classes {
        for symbol_sheet_path in &symbol_sheets {
            if sheet_path_is_contained_within(symbol_sheet_path, sheet_path) {
                comp_class_names.extend(classes.iter().cloned());
            }
        }
    }

    // std::sort with wxString::Cmp (bytewise); BTreeSet iteration is the
    // same lexicographic order for UTF-8 strings.
    comp_class_names.into_iter().collect()
}

fn resolved_sheet_property_name(property: &Property) -> String {
    if property.kind.is_mandatory() {
        property.kind.canonical_key().to_string()
    } else {
        property.key.clone()
    }
}

// upstream: NETLIST_EXPORTER_XML::makeSymbols() `sheet.Last()->GetFields()` loop
// parity_status: partial
// local_kind: upstream-native
// divergence: reads loaded sheet snapshots instead of a live `SCH_SHEET_PATH`; the root sheet's
//   fields come from `root_sheet_fields` because the loader keeps no root sheet object
// local_only_reason: none
// replaced_by: none
// remove_when: none
fn collect_parent_sheet_properties(
    project: &SchematicProject,
    sheet_path: &crate::loader::LoadedSheetPath,
) -> Vec<(String, String)> {
    let fields = match crate::loader::root_sheet_fields(
        sheet_path,
        project
            .project
            .as_ref()
            .and_then(|settings| settings.path.parent())
            .or_else(|| {
                project
                    .project_local_settings
                    .as_ref()
                    .and_then(|settings| settings.path.parent())
            }),
    ) {
        Some(fields) => fields,
        None => match resolved_sheet_text_state(
            &project.schematics,
            &project.sheet_paths,
            sheet_path,
            project.current_variant(),
        ) {
            Some(state) => state.properties,
            None => return Vec::new(),
        },
    };

    fields
        .iter()
        .map(|property| {
            (
                resolved_sheet_property_name(property),
                crate::loader::resolve_sheet_field_text(
                    &project.schematics,
                    &project.sheet_paths,
                    sheet_path,
                    None,
                    project.project.as_ref(),
                    project.current_variant(),
                    &property.value,
                    0,
                ),
            )
        })
        .collect::<Vec<_>>()
}

fn natural_compare_segment(a: &str, b: &str) -> std::cmp::Ordering {
    let a_trimmed = a.trim_start_matches('0');
    let b_trimmed = b.trim_start_matches('0');
    let a_normalized = if a_trimmed.is_empty() { "0" } else { a_trimmed };
    let b_normalized = if b_trimmed.is_empty() { "0" } else { b_trimmed };

    a_normalized
        .len()
        .cmp(&b_normalized.len())
        .then_with(|| a_normalized.cmp(b_normalized))
        .then_with(|| a.len().cmp(&b.len()))
}

// Decorate-sort key form of str_num_cmp: digit runs key by
// (normalized length, normalized digits, raw length), matching
// natural_compare_segment including its raw-length tiebreak;
// non-digit chars key by the (optionally lowercased) char.
#[derive(Clone)]
pub(crate) enum NetlistStrNumChunk {
    Char(char),
    Num(char, String, usize),
}

impl PartialEq for NetlistStrNumChunk {
    fn eq(&self, other: &Self) -> bool {
        match (self, other) {
            (NetlistStrNumChunk::Char(a), NetlistStrNumChunk::Char(b)) => a == b,
            (NetlistStrNumChunk::Num(_, a, la), NetlistStrNumChunk::Num(_, b, lb)) => {
                a == b && la == lb
            }
            _ => false,
        }
    }
}

impl Eq for NetlistStrNumChunk {}

impl PartialOrd for NetlistStrNumChunk {
    fn partial_cmp(&self, other: &Self) -> Option<std::cmp::Ordering> {
        Some(self.cmp(other))
    }
}

impl Ord for NetlistStrNumChunk {
    fn cmp(&self, other: &Self) -> std::cmp::Ordering {
        match (self, other) {
            (NetlistStrNumChunk::Char(a), NetlistStrNumChunk::Char(b)) => a.cmp(b),
            (NetlistStrNumChunk::Num(_, a, la), NetlistStrNumChunk::Num(_, b, lb)) => a
                .len()
                .cmp(&b.len())
                .then_with(|| a.cmp(b))
                .then_with(|| la.cmp(lb)),
            (NetlistStrNumChunk::Num(first, _, _), NetlistStrNumChunk::Char(b)) => first.cmp(b),
            (NetlistStrNumChunk::Char(a), NetlistStrNumChunk::Num(first, _, _)) => a.cmp(first),
        }
    }
}

#[derive(Clone, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) struct NetlistStrNumKey(Vec<NetlistStrNumChunk>);

pub(crate) fn netlist_str_num_key(text: &str, ignore_case: bool) -> NetlistStrNumKey {
    let mut chunks = Vec::new();
    let mut chars = text.chars().peekable();
    while let Some(ch) = chars.next() {
        if ch.is_ascii_digit() {
            let first = ch;
            let mut digits = String::new();
            digits.push(ch);
            while let Some(next) = chars.peek().copied() {
                if !next.is_ascii_digit() {
                    break;
                }
                digits.push(next);
                chars.next();
            }
            let raw_len = digits.len();
            let trimmed = digits.trim_start_matches('0');
            let normalized = if trimmed.is_empty() { "0" } else { trimmed };
            chunks.push(NetlistStrNumChunk::Num(first, normalized.to_string(), raw_len));
        } else {
            chunks.push(NetlistStrNumChunk::Char(if ignore_case {
                ch.to_ascii_lowercase()
            } else {
                ch
            }));
        }
    }
    NetlistStrNumKey(chunks)
}

pub(crate) fn str_num_cmp(a: &str, b: &str, ignore_case: bool) -> std::cmp::Ordering {
    use std::cmp::Ordering;

    if a == b {
        return Ordering::Equal;
    }

    let mut a_chars = a.chars().peekable();
    let mut b_chars = b.chars().peekable();

    loop {
        match (a_chars.peek().copied(), b_chars.peek().copied()) {
            (None, None) => return Ordering::Equal,
            (None, Some(_)) => return Ordering::Less,
            (Some(_), None) => return Ordering::Greater,
            (Some(a_ch), Some(b_ch)) if a_ch.is_ascii_digit() && b_ch.is_ascii_digit() => {
                let mut a_digits = String::new();
                let mut b_digits = String::new();

                while let Some(ch) = a_chars.peek().copied() {
                    if !ch.is_ascii_digit() {
                        break;
                    }

                    a_digits.push(ch);
                    a_chars.next();
                }

                while let Some(ch) = b_chars.peek().copied() {
                    if !ch.is_ascii_digit() {
                        break;
                    }

                    b_digits.push(ch);
                    b_chars.next();
                }

                let ordering = natural_compare_segment(&a_digits, &b_digits);

                if ordering != Ordering::Equal {
                    return ordering;
                }
            }
            (Some(a_ch), Some(b_ch)) => {
                let a_cmp = if ignore_case {
                    a_ch.to_ascii_lowercase()
                } else {
                    a_ch
                };
                let b_cmp = if ignore_case {
                    b_ch.to_ascii_lowercase()
                } else {
                    b_ch
                };
                let ordering = a_cmp.cmp(&b_cmp);
                a_chars.next();
                b_chars.next();

                if ordering != Ordering::Equal {
                    return ordering;
                }
            }
        }
    }
}

// upstream: NETLIST_EXPORTER_BASE::findNextSymbol() and NETLIST_EXPORTER_XML::makeSymbols()
// parity_status: partial
// local_kind: local-only-transitional
// divergence: uses reduced symbols and projected screen-R-tree order; duplicate-unit order still
// differs on two upstream fixtures
// local_only_reason: supplies the current shared occurrence-aware symbol walk to netlist exporters
// replaced_by: live SCH_SHEET_PATH and SCH_SCREEN item traversal with native library ownership
// remove_when: exporter symbol discovery consumes the upstream hierarchy and item owners
// upstream: SCH_SYMBOL::ResolveExcludedFromBOM() variant selection
// parity_status: partial
// local_kind: upstream-native
// divergence: reads reduced occurrence/variant state instead of live instance data
// local_only_reason: none
// replaced_by: none
// remove_when: none
fn symbol_in_bom(
    project: &SchematicProject,
    sheet_path: &crate::loader::LoadedSheetPath,
    symbol: &Symbol,
) -> bool {
    if let Some(variant_name) = project.current_variant() {
        if let Some(variant) = symbol
            .instances
            .iter()
            .find(|instance| instance.path == sheet_path.instance_path)
            .and_then(|instance| instance.variants.get(variant_name))
        {
            return variant.in_bom;
        }
    }

    symbol
        .occurrence_base
        .as_ref()
        .map(|base| base.in_bom)
        .unwrap_or(symbol.in_bom)
}

fn collect_ordered_netlist_symbols<'a>(
    project: &'a SchematicProject,
    for_board: bool,
    for_bom: bool,
) -> Vec<OrderedNetlistSymbol<'a>> {
    let mut ordered = Vec::new();
    let mut seen_multi_unit_refs = BTreeMap::<String, ()>::new();
    for sheet_path in exporter_sheet_paths(project) {
        if for_board
            && !resolved_sheet_on_board(
                &project.schematics,
                &project.sheet_paths,
                sheet_path,
                project.current_variant(),
            )
            .unwrap_or(true)
        {
            continue;
        }

        // upstream: NETLIST_EXPORTER_XML::makeSymbols() GNL_OPT_BOM sheet filter
        // parity_status: partial
        // local_kind: upstream-native
        // divergence: reads the reduced resolved sheet state instead of the live
        //   SCH_SHEET_PATH excluded-from-BOM flags
        // local_only_reason: none
        // replaced_by: none
        // remove_when: none
        if for_bom
            && !project
                .cached_resolved_sheet_text_state(sheet_path)
                .map(|state| state.in_bom)
            .unwrap_or(true)
        {
            continue;
        }

        let Some(schematic) = project.schematic(&sheet_path.schematic_path) else {
            continue;
        };

        let mut primary_symbols =
            BTreeMap::<String, (String, String, &'a Symbol, Vec<&'a Symbol>)>::new();

        let symbol_order = project.cached_symbol_iteration_order(schematic);
        for item_index in symbol_order.iter().copied() {
            let SchItem::Symbol(symbol) = &schematic.screen.items[item_index] else {
                continue;
            };

            if !symbol.in_netlist {
                continue;
            }

            if for_board && !symbol.on_board {
                continue;
            }

            // upstream: NETLIST_EXPORTER_XML::makeSymbols() GNL_OPT_BOM symbol filter
            //   (ResolveExcludedFromBOM on the sheet path)
            // parity_status: partial
            // local_kind: upstream-native
            // divergence: resolves the flag from reduced occurrence/variant state
            // local_only_reason: none
            // replaced_by: none
            // remove_when: none
            if for_bom && !symbol_in_bom(project, sheet_path, symbol) {
                continue;
            }

            if symbol.lib_symbol.is_none() {
                continue;
            }

            let Some(reference) = resolved_symbol_text_property_value_with_state(
                &project.schematics,
                &project.sheet_paths,
                sheet_path,
                project.project.as_ref(),
                project.current_variant(),
                symbol,
                &project.cached_resolved_symbol_text_state(symbol, &sheet_path.instance_path),
                "Reference",
                None,
            ) else {
                continue;
            };

            if reference.starts_with('#') {
                continue;
            }

            let key = reference.to_ascii_uppercase();
            // Borrowed until an insert/replace actually stores it;
            // the former clone was paid per symbol occurrence.
            let uuid = symbol.uuid.as_deref().unwrap_or_default();

            match primary_symbols.get_mut(&key) {
                Some((_, current_uuid, current_symbol, extra_symbols)) => {
                    if uuid < current_uuid.as_str() {
                        extra_symbols.push(*current_symbol);
                        *current_uuid = uuid.to_string();
                        *current_symbol = symbol;
                    } else {
                        extra_symbols.push(symbol);
                    }
                }
                None => {
                    primary_symbols.insert(key, (reference, uuid.to_string(), symbol, Vec::new()));
                }
            }
        }

        let mut primaries: Vec<(NetlistStrNumKey, _)> = primary_symbols
            .into_values()
            .map(|entry| (netlist_str_num_key(&entry.0, true), entry))
            .collect();
        primaries.sort_by(|(lhs_key, _), (rhs_key, _)| lhs_key.cmp(rhs_key));
        let primaries: Vec<_> = primaries.into_iter().map(|(_key, entry)| entry).collect();

        for (reference, _uuid, symbol, extra_symbols) in primaries {
            // findNextSymbol(): libSymbol->GetUnitCount() > 1.
            let unit_count = symbol
                .lib_symbol
                .as_ref()
                .map(|lib_symbol| lib_symbol.unit_count())
                .unwrap_or(0);

            if unit_count > 1 {
                let reference_key = reference.to_ascii_uppercase();
                if seen_multi_unit_refs.contains_key(&reference_key) {
                    continue;
                }
                seen_multi_unit_refs.insert(reference_key, ());
            }

            ordered.push(OrderedNetlistSymbol {
                sheet_path,
                symbol,
                extra_symbols,
            });
        }
    }

    ordered
}

// Upstream parity: reduced local analogue for the symbol iteration portion of
// `NETLIST_EXPORTER_XML::makeSymbols()`. This is not a 1:1 exporter-base walk because the Rust
// tree still omits the full libpart pointer cache and full connection-graph-backed symbol state,
// but it now shares one exporter-base-style ordered symbol pass, chooses same-reference primaries
// before component construction, and preserves the current occurrence-aware
// reference/value/footprint exposure and `LIB_ID` split needed by the live netlist CLI slice.
// Remaining divergence is the fuller KiCad variant/libpart walk and broader sheet/symbol filter
// ownership outside the current loaded sheet-state carrier.
pub fn collect_xml_components(
    project: &SchematicProject,
    for_board: bool,
) -> Vec<NetlistComponent> {
    collect_xml_components_for_bom(project, for_board, false)
}

pub fn collect_xml_components_for_bom(
    project: &SchematicProject,
    for_board: bool,
    for_bom: bool,
) -> Vec<NetlistComponent> {
    let mut components = Vec::new();
    let sheet_component_classes = collect_sheet_component_classes(project);

    for ordered_symbol in collect_ordered_netlist_symbols(project, for_board, for_bom) {
        if let Some(component) = symbol_to_xml_component(
            project,
            ordered_symbol.sheet_path,
            ordered_symbol.symbol,
            &ordered_symbol.extra_symbols,
            &sheet_component_classes,
        ) {
            components.push(component);
        }
    }

    components
}

// Upstream parity: reduced local analogue for `NETLIST_EXPORTER_XML::makeLibParts()`. This is not
// a 1:1 KiCad libpart exporter because the Rust tree still sources libparts only from the
// schematic-linked lib-symbol snapshots instead of the full library adapter stack, but it
// now shares the same exporter-base-style symbol walk used by component export before collecting
// unique libparts. Remaining divergence is the still-missing full library adapter stack beyond the
// current reduced field/docs/footprint and duplicate-pin-number export slice.
pub fn collect_xml_libparts(project: &SchematicProject) -> Vec<NetlistLibPart> {
    // upstream: m_libParts is a set of LIB_SYMBOL pointers — distinct
    //   linked copies emit distinct libparts even under one lib_id
    //   (legacy lib_name symbols); dedupe by the emitted (lib, part)
    let mut libparts = BTreeMap::<(String, String), NetlistLibPart>::new();

    for ordered_symbol in collect_ordered_netlist_symbols(project, false, false) {
        let symbol = ordered_symbol.symbol;
        let Some(lib_symbol) = symbol.lib_symbol.as_ref() else {
            continue;
        };

        let libpart = lib_symbol_to_xml_libpart(symbol.lib_id.as_str(), lib_symbol);
        libparts
            .entry((libpart.lib.clone(), libpart.part.clone()))
            .or_insert(libpart);
    }

    libparts.into_values().collect()
}

// upstream: NETLIST_EXPORTER_XML::makeListOfNets
// parity_status: partial
// local_kind: upstream-native
// divergence: reads the shared reduced `GetNetMap()` snapshot instead of live
//   `CONNECTION_SUBGRAPH*` objects, and its nodes are already expanded per stacked pin number, so
//   node sorting and the single-node no-connect test see expanded numbers rather than one
//   `SCH_PIN` per stacked pin
// local_only_reason: none
// replaced_by: none
// remove_when: none
// upstream: SCH_SYMBOL::ResolveExcludedFromBOM() / SCH_SHEET_PATH::GetExcludedFromBOM()
//   as consulted by makeListOfNets() under GNL_OPT_BOM
// parity_status: partial
// local_kind: upstream-native
// divergence: resolves flags from reduced occurrence/variant state by matching the
//   base pin's sheet path and symbol UUID
// local_only_reason: none
// replaced_by: none
// remove_when: none
fn base_pin_excluded_from_bom(
    project: &SchematicProject,
    base_pin: &crate::connectivity::ReducedProjectBasePin,
) -> bool {
    let Some(sheet_path) = project.sheet_path(&base_pin.key.sheet_instance_path) else {
        return false;
    };

    if !project
        .cached_resolved_sheet_text_state(sheet_path)
        .map(|state| state.in_bom)
        .unwrap_or(true)
    {
        return true;
    }

    let Some(symbol_uuid) = base_pin.key.symbol_uuid.as_ref() else {
        return false;
    };
    let Some(schematic) = project.schematic(&sheet_path.schematic_path) else {
        return false;
    };
    let Some(symbol) = project
        .symbol_item_index_for_uuid(schematic, symbol_uuid)
        .and_then(|index| schematic.screen.items.get(index))
        .and_then(|item| match item {
            SchItem::Symbol(symbol) => Some(symbol),
            _ => None,
        })
    else {
        return false;
    };

    !symbol_in_bom(project, sheet_path, symbol)
}

// upstream: NETLIST_EXPORTER_XML::makeListOfNets (non-BOM branch)
// parity_status: partial
// local_kind: upstream-native
// divergence: see collect_xml_nets_for_bom
// local_only_reason: none
// replaced_by: none
// remove_when: none
pub fn collect_xml_nets(project: &SchematicProject, for_board: bool) -> Vec<NetlistNet> {
    collect_xml_nets_for_bom(project, for_board, false, false)
}

// upstream: NETLIST_EXPORTER_XML::makeListOfNets() GNL_OPT_BOM pin-node filter
// parity_status: partial
// local_kind: upstream-native
// divergence: upstream filters each owning SCH_PIN/sheet occurrence during
//   subgraph traversal, before deduplication and stacked-pin expansion; the
//   reduced net map has already expanded stacked pins into export nodes, so
//   exclusion is decided by each node's owning base pin (sheet occurrence +
//   symbol identity) and applied before dedup/emission, matching upstream's
//   outcome and ordering relative to the remaining exporter steps
// local_only_reason: none
// replaced_by: none
// remove_when: none
pub fn collect_xml_nets_for_bom(
    project: &SchematicProject,
    for_board: bool,
    for_bom: bool,
    preserve_netname_escapes: bool,
) -> Vec<NetlistNet> {
    let mut nets = collect_reduced_project_net_map(project, for_board)
        .into_iter()
        .map(|net| {
            // Exclude by owning base pin identity (sheet occurrence + symbol),
            // mirroring upstream's per-SCH_PIN ResolveExcludedFromBOM filter:
            // every expanded stacked member of an excluded pin is dropped
            // together with its owner, before dedup/emission below.
            let excluded_owner_keys: BTreeSet<crate::connectivity::ReducedNetBasePinKey> =
                if for_bom {
                    net.base_pins
                        .iter()
                        .filter(|base_pin| base_pin_excluded_from_bom(project, base_pin))
                        .map(|base_pin| base_pin.key.clone())
                        .collect()
                } else {
                    BTreeSet::new()
                };
            let mut nodes = net
                .nodes
                .into_iter()
                .filter(|node| {
                    if excluded_owner_keys.is_empty() {
                        return true;
                    }
                    match crate::connectivity::reduced_export_node_owner(node, &net.base_pins) {
                        Some(owner) => !excluded_owner_keys.contains(&owner.key),
                        None => true,
                    }
                })
                .map(|node| {
                    // upstream: node sort keys on the owning pin's shown
                    //   number (stacked expansions share one notation)
                    let shown_number = crate::connectivity::reduced_export_node_owner(
                        &node,
                        &net.base_pins,
                    )
                    .and_then(|owner| owner.number.clone())
                    .unwrap_or_else(|| node.pin.clone());
                    (
                        NetlistNode {
                            reference: node.reference,
                            pin: node.pin,
                            pinfunction: node.pinfunction,
                            pintype: node.pintype,
                        },
                        shown_number,
                    )
                })
                .collect::<Vec<_>>();

            // Netlist ordering: ref des, then pin; then alg::remove_duplicates.
            // upstream: wxString ref compare, then GetShownNumber()
            //   lexicographic; stacked expansions of one pin share the
            //   shown notation and keep their GetUnitPinInfo insertion
            //   order (StrNumCmp by expanded number)
            nodes.sort_by(|(lhs, lhs_shown), (rhs, rhs_shown)| {
                let ordering = lhs.reference.cmp(&rhs.reference);

                if ordering == std::cmp::Ordering::Equal {
                    let ordering = lhs_shown.cmp(rhs_shown);

                    if ordering == std::cmp::Ordering::Equal {
                        str_num_cmp(&lhs.pin, &rhs.pin, true)
                    } else {
                        ordering
                    }
                } else {
                    ordering
                }
            });
            let mut nodes = nodes
                .into_iter()
                .map(|(node, _shown)| node)
                .collect::<Vec<_>>();
            nodes.dedup_by(|lhs, rhs| lhs.reference == rhs.reference && lhs.pin == rhs.pin);

            let all_net_pins_stacked = net.base_pins.first().is_some_and(|first| {
                net.base_pins.iter().all(|base_pin| {
                    base_pin.key == first.key
                        || (first.key.symbol_uuid.is_some()
                            && base_pin.key.symbol_uuid == first.key.symbol_uuid
                            && base_pin.key.sheet_instance_path == first.key.sheet_instance_path
                            && base_pin.key.at == first.key.at
                            && base_pin.key.name == first.key.name)
                })
            });

            // `m_Nodes.size()` still includes power/virtual pins at this point.
            let mark_no_connect = net.has_no_connect && (nodes.len() == 1 || all_net_pins_stacked);

            // Skip power symbols and virtual symbols.
            nodes.retain(|node| !node.reference.starts_with('#'));

            if mark_no_connect {
                for node in &mut nodes {
                    node.pintype.push_str("+no_connect");
                }
            }

            (net.name, net.class, nodes)
        })
        .collect::<Vec<_>>();
    // upstream: makeListOfNets() unescapes net names before sorting for the
    //   plain-XML branch and keeps the escaped form for GNL_OPT_KICAD
    // parity_status: partial
    // local_kind: upstream-native
    // divergence: none for the sort key; node ordering still uses expanded pins
    // local_only_reason: none
    // replaced_by: none
    // remove_when: none
    nets.sort_by(|(lhs_name, _, _), (rhs_name, _, _)| {
        if preserve_netname_escapes {
            str_num_cmp(lhs_name, rhs_name, false)
        } else {
            str_num_cmp(
                &unescape_string_netname(lhs_name),
                &unescape_string_netname(rhs_name),
                false,
            )
        }
    });

    // Codes are `i + 1` over every sorted net, so a net with no emitted node leaves a gap.
    nets.into_iter()
        .enumerate()
        .filter(|(_index, (_name, _class, nodes))| !nodes.is_empty())
        .map(|(index, (name, class, nodes))| NetlistNet {
            code: index + 1,
            name,
            class,
            nodes,
        })
        .collect()
}

// Upstream parity: reduced local helper for `NETLIST_EXPORTER_XML::addSymbolFields()` /
// `makeSymbols()`. This is not a 1:1 KiCad field resolver because the Rust tree still lacks the
// full libpart/groups/variants export stack, but it keeps the first XML export slice on the same
// occurrence-aware symbol text state instead of serializing raw parser-owned fields directly. It
// now also carries the representable `addSymbolFields()` multi-unit field scavenging plus the
// `makeSymbols()` unit/tstamp data and exercised `UseLibIdLookup()` / schematic `lib_name` split
// so same-reference units can collapse onto one component owner without losing the KiCad
// `<libsource>` branch choice. Component `<units>` now also preserve the linked library-unit order
// instead of applying the old repo-local name sort, matching the exercised `GetUnitPinInfo()`
// ownership more closely.
fn symbol_to_xml_component(
    project: &SchematicProject,
    sheet_path: &crate::loader::LoadedSheetPath,
    symbol: &Symbol,
    extra_symbols: &[&Symbol],
    sheet_component_classes: &[(String, Vec<String>)],
) -> Option<NetlistComponent> {
    fn upsert_component_field(
        fields: &mut Vec<(String, (i32, String))>,
        key: &str,
        unit: i32,
        value: String,
    ) {
        match fields.iter_mut().find(|(field_key, _)| field_key == key) {
            Some((_, (field_unit, field_value))) if *field_unit <= unit => {}
            Some((_, (field_unit, field_value))) => {
                *field_unit = unit;
                *field_value = value;
            }
            None => fields.push((key.to_string(), (unit, value))),
        }
    }

    let base_state = std::rc::Rc::new(resolved_symbol_text_state(
        symbol,
        &sheet_path.instance_path,
        None,
    ));
    let state = match project.current_variant() {
        Some(_) => {
            project.cached_resolved_symbol_text_state(symbol, &sheet_path.instance_path)
        }
        None => base_state.clone(),
    };
    let base_dnp = symbol
        .occurrence_base
        .as_ref()
        .map(|base| base.dnp)
        .unwrap_or(symbol.dnp);
    let base_in_bom = symbol
        .occurrence_base
        .as_ref()
        .map(|base| base.in_bom)
        .unwrap_or(symbol.in_bom);
    let base_excluded_from_sim = symbol
        .occurrence_base
        .as_ref()
        .map(|base| base.excluded_from_sim)
        .unwrap_or(symbol.excluded_from_sim);
    let base_in_pos_files = symbol
        .occurrence_base
        .as_ref()
        .map(|base| base.in_pos_files)
        .unwrap_or(symbol.in_pos_files);
    let reference = resolved_property_value(&state.properties, "Reference")?;
    // upstream: NETLIST_EXPORTER_XML::makeComponents reads Value/Footprint/
    //   Datasheet/Description and every user field through GetShownText()
    //   when m_resolveTextVars (the CLI netlist job default), so tokens
    //   resolve through the same symbol-context chain as ERC text vars
    let shown_field = |field_symbol: &Symbol,
                       field_state: &crate::loader::ResolvedSymbolTextState,
                       field_path: &crate::loader::LoadedSheetPath,
                       field_name: &str|
     -> String {
        let graph = project.reduced_project_net_graph(false);
        resolved_symbol_text_property_value_with_state(
            &project.schematics,
            &project.sheet_paths,
            field_path,
            project.project.as_ref(),
            project.current_variant(),
            field_symbol,
            field_state,
            field_name,
            Some(&graph),
        )
        .unwrap_or_default()
    };
    let mut value = shown_field(symbol, &state, sheet_path, "Value");
    let mut footprint = shown_field(symbol, &state, sheet_path, "Footprint");
    let mut datasheet = shown_field(symbol, &state, sheet_path, "Datasheet");
    let mut description = shown_field(symbol, &state, sheet_path, "Description");
    let (lib, part) = match symbol.lib_name.as_deref() {
        Some(lib_name) if !lib_name.is_empty() => (String::new(), lib_name.to_string()),
        _ => symbol
            .lib_id
            .split_once(':')
            .map(|(lib, part)| (lib.to_string(), part.to_string()))
            .unwrap_or_else(|| (String::new(), symbol.lib_id.clone())),
    };
    let component_classes = collect_component_class_names_for_all_symbol_units(
        project,
        symbol,
        sheet_path,
        &reference,
        sheet_component_classes,
    );
    let variants = symbol
        .instances
        .iter()
        .find(|instance| instance.path == sheet_path.instance_path)
        .map(|instance| {
            instance
                .variants
                .iter()
                .filter_map(|(name, variant)| {
                    let mut properties = Vec::new();

                    if variant.dnp != base_dnp {
                        properties.push((
                            "dnp".to_string(),
                            if variant.dnp { "1" } else { "0" }.to_string(),
                        ));
                    }

                    if variant.in_bom != base_in_bom {
                        properties.push((
                            "exclude_from_bom".to_string(),
                            if variant.in_bom { "0" } else { "1" }.to_string(),
                        ));
                    }

                    if variant.excluded_from_sim != base_excluded_from_sim {
                        properties.push((
                            "exclude_from_sim".to_string(),
                            if variant.excluded_from_sim { "1" } else { "0" }.to_string(),
                        ));
                    }

                    if variant.in_pos_files != base_in_pos_files {
                        properties.push((
                            "exclude_from_pos_files".to_string(),
                            if variant.in_pos_files { "0" } else { "1" }.to_string(),
                        ));
                    }

                    let mut fields = variant
                        .fields
                        .iter()
                        .filter_map(|(field_name, field_value)| {
                            let base_value = base_state
                                .properties
                                .iter()
                                .find(|property| {
                                    let property_key = if property.kind.is_mandatory() {
                                        property.kind.canonical_key()
                                    } else {
                                        property.key.as_str()
                                    };

                                    property_key.eq_ignore_ascii_case(field_name)
                                })
                                .map(|property| property.value.as_str())
                                .unwrap_or_default();

                            (field_value != base_value)
                                .then(|| (field_name.clone(), field_value.clone()))
                        })
                        .collect::<Vec<_>>();
                    fields.sort_by(|(lhs, _), (rhs, _)| lhs.cmp(rhs));

                    (!properties.is_empty() || !fields.is_empty()).then(|| {
                        NetlistComponentVariant {
                            name: name.clone(),
                            properties,
                            fields,
                        }
                    })
                })
                .collect::<Vec<_>>()
        })
        .unwrap_or_default();

    let mut fields = state
        .properties
        .iter()
        .filter(|property| !property.kind.is_mandatory() && !property.is_private)
        .map(|property| {
            (
                property.key.clone(),
                (
                    symbol.unit.unwrap_or(1),
                    shown_field(symbol, &state, sheet_path, &property.key),
                ),
            )
        })
        .collect::<Vec<_>>();

    if symbol
        .lib_symbol
        .as_ref()
        .map(|lib_symbol| lib_symbol.units.len() > 1)
        .unwrap_or(false)
    {
        let mut min_unit = symbol.unit.unwrap_or(1);

        for candidate_path in &project.sheet_paths {
            let Some(schematic) = project.schematic(&candidate_path.schematic_path) else {
                continue;
            };

            for item in &schematic.screen.items {
                let SchItem::Symbol(candidate_symbol) = item else {
                    continue;
                };

                let Some(candidate_reference) =
                    resolved_symbol_text_property_value_with_state(
                        &project.schematics,
                        &project.sheet_paths,
                        candidate_path,
                        project.project.as_ref(),
                        project.current_variant(),
                        candidate_symbol,
                        &project.cached_resolved_symbol_text_state(
                            candidate_symbol,
                            &candidate_path.instance_path,
                        ),
                        "Reference",
                        None,
                    ) else {
                    continue;
                };

                if !candidate_reference.eq_ignore_ascii_case(&reference) {
                    continue;
                }

                let candidate_unit = candidate_symbol.unit.unwrap_or(1);
                let candidate_state = project.cached_resolved_symbol_text_state(
                    candidate_symbol,
                    &candidate_path.instance_path,
                );

                let candidate_value =
                    shown_field(candidate_symbol, &candidate_state, candidate_path, "Value");
                if !candidate_value.is_empty() && (candidate_unit < min_unit || value.is_empty()) {
                    value = candidate_value;
                }

                let candidate_footprint =
                    shown_field(candidate_symbol, &candidate_state, candidate_path, "Footprint");
                if !candidate_footprint.is_empty()
                    && (candidate_unit < min_unit || footprint.is_empty())
                {
                    footprint = candidate_footprint;
                }

                let candidate_datasheet =
                    shown_field(candidate_symbol, &candidate_state, candidate_path, "Datasheet");
                if !candidate_datasheet.is_empty()
                    && (candidate_unit < min_unit || datasheet.is_empty())
                {
                    datasheet = candidate_datasheet;
                }

                let candidate_description = shown_field(
                    candidate_symbol,
                    &candidate_state,
                    candidate_path,
                    "Description",
                );
                if !candidate_description.is_empty()
                    && (candidate_unit < min_unit || description.is_empty())
                {
                    description = candidate_description;
                }

                for property in &candidate_state.properties {
                    if property.kind.is_mandatory() || property.is_private {
                        continue;
                    }

                    upsert_component_field(
                        &mut fields,
                        &property.key,
                        candidate_unit,
                        shown_field(
                            candidate_symbol,
                            &candidate_state,
                            candidate_path,
                            &property.key,
                        ),
                    );
                }

                min_unit = min_unit.min(candidate_unit);
            }
        }
    }

    upsert_component_field(&mut fields, "Footprint", i32::MAX, footprint.clone());
    upsert_component_field(&mut fields, "Datasheet", i32::MAX, datasheet.clone());
    upsert_component_field(&mut fields, "Description", i32::MAX, description.clone());

    let mut metadata_properties = state
        .properties
        .iter()
        .filter(|property| !property.kind.is_mandatory() && !property.is_private)
        .map(|property| {
            (
                property.key.clone(),
                Some(shown_field(symbol, &state, sheet_path, &property.key)),
            )
        })
        .collect::<Vec<_>>();

    metadata_properties.extend(
        collect_parent_sheet_properties(project, sheet_path)
            .into_iter()
            .map(|(name, value)| (name, Some(value))),
    );

    if !symbol.in_bom {
        metadata_properties.push(("exclude_from_bom".to_string(), None));
    }

    if !symbol.on_board {
        metadata_properties.push(("exclude_from_board".to_string(), None));
    }

    if !symbol.in_pos_files {
        metadata_properties.push(("exclude_from_pos_files".to_string(), None));
    }

    if symbol.dnp {
        metadata_properties.push(("dnp".to_string(), None));
    }

    // makeSymbols() emits the library keyword / footprint-filter properties after `<variants>`.
    let mut library_properties = Vec::new();

    if let Some(keywords) = symbol
        .lib_symbol
        .as_ref()
        .and_then(|lib_symbol| lib_symbol.keywords.clone())
    {
        library_properties.push(("ki_keywords".to_string(), keywords));
    }

    let fp_filters = symbol
        .lib_symbol
        .as_ref()
        .map(|lib_symbol| lib_symbol.fp_filters.clone())
        .unwrap_or_default()
        .into_iter()
        .filter(|filter| !filter.is_empty())
        .collect::<Vec<_>>();
    if !fp_filters.is_empty() {
        library_properties.push(("ki_fp_filters".to_string(), fp_filters.join(" ")));
    }

    Some(NetlistComponent {
        reference,
        unit_number: symbol.unit.unwrap_or(1),
        value: if value.is_empty() {
            "~".to_string()
        } else {
            value
        },
        footprint,
        datasheet,
        description,
        lib,
        part,
        // makeSymbols(): `<libsource description>` is SCH_SYMBOL::GetShownDescription(), which
        // reads the linked library symbol rather than the placed symbol's Description field.
        libsource_description: symbol
            .lib_symbol
            .as_ref()
            .map(crate::model::LibSymbol::shown_description)
            .unwrap_or_default(),
        // makeSymbols(): sheet.PathHumanReadable() and sheet.PathAsString().
        path_names: crate::loader::sheet_path_human_readable(
            &project.schematics,
            &project.sheet_paths,
            sheet_path,
            None,
            project.project.as_ref(),
            project.current_variant(),
            true,
            false,
            false,
        ),
        path: crate::loader::sheet_path_as_string(sheet_path),
        tstamps: {
            let mut tstamps = extra_symbols
                .iter()
                .filter_map(|extra_symbol| extra_symbol.uuid.clone())
                .collect::<Vec<_>>();
            if let Some(uuid) = symbol.uuid.clone() {
                tstamps.push(uuid);
            }
            tstamps
        },
        // makeSymbols(): every unit the library symbol defines, from GetUnitPinInfo().
        units: symbol
            .lib_symbol
            .as_ref()
            .map(|lib_symbol| {
                lib_symbol
                    .unit_pin_info()
                    .into_iter()
                    .map(|info| NetlistComponentUnit {
                        name: info.unit_name,
                        pins: info.pin_numbers,
                    })
                    .collect::<Vec<_>>()
            })
            .unwrap_or_default(),
        duplicate_pin_numbers_are_jumpers: symbol
            .lib_symbol
            .as_ref()
            .map(|lib_symbol| lib_symbol.duplicate_pin_numbers_are_jumpers)
            .unwrap_or(false),
        jumper_pin_groups: symbol
            .lib_symbol
            .as_ref()
            .map(|lib_symbol| {
                lib_symbol
                    .jumper_pin_groups
                    .iter()
                    .map(|group| {
                        let mut pins = group.iter().cloned().collect::<Vec<_>>();
                        pins.sort();
                        pins
                    })
                    .collect()
            })
            .unwrap_or_default(),
        component_classes,
        variants,
        metadata_properties,
        library_properties,
        fields: fields
            .into_iter()
            .map(|(key, (_unit, value))| (key, value))
            .collect(),
    })
}

// Upstream parity: reduced local analogue for the pin portion of
// `NETLIST_EXPORTER_XML::makeLibParts()`. This is not a 1:1 library-adapter walk because the Rust
// tree still reads schematic-linked lib-symbol snapshots, but it preserves the exercised
// full libpart field list, duplicate-pin-number erasure, `StrNumCmp` pin ordering, stacked-pin
// expansion, pin-type emission, and library-field iteration order so downstream netlist consumers
// see the same logical pin list and field order KiCad exports.
fn lib_symbol_to_xml_libpart(lib_id: &str, lib_symbol: &crate::model::LibSymbol) -> NetlistLibPart {
    // upstream: makeLibParts uses the LIB_SYMBOL's own LibId nickname
    //   (empty for embedded schematic copies) and GetName(), which can
    //   differ from the placed symbol's lib_id (legacy lib_name form)
    let _ = lib_id;
    let lib = lib_symbol
        .lib_id
        .split_once(':')
        .map(|(lib, _)| lib.to_string())
        .unwrap_or_default();
    let part = lib_symbol.name.clone();
    let docs = lib_symbol
        .properties
        .iter()
        .find(|property| property.kind == crate::model::PropertyKind::SymbolDatasheet)
        .map(|property| property.value.clone())
        .unwrap_or_default();
    let description = lib_symbol.description.clone().unwrap_or_else(|| {
        lib_symbol
            .properties
            .iter()
            .find(|property| property.kind == crate::model::PropertyKind::SymbolDescription)
            .map(|property| property.value.clone())
            .unwrap_or_default()
    });
    let mut fields = lib_symbol
        .properties
        .iter()
        .map(|property| {
            (
                if property.kind.is_mandatory() {
                    property.kind.canonical_key().to_string()
                } else {
                    property.key.clone()
                },
                property.value.clone(),
            )
        })
        .collect::<Vec<_>>();
    // upstream: NETLIST_EXPORTER_XML::makeLibPart iterates
    //   LIB_SYMBOL::GetFields() — mandatory fields first, then user
    //   fields in file order. ki2's parser stores user lib properties
    //   as "field" draw items on unit 1_1 (parse_lib_property) whose
    //   draw order is resorted for rendering, so restore file order
    //   via the parse-time field ordinal.
    let mut user_fields: Vec<(i32, String, String)> = Vec::new();
    for unit in &lib_symbol.units {
        for item in &unit.draw_items {
            if item.kind != "field" {
                continue;
            }
            if let (Some(name), Some(text)) = (item.name.clone(), item.text.clone()) {
                user_fields.push((item.field_ordinal.unwrap_or(i32::MAX), name, text));
            }
        }
    }
    user_fields.sort_by_key(|(ordinal, _, _)| *ordinal);
    fields.extend(user_fields.into_iter().map(|(_, name, text)| (name, text)));

    let mut pins = BTreeMap::<String, NetlistLibPartPin>::new();

    for unit in &lib_symbol.units {
        for pin in unit.draw_items.iter().filter(|item| item.kind == "pin") {
            let Some(number) = pin.number.clone() else {
                continue;
            };
            let name = pin.name.clone().unwrap_or_else(|| number.clone());
            let stacked_valid = crate::string_utils::stacked_pin_notation_valid(&number);

            if stacked_valid {
                for expanded_number in
                    crate::string_utils::stacked_pin_notation_values(&number).map(|value| {
                        value.into_owned()
                    })
                {
                    pins.entry(expanded_number.clone())
                        .or_insert_with(|| NetlistLibPartPin {
                            number: expanded_number,
                            name: name.clone(),
                            electrical_type: pin.electrical_type.clone().unwrap_or_default(),
                        });
                }
            } else {
                pins.entry(number.clone()).or_insert(NetlistLibPartPin {
                    number,
                    name,
                    electrical_type: pin.electrical_type.clone().unwrap_or_default(),
                });
            }
        }
    }

    let mut decorated_pins: Vec<(NetlistStrNumKey, NetlistLibPartPin)> = pins
        .into_values()
        .map(|pin| (netlist_str_num_key(&pin.number, true), pin))
        .collect();
    decorated_pins.sort_by(|(lhs_key, _), (rhs_key, _)| lhs_key.cmp(rhs_key));
    let pins: Vec<NetlistLibPartPin> =
        decorated_pins.into_iter().map(|(_key, pin)| pin).collect();

    NetlistLibPart {
        lib,
        part,
        description,
        docs,
        fields,
        footprints: lib_symbol
            .fp_filters
            .iter()
            .filter(|filter| !filter.is_empty())
            .cloned()
            .collect(),
        pins,
    }
}

fn escape_xml(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\r', "&#13;")
        .replace('\n', "&#10;")
        .replace('\t', "&#9;")
}

fn current_iso8601_datetime() -> String {
    let now = OffsetDateTime::now_local().unwrap_or_else(|_| OffsetDateTime::now_utc());
    now.format(format_description!(
        "[year]-[month]-[day]T[hour]:[minute]:[second]"
    ))
    .unwrap_or_else(|_| "1970-01-01T00:00:00".to_string())
}

fn path_filename(path: &Path) -> String {
    path.file_name()
        .and_then(|name| name.to_str())
        .unwrap_or_default()
        .to_string()
}

// upstream: NETLIST_EXPORTER_XML::makeDesignHeader() hierarchy loop
// parity_status: partial
// local_kind: local-only-transitional
// divergence: iterates reduced LoadedSheetPath records and lacks full project/build-version and
// worksheet metadata ownership
// local_only_reason: builds the current Rust export design header from the loaded project model
// replaced_by: live SCH_SHEET_PATH hierarchy and project-owned export metadata
// remove_when: netlist export consumes the upstream-shaped schematic hierarchy owner
pub fn collect_xml_design(project: &SchematicProject) -> NetlistDesign {
    let text_vars = project
        .project
        .as_ref()
        .map(|project| {
            project
                .text_variables
                .iter()
                .map(|(name, value)| (name.clone(), value.clone()))
                .collect()
        })
        .unwrap_or_default();

    let mut sheets = Vec::new();

    for (index, sheet_path) in exporter_sheet_paths(project).enumerate() {
        let Some(schematic) = project.schematic(&sheet_path.schematic_path) else {
            continue;
        };
        let title_block = schematic.screen.title_block.as_ref();
        let field = |raw: Option<&str>| {
            resolve_text_variables(
                raw.unwrap_or_default(),
                &|token| {
                    resolve_sheet_text_var(
                        &project.schematics,
                        &project.sheet_paths,
                        sheet_path,
                        project.project.as_ref(),
                        project.current_variant(),
                        token,
                        0,
                    )
                    .or_else(|| {
                        resolve_schematic_text_var(
                            &project.schematics,
                            sheet_path,
                            project.project.as_ref(),
                            project.current_variant(),
                            token,
                        )
                    })
                },
                0,
            )
        };
        let comments = (1..=9)
            .map(|number| {
                (
                    number,
                    field(title_block.and_then(|title_block| title_block.comment(number))),
                )
            })
            .collect();

        sheets.push(NetlistSheetDesign {
            number: index + 1,
            // makeDesignHeader(): sheet.PathHumanReadable() and sheet.PathAsString().
            name: crate::loader::sheet_path_human_readable(
                &project.schematics,
                &project.sheet_paths,
                sheet_path,
                Some(sheet_path),
                project.project.as_ref(),
                project.current_variant(),
                true,
                false,
                false,
            ),
            tstamps: crate::loader::sheet_path_as_string(sheet_path),
            title: field(title_block.and_then(|title_block| title_block.title.as_deref())),
            company: field(title_block.and_then(|title_block| title_block.company.as_deref())),
            revision: field(title_block.and_then(|title_block| title_block.revision.as_deref())),
            date: field(title_block.and_then(|title_block| title_block.date.as_deref())),
            source: path_filename(&schematic.path),
            comments,
        });
    }

    NetlistDesign {
        source: project.root_path.to_string_lossy().into_owned(),
        date: current_iso8601_datetime(),
        tool: format!("Eeschema {}", env!("CARGO_PKG_VERSION")),
        text_vars,
        sheets,
    }
}

// upstream: NETLIST_EXPORTER_XML hierarchy consumers over `SCHEMATIC::Hierarchy()`
// parity_status: partial
// local_kind: local-only-transitional
// divergence: reorders reduced loaded paths to put the synthetic root occurrence first; child
// occurrences retain loader page order instead of live SCH_SHEET_PATH traversal
// local_only_reason: local hierarchy sorting can place the synthetic root after legacy page paths
// replaced_by: direct iteration of the upstream schematic hierarchy owner
// remove_when: netlist exporters consume live SCH_SHEET_PATH hierarchy order
pub(crate) fn exporter_sheet_paths(
    project: &SchematicProject,
) -> impl Iterator<Item = &crate::loader::LoadedSheetPath> {
    project
        .sheet_paths
        .iter()
        .filter(|sheet_path| sheet_path.instance_path.is_empty())
        .chain(
            project
                .sheet_paths
                .iter()
                .filter(|sheet_path| !sheet_path.instance_path.is_empty()),
        )
}

// upstream: NETLIST_EXPORTER_XML::makeGroups() under `GNL_OPT_KICAD`
// parity_status: partial
// local_kind: local-only-transitional
// divergence: reads reduced group members and symbol UUIDs instead of the live SCH_GROUP item graph
// local_only_reason: exports the exercised group payload while the Rust model remains parsed data
// replaced_by: live SCH_GROUP membership and hierarchy owners
// remove_when: group export consumes the upstream schematic item graph
pub fn collect_kicad_groups(project: &SchematicProject) -> Vec<NetlistGroup> {
    let symbol_uuids = project
        .schematics
        .iter()
        .flat_map(|schematic| schematic.screen.items.iter())
        .filter_map(|item| match item {
            SchItem::Symbol(symbol) => symbol.uuid.clone(),
            _ => None,
        })
        .collect::<std::collections::BTreeSet<_>>();
    let mut groups = Vec::new();

    for sheet_path in exporter_sheet_paths(project) {
        let Some(schematic) = project.schematic(&sheet_path.schematic_path) else {
            continue;
        };

        for item in &schematic.screen.items {
            let SchItem::Group(group) = item else {
                continue;
            };

            let Some(uuid) = group.uuid.clone() else {
                continue;
            };

            groups.push(NetlistGroup {
                name: group.name.clone().unwrap_or_default(),
                uuid,
                lib_id: group.lib_id.clone().unwrap_or_default(),
                members: group
                    .members
                    .iter()
                    .filter(|member| symbol_uuids.contains(*member))
                    .cloned()
                    .collect(),
            });
        }
    }

    groups
}

// Upstream parity: reduced local analogue for `NETLIST_EXPORTER_XML::makeVariants()` under
// KiCad's `GNL_OPT_KICAD` path. This is not a 1:1 schematic/controller path because the current
// tree still sources variant descriptions only from the companion project JSON, but it preserves
// the exercised variant-name/description root section needed by the first live KiCad-format
// netlist slice.
pub fn collect_kicad_variants(project: &SchematicProject) -> Vec<NetlistVariant> {
    project
        .project
        .as_ref()
        .map(|project| {
            project
                .schematic
                .variant_descriptions
                .iter()
                .map(|(name, description)| NetlistVariant {
                    name: name.clone(),
                    description: description.clone(),
                })
                .collect()
        })
        .unwrap_or_default()
}

// upstream: NETLIST_EXPORTER_XML::makeLibraries
// parity_status: partial
// local_kind: upstream-native
// divergence: `m_libraries` is rebuilt from the exported libparts instead of being filled as a
//   side effect of makeLibParts(); URIs come from the reduced `SymbolLibraryManager`
// local_only_reason: none
// replaced_by: none
// remove_when: none
pub fn collect_xml_libraries(project: &SchematicProject) -> Vec<NetlistLibrary> {
    // makeLibParts(): the nickname is empty when the cache library is used.
    let libraries = collect_xml_libparts(project)
        .into_iter()
        .map(|libpart| libpart.lib)
        .filter(|nickname| !nickname.is_empty())
        .collect::<std::collections::BTreeSet<_>>();

    if libraries.is_empty() {
        return Vec::new();
    }

    let manager = crate::symbol_library::SymbolLibraryManager::load(&project.root_path);

    libraries
        .into_iter()
        .map(|logical| NetlistLibrary {
            uri: manager.get_full_uri(&logical, false),
            logical,
        })
        .collect()
}

// Upstream parity: reduced local analogue for `NETLIST_EXPORTER_XML::makeRoot()`. This is not a
// 1:1 KiCad netlist exporter because the Rust tree still lacks the full exporter base, populated
// `<libraries>` adapter stack, and non-XML format backends, but it preserves the same outer XML
// root ownership and the live reduced `design` / `components` / `libparts` / `nets` sections
// instead of inventing a repo-local export schema.
pub fn render_reduced_xml_netlist(project: &SchematicProject) -> String {
    render_reduced_netlist(project, false, false, false)
}

// upstream: NETLIST_EXPORTER_CADSTAR::WriteNetlist + writeListOfNets
// parity_status: partial
// local_kind: upstream-native
// divergence: components walk the reduced sheet/symbol carriers
//   (UUID-sorted per sheet, multi-unit ref dedup, own excluded-from-
//   board flag) instead of live SCH_SHEET_PATH/SCH_SYMBOL objects;
//   nets come from the reduced net map (base pins carry shown
//   numbers) instead of live subgraph items
// local_only_reason: none
// replaced_by: none
// remove_when: none
pub fn render_reduced_cadstar_netlist(project: &SchematicProject) -> String {
    let mut out = String::new();
    out.push_str(".HEA\n");
    out.push_str(&format!(".TIM {}\n", current_iso8601_datetime()));
    out.push_str(&format!(
        ".APP \"Eeschema {}\"\n",
        env!("CARGO_PKG_VERSION")
    ));
    out.push_str(".TYP FULL\n\n");

    let mut seen_multi_unit_refs: std::collections::BTreeSet<String> =
        std::collections::BTreeSet::new();
    for sheet_path in exporter_sheet_paths(project) {
        let Some(schematic) = project.schematic(&sheet_path.schematic_path) else {
            continue;
        };
        let mut symbols: Vec<&crate::model::Symbol> = schematic
            .screen
            .items
            .iter()
            .filter_map(|item| match item {
                SchItem::Symbol(symbol) => Some(symbol),
                _ => None,
            })
            .collect();
        symbols.sort_by(|a, b| {
            a.uuid
                .as_deref()
                .unwrap_or_default()
                .cmp(b.uuid.as_deref().unwrap_or_default())
        });

        for symbol in symbols {
            let Some(lib_symbol) = symbol.lib_symbol.as_ref() else {
                continue;
            };
            let state =
                project.cached_resolved_symbol_text_state(symbol, &sheet_path.instance_path);
            let Some(reference) = crate::loader::resolved_symbol_text_property_value_with_state(
                &project.schematics,
                &project.sheet_paths,
                sheet_path,
                project.project.as_ref(),
                project.current_variant(),
                symbol,
                &state,
                "Reference",
                None,
            ) else {
                continue;
            };
            if reference.starts_with('#') {
                continue;
            }
            if lib_symbol.unit_count() > 1 && !seen_multi_unit_refs.insert(reference.clone()) {
                continue;
            }
            if !symbol.on_board {
                continue;
            }
            let value =
                crate::loader::resolved_symbol_text_property_value_with_state(
                    &project.schematics,
                    &project.sheet_paths,
                    sheet_path,
                    project.project.as_ref(),
                    project.current_variant(),
                    symbol,
                    &state,
                    "Value",
                    None,
                )
                .unwrap_or_default()
                .replace(' ', "_");
            let footprint =
                crate::loader::resolved_symbol_text_property_value_with_state(
                    &project.schematics,
                    &project.sheet_paths,
                    sheet_path,
                    project.project.as_ref(),
                    project.current_variant(),
                    symbol,
                    &state,
                    "Footprint",
                    None,
                )
                .unwrap_or_default();
            let footprint = if footprint.is_empty() {
                "$noname".to_string()
            } else {
                footprint
            };
            out.push_str(&format!(
                ".ADD_COM     {}     \"{}\"     \"{}\"\n",
                reference, value, footprint
            ));
        }
    }

    out.push('\n');

    let mut all_nets: Vec<(String, Vec<(String, String)>)> =
        collect_base_exporter_nets(project)
            .into_iter()
            .map(|(name, pins)| (format!("\"{name}\""), pins))
            .collect();
    all_nets.sort_by(|a, b| a.0.cmp(&b.0));

    for (net_name, pins) in &all_nets {
        let mut print_ter = 0usize;
        let mut buffered = String::new();
        for (reference, pin_text) in pins {
            if reference.starts_with('#') {
                continue;
            }
            let pin4: String = pin_text.chars().take(4).collect();
            match print_ter {
                0 => {
                    buffered = format!("\n.ADD_TER   {}   {}     {}", reference, pin4, net_name);
                    print_ter += 1;
                }
                1 => {
                    out.push_str(&buffered);
                    out.push('\n');
                    out.push_str(&format!(".TER       {}   {}\n", reference, pin4));
                    print_ter += 1;
                }
                _ => {
                    out.push_str(&format!("            {}   {}\n", reference, pin4));
                }
            }
        }
    }

    out.push_str("\n.END\n");
    out
}

// upstream: NETLIST_EXPORTER_CADSTAR/PADS writeListOfNets net collection
//   (GetNetMap pins sorted by ref then shown number, consecutive
//   duplicates removed, nets sorted by name)
// parity_status: partial
// local_kind: upstream-native
// divergence: pins come from the reduced net map base pins (shown
//   numbers) instead of live subgraph SCH_PIN items
// local_only_reason: none
// replaced_by: none
// remove_when: none
fn collect_base_exporter_nets(
    project: &SchematicProject,
) -> Vec<(String, Vec<(String, String)>)> {
    let entries = collect_reduced_project_net_map(project, false);
    let mut all_nets: Vec<(String, Vec<(String, String)>)> = entries
        .iter()
        .map(|entry| {
            let mut pins: Vec<(String, String)> = entry
                .base_pins
                .iter()
                .map(|pin| {
                    (
                        pin.reference.clone().unwrap_or_default(),
                        pin.number.clone().unwrap_or_default(),
                    )
                })
                .collect();
            pins.sort();
            pins.dedup();
            (entry.name.clone(), pins)
        })
        .collect();
    all_nets.sort_by(|a, b| a.0.cmp(&b.0));
    all_nets
}

// upstream: NETLIST_EXPORTER_PADS::WriteNetlist + writeListOfNets
// parity_status: partial
// local_kind: upstream-native
// divergence: component walk mirrors the Cadstar reduced walk
//   (UUID order, multi-unit dedup, own excluded-from-board flag);
//   footprint falls back to the value field when empty (trimmed,
//   spaces to underscores) per upstream
// local_only_reason: none
// replaced_by: none
// remove_when: none
pub fn render_reduced_pads_netlist(project: &SchematicProject) -> String {
    let mut out = String::new();
    out.push_str("*PADS-PCB*\n*PART*\n");

    let mut seen_multi_unit_refs: std::collections::BTreeSet<String> =
        std::collections::BTreeSet::new();
    for sheet_path in exporter_sheet_paths(project) {
        let Some(schematic) = project.schematic(&sheet_path.schematic_path) else {
            continue;
        };
        let mut symbols: Vec<&crate::model::Symbol> = schematic
            .screen
            .items
            .iter()
            .filter_map(|item| match item {
                SchItem::Symbol(symbol) => Some(symbol),
                _ => None,
            })
            .collect();
        symbols.sort_by(|a, b| {
            a.uuid
                .as_deref()
                .unwrap_or_default()
                .cmp(b.uuid.as_deref().unwrap_or_default())
        });

        for symbol in symbols {
            let Some(lib_symbol) = symbol.lib_symbol.as_ref() else {
                continue;
            };
            let state =
                project.cached_resolved_symbol_text_state(symbol, &sheet_path.instance_path);
            let Some(reference) = crate::loader::resolved_symbol_text_property_value_with_state(
                &project.schematics,
                &project.sheet_paths,
                sheet_path,
                project.project.as_ref(),
                project.current_variant(),
                symbol,
                &state,
                "Reference",
                None,
            ) else {
                continue;
            };
            if reference.starts_with('#') {
                continue;
            }
            if lib_symbol.unit_count() > 1 && !seen_multi_unit_refs.insert(reference.clone()) {
                continue;
            }
            if !symbol.on_board {
                continue;
            }
            let resolve_field = |field_name: &str| {
                crate::loader::resolved_symbol_text_property_value_with_state(
                    &project.schematics,
                    &project.sheet_paths,
                    sheet_path,
                    project.project.as_ref(),
                    project.current_variant(),
                    symbol,
                    &state,
                    field_name,
                    None,
                )
                .unwrap_or_default()
            };
            let mut footprint = resolve_field("Footprint")
                .trim()
                .replace(' ', "_");
            if footprint.is_empty() {
                footprint = resolve_field("Value").replace(' ', "_").trim().to_string();
            }
            out.push_str(&format!("{:<16} {}\n", reference, footprint));
        }
    }

    out.push_str("\n*NET*\n");

    for (net_name, pins) in &collect_base_exporter_nets(project) {
        let mut net_conns: Vec<String> = Vec::new();
        for (reference, pin_text) in pins {
            if reference.starts_with('#') {
                continue;
            }
            let pin4: String = pin_text.chars().take(4).collect();
            net_conns.push(format!("{reference}.{pin4}"));
        }
        if net_conns.len() > 1 {
            out.push_str(&format!("*SIGNAL* {}\n", net_name));
            let mut cnt = 0usize;
            for conn in &net_conns {
                out.push_str(conn);
                if cnt != 0 && cnt % 6 == 0 {
                    out.push('\n');
                } else {
                    out.push(' ');
                }
                cnt += 1;
            }
            out.push('\n');
        }
    }

    out.push_str("*END*\n");
    out
}

// upstream: NETLIST_EXPORTER_ORCADPCB2::WriteNetlist +
//   NETLIST_EXPORTER_BASE::CreatePinList/eraseDuplicatePins
// parity_status: partial
// local_kind: upstream-native
// divergence: component walk and pin lists come from the reduced
//   sheet/symbol carriers and net-map base pins instead of live
//   SCH_SYMBOL/SCH_PIN objects; multi-unit pin collection follows
//   the same all-units-by-reference search over reduced occurrences
// local_only_reason: none
// replaced_by: none
// remove_when: none
pub fn render_reduced_orcadpcb2_netlist(project: &SchematicProject) -> String {
    let mut out = String::new();
    out.push_str(&format!(
        "( {{ EESchema Netlist Version 1.1 created  {} }}\n",
        current_iso8601_datetime()
    ));

    // pin -> net name by (sheet instance path, symbol uuid, shown number)
    let entries = collect_reduced_project_net_map(project, false);
    let mut pin_net_names: BTreeMap<(String, String, String), String> = BTreeMap::new();
    for entry in &entries {
        for base_pin in &entry.base_pins {
            if let (Some(uuid), Some(number)) = (
                base_pin.key.symbol_uuid.as_deref(),
                base_pin.number.as_deref(),
            ) {
                pin_net_names
                    .entry((
                        base_pin.key.sheet_instance_path.clone(),
                        uuid.to_string(),
                        number.to_string(),
                    ))
                    .or_insert_with(|| entry.name.clone());
            }
        }
    }

    let pin_list_for = |symbol: &crate::model::Symbol,
                        sheet_path: &crate::loader::LoadedSheetPath|
     -> Vec<(String, String)> {
        let lib_symbol = symbol.lib_symbol.as_ref();
        let multi_unit = lib_symbol.is_some_and(|lib| lib.unit_count() > 1);
        let mut pins: Vec<(String, String)> = Vec::new();
        let mut collect_pins = |owner: &crate::model::Symbol,
                                owner_sheet: &crate::loader::LoadedSheetPath| {
            for pin in crate::connectivity::projected_symbol_pin_info_for_sheet(
                owner,
                owner_sheet,
            ) {
                let Some(number) = pin.number.as_deref() else {
                    continue;
                };
                let fallback_name;
                let net_name = match pin_net_names.get(&(
                    owner_sheet.instance_path.clone(),
                    owner.uuid.clone().unwrap_or_default(),
                    number.to_string(),
                )) {
                    Some(name) => name,
                    None => {
                        // upstream: driverless connection name caches
                        //   "<NO NET>" behind the sheet path prefix
                        fallback_name = format!(
                            "{}<NO NET>",
                            crate::loader::sheet_path_human_readable(
                                &project.schematics,
                                &project.sheet_paths,
                                owner_sheet,
                                Some(owner_sheet),
                                project.project.as_ref(),
                                project.current_variant(),
                                true,
                                false,
                                false,
                            )
                        );
                        &fallback_name
                    }
                };
                if crate::string_utils::stacked_pin_notation_valid(number) {
                    for expanded in crate::string_utils::stacked_pin_notation_values(number) {
                        pins.push((expanded.into_owned(), net_name.clone()));
                    }
                } else {
                    pins.push((number.to_string(), net_name.clone()));
                }
            }
        };
        if multi_unit {
            let own_reference =
                symbol_reference_text_for_cadstar(project, sheet_path, symbol);
            for other_sheet in exporter_sheet_paths(project) {
                let Some(other_schematic) = project.schematic(&other_sheet.schematic_path)
                else {
                    continue;
                };
                for item in &other_schematic.screen.items {
                    let SchItem::Symbol(other) = item else {
                        continue;
                    };
                    let other_reference =
                        symbol_reference_text_for_cadstar(project, other_sheet, other);
                    if other_reference.eq_ignore_ascii_case(&own_reference) {
                        collect_pins(other, other_sheet);
                    }
                }
            }
        } else {
            collect_pins(symbol, sheet_path);
        }

        pins.sort_by(|a, b| str_num_cmp(&a.0, &b.0, true));
        // upstream eraseDuplicatePins: consecutive equal numbers keep
        //   the first user-assigned (non auto-generated) net
        let is_auto = |name: &str| {
            name.starts_with("unconnected-(") || name.starts_with("Net-(")
        };
        let mut erased: std::collections::BTreeSet<usize> = std::collections::BTreeSet::new();
        let mut index = 0;
        while index < pins.len() {
            let mut best = index;
            let mut next = index + 1;
            while next < pins.len() && pins[next].0 == pins[best].0 {
                if is_auto(&pins[best].1) && !is_auto(&pins[next].1) {
                    erased.insert(best);
                    best = next;
                } else {
                    erased.insert(next);
                }
                next += 1;
            }
            index = next.max(index + 1);
        }
        pins.into_iter()
            .enumerate()
            .filter(|(i, _)| !erased.contains(i))
            .map(|(_, pin)| pin)
            .filter(|(num, _)| !num.is_empty())
            .collect()
    };

    let mut seen_multi_unit_refs: std::collections::BTreeSet<String> =
        std::collections::BTreeSet::new();
    for sheet_path in exporter_sheet_paths(project) {
        let Some(schematic) = project.schematic(&sheet_path.schematic_path) else {
            continue;
        };
        let mut symbols: Vec<&crate::model::Symbol> = schematic
            .screen
            .items
            .iter()
            .filter_map(|item| match item {
                SchItem::Symbol(symbol) => Some(symbol),
                _ => None,
            })
            .collect();
        symbols.sort_by(|a, b| {
            a.uuid
                .as_deref()
                .unwrap_or_default()
                .cmp(b.uuid.as_deref().unwrap_or_default())
        });

        for symbol in symbols {
            let Some(lib_symbol) = symbol.lib_symbol.as_ref() else {
                continue;
            };
            let state =
                project.cached_resolved_symbol_text_state(symbol, &sheet_path.instance_path);
            let resolve_field = |field_name: &str| {
                crate::loader::resolved_symbol_text_property_value_with_state(
                    &project.schematics,
                    &project.sheet_paths,
                    sheet_path,
                    project.project.as_ref(),
                    project.current_variant(),
                    symbol,
                    &state,
                    field_name,
                    None,
                )
                .unwrap_or_default()
            };
            let Some(reference) = crate::loader::resolved_symbol_text_property_value_with_state(
                &project.schematics,
                &project.sheet_paths,
                sheet_path,
                project.project.as_ref(),
                project.current_variant(),
                symbol,
                &state,
                "Reference",
                None,
            ) else {
                continue;
            };
            if reference.starts_with('#') {
                continue;
            }
            if lib_symbol.unit_count() > 1 && !seen_multi_unit_refs.insert(reference.clone()) {
                continue;
            }
            if !symbol.on_board {
                continue;
            }

            let mut footprint = resolve_field("Footprint").replace(' ', "_");
            if footprint.is_empty() {
                footprint = "$noname".to_string();
            }
            let value = resolve_field("Value").replace(' ', "_");

            // upstream: SCH_SHEET_PATH::PathAsString() (root uuid omitted,
            //   trailing slash) + symbol uuid
            let mut path_string = String::from("/");
            let segments: Vec<&str> = sheet_path
                .instance_path
                .split('/')
                .filter(|segment| !segment.is_empty())
                .collect();
            for segment in segments.iter().skip(1) {
                path_string.push_str(segment);
                path_string.push('/');
            }
            out.push_str(&format!(
                " ( {}{} {}  {} {}\n",
                path_string,
                symbol.uuid.as_deref().unwrap_or_default(),
                footprint,
                reference,
                value
            ));

            for (number, net_name) in pin_list_for(symbol, sheet_path) {
                out.push_str(&format!(
                    "  ( {:>4.4} {} )\n",
                    number,
                    net_name.replace(' ', "_")
                ));
            }

            out.push_str(" )\n");
        }
    }

    out.push_str(")\n*\n");
    out
}

fn symbol_reference_text_for_cadstar(
    project: &SchematicProject,
    sheet_path: &crate::loader::LoadedSheetPath,
    symbol: &crate::model::Symbol,
) -> String {
    crate::loader::resolved_symbol_text_property_value_with_state(
        &project.schematics,
        &project.sheet_paths,
        sheet_path,
        project.project.as_ref(),
        project.current_variant(),
        symbol,
        &project.cached_resolved_symbol_text_state(symbol, &sheet_path.instance_path),
        "Reference",
        None,
    )
    .unwrap_or_default()
}

// upstream: NETLIST_EXPORTER_XML::WriteNetlist( out, GNL_OPT_BOM, ... ) via
//   EESCHEMA_JOBS_HANDLER::JobExportPythonBom()
// parity_status: partial
// local_kind: upstream-native
// divergence: component and pin-node BOM filtering follow makeSymbols() and
//   makeListOfNets(); pin exclusion is decided by each node's owning base pin
//   (sheet occurrence + symbol identity) before dedup/emission, matching
//   upstream's per-SCH_PIN filter outcome
// local_only_reason: none
// replaced_by: none
// remove_when: none
pub fn render_reduced_python_bom_xml_netlist(project: &SchematicProject) -> String {
    render_reduced_netlist(project, false, false, true)
}

// upstream: NETLIST_EXPORTER_KICAD::Format / WriteNetlist
// parity_status: partial
// local_kind: upstream-native
// divergence: the export tree is still built as XML text and re-parsed instead of being an
//   in-memory XNODE tree, so every attribute is formatted as a quoted string (upstream leaves
//   int/double XATTR values unquoted; the netlist exporter only uses string attributes)
// local_only_reason: none
// replaced_by: an XNODE-shaped tree shared by the XML and S-expression exporters
// remove_when: makeRoot builds that tree directly
pub fn render_reduced_kicad_netlist(
    project: &SchematicProject,
) -> Result<String, roxmltree::Error> {
    let xml = render_reduced_netlist(project, true, true, false);
    let document = roxmltree::Document::parse(&xml)?;
    let mut output = String::new();
    format_xnode(document.root_element(), &mut output);
    // PRETTIFIED_FILE_OUTPUTFORMATTER::Finish
    Ok(crate::kicad_format::prettify(
        &output,
        crate::kicad_format::FormatMode::Normal,
    ))
}

// upstream: OUTPUTFORMATTER::Quotes
// parity_status: same
// local_kind: upstream-native
// divergence: none
// local_only_reason: none
// replaced_by: none
// remove_when: none
fn output_formatter_quotes(text: &str, output: &mut String) {
    output.push('"');
    for ch in text.chars() {
        match ch {
            '\n' => output.push_str("\\n"),
            '\r' => output.push_str("\\r"),
            '\\' => output.push_str("\\\\"),
            '"' => output.push_str("\\\""),
            _ => output.push(ch),
        }
    }
    output.push('"');
}

// upstream: XNODE::Format and XNODE::FormatContents
// parity_status: partial
// local_kind: upstream-native
// divergence: walks a parsed XML document; formatting whitespace text nodes from the XML
//   writer are skipped because upstream's XNODE tree never contains them
// local_only_reason: none
// replaced_by: none
// remove_when: none
fn is_xml_writer_indentation(text: &str) -> bool {
    text.contains('\n') && text.chars().all(char::is_whitespace)
}

fn format_xnode(node: roxmltree::Node<'_, '_>, output: &mut String) {
    output.push('(');
    output.push_str(node.tag_name().name());

    for attribute in node.attributes() {
        output.push_str(" (");
        output.push_str(attribute.name());
        output.push(' ');
        output_formatter_quotes(attribute.value(), output);
        output.push(')');
    }

    let has_element_children = node.children().any(|child| child.is_element());
    let mut first = true;
    for child in node.children() {
        if child.is_element() {
            if first {
                output.push('\n');
            }
            format_xnode(child, output);
        } else if child.is_text()
            && !has_element_children
            && !child.text().is_some_and(is_xml_writer_indentation)
        {
            let text = child.text().unwrap_or_default();

            // makeSymbols() adds one text node per unit UUID to `<comp><tstamps>` in
            // GNL_OPT_KICAD mode; the XML carrier joins them with spaces, so split them back.
            if node.tag_name().name() == "tstamps"
                && node
                    .parent_element()
                    .is_some_and(|parent| parent.tag_name().name() == "comp")
            {
                for uuid in text.split(' ').filter(|uuid| !uuid.is_empty()) {
                    output.push(' ');
                    output_formatter_quotes(uuid, output);
                }
            } else {
                output.push(' ');
                output_formatter_quotes(text, output);
            }
        } else {
            continue;
        }
        first = false;
    }

    let has_next = node
        .next_siblings()
        .skip(1)
        .any(|sibling| sibling.is_element());
    output.push_str(if has_next { ")\n" } else { ")" });
}


// upstream: wxXmlDocument::Save() empty-element rendering
// parity_status: partial
// local_kind: upstream-native
// divergence: hand-built XML text instead of a live XNODE tree; only the
//   empty-element self-closing form is reproduced
// local_only_reason: the reduced exporter still serializes as text
// replaced_by: none
// remove_when: the exporter builds a live XNODE tree shared by both formats
fn xml_text_element(indent: &str, tag: &str, text: &str) -> String {
    if text.is_empty() {
        format!("{indent}<{tag}/>\n")
    } else {
        format!("{indent}<{tag}>{}</{tag}>\n", escape_xml(text))
    }
}

// upstream: wxXmlDocument::Save() empty-element rendering for <field>
// parity_status: partial
// local_kind: upstream-native
// divergence: see xml_text_element
// local_only_reason: see xml_text_element
// replaced_by: none
// remove_when: none
fn xml_field_element(indent: &str, name: &str, value: &str) -> String {
    // upstream: field name attribute and value text are unescaped at
    //   emission, like value/footprint/datasheet/description
    if value.is_empty() {
        format!(
            "{indent}<field name=\"{}\"/>\n",
            escape_xml(&unescape_string_netname(name))
        )
    } else {
        format!(
            "{indent}<field name=\"{}\">{}</field>\n",
            escape_xml(&unescape_string_netname(name)),
            escape_xml(&unescape_string_netname(value))
        )
    }
}

fn render_reduced_netlist(
    project: &SchematicProject,
    include_kicad_sections: bool,
    preserve_netname_escapes: bool,
    for_bom: bool,
) -> String {
    let design = collect_xml_design(project);
    let mut xml = String::from("<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<export version=\"E\">\n");
    xml.push_str("  <design>\n");
    xml.push_str(&format!(
        "    <source>{}</source>\n",
        escape_xml(&design.source)
    ));
    xml.push_str(&format!("    <date>{}</date>\n", escape_xml(&design.date)));
    xml.push_str(&format!("    <tool>{}</tool>\n", escape_xml(&design.tool)));

    for (name, value) in design.text_vars {
        xml.push_str(&format!(
            "    <textvar name=\"{}\">{}</textvar>\n",
            escape_xml(&name),
            escape_xml(&value)
        ));
    }

    for sheet in design.sheets {
        xml.push_str(&format!(
            "    <sheet number=\"{}\" name=\"{}\" tstamps=\"{}\">\n",
            sheet.number,
            escape_xml(&sheet.name),
            escape_xml(&sheet.tstamps)
        ));
        xml.push_str("      <title_block>\n");
        xml.push_str(&xml_text_element("        ", "title", &sheet.title));
        xml.push_str(&xml_text_element("        ", "company", &sheet.company));
        xml.push_str(&xml_text_element("        ", "rev", &sheet.revision));
        xml.push_str(&xml_text_element("        ", "date", &sheet.date));
        xml.push_str(&format!(
            "        <source>{}</source>\n",
            escape_xml(&sheet.source)
        ));

        for (number, value) in sheet.comments {
            xml.push_str(&format!(
                "        <comment number=\"{}\" value=\"{}\"/>\n",
                number,
                escape_xml(&value)
            ));
        }

        xml.push_str("      </title_block>\n");
        xml.push_str("    </sheet>\n");
    }

    xml.push_str("  </design>\n");
    let components = collect_xml_components_for_bom(project, include_kicad_sections, for_bom);
    let components_empty = components.is_empty();
    if components_empty {
        xml.push_str("  <components/>\n");
    } else {
        xml.push_str("  <components>\n");
    }

    for component in components {
        xml.push_str(&format!(
            "    <comp ref=\"{}\">\n",
            escape_xml(&component.reference)
        ));
        let value = if component.value.is_empty() {
            "~"
        } else {
            component.value.as_str()
        };
        // upstream: NETLIST_EXPORTER_XML unescapes value/footprint/
        //   datasheet/description and field text at emission (internal
        //   net-name escapes such as "{slash}" from NET_NAME(pin)
        //   resolutions decode back to raw characters)
        xml.push_str(&format!(
            "      <value>{}</value>\n",
            escape_xml(&unescape_string_netname(value))
        ));

        if !component.footprint.is_empty() {
            xml.push_str(&format!(
                "      <footprint>{}</footprint>\n",
                escape_xml(&unescape_string_netname(&component.footprint))
            ));
        }

        if !component.datasheet.is_empty() {
            xml.push_str(&format!(
                "      <datasheet>{}</datasheet>\n",
                escape_xml(&unescape_string_netname(&component.datasheet))
            ));
        }

        if !component.description.is_empty() {
            xml.push_str(&format!(
                "      <description>{}</description>\n",
                escape_xml(&unescape_string_netname(&component.description))
            ));
        }

        if !component.fields.is_empty() {
            xml.push_str("      <fields>\n");

            for (name, value) in component.fields {
                xml.push_str(&xml_field_element("        ", &name, &value));
            }

            xml.push_str("      </fields>\n");
        }

        xml.push_str("      <libsource");
        xml.push_str(&format!(" lib=\"{}\"", escape_xml(&component.lib)));
        xml.push_str(&format!(" part=\"{}\"", escape_xml(&component.part)));

        xml.push_str(&format!(
            " description=\"{}\"",
            escape_xml(&component.libsource_description)
        ));

        xml.push_str("/>\n");
        for (name, value) in component.metadata_properties {
            match value {
                Some(value) => xml.push_str(&format!(
                    "      <property name=\"{}\" value=\"{}\"/>\n",
                    escape_xml(&name),
                    escape_xml(&value)
                )),
                None => xml.push_str(&format!(
                    "      <property name=\"{}\"/>\n",
                    escape_xml(&name)
                )),
            }
        }

        if !component.variants.is_empty() {
            xml.push_str("      <variants>\n");

            for variant in component.variants {
                xml.push_str(&format!(
                    "        <variant name=\"{}\">\n",
                    escape_xml(&variant.name)
                ));

                for (name, value) in variant.properties {
                    xml.push_str(&format!(
                        "          <property name=\"{}\" value=\"{}\"/>\n",
                        escape_xml(&name),
                        escape_xml(&value)
                    ));
                }

                if !variant.fields.is_empty() {
                    xml.push_str("          <fields>\n");

                    for (name, value) in variant.fields {
                        xml.push_str(&xml_field_element("            ", &name, &value));
                    }

                    xml.push_str("          </fields>\n");
                }

                xml.push_str("        </variant>\n");
            }

            xml.push_str("      </variants>\n");
        }

        for (name, value) in component.library_properties {
            xml.push_str(&format!(
                "      <property name=\"{}\" value=\"{}\"/>\n",
                escape_xml(&name),
                escape_xml(&value)
            ));
        }

        if component.duplicate_pin_numbers_are_jumpers {
            xml.push_str(
                "      <duplicate_pin_numbers_are_jumpers>1</duplicate_pin_numbers_are_jumpers>\n",
            );
        }

        if !component.jumper_pin_groups.is_empty() {
            xml.push_str("      <jumper_pin_groups>\n");

            for group in component.jumper_pin_groups {
                xml.push_str("        <group>\n");

                for pin_name in group {
                    xml.push_str(&format!("          <pin>{}</pin>\n", escape_xml(&pin_name)));
                }

                xml.push_str("        </group>\n");
            }

            xml.push_str("      </jumper_pin_groups>\n");
        }

        xml.push_str(&format!(
            "      <sheetpath names=\"{}\" tstamps=\"{}\"/>\n",
            escape_xml(&component.path_names),
            escape_xml(&component.path)
        ));

        if !component.component_classes.is_empty() {
            xml.push_str("      <component_classes>\n");

            for class_name in component.component_classes {
                xml.push_str(&format!(
                    "        <class>{}</class>\n",
                    escape_xml(&class_name)
                ));
            }

            xml.push_str("      </component_classes>\n");
        }

        if !component.tstamps.is_empty() {
            xml.push_str("      <tstamps>");

            for (index, tstamp) in component.tstamps.iter().enumerate() {
                if index > 0 {
                    xml.push(' ');
                }

                xml.push_str(&escape_xml(tstamp));
            }

            xml.push_str("</tstamps>\n");
        }

        if !component.units.is_empty() {
            xml.push_str("      <units>\n");

            for unit in component.units {
                xml.push_str(&format!(
                    "        <unit name=\"{}\">\n",
                    escape_xml(&unit.name)
                ));
                if unit.pins.is_empty() {
                    xml.push_str("          <pins/>\n");
                } else {
                    xml.push_str("          <pins>\n");

                    for pin in unit.pins {
                        xml.push_str(&format!(
                            "            <pin num=\"{}\"/>\n",
                            escape_xml(&pin)
                        ));
                    }

                    xml.push_str("          </pins>\n");
                }
                xml.push_str("        </unit>\n");
            }

            xml.push_str("      </units>\n");
        }

        xml.push_str("    </comp>\n");
    }

    if !components_empty {
        xml.push_str("  </components>\n");
    }

    if include_kicad_sections {
        xml.push_str("  <groups>\n");

        for group in collect_kicad_groups(project) {
            xml.push_str(&format!(
                "    <group name=\"{}\" uuid=\"{}\" lib_id=\"{}\">\n",
                escape_xml(&group.name),
                escape_xml(&group.uuid),
                escape_xml(&group.lib_id)
            ));
            xml.push_str("      <members>\n");

            for member in group.members {
                xml.push_str(&format!(
                    "        <member uuid=\"{}\"/>\n",
                    escape_xml(&member)
                ));
            }

            xml.push_str("      </members>\n");
            xml.push_str("    </group>\n");
        }

        xml.push_str("  </groups>\n");
        xml.push_str("  <variants>\n");

        for variant in collect_kicad_variants(project) {
            xml.push_str(&format!(
                "    <variant name=\"{}\"",
                escape_xml(&variant.name)
            ));

            if !variant.description.is_empty() {
                xml.push_str(&format!(
                    " description=\"{}\"",
                    escape_xml(&variant.description)
                ));
            }

            xml.push_str("/>\n");
        }

        xml.push_str("  </variants>\n");
    }

    let libparts = collect_xml_libparts(project);
    let libparts_empty = libparts.is_empty();
    if libparts_empty {
        xml.push_str("  <libparts/>\n");
    } else {
        xml.push_str("  <libparts>\n");
    }

    for libpart in libparts {
        xml.push_str(&format!(
            "    <libpart lib=\"{}\" part=\"{}\">\n",
            escape_xml(&libpart.lib),
            escape_xml(&libpart.part)
        ));

        if !libpart.description.is_empty() {
            xml.push_str(&format!(
                "      <description>{}</description>\n",
                escape_xml(&libpart.description)
            ));
        }

        if !libpart.docs.is_empty() {
            xml.push_str(&format!(
                "      <docs>{}</docs>\n",
                escape_xml(&libpart.docs)
            ));
        }

        if !libpart.footprints.is_empty() {
            xml.push_str("      <footprints>\n");

            for footprint in libpart.footprints {
                xml.push_str(&format!("        <fp>{}</fp>\n", escape_xml(&footprint)));
            }

            xml.push_str("      </footprints>\n");
        }

        xml.push_str("      <fields>\n");

        for (name, value) in libpart.fields {
            xml.push_str(&xml_field_element("        ", &name, &value));
        }

        xml.push_str("      </fields>\n");

        if !libpart.pins.is_empty() {
            xml.push_str("      <pins>\n");

            for pin in libpart.pins {
                xml.push_str(&format!(
                    "        <pin num=\"{}\" name=\"{}\" type=\"{}\"/>\n",
                    escape_xml(&pin.number),
                    escape_xml(&pin.name),
                    escape_xml(&pin.electrical_type)
                ));
            }

            xml.push_str("      </pins>\n");
        }

        xml.push_str("    </libpart>\n");
    }

    if !libparts_empty {
        xml.push_str("  </libparts>\n");
    }
    let libraries: Vec<_> = collect_xml_libraries(project)
        .into_iter()
        .filter_map(|library| library.uri.map(|uri| (library.logical, uri)))
        .collect();
    if libraries.is_empty() {
        xml.push_str("  <libraries/>\n");
    } else {
        xml.push_str("  <libraries>\n");
        for (logical, uri) in libraries {
            xml.push_str(&format!(
                "    <library logical=\"{}\">\n",
                escape_xml(&logical)
            ));
            xml.push_str(&format!("      <uri>{}</uri>\n", escape_xml(&uri)));
            xml.push_str("    </library>\n");
        }
        xml.push_str("  </libraries>\n");
    }
    let nets = collect_xml_nets_for_bom(project, include_kicad_sections, for_bom, preserve_netname_escapes);
    if nets.is_empty() {
        xml.push_str("  <nets/>\n</export>\n");
        return xml;
    }
    xml.push_str("  <nets>\n");

    for net in nets {
        let net_name = if preserve_netname_escapes {
            net.name.clone()
        } else {
            unescape_string_netname(&net.name)
        };
        xml.push_str(&format!(
            "    <net code=\"{}\" name=\"{}\" class=\"{}\">\n",
            net.code,
            escape_xml(&net_name),
            escape_xml(&net.class)
        ));

        for node in net.nodes {
            xml.push_str(&format!(
                "      <node ref=\"{}\" pin=\"{}\"",
                escape_xml(&node.reference),
                escape_xml(&node.pin),
            ));

            if let Some(pinfunction) = node.pinfunction {
                xml.push_str(&format!(" pinfunction=\"{}\"", escape_xml(&pinfunction)));
            }

            xml.push_str(&format!(" pintype=\"{}\"/>\n", escape_xml(&node.pintype)));
        }

        xml.push_str("    </net>\n");
    }

    xml.push_str("  </nets>\n</export>\n");
    xml
}

#[cfg(test)]
mod netname_unescape_tests {
    use crate::string_utils::unescape_string_netname;

    #[test]
    fn follows_kicad_unescape_string_markers_and_brace_rules() {
        assert_eq!(
            unescape_string_netname(
                "{dblquote}{quote}{lt}{gt}{backslash}{slash}{bar}{comma}{colon}{space}{dollar}{tab}{return}{brace}"
            ),
            "\"'< >\\/|,: $\t\n{".replace("< >", "<>")
        );
        assert_eq!(unescape_string_netname("A{unknown}B"), "A{unknown}B");
        assert_eq!(unescape_string_netname("A{nested{slash}}B"), "A{nested/}B");
        assert_eq!(
            unescape_string_netname("${slash}~{space}^{slash}_{colon}"),
            "${slash}~{space}^{slash}_{colon}"
        );
        assert_eq!(unescape_string_netname("A{unfinished"), "A{unfinished");
    }
}
