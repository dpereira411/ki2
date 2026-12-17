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
// upstream: NETLIST_EXPORTER_BASE::CreatePinList net-name source
//   (pin -> net name by sheet instance path, symbol uuid, shown number)
fn build_pin_net_names(
    project: &SchematicProject,
) -> BTreeMap<(String, String, String), String> {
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

    pin_net_names
}

// upstream: NETLIST_EXPORTER_BASE::createPinList/findAllUnitsOfSymbol +
//   eraseDuplicatePins (netlist_exporter_base.cpp:215)
// parity_status: same
// local_kind: upstream-native
// divergence: none for the exercised duplicate-pin preference branch; the
//   unit walk uses the cached symbol iteration order instead of the EE_RTREE
//   traversal order (file order on fresh loads)
// local_only_reason: none
// replaced_by: none
// remove_when: none
pub(crate) fn create_base_pin_list(
    project: &SchematicProject,
    pin_net_names: &BTreeMap<(String, String, String), String>,
    symbol: &crate::model::Symbol,
    sheet_path: &crate::loader::LoadedSheetPath,
) -> Vec<(String, String)> {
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
            // upstream: findAllUnitsOfSymbol() walks
            //   Hierarchy() sheets x Items().OfType(SCH_SYMBOL_T)
            //   (EE_RTREE traversal order), so duplicate pin
            //   numbers resolve in that collection order after the
            //   stable number sort
            let own_reference =
                symbol_reference_text_for_cadstar(project, sheet_path, symbol);
            for other_sheet in exporter_sheet_paths(project) {
                let Some(other_schematic) = project.schematic(&other_sheet.schematic_path)
                else {
                    continue;
                };
                for item_index in
                    project.cached_symbol_iteration_order(other_schematic).iter().copied()
                {
                    let Some(SchItem::Symbol(other)) =
                        other_schematic.screen.items.get(item_index)
                    else {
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
}

pub fn render_reduced_orcadpcb2_netlist(project: &SchematicProject) -> String {
    let mut out = String::new();
    out.push_str(&format!(
        "( {{ EESchema Netlist Version 1.1 created  {} }}\n",
        current_iso8601_datetime()
    ));

    let pin_net_names = build_pin_net_names(project);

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

            for (number, net_name) in create_base_pin_list(project, &pin_net_names, symbol, sheet_path) {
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

// upstream: SIM_VALUE::ToSpice (ConvertNotation SI -> SPICE)
// parity_status: partial
// local_kind: upstream-native
// divergence: f64 parsing instead of fast_float; {:g} via the shared
//   loader approximation
// local_only_reason: none
// replaced_by: none
// remove_when: none
fn sim_value_to_spice(value: &str) -> String {
    if !value.is_empty() && value.chars().all(|ch| ch.is_ascii_digit() || ch == '.') {
        return value.to_string();
    }
    let bytes = value.as_bytes();
    let mut index = 0;
    if index < bytes.len() && matches!(bytes[index], b'+' | b'-') {
        index += 1;
    }
    let mut saw_digit = false;
    while index < bytes.len() && (bytes[index].is_ascii_digit() || bytes[index] == b'.') {
        saw_digit |= bytes[index].is_ascii_digit();
        index += 1;
    }
    if !saw_digit {
        return value.to_string();
    }
    let mantissa_end = index;
    let mut exponent: i32 = 0;
    if index < bytes.len() && matches!(bytes[index], b'e' | b'E') {
        let exp_start = index;
        index += 1;
        if index < bytes.len() && matches!(bytes[index], b'+' | b'-') {
            index += 1;
        }
        let digits_start = index;
        while index < bytes.len() && bytes[index].is_ascii_digit() {
            index += 1;
        }
        if index > digits_start {
            exponent = value[exp_start + 1..index].parse::<i32>().unwrap_or(0);
        } else {
            index = exp_start;
        }
    }
    // upstream: SIM_VALUE_PARSER SI grammar is significand +
    //   opt exponent + opt single-char unitPrefix + EOF (garbageSuffix
    //   is empty for SI); any other trailing text fails the parse and
    //   ToSpice returns the original string (e.g. "1U")
    if index < bytes.len() {
        let suffix = &value[index..];
        let first = bytes[index];
        if suffix.len() > 1
            || !matches!(
                first,
                b'a' | b'f' | b'p' | b'n' | b'u' | b'm' | b'k' | b'K' | b'M' | b'G' | b'T'
                    | b'P' | b'E'
            )
        {
            return value.to_string();
        }
    }
    let prefix_exponent = if index < bytes.len() {
        match bytes[index] {
            b'a' => -18,
            b'f' => -15,
            b'p' => -12,
            b'n' => -9,
            b'u' => -6,
            b'm' => -3,
            b'k' | b'K' => 3,
            b'M' => 6,
            b'G' => 9,
            b'T' => 12,
            b'P' => 15,
            b'E' => 18,
            _ => 0,
        }
    } else {
        0
    };
    let total_exponent = exponent + prefix_exponent;
    let (prefix, reduction) = if (-18..=-15).contains(&total_exponent) {
        ("a", -18)
    } else if (-15..-12).contains(&total_exponent) {
        ("f", -15)
    } else if (-12..-9).contains(&total_exponent) {
        ("p", -12)
    } else if (-9..-6).contains(&total_exponent) {
        ("n", -9)
    } else if (-6..-3).contains(&total_exponent) {
        ("u", -6)
    } else if (-3..0).contains(&total_exponent) {
        ("m", -3)
    } else if (0..3).contains(&total_exponent) {
        ("", 0)
    } else if (3..6).contains(&total_exponent) {
        ("k", 3)
    } else if (6..9).contains(&total_exponent) {
        ("Meg", 6)
    } else if (9..12).contains(&total_exponent) {
        ("G", 9)
    } else if (12..15).contains(&total_exponent) {
        ("T", 12)
    } else {
        ("", 0)
    };
    let Ok(significand) = value[..mantissa_end].parse::<f64>() else {
        return value.to_string();
    };
    let scaled = significand * 10f64.powi(total_exponent - reduction);
    format!("{}{}", crate::loader::format_sim_g(scaled), prefix)
}

// upstream: NETLIST_EXPORTER_SPICE::ConvertToSpiceMarkup +
//   GenerateItemPinNetName
// parity_status: partial
// local_kind: upstream-native
// divergence: markup parsing is a flat scan (overbar/~, sub/superscript
//   braces) instead of the full MARKUP_PARSER tree
// local_only_reason: none
// replaced_by: none
// remove_when: none
fn spice_convert_net_name(raw_name: &str, nc_counter: &mut i32) -> String {
    let unescaped = unescape_string_netname(raw_name);
    let mut out = String::new();
    let mut chars = unescaped.chars().peekable();
    while let Some(ch) = chars.next() {
        if (ch == '~' || ch == '_' || ch == '^') && chars.peek() == Some(&'{') {
            chars.next();
            if ch == '~' {
                out.push('~');
            }
            let mut depth = 1;
            for inner in chars.by_ref() {
                if inner == '{' {
                    depth += 1;
                    out.push(inner);
                } else if inner == '}' {
                    depth -= 1;
                    if depth == 0 {
                        break;
                    }
                    out.push(inner);
                } else {
                    out.push(inner);
                }
            }
        } else {
            out.push(ch);
        }
    }
    let mut converted: String = out
        .chars()
        .map(|ch| {
            if matches!(ch, '%' | '(' | ')' | ',' | '[' | ']' | '<' | '>' | '~' | ' ') {
                '_'
            } else {
                ch
            }
        })
        .collect();
    if converted.starts_with("//") {
        converted = converted.replace("//", "/root/");
    }
    if converted.is_empty() {
        converted = format!("NC-{}", *nc_counter);
        *nc_counter += 1;
    }
    converted
}

struct SpiceItemData {
    ref_name: String,
    pins: Vec<(String, String)>,
    sim_model: Option<crate::model::SimModel>,
    value_shown: String,
    // upstream: SIM_MODEL_SERIALIZER::ParsePins grammar requires
    //   name=value assignments; a bare-token Sim.Pins field throws
    //   IO_ERROR in ReadDataFields before ParseParams runs, so model
    //   params stay unset for such items
    pins_parse_ok: bool,
}

// upstream: NETLIST_EXPORTER_SPICE::ReadSchematicAndLibraries item walk
//   (findNextSymbol + ResolveExcludedFromSim + CreatePinList +
//   GenerateItemPinNetName over the reduced carriers)
// parity_status: partial
// local_kind: upstream-native
// divergence: models come from the loader-synced SimModel snapshots
//   instead of live SIM_LIB_MGR::CreateModel; node-pattern (Sim.NodesFormat)
//   rewriting is not applied
// local_only_reason: none
// replaced_by: none
// remove_when: none
fn collect_spice_items(
    project: &SchematicProject,
    pin_net_names: &BTreeMap<(String, String, String), String>,
    nc_counter: &mut i32,
    port_names: &BTreeMap<String, String>,
) -> Vec<SpiceItemData> {
    let mut items = Vec::new();
    let mut seen_multi_unit_refs: std::collections::BTreeSet<String> =
        std::collections::BTreeSet::new();
    for sheet_path in exporter_sheet_paths(project) {
        if project
            .cached_resolved_sheet_text_state(sheet_path)
            .is_some_and(|state| state.excluded_from_sim)
        {
            continue;
        }
        let Some(schematic) = project.schematic(&sheet_path.schematic_path) else {
            continue;
        };
        for item_index in project.cached_symbol_iteration_order(schematic).iter().copied() {
            let Some(SchItem::Symbol(symbol)) = schematic.screen.items.get(item_index) else {
                continue;
            };
            let Some(lib_symbol) = symbol.lib_symbol.as_ref() else {
                continue;
            };
            let reference =
                symbol_reference_text_for_cadstar(project, sheet_path, symbol);
            if reference.starts_with('#') {
                continue;
            }
            if lib_symbol.unit_count() > 1
                && !seen_multi_unit_refs.insert(reference.clone())
            {
                continue;
            }
            let excluded_from_sim = symbol
                .excluded_from_sim
                || crate::connectivity::reduced_symbol_in_excluded_rule_area(
                    schematic,
                    sheet_path,
                    item_index,
                    crate::connectivity::ReducedRuleAreaExcludeFlag::Sim,
                );
            if excluded_from_sim {
                continue;
            }

            let mut pins: Vec<(String, String)> =
                create_base_pin_list(project, pin_net_names, symbol, sheet_path)
                    .into_iter()
                    .map(|(num, raw_name)| {
                        let mapped = port_names
                            .get(&raw_name)
                            .cloned()
                            .unwrap_or_else(|| raw_name.clone());
                        (num, spice_convert_net_name(&mapped, nc_counter))
                    })
                    .collect();
            if pins.is_empty() {
                continue;
            }
            // keep (num, net) pairs only; nums retained for model pairing
            let value_shown =
                crate::loader::resolved_symbol_text_property_value_with_state(
                    &project.schematics,
                    &project.sheet_paths,
                    sheet_path,
                    project.project.as_ref(),
                    project.current_variant(),
                    symbol,
                    &project
                        .cached_resolved_symbol_text_state(symbol, &sheet_path.instance_path),
                    "Value",
                    None,
                )
                .unwrap_or_default();
            let sim_pins_parse_ok = |owner: &crate::model::Symbol| -> bool {
                owner
                    .properties
                    .iter()
                    .find(|property| property.key == "Sim.Pins")
                    .map(|property| {
                        property
                            .value
                            .split_whitespace()
                            .all(|token| token.contains('='))
                    })
                    .unwrap_or(true)
            };
            let mut pins_parse_ok = sim_pins_parse_ok(symbol);
            if lib_symbol.unit_count() > 1 {
                // upstream: collectMergedSimPins concatenates every
                //   unit's Sim.Pins, so a bare token in any unit
                //   poisons the merged parse for the item
                'units: for other_sheet in exporter_sheet_paths(project) {
                    let Some(other_schematic) = project.schematic(&other_sheet.schematic_path)
                    else {
                        continue;
                    };
                    for other_item in &other_schematic.screen.items {
                        let crate::model::SchItem::Symbol(other) = other_item else {
                            continue;
                        };
                        if symbol_reference_text_for_cadstar(project, other_sheet, other)
                            == reference
                            && !sim_pins_parse_ok(other)
                        {
                            pins_parse_ok = false;
                            break 'units;
                        }
                    }
                }
            }
            items.push(SpiceItemData {
                ref_name: reference,
                pins: std::mem::take(&mut pins),
                sim_model: symbol.sim_model.clone(),
                value_shown,
                pins_parse_ok,
            });
        }
    }
    items
}

fn spice_item_name(item_type: &str, ref_name: &str) -> String {
    if !item_type.is_empty() && ref_name.starts_with(item_type) {
        ref_name.to_string()
    } else {
        format!("{item_type}{ref_name}")
    }
}

fn spice_param_value<'a>(sim: &'a crate::model::SimModel, name: &str) -> Option<&'a str> {
    sim.param_values
        .get(name)
        .map(|value| value.as_str())
        .filter(|value| !value.is_empty())
}

// upstream: SIM_MODEL_SOURCE::make*ParamInfos (name, defaultValue)
//   plus appendAcParamInfos/appendSpParamInfos tails
fn spice_source_param_definitions(
    device: &str,
    model_type: &str,
) -> Vec<(&'static str, &'static str)> {
    let mut defs: Vec<(&'static str, &'static str)> = match model_type {
        "SIN" => vec![
            ("dc", ""),
            ("ampl", ""),
            ("f", "1/tstop"),
            ("td", "0"),
            ("theta", "0"),
            ("phase", "0"),
        ],
        "PULSE" => vec![
            ("y1", ""),
            ("y2", ""),
            ("td", "0"),
            ("tr", "tstep"),
            ("tf", "tstep"),
            ("tw", "tstop"),
            ("per", "tstop"),
            ("np", ""),
        ],
        "EXP" => vec![
            ("y1", ""),
            ("y2", ""),
            ("td1", "0"),
            ("tau1", "tstep"),
            ("td2", "td1+tstep"),
            ("tau2", "tstep"),
        ],
        "AM" => vec![
            ("vo", ""),
            ("vmo", ""),
            ("vma", ""),
            ("fm", "5/tstop"),
            ("fc", "500/tstop"),
            ("td", "0"),
            ("phasem", "0"),
            ("phasec", "0"),
        ],
        "SFFM" => vec![
            ("vo", ""),
            ("va", ""),
            ("fm", "5/tstop"),
            ("mdi", ""),
            ("fc", "500/tstop"),
            ("phasem", "0"),
            ("phasec", "0"),
        ],
        "PWL" => vec![("pwl", "")],
        "WHITENOISE" => vec![("rms", "0"), ("dt", "0")],
        "PINKNOISE" => vec![("rms", "0"), ("slope", "1"), ("dt", "0")],
        "BURSTNOISE" => vec![("ampl", "0"), ("tcapt", "0"), ("temit", "0")],
        "RANDUNIFORM" => vec![
            ("ts", ""),
            ("td", "0"),
            ("range", "1"),
            ("offset", "0"),
        ],
        "RANDGAUSSIAN" => vec![
            ("ts", ""),
            ("td", "0"),
            ("stddev", "1"),
            ("mean", "0"),
        ],
        "RANDEXP" => vec![
            ("ts", ""),
            ("td", "0"),
            ("mean", "1"),
            ("offset", "0"),
        ],
        "RANDPOISSON" => vec![
            ("ts", ""),
            ("td", "0"),
            ("lambda", "1"),
            ("offset", "0"),
        ],
        _ => vec![("dc", "0")],
    };
    defs.push(("ac", "0"));
    defs.push(("ph", "0"));
    if device == "V" {
        defs.push(("portnum", ""));
        defs.push(("z0", ""));
    }
    defs
}

// upstream: SIM_MODEL_SOURCE::doSetParamValue autofill — setting a
//   later param fills preceding unset params with their defaults
//   (non-numeric defaults become "0"); nulling clears the tail
fn spice_effective_param_values(
    sim: &crate::model::SimModel,
    defs: &[(&'static str, &'static str)],
) -> Vec<String> {
    let mut values = vec![String::new(); defs.len()];
    let numeric_or_zero = |default: &str| -> String {
        if default.parse::<f64>().is_ok() {
            default.to_string()
        } else {
            "0".to_string()
        }
    };
    for (name, value) in &sim.param_pairs {
        let Some(index) = defs.iter().position(|(def_name, _)| def_name == name) else {
            continue;
        };
        if value.is_empty() {
            for slot in values.iter_mut().skip(index) {
                slot.clear();
            }
        } else {
            for slot in 0..index {
                if values[slot].is_empty() {
                    values[slot] = numeric_or_zero(defs[slot].1);
                }
            }
            values[index] = value.clone();
        }
    }
    values
}

fn spice_source_model_name(
    sim: &crate::model::SimModel,
    model_type: &str,
) -> String {
    let device = sim.device.as_deref().unwrap_or_default();
    let defs = spice_source_param_definitions(device, model_type);
    let values = spice_effective_param_values(sim, &defs);
    let get = |name: &str| -> String {
        defs.iter()
            .position(|(def_name, _)| *def_name == name)
            .map(|index| sim_value_to_spice(&values[index]))
            .unwrap_or_default()
    };
    let dc = get("dc");
    let ac = get("ac");
    let mut text = String::new();
    let mut empty_line = true;
    if !dc.is_empty() {
        text.push_str(&format!("DC {} ", dc));
        empty_line = false;
    }
    // upstream: SPICE_GENERATOR_SOURCE::ItemLine only enters the
    //   function branch when SpiceInfo().functionName != "" and the
    //   type is not plain DC (V/I); VCL/CCL/behavioral have no
    //   function name and fall to the else branch below
    let is_dc_only = model_type.is_empty()
        || model_type == "DC"
        || model_type == "VCL"
        || model_type == "CCL"
        || model_type == "BEHAVIORAL"
        || model_type == "=";
    if !is_dc_only {
        let args: String = match model_type {
            "PWL" => {
                let raw = spice_param_value(sim, "pwl").unwrap_or_default();
                raw.split_whitespace()
                    .map(|token| format!("{} ", sim_value_to_spice(token)))
                    .collect()
            }
            "WHITENOISE" | "TRNOISE" => {
                format!(
                    "{} {} 0 0 0 0 0 ",
                    get_or_default(sim, "rms", "0"),
                    get_or_default(sim, "dt", "0")
                )
            }
            "PINKNOISE" => {
                format!(
                    "0 {} {} {} 0 0 0 ",
                    get_or_default(sim, "dt", "0"),
                    get_or_default(sim, "slope", "0"),
                    get_or_default(sim, "rms", "0")
                )
            }
            "BURSTNOISE" => {
                format!(
                    "0 0 0 0 {} {} {} ",
                    get_or_default(sim, "ampl", "0"),
                    get_or_default(sim, "tcapt", "0"),
                    get_or_default(sim, "temit", "0")
                )
            }
            "RANDUNIFORM" | "TRRANDOM" => {
                format!(
                    "1 {} {} {} {} ",
                    get_or_default(sim, "ts", "0"),
                    get_or_default(sim, "td", "0"),
                    get_or_default(sim, "range", "1"),
                    get_or_default(sim, "offset", "0")
                )
            }
            "RANDGAUSSIAN" => {
                format!(
                    "2 {} {} {} {} ",
                    get_or_default(sim, "ts", "0"),
                    get_or_default(sim, "td", "0"),
                    get_or_default(sim, "stddev", "1"),
                    get_or_default(sim, "mean", "0")
                )
            }
            "RANDEXP" => {
                format!(
                    "3 {} {} {} {} ",
                    get_or_default(sim, "ts", "0"),
                    get_or_default(sim, "td", "0"),
                    get_or_default(sim, "mean", "1"),
                    get_or_default(sim, "offset", "0")
                )
            }
            "RANDPOISSON" => {
                format!(
                    "4 {} {} {} {} ",
                    get_or_default(sim, "ts", "0"),
                    get_or_default(sim, "td", "0"),
                    get_or_default(sim, "lambda", "1"),
                    get_or_default(sim, "offset", "0")
                )
            }
            _ => {
                let mut args = String::new();
                for ((name, _), value) in defs.iter().zip(values.iter()) {
                    if !ac.is_empty() && (*name == "ac" || *name == "ph") {
                        continue;
                    }
                    let converted = sim_value_to_spice(value);
                    if !converted.is_empty() {
                        args.push_str(&converted);
                        args.push(' ');
                    }
                }
                args
            }
        };
        // upstream: SpiceInfo().functionName (TRNOISE for the noise
        //   types, TRRANDOM for the random types), not the type name
        let function_name = match model_type {
            "WHITENOISE" | "PINKNOISE" | "BURSTNOISE" | "TRNOISE" => "TRNOISE",
            "RANDUNIFORM" | "RANDGAUSSIAN" | "RANDEXP" | "RANDPOISSON" | "TRRANDOM" => {
                "TRRANDOM"
            }
            other => other,
        };
        text.push_str(&format!("{}( {}) ", function_name, args));
        empty_line = false;
    } else {
        match model_type {
            "VCL" => {
                text.push_str(&format!("{} ", get_or_default(sim, "gain", "1.0")));
                empty_line = false;
            }
            "CCL" => {
                text.push_str(&format!(
                    "{} {} ",
                    get_or_default(sim, "control", "V?"),
                    get_or_default(sim, "gain", "1.0")
                ));
                empty_line = false;
            }
            _ => {}
        }
    }
    if !ac.is_empty() {
        let ph = get("ph");
        text.push_str(&format!("AC {} {} ", ac, ph));
        empty_line = false;
    }
    let portnum = get("portnum");
    if !portnum.is_empty() {
        text.push_str(&format!("portnum {} ", portnum));
        let z0 = get("z0");
        if !z0.is_empty() {
            text.push_str(&format!("z0 {} ", z0));
        }
        empty_line = false;
    }
    if empty_line {
        // upstream: fall back to the first param definition's value
        if let Some(value) = values.first().filter(|value| !value.is_empty()) {
            text = sim_value_to_spice(value);
        } else if let Some((_, value)) = sim.param_pairs.first() {
            text = sim_value_to_spice(value);
        }
    }
    text
}

fn get_or_default(sim: &crate::model::SimModel, name: &str, default: &str) -> String {
    spice_param_value(sim, name)
        .map(sim_value_to_spice)
        .filter(|value| !value.is_empty())
        .unwrap_or_else(|| default.to_string())
}

// upstream: SIM_MODEL::createPins + SIM_MODEL_SERIALIZER::ParsePins +
//   SPICE_GENERATOR{,_SOURCE,_RAW_SPICE}::ItemPins — model pins in
//   model-pin order, each resolved through its assigned symbol pin
//   number (default: zip with all lib pins sorted by StrNumCmp, which
//   is the order SpiceItemData.pins carries); unassigned model pins
//   become NC-{ref}-{n} with a per-item counter from 0
// parity_status: partial
// local_kind: upstream-native
// divergence: unknown model-pin names on generic models append
//   (fallback-model behavior) instead of throwing IO_ERROR and
//   dropping the item's params; multi-unit merged Sim.Pins come from
//   the loader-synced pin_pairs carrier
// local_only_reason: none
// replaced_by: none
// remove_when: none
fn spice_pin_sequence(
    item: &SpiceItemData,
    sim: &crate::model::SimModel,
    template: Option<&[&str]>,
    raw_numeric: bool,
    append_unknown: bool,
) -> (Vec<Option<String>>, bool) {
    let mut pins_ok = item.pins_parse_ok;
    if raw_numeric {
        let mut sequence: Vec<Option<String>> = Vec::new();
        for (symbol_pin, model_pin) in &sim.pin_pairs {
            let Ok(index) = model_pin.trim().parse::<usize>() else {
                continue;
            };
            if index == 0 {
                continue;
            }
            if sequence.len() < index {
                sequence.resize(index, None);
            }
            sequence[index - 1] = Some(symbol_pin.clone());
        }
        return (sequence, pins_ok);
    }
    let Some(template) = template else {
        // no model pin names known: upstream emits the symbol pins
        let sequence = item
            .pins
            .iter()
            .map(|(number, _)| Some(number.clone()))
            .collect();
        return (sequence, pins_ok);
    };
    fn strip_optional(name: &str) -> &str {
        name.strip_prefix('<')
            .and_then(|s| s.strip_suffix('>'))
            .unwrap_or(name)
    }
    let is_optional = |name: &str| name.starts_with('<') && name.ends_with('>');
    // createPins zip: template index -> sequence index (optional
    // pins beyond the symbol pin count are not added at all)
    let mut positions: Vec<Option<usize>> = Vec::new();
    let mut sequence: Vec<Option<String>> = Vec::new();
    for (index, name) in template.iter().enumerate() {
        if index < item.pins.len() {
            positions.push(Some(sequence.len()));
            sequence.push(Some(item.pins[index].0.clone()));
        } else if !is_optional(name) {
            positions.push(Some(sequence.len()));
            sequence.push(None);
        } else {
            positions.push(None);
        }
    }
    for (symbol_pin, model_pin) in &sim.pin_pairs {
        let model_pin = model_pin.trim();
        if let Ok(index) = model_pin.parse::<usize>() {
            if index >= 1
                && index <= template.len()
                && let Some(seq_index) = positions[index - 1]
            {
                sequence[seq_index] = Some(symbol_pin.clone());
            } else if !append_unknown {
                pins_ok = false;
            }
            continue;
        }
        let stripped = strip_optional(model_pin);
        if let Some(position) = template
            .iter()
            .position(|name| strip_optional(name) == stripped)
        {
            match positions[position] {
                Some(seq_index) => {
                    sequence[seq_index] = Some(symbol_pin.clone());
                }
                None if append_unknown => {
                    sequence.push(Some(symbol_pin.clone()));
                }
                None => {
                    pins_ok = false;
                }
            }
        } else if append_unknown {
            sequence.push(Some(symbol_pin.clone()));
        } else {
            pins_ok = false;
        }
    }
    (sequence, pins_ok)
}

fn spice_pins_text(item: &SpiceItemData, sequence: &[Option<String>]) -> String {
    let mut result = String::new();
    let mut nc_counter = 0;
    for assigned in sequence {
        match assigned
            .as_deref()
            .and_then(|number| item.pins.iter().find(|(num, _)| num == number))
        {
            Some((_, net_name)) => {
                result.push_str(&format!(" {}", net_name));
            }
            None => {
                result.push_str(&format!(" NC-{}-{}", item.ref_name, nc_counter));
                nc_counter += 1;
            }
        }
    }
    result
}

fn spice_param_lookup<'a>(sim: &'a crate::model::SimModel, name: &str) -> Option<&'a str> {
    sim.param_pairs
        .iter()
        .rev()
        .find(|(param_name, _)| param_name.eq_ignore_ascii_case(name))
        .map(|(_, value)| value.as_str())
        .or_else(|| spice_param_value(sim, name))
}

// upstream: SIM_MODEL_NGSPICE::getModelType() mapping from the
//   .model type token + level (library models) or the Sim.Type
//   field (field-created models) to MODEL_TYPE keys of the
//   generated param tables
pub(crate) fn spice_ngspice_key(
    sim: &crate::model::SimModel,
    resolved_token: &str,
    model_type: &str,
) -> Option<&'static str> {
    let token = resolved_token.trim().to_ascii_uppercase();
    let field = model_type.trim().to_ascii_uppercase();
    let level = sim
        .generated_param_pairs
        .iter()
        .find_map(|(name, value)| {
            if name.eq_ignore_ascii_case("level") {
                value.as_deref().and_then(|v| v.trim().parse::<i32>().ok())
            } else {
                None
            }
        })
        .or_else(|| spice_ngspice_field_level(&field));
    let mos_key = |level: i32| -> Option<&'static str> {
        Some(match level {
            1 => "MOS1",
            2 => "MOS2",
            3 => "MOS3",
            4 => "BSIM1",
            5 => "BSIM2",
            6 => "MOS6",
            8 => "BSIM3",
            9 => "MOS9",
            10 => "B4SOI",
            14 => "BSIM4",
            55 => "B3SOIFD",
            56 => "B3SOIDD",
            57 => "B3SOIPD",
            68 => "HISIM2",
            73 => {
                if field == "HISIMHV2" {
                    "HISIMHV2"
                } else {
                    "HISIMHV1"
                }
            }
            _ => return None,
        })
    };
    match token.as_str() {
        "NPN" | "PNP" => Some(match (level, field.as_str()) {
            (Some(4), _) | (_, "VBIC") => "VBIC",
            (Some(8), _) | (_, "HICUM2") => "HICUM2",
            _ => "BJT",
        }),
        "D" => Some("DIODE"),
        "NJF" | "PJF" => Some(if level == Some(2) || field == "PARKERSKELLERN" {
            "JFET2"
        } else {
            "JFET"
        }),
        "NMOS" | "PMOS" => level.and_then(mos_key),
        "NMF" | "PMF" => Some(match level {
            Some(2) => "MESA",
            Some(5) => "HFET1",
            Some(6) => "HFET2",
            _ => "MES",
        }),
        "VDMOS" => Some("VDMOS"),
        _ => match field.as_str() {
            "MOS1" | "MOS2" | "MOS3" | "MOS6" | "MOS9" | "BSIM1" | "BSIM2" | "BSIM3"
            | "BSIM4" | "B4SOI" | "B3SOIFD" | "B3SOIDD" | "B3SOIPD" | "HISIM2"
            | "HISIMHV1" | "HISIMHV2" => {
                match field.as_str() {
                    "MOS1" => Some("MOS1"),
                    "MOS2" => Some("MOS2"),
                    "MOS3" => Some("MOS3"),
                    "MOS6" => Some("MOS6"),
                    "MOS9" => Some("MOS9"),
                    "BSIM1" => Some("BSIM1"),
                    "BSIM2" => Some("BSIM2"),
                    "BSIM3" => Some("BSIM3"),
                    "BSIM4" => Some("BSIM4"),
                    "B4SOI" => Some("B4SOI"),
                    "B3SOIFD" => Some("B3SOIFD"),
                    "B3SOIDD" => Some("B3SOIDD"),
                    "B3SOIPD" => Some("B3SOIPD"),
                    "HISIM2" => Some("HISIM2"),
                    "HISIMHV1" => Some("HISIMHV1"),
                    _ => Some("HISIMHV2"),
                }
            }
            "GUMMELPOON" => Some("BJT"),
            "VBIC" => Some("VBIC"),
            "HICUM2" => Some("HICUM2"),
            "SHICHMANHODGES" => Some("JFET"),
            "PARKERSKELLERN" => Some("JFET2"),
            "STATZ" => Some("MES"),
            "YTTERDAL" => Some("MESA"),
            "HFET1" => Some("HFET1"),
            "HFET2" => Some("HFET2"),
            "VDMOS" => Some("VDMOS"),
            _ => None,
        },
    }
}

fn spice_ngspice_field_level(field: &str) -> Option<i32> {
    Some(match field {
        "MOS2" => 2,
        "MOS3" => 3,
        "BSIM1" => 4,
        "BSIM2" => 5,
        "MOS6" => 6,
        "BSIM3" => 8,
        "MOS9" => 9,
        "B4SOI" => 10,
        "BSIM4" => 14,
        "B3SOIFD" => 55,
        "B3SOIDD" => 56,
        "B3SOIPD" => 57,
        "HISIM2" => 68,
        "HISIMHV1" | "HISIMHV2" => 73,
        "PARKERSKELLERN" => 2,
        "YTTERDAL" => 2,
        "HFET1" => 5,
        "HFET2" => 6,
        _ => return None,
    })
}

pub(crate) fn spice_def_name_known(defs: &crate::ngspice_model_params::NgspiceParamDef, name: &str) -> bool {
    // upstream: doFindParam first pass exact (case-insensitive)
    //   name match, second pass escaped trailing-underscore names
    let matches_def = |def_name: &str| {
        def_name.eq_ignore_ascii_case(name)
            || (def_name.ends_with('_')
                && def_name[..def_name.len() - 1].eq_ignore_ascii_case(name))
            || format!("{name}_").eq_ignore_ascii_case(def_name)
    };
    defs.model_params.iter().any(|(n, _)| matches_def(n))
        || defs.instance_params.iter().any(|(n, _, _)| matches_def(n))
}

fn spice_lookup_def_pair<'a>(
    pairs: &'a [(String, String)],
    def_name: &str,
) -> Option<&'a str> {
    pairs
        .iter()
        .rev()
        .find(|(param_name, _)| {
            param_name.eq_ignore_ascii_case(def_name)
                || (def_name.ends_with('_')
                    && param_name.eq_ignore_ascii_case(&def_name[..def_name.len() - 1]))
        })
        .map(|(_, value)| value.as_str())
}

// upstream: SIM_MODEL::Create(fields) raw-spice fallback triggers
//   when ReadDataFields throws (unknown parameter, unknown model
//   pin, malformed Sim.Params grammar) and no base model exists;
//   the raw item uses the ref name, all symbol pins, and the
//   Sim.Params (or Value) field text as the model text
fn spice_raw_fallback_line(item: &SpiceItemData, sim: &crate::model::SimModel) -> String {
    let pins_text: String = item
        .pins
        .iter()
        .map(|(_, net)| format!(" {net}"))
        .collect();
    let model_data = sim
        .params
        .as_deref()
        .filter(|text| !text.trim().is_empty())
        .map(str::to_string)
        .unwrap_or_else(|| sim_value_to_spice(&item.value_shown));
    let model_text = sim_value_to_spice(&model_data);
    format!("{}{} {}\n", item.ref_name, pins_text, model_text)
}

// upstream: SIM_MODEL_SERIALIZER fieldParamValuePairsGrammar
//   (flagParam words off/thermal/xpart, or param sep* '=' sep*
//   value pairs separated by sep); whole-field failure throws
fn sim_params_grammar_malformed(text: &str) -> bool {
    let chars: Vec<char> = text.chars().collect();
    let mut pos = 0usize;
    let skip_sep = |pos: &mut usize| {
        while *pos < chars.len() && matches!(chars[*pos], ' ' | '\t' | '(' | ')' | ',') {
            *pos += 1;
        }
    };
    skip_sep(&mut pos);
    while pos < chars.len() {
        // flagParam?
        let rest: String = chars[pos..].iter().take(9).collect::<String>().to_ascii_lowercase();
        let mut is_flag = false;
        for flag in ["off", "thermal", "xpart"] {
            if rest.starts_with(flag) {
                let after = chars.get(pos + flag.len());
                if after.is_none_or(|ch| !ch.is_ascii_alphanumeric()) {
                    pos += flag.len();
                    is_flag = true;
                    break;
                }
            }
        }
        if is_flag {
            skip_sep(&mut pos);
            continue;
        }
        // identifier
        let first = chars[pos];
        if !(first.is_ascii_alphabetic() || first == '_') {
            return true;
        }
        while pos < chars.len()
            && (chars[pos].is_ascii_alphanumeric() || chars[pos] == '_' || chars[pos] == '.')
        {
            pos += 1;
        }
        skip_sep(&mut pos);
        if pos >= chars.len() || chars[pos] != '=' {
            return true;
        }
        pos += 1;
        skip_sep(&mut pos);
        if pos >= chars.len() {
            break;
        }
        if chars[pos] == '"' {
            match chars[pos + 1..].iter().position(|ch| *ch == '"') {
                Some(end) => pos += end + 2,
                None => return true,
            }
        } else if chars[pos] == '{' {
            match chars[pos..].iter().position(|ch| *ch == '}') {
                Some(end) => pos += end + 1,
                None => return true,
            }
        } else if chars[pos] == '[' {
            match chars[pos..].iter().position(|ch| *ch == ']') {
                Some(end) => pos += end + 1,
                None => return true,
            }
        } else {
            // unquotedString: run of non-separator chars
            let value_start = pos;
            while pos < chars.len() && !matches!(chars[pos], ' ' | '\t' | '(' | ')' | ',') {
                pos += 1;
            }
            if pos == value_start {
                return true;
            }
        }
        skip_sep(&mut pos);
    }
    false
}

// upstream: SIM_MODEL::AssignSymbolPinNumberToModelPin — exact
//   model pin name match first, then strtol 1-based index fallback
//   (strtol consumes leading whitespace/sign/digits without
//   requiring full consumption; out-of-range throws)
pub(crate) fn spice_model_pin_known(template: &[&str], model_pin: &str) -> bool {
    if template.contains(&model_pin) {
        return true;
    }
    let trimmed = model_pin.trim_start_matches(|ch: char| ch.is_ascii_whitespace());
    let (negative, rest) = match trimmed.strip_prefix('-') {
        Some(rest) => (true, rest),
        None => (false, trimmed.strip_prefix('+').unwrap_or(trimmed)),
    };
    let mut value: i128 = 0;
    let mut any_digit = false;
    for ch in rest.chars() {
        let Some(digit) = ch.to_digit(10) else {
            break;
        };
        any_digit = true;
        value = value.saturating_mul(10).saturating_add(i128::from(digit));
    }
    if !any_digit || negative {
        return false;
    }
    value >= 1 && value <= template.len() as i128
}

fn spice_has_unknown_pin(sim: &crate::model::SimModel, template: &[&str]) -> bool {
    for (_, model_pin) in &sim.pin_pairs {
        let model_pin = model_pin.trim();
        if !spice_model_pin_known(template, model_pin) {
            return true;
        }
    }
    false
}

// upstream: SIM_MODEL_NGSPICE ModelInfo pinNames templates and
//   SIM_MODEL::SpiceInfo itemType/modelType tables, keyed by the
//   .model type token / Sim.Type field / Sim.Device field
pub(crate) fn spice_ngspice_template(
    token: &str,
    field_type: &str,
    device: &str,
) -> Option<(&'static str, Vec<&'static str>)> {
    let token = token.to_ascii_uppercase();
    let field_type = field_type.to_ascii_uppercase();
    let device = device.to_ascii_uppercase();
    let by_token: Option<(&'static str, Vec<&'static str>)> = match token.as_str() {
        "NPN" | "PNP" => Some(("Q", vec!["C", "B", "E", "<S>"])),
        "D" => Some(("D", vec!["A", "K"])),
        "NJF" | "PJF" => Some(("J", vec!["D", "G", "S"])),
        "NMOS" | "PMOS" => Some(("M", vec!["D", "G", "S", "B"])),
        "NMF" | "PMF" => Some(("Z", vec!["D", "G", "S"])),
        "VDMOS" => Some(("M", vec!["D", "G", "S", "<TJ>", "<TCASE>"])),
        _ => None,
    };
    if by_token.is_some() {
        return by_token;
    }
    let by_field: Option<(&'static str, Vec<&'static str>)> = match field_type.as_str() {
        "MOS1" | "MOS2" | "MOS3" | "MOS6" | "MOS9" | "BSIM1" | "BSIM2" | "BSIM3"
        | "BSIM4" | "B4SOI" | "B3SOIFD" | "B3SOIDD" | "B3SOIPD" | "HISIM2" | "HISIMHV1"
        | "HISIMHV2" => Some(("M", vec!["D", "G", "S", "B"])),
        "GUMMELPOON" => Some(("Q", vec!["C", "B", "E", "<S>"])),
        "VBIC" => Some(("Q", vec!["C", "B", "E", "<S>", "<TJ>"])),
        "HICUM2" => Some(("Q", vec!["C", "B", "E", "S", "TJ"])),
        "SHICHMANHODGES" | "PARKERSKELLERN" => Some(("J", vec!["D", "G", "S"])),
        "STATZ" | "YTTERDAL" | "HFET1" | "HFET2" => Some(("Z", vec!["D", "G", "S"])),
        "VDMOS" => Some(("M", vec!["D", "G", "S", "<TJ>", "<TCASE>"])),
        _ => None,
    };
    if by_field.is_some() {
        return by_field;
    }
    match device.as_str() {
        "NMOS" | "PMOS" => Some(("M", vec!["D", "G", "S", "B"])),
        "NPN" | "PNP" => Some(("Q", vec!["C", "B", "E", "<S>"])),
        _ => None,
    }
}

// upstream: SIM_MODEL::SpiceInfo level column + NGSPICE_MODEL_INFO_MAP
//   pinNames — the library .model token NPN/PNP selects GUMMELPOON
//   (default/level 1), VBIC (level 4) or HICUM2 (level 8) via
//   SPICE_MODEL_PARSER::ReadTypeFromSpiceStrings; the other families'
//   levels share pin names. A Sim.Type of VBIC/HICUM2 overrides the
//   raw token the same way.
pub(crate) fn spice_ngspice_bjt_pin_template(
    token: &str,
    field_type: &str,
    level: Option<&str>,
) -> Option<(&'static str, Vec<&'static str>)> {
    if !matches!(token.to_ascii_uppercase().as_str(), "NPN" | "PNP") {
        return None;
    }

    let level_num = level.and_then(|level| {
        level
            .split('.')
            .next()?
            .trim()
            .parse::<i32>()
            .ok()
    });
    let field = field_type.trim().to_ascii_uppercase();

    if level_num == Some(8) || field == "HICUM2" {
        Some(("Q", vec!["C", "B", "E", "S", "TJ"]))
    } else if level_num == Some(4) || field == "VBIC" {
        Some(("Q", vec!["C", "B", "E", "<S>", "<TJ>"]))
    } else {
        Some(("Q", vec!["C", "B", "E", "<S>"]))
    }
}

// upstream: the .model line's level parameter (read by
//   SPICE_MODEL_PARSER::ReadTypeFromSpiceStrings from the model
//   source's param list)
pub(crate) fn sim_model_line_level(sim: &crate::model::SimModel) -> Option<String> {
    sim.generated_param_pairs
        .iter()
        .find_map(|(name, value)| {
            if name.eq_ignore_ascii_case("level") {
                Some(value.clone())
            } else {
                None
            }
        })
        .flatten()
}

// upstream: SPICE_GENERATOR::ItemParams — instance params in model
//   definition order (NGSPICE ModelInfo instanceParams inputs only;
//   DIR_OUT entries never carry user values)
// upstream: SIM_MODEL::ReadDataFields sequential param setting —
//   ParsePins runs before ParseParams, and ParseParams stops at
//   the first unknown parameter (SetParamValue throws), so the
//   effective set is the known prefix of Sim.Params (empty when
//   pins grammar or params grammar failed the whole parse)
fn spice_effective_pairs(
    item: &SpiceItemData,
    sim: &crate::model::SimModel,
    defs: Option<&crate::ngspice_model_params::NgspiceParamDef>,
    unknown_pin: bool,
) -> Vec<(String, String)> {
    if !item.pins_parse_ok
        || unknown_pin
        || sim_params_grammar_malformed(sim.params.as_deref().unwrap_or(""))
    {
        return Vec::new();
    }
    match defs {
        Some(defs) => {
            let mut out = Vec::new();
            for pair in &sim.param_pairs {
                if !spice_def_name_known(defs, &pair.0) {
                    break;
                }
                out.push(pair.clone());
            }
            out
        }
        None => sim.param_pairs.clone(),
    }
}

// upstream: SIM_MODEL::Create(fields) raw-spice fallback when
//   ReadDataFields throws and no base model exists; with a base
//   model the partially-read model is kept instead
fn spice_raw_applies(
    item: &SpiceItemData,
    sim: &crate::model::SimModel,
    known_names: &[&str],
    template: Option<&[&str]>,
) -> bool {
    if sim.resolved_library.is_some() {
        return false;
    }
    if !item.pins_parse_ok || sim_params_grammar_malformed(sim.params.as_deref().unwrap_or("")) {
        return true;
    }
    if sim
        .param_pairs
        .iter()
        .any(|(name, _)| !known_names.iter().any(|known| known.eq_ignore_ascii_case(name)))
    {
        return true;
    }
    template.is_some_and(|pins| spice_has_unknown_pin(sim, pins))
}

fn spice_instance_params(
    sim: &crate::model::SimModel,
    category: &str,
    defs: Option<&crate::ngspice_model_params::NgspiceParamDef>,
    effective_pairs: &[(String, String)],
) -> String {
    let mut result = String::new();
    if let Some(defs) = defs {
        for (name, is_flag, instance_name) in defs.instance_params {
            let Some(raw_value) = spice_lookup_def_pair(effective_pairs, name) else {
                continue;
            };
            let value = sim_value_to_spice(raw_value);
            if *is_flag {
                if value == "1" {
                    result.push_str(&format!(" {instance_name}"));
                }
                continue;
            }
            if !value.is_empty() {
                result.push_str(&format!(" {instance_name}={value}"));
            }
        }
        return result;
    }
    let _ = sim;
    let names: &[&str] = match category {
        "MOS" => &[
            "m", "l", "w", "ad", "as", "pd", "ps", "nrd", "nrs", "nf", "sa", "sb", "sd",
            "sca", "scb", "scc", "off", "icvds", "icvgs", "icvbs", "temp", "dtemp", "ic",
        ],
        "BJT" => &[
            "off", "icvbe", "icvce", "m", "area", "areab", "areac", "ic", "sens_area",
            "temp", "dtemp",
        ],
        "DIODE" => &[
            "off", "temp", "dtemp", "ic", "m", "area", "pj", "w", "l", "lm", "lp", "wm", "wp",
        ],
        "JFET" | "MES" => &[
            "off", "ic", "m", "area", "l", "w", "temp", "dtemp", "icvds", "icvgs",
        ],
        _ => &[],
    };
    for name in names {
        let Some(raw_value) = spice_lookup_def_pair(effective_pairs, name) else {
            continue;
        };
        let value = sim_value_to_spice(raw_value);
        if *name == "off" {
            if value == "1" {
                result.push_str(" off");
            }
            continue;
        }
        if !value.is_empty() {
            result.push_str(&format!(" {}={}", name, value));
        }
    }
    result
}

// upstream: SIM_MODEL::requiresSpiceModelLine — true when there is
//   no base model (or the base model name is empty), or when a
//   non-instance parameter value differs from the base model value
fn spice_requires_model_line(
    sim: &crate::model::SimModel,
    category: &str,
    params_ok: bool,
    defs: Option<&crate::ngspice_model_params::NgspiceParamDef>,
    effective_pairs: &[(String, String)],
) -> bool {
    let base_name = sim.name.as_deref().unwrap_or_default();
    if base_name.trim().is_empty() {
        return true;
    }
    if !params_ok {
        return false;
    }
    let is_instance = |name: &str| -> bool {
        if let Some(defs) = defs {
            return defs
                .instance_params
                .iter()
                .any(|(inst_name, _, _)| inst_name.eq_ignore_ascii_case(name));
        }
        let names: &[&str] = match category {
            "MOS" => &[
                "m", "l", "w", "ad", "as", "pd", "ps", "nrd", "nrs", "nf", "sa", "sb", "sd",
                "sca", "scb", "scc", "off", "icvds", "icvgs", "icvbs", "temp", "dtemp", "ic",
            ],
            "BJT" => &[
                "off", "icvbe", "icvce", "m", "area", "areab", "areac", "ic", "sens_area",
                "temp", "dtemp",
            ],
            "DIODE" => &[
                "off", "temp", "dtemp", "ic", "m", "area", "pj", "w", "l", "lm", "lp", "wm",
                "wp",
            ],
            "JFET" | "MES" => &[
                "off", "ic", "m", "area", "l", "w", "temp", "dtemp", "icvds", "icvgs",
            ],
            _ => &[],
        };
        names.iter().any(|instance| instance.eq_ignore_ascii_case(name))
    };
    for (name, value) in effective_pairs {
        if value.trim().is_empty() || is_instance(name) {
            continue;
        }
        let base_value = sim
            .generated_param_pairs
            .iter()
            .rev()
            .find(|(base_name, _)| base_name.eq_ignore_ascii_case(name))
            .and_then(|(_, base_value)| base_value.as_deref());
        match base_value {
            Some(base_value) if base_value == value.as_str() => continue,
            Some(base_value) => {
                let normalize = |text: &str| -> Option<f64> { spice_si_to_double(text) };
                if normalize(base_value) == normalize(value)
                    && normalize(value).is_some()
                {
                    continue;
                }
                return true;
            }
            None => return true,
        }
    }
    false
}

fn spice_effective_param<'a>(
    sim: &'a crate::model::SimModel,
    name: &str,
    params_ok: bool,
) -> Option<&'a str> {
    if params_ok {
        spice_param_lookup(sim, name)
    } else {
        None
    }
}

fn spice_si_to_double(text: &str) -> Option<f64> {
    // upstream: SIM_VALUE::ToDouble over an SI-notation value
    //   (significand x 10^(exponent + unit-prefix exponent))
    let bytes = text.as_bytes();
    let mut index = 0;
    if index < bytes.len() && matches!(bytes[index], b'+' | b'-') {
        index += 1;
    }
    let mut saw_digit = false;
    while index < bytes.len() && (bytes[index].is_ascii_digit() || bytes[index] == b'.') {
        saw_digit |= bytes[index].is_ascii_digit();
        index += 1;
    }
    if !saw_digit {
        return None;
    }
    let mantissa_end = index;
    let mut exponent: i32 = 0;
    if index < bytes.len() && matches!(bytes[index], b'e' | b'E') {
        let exp_start = index;
        index += 1;
        if index < bytes.len() && matches!(bytes[index], b'+' | b'-') {
            index += 1;
        }
        let digits_start = index;
        while index < bytes.len() && bytes[index].is_ascii_digit() {
            index += 1;
        }
        if index > digits_start {
            exponent = text[exp_start + 1..index].parse::<i32>().ok()?;
        } else {
            index = exp_start;
        }
    }
    let prefix_exponent = if index < bytes.len() {
        match bytes[index] {
            b'a' => -18,
            b'f' => -15,
            b'p' => -12,
            b'n' => -9,
            b'u' => -6,
            b'm' => -3,
            b'k' | b'K' => 3,
            b'M' => 6,
            b'G' => 9,
            b'T' => 12,
            b'P' => 15,
            b'E' => 18,
            _ => return None,
        }
    } else {
        0
    };
    if index < bytes.len() && index != mantissa_end {
        // trailing unit text after the prefix is not an SI number
        if bytes.len() - index > 1 {
            return None;
        }
    }
    let significand: f64 = text[..mantissa_end].parse().ok()?;
    Some(significand * 10f64.powi(exponent + prefix_exponent))
}

// upstream: SPICE_GENERATOR::{R_POT,TLINE}::ModelLine custom bodies
//   and SPICE_GENERATOR::ModelLine (generic, used by SWITCH and
//   NGSPICE models) driven by writeModels in item order
// parity_status: partial
// local_kind: upstream-native
// divergence: generic NGSPICE model-line parameter order follows
//   Sim.Params order (upstream uses ModelInfo definition order) and
//   level/version emission covers only the SpiceInfo table entries
//   encoded in spice_ngspice_model_type_level
// local_only_reason: none
// replaced_by: none
// remove_when: none
fn spice_model_line(item: &SpiceItemData) -> String {
    let Some(sim) = item.sim_model.as_ref() else {
        return String::new();
    };
    if !sim.enabled {
        return String::new();
    }
    let device = sim.device.as_deref().unwrap_or_default();
    let model_type = sim.model_type.as_deref().unwrap_or_default();
    let device_upper = device.to_ascii_uppercase();
    let model_type_upper = model_type.to_ascii_uppercase();
    let params_ok = item.pins_parse_ok;
    let model_name = format!("__{}", item.ref_name);

    if device_upper == "R" && model_type_upper == "POT" {
        if spice_raw_applies(item, sim, &["r", "pos"], Some(&["r0", "wiper", "r1"])) {
            return String::new();
        }
        let r = spice_effective_param(sim, "r", params_ok)
            .map(sim_value_to_spice)
            .unwrap_or_else(|| {
                if params_ok && !item.value_shown.trim().is_empty() {
                    sim_value_to_spice(item.value_shown.trim())
                } else if params_ok {
                    "0".to_string()
                } else {
                    String::new()
                }
            });
        let position = spice_effective_param(sim, "pos", params_ok)
            .map(sim_value_to_spice)
            .unwrap_or_default();
        if !position.is_empty() {
            return format!(
                ".model {} potentiometer( r={} position={} )\n",
                model_name, r, position
            );
        }
        return format!(".model {} potentiometer( r={} )\n", model_name, r);
    }

    if device_upper == "SW" {
        if spice_raw_applies(
            item,
            sim,
            &["thr", "his", "ron", "roff", "ic"],
            Some(&["ctrl+", "ctrl-", "no+", "no-"]),
        ) {
            return String::new();
        }
        let is_current = model_type_upper == "I";
        let model_type_str = if is_current { "CSW" } else { "SW" };
        let param_defs: [(&str, &str); 4] = if is_current {
            [("thr", "it"), ("his", "ih"), ("ron", "ron"), ("roff", "roff")]
        } else {
            [("thr", "vt"), ("his", "vh"), ("ron", "ron"), ("roff", "roff")]
        };
        let head = format!(".model {} ", model_name);
        let indent = head.len();
        let mut result = format!("{}{}\n", head, model_type_str);
        for (name, spice_name) in param_defs {
            let Some(raw_value) = spice_effective_param(sim, name, params_ok) else {
                continue;
            };
            let value = sim_value_to_spice(raw_value);
            if value.is_empty() {
                continue;
            }
            result.push_str(&format!(
                "+{}{}={}\n",
                " ".repeat(indent - 1),
                spice_name,
                value
            ));
        }
        if result.len() == indent + 1 {
            return String::new();
        }
        return result;
    }

    if device_upper == "TLINE" {
        let known: &[&str] = if model_type_upper == "RLGC" {
            &["len", "r", "l", "g", "c"]
        } else {
            &["z0", "td"]
        };
        if spice_raw_applies(item, sim, known, Some(&["1+", "1-", "2+", "2-"])) {
            return String::new();
        }
        if model_type_upper == "RLGC" {
            let get = |name: &str| -> String {
                spice_effective_param(sim, name, params_ok)
                    .map(sim_value_to_spice)
                    .unwrap_or_default()
            };
            return format!(
                ".model {} LTRA( r={} l={} g={} c={} len={} )\n",
                model_name,
                get("r"),
                get("l"),
                get("g"),
                get("c"),
                {
                    let len = get("len");
                    if len.is_empty() && params_ok {
                        // upstream: FindParam("len") exists with an
                        // empty value, so an unset len stays empty;
                        // the "1" initializer only survives when the
                        // parameter is absent entirely
                        if sim
                            .param_pairs
                            .iter()
                            .any(|(name, _)| name.eq_ignore_ascii_case("len"))
                        {
                            len
                        } else {
                            "1".to_string()
                        }
                    } else {
                        len
                    }
                }
            );
        }
        let z0 = spice_effective_param(sim, "z0", params_ok)
            .and_then(|value| spice_si_to_double(value));
        let td = spice_effective_param(sim, "td", params_ok)
            .and_then(|value| spice_si_to_double(value));
        let (l_text, c_text) = match (z0, td) {
            (Some(z0), Some(td)) if z0 != 0.0 && td.is_finite() && z0.is_finite() => (
                crate::loader::format_sim_g(td * z0),
                crate::loader::format_sim_g(td / z0),
            ),
            _ => return format!(".model {} LTRA()\n", model_name),
        };
        return format!(
            ".model {} LTRA( r=0 l={} g=0 c={} len=1 )\n",
            model_name, l_text, c_text
        );
    }

    // generic NGSPICE/FALLBACK models: only when a model line is
    //   required (no base model or a differing non-instance param);
    //   params emit in ModelInfo definition order
    let resolved_token = sim.resolved_model_type.as_deref().unwrap_or_default();
    let (item_type, _) = match spice_ngspice_template(
        resolved_token,
        model_type,
        device,
    ) {
        Some((letter, _)) => (letter.to_string(), ()),
        None => (String::new(), ()),
    };
    let category = match item_type.as_str() {
        "M" => "MOS",
        "Q" => "BJT",
        "D" => "DIODE",
        "J" | "Z" => "JFET",
        _ => return String::new(),
    };
    if sim.resolved_kind == Some(crate::model::ResolvedSimModelKind::SpiceSubckt) {
        return String::new();
    }
    let key = spice_ngspice_key(sim, resolved_token, model_type);
    let defs = key.and_then(crate::ngspice_model_params::ngspice_param_defs);
    let unknown_pin = spice_ngspice_bjt_pin_template(
        resolved_token,
        model_type,
        sim_model_line_level(sim).as_deref(),
    )
    .or_else(|| spice_ngspice_template(resolved_token, model_type, device))
    .is_some_and(|(_, pins)| spice_has_unknown_pin(sim, &pins));
    let effective_pairs = spice_effective_pairs(item, sim, defs, unknown_pin);
    if sim.resolved_library.is_none()
        && (!item.pins_parse_ok
            || sim_params_grammar_malformed(sim.params.as_deref().unwrap_or(""))
            || unknown_pin
            || defs.is_some_and(|defs| {
                sim.param_pairs
                    .iter()
                    .any(|(name, _)| !spice_def_name_known(defs, name))
            }))
    {
        // upstream: raw-spice fallback writes no .model line
        return String::new();
    }
    let base_name = sim.name.as_deref().unwrap_or_default().trim();
    if !spice_requires_model_line(sim, category, params_ok, defs, &effective_pairs) {
        return String::new();
    }
    let line_model_name = if base_name.is_empty() {
        model_name.clone()
    } else {
        format!("{}.{}", item.ref_name, base_name)
    };
    let (model_type_str, level, version) =
        spice_ngspice_model_type_level(sim, resolved_token, model_type, key);
    let head = format!(".model {} ", line_model_name);
    let indent = head.len();
    let mut result = format!("{}{}", head, model_type_str);
    if let Some(level) = level {
        result.push_str(&format!(" level={}", level));
    }
    if let Some(version) = version {
        result.push_str(&format!(" version={}", version));
    }
    result.push('\n');
    if let Some(defs) = defs {
        for (name, is_flag) in defs.model_params {
            let Some(raw_value) = spice_lookup_def_pair(&effective_pairs, name) else {
                continue;
            };
            let value = sim_value_to_spice(raw_value);
            if value.is_empty() {
                continue;
            }
            let spice_name = name.strip_suffix('_').unwrap_or(name);
            if *is_flag && value == "1" {
                result.push_str(&format!("+{spice_name}\n"));
            } else {
                result.push_str(&format!(
                    "+{}{}={}\n",
                    " ".repeat(indent - 1),
                    spice_name,
                    value
                ));
            }
        }
    } else if params_ok {
        let instance_names: &[&str] = match category {
            "MOS" => &[
                "m", "l", "w", "ad", "as", "pd", "ps", "nrd", "nrs", "nf", "sa", "sb", "sd",
                "sca", "scb", "scc", "off", "icvds", "icvgs", "icvbs", "temp", "dtemp", "ic",
            ],
            "BJT" => &[
                "off", "icvbe", "icvce", "m", "area", "areab", "areac", "ic", "sens_area",
                "temp", "dtemp",
            ],
            "DIODE" => &[
                "off", "temp", "dtemp", "ic", "m", "area", "pj", "w", "l", "lm", "lp", "wm",
                "wp",
            ],
            _ => &[
                "off", "ic", "m", "area", "l", "w", "temp", "dtemp", "icvds", "icvgs",
            ],
        };
        for (name, raw_value) in &effective_pairs {
            if instance_names
                .iter()
                .any(|instance| instance.eq_ignore_ascii_case(name))
            {
                continue;
            }
            let value = sim_value_to_spice(raw_value);
            if value.is_empty() {
                continue;
            }
            let spice_name = name.strip_suffix('_').unwrap_or(name);
            result.push_str(&format!(
                "+{}{}={}\n",
                " ".repeat(indent - 1),
                spice_name,
                value
            ));
        }
    }
    if result.len() == indent + 1 {
        return String::new();
    }
    result
}

// upstream: SIM_MODEL::SpiceInfo(TYPE) modelType/level/version for
//   the NGSPICE types, keyed by the effective MODEL_TYPE
fn spice_ngspice_model_type_level(
    sim: &crate::model::SimModel,
    resolved_token: &str,
    model_type: &str,
    key: Option<&str>,
) -> (String, Option<String>, Option<String>) {
    let device_upper = sim
        .device
        .as_deref()
        .unwrap_or_default()
        .trim()
        .to_ascii_uppercase();
    let token_upper = resolved_token.trim().to_ascii_uppercase();
    let is_p_variant = device_upper.starts_with('P')
        || matches!(token_upper.as_str(), "PNP" | "PMOS" | "PJF" | "PMF");
    if let Some(key) = key {
        let pick = |np: &str, pp: &str| {
            if is_p_variant {
                pp.to_string()
            } else {
                np.to_string()
            }
        };
        return match key {
            "BJT" => (pick("NPN", "PNP"), None, None),
            "VBIC" => (pick("NPN", "PNP"), Some("4".to_string()), None),
            "HICUM2" => (pick("NPN", "PNP"), Some("8".to_string()), None),
            "DIODE" => ("D".to_string(), None, None),
            "JFET" => (pick("NJF", "PJF"), None, None),
            "JFET2" => (pick("NJF", "PJF"), Some("2".to_string()), None),
            "MES" => (pick("NMF", "PMF"), None, None),
            "MESA" => (pick("NMF", "PMF"), Some("2".to_string()), None),
            "HFET1" => (pick("NMF", "PMF"), Some("5".to_string()), None),
            "HFET2" => (pick("NMF", "PMF"), Some("6".to_string()), None),
            "MOS1" => (pick("NMOS", "PMOS"), None, None),
            "MOS2" => (pick("NMOS", "PMOS"), Some("2".to_string()), None),
            "MOS3" => (pick("NMOS", "PMOS"), Some("3".to_string()), None),
            "BSIM1" => (pick("NMOS", "PMOS"), Some("4".to_string()), None),
            "BSIM2" => (pick("NMOS", "PMOS"), Some("5".to_string()), None),
            "MOS6" => (pick("NMOS", "PMOS"), Some("6".to_string()), None),
            "BSIM3" => (pick("NMOS", "PMOS"), Some("8".to_string()), None),
            "MOS9" => (pick("NMOS", "PMOS"), Some("9".to_string()), None),
            "B4SOI" => (pick("NMOS", "PMOS"), Some("10".to_string()), None),
            "BSIM4" => (pick("NMOS", "PMOS"), Some("14".to_string()), None),
            "B3SOIFD" => (pick("NMOS", "PMOS"), Some("55".to_string()), None),
            "B3SOIDD" => (pick("NMOS", "PMOS"), Some("56".to_string()), None),
            "B3SOIPD" => (pick("NMOS", "PMOS"), Some("57".to_string()), None),
            "HISIM2" => (pick("NMOS", "PMOS"), Some("68".to_string()), None),
            "HISIMHV1" => (
                pick("NMOS", "PMOS"),
                Some("73".to_string()),
                Some("1.2.4".to_string()),
            ),
            "HISIMHV2" => (
                pick("NMOS", "PMOS"),
                Some("73".to_string()),
                Some("2.2.0".to_string()),
            ),
            "VDMOS" => (
                if is_p_variant {
                    "VDMOS PCHAN".to_string()
                } else {
                    "VDMOS NCHAN".to_string()
                },
                None,
                None,
            ),
            _ => (token_upper.clone(), None, None),
        };
    }
    let token = resolved_token.trim().to_ascii_uppercase();
    let field = model_type.trim().to_ascii_uppercase();
    let level_param = sim
        .generated_param_pairs
        .iter()
        .find(|(name, _)| name.eq_ignore_ascii_case("level"))
        .and_then(|(_, value)| value.as_deref())
        .map(str::to_string);
    match token.as_str() {
        "D" => ("D".to_string(), None, None),
        "NPN" | "PNP" => {
            let (level, is_default) = match (level_param.as_deref(), field.as_str()) {
                (Some("4"), _) | (_, "VBIC") => ("4".to_string(), false),
                (Some("8"), _) | (_, "HICUM2") => ("8".to_string(), false),
                _ => ("1".to_string(), true),
            };
            (
                token.clone(),
                if is_default { None } else { Some(level) },
                None,
            )
        }
        "NMOS" | "PMOS" => {
            let level = level_param.unwrap_or_else(|| match field.as_str() {
                "MOS2" => "2".to_string(),
                "MOS3" => "3".to_string(),
                "BSIM1" => "4".to_string(),
                "BSIM2" => "5".to_string(),
                "MOS6" => "6".to_string(),
                "BSIM3" => "8".to_string(),
                "MOS9" => "9".to_string(),
                "B4SOI" => "10".to_string(),
                "BSIM4" => "14".to_string(),
                "B3SOIFD" => "55".to_string(),
                "B3SOIDD" => "56".to_string(),
                "B3SOIPD" => "57".to_string(),
                "HISIM2" => "68".to_string(),
                "HISIMHV1" | "HISIMHV2" => "73".to_string(),
                _ => "1".to_string(),
            });
            let is_default = level == "1";
            let version = match field.as_str() {
                "HISIMHV1" => Some("1.2.4".to_string()),
                "HISIMHV2" => Some("2.2.0".to_string()),
                _ => None,
            };
            (
                token.clone(),
                if is_default { None } else { Some(level) },
                version,
            )
        }
        "NJF" | "PJF" => {
            let is_default = field != "PARKERSKELLERN";
            (
                token.clone(),
                if is_default {
                    None
                } else {
                    Some("2".to_string())
                },
                None,
            )
        }
        "NMF" | "PMF" => {
            let level = match field.as_str() {
                "YTTERDAL" => "2",
                "HFET1" => "5",
                "HFET2" => "6",
                _ => "1",
            };
            (
                token.clone(),
                if level == "1" {
                    None
                } else {
                    Some(level.to_string())
                },
                None,
            )
        }
        "VDMOS" => {
            let channel = if token.starts_with('P') || field.starts_with('P') {
                "VDMOS PCHAN"
            } else {
                "VDMOS NCHAN"
            };
            (channel.to_string(), None, None)
        }
        _ => (token, None, None),
    }
}

fn spice_item_line(item: &SpiceItemData) -> String {
    // upstream: symbols without a determinable simulation model
    //   still become items (TYPE::NONE: empty item type and pins,
    //   "__{ref}" model name forced by ModelName())
    let model_less = item.sim_model.as_ref().is_none_or(|sim| {
        sim.device.as_deref().unwrap_or_default().trim().is_empty()
            && sim.model_type.as_deref().unwrap_or_default().trim().is_empty()
            && sim.name.as_deref().unwrap_or_default().trim().is_empty()
            && sim.resolved_kind.is_none()
            && sim.origin != Some(crate::model::SimModelOrigin::RawSpice)
    });
    if model_less {
        let enabled = item
            .sim_model
            .as_ref()
            .map(|sim| sim.enabled)
            .unwrap_or(true);
        if !enabled {
            return String::new();
        }
        return format!("{} __{}\n", item.ref_name, item.ref_name);
    }
    let Some(sim) = item.sim_model.as_ref() else {
        return String::new();
    };
    if !sim.enabled {
        return String::new();
    }
    let device = sim.device.as_deref().unwrap_or_default();
    let model_type = sim.model_type.as_deref().unwrap_or_default();
    let device_upper = device.to_ascii_uppercase();
    let model_type_upper = model_type.to_ascii_uppercase();
    let is_library = sim.origin == Some(crate::model::SimModelOrigin::LibraryReference)
        || sim.resolved_kind.is_some();
    let is_raw = device_upper == "SPICE"
        || sim.origin == Some(crate::model::SimModelOrigin::RawSpice);
    let params_ok = item.pins_parse_ok;

    // upstream: SPICE_GENERATOR_IDEAL for R/L/C builtins (R_POT is a
    //   separate model class with itemType A)
    let is_pot = device_upper == "R" && model_type_upper == "POT";
    if matches!(device_upper.as_str(), "R" | "L" | "C") && !is_library && !is_pot {
        let key = device_upper.to_ascii_lowercase();
        if spice_raw_applies(item, sim, &[&key], Some(&["+", "-"])) {
            return spice_raw_fallback_line(item, sim);
        }
        let value = spice_param_value(sim, &key)
            .map(sim_value_to_spice)
            .filter(|value| !value.is_empty())
            .unwrap_or_else(|| sim_value_to_spice(&item.value_shown));
        if value.is_empty() {
            return String::new();
        }
        let (sequence, _) = spice_pin_sequence(item, sim, Some(&["+", "-"]), false, false);
        let pins_text = spice_pins_text(item, &sequence);
        let item_name = spice_item_name(&device_upper, &item.ref_name);
        return format!("{}{} {}\n", item_name, pins_text, value);
    }

    // upstream: SIM_MODEL_R_POT (potentiometer model line written by
    //   writeModels; item carries the generated __{ref} model name)
    if is_pot {
        if spice_raw_applies(item, sim, &["r", "pos"], Some(&["r0", "wiper", "r1"])) {
            return spice_raw_fallback_line(item, sim);
        }
        let (sequence, _) =
            spice_pin_sequence(item, sim, Some(&["r0", "wiper", "r1"]), false, false);
        let pins_text = spice_pins_text(item, &sequence);
        let item_name = spice_item_name("A", &item.ref_name);
        return format!("{}{} __{}\n", item_name, pins_text, item.ref_name);
    }

    // upstream: SIM_MODEL_SWITCH (SW/CSW model lines via writeModels);
    //   SPICE_GENERATOR_SWITCH::GetPins reorders SW_V model pins to
    //   [no+, no-, ctrl+, ctrl-] and SW_I to [no+, no-], and its
    //   ItemParams emits the positional ic value when not "none"
    if device_upper == "SW" {
        if spice_raw_applies(
            item,
            sim,
            &["thr", "his", "ron", "roff", "ic"],
            Some(&["ctrl+", "ctrl-", "no+", "no-"]),
        ) {
            return spice_raw_fallback_line(item, sim);
        }
        let (sequence, _) = spice_pin_sequence(
            item,
            sim,
            Some(&["ctrl+", "ctrl-", "no+", "no-"]),
            false,
            false,
        );
        let ic_default = if model_type_upper == "I" { "1" } else { "none" };
        let ic_value = if params_ok {
            spice_param_lookup(sim, "ic")
                .map(str::to_string)
                .unwrap_or_else(|| ic_default.to_string())
        } else {
            ic_default.to_string()
        };
        let ic_text = if ic_value != "none" {
            format!(" {}", ic_value)
        } else {
            String::new()
        };
        if model_type_upper == "I" {
            let reordered: Vec<Option<String>> = vec![
                sequence.get(2).cloned().flatten(),
                sequence.get(3).cloned().flatten(),
            ];
            let pins_text = spice_pins_text(item, &reordered);
            let item_name = spice_item_name("W", &item.ref_name);
            let first_nets: Vec<&str> = item
                .pins
                .iter()
                .take(2)
                .map(|(_, net)| net.as_str())
                .collect();
            let first_line = if first_nets.len() >= 2 {
                format!("{} {} 0\n", first_nets[0], first_nets[1])
            } else {
                String::new()
            };
            return format!(
                "{}{}{} V__{} __{}{}\n",
                first_line, item_name, pins_text, item.ref_name, item.ref_name, ic_text
            );
        }
        let reordered: Vec<Option<String>> = vec![
            sequence.get(2).cloned().flatten(),
            sequence.get(3).cloned().flatten(),
            sequence.get(0).cloned().flatten(),
            sequence.get(1).cloned().flatten(),
        ];
        let pins_text = spice_pins_text(item, &reordered);
        let item_name = spice_item_name("S", &item.ref_name);
        return format!("{}{} __{}{}\n", item_name, pins_text, item.ref_name, ic_text);
    }

    // upstream: SIM_MODEL_TLINE (LTRA model line via writeModels)
    if device_upper == "TLINE" {
        let known: &[&str] = if model_type_upper == "RLGC" {
            &["len", "r", "l", "g", "c"]
        } else {
            &["z0", "td"]
        };
        if spice_raw_applies(item, sim, known, Some(&["1+", "1-", "2+", "2-"])) {
            return spice_raw_fallback_line(item, sim);
        }
        let (sequence, _) =
            spice_pin_sequence(item, sim, Some(&["1+", "1-", "2+", "2-"]), false, false);
        let pins_text = spice_pins_text(item, &sequence);
        let item_name = spice_item_name("O", &item.ref_name);
        return format!("{}{} __{}\n", item_name, pins_text, item.ref_name);
    }

    // upstream: SPICE_GENERATOR_SOURCE for V/I/E/G/F/H builtins
    if matches!(device_upper.as_str(), "V" | "I" | "E" | "G" | "F" | "H") && !is_library {
        let item_type = match model_type_upper.as_str() {
            "VCL" => {
                if matches!(device_upper.as_str(), "V" | "E") {
                    "E"
                } else {
                    "G"
                }
            }
            "CCL" => {
                if matches!(device_upper.as_str(), "V" | "H") {
                    "H"
                } else {
                    "F"
                }
            }
            "BEHAVIORAL" | "=" => "B",
            _ => {
                if device_upper.len() == 1 {
                    device_upper.as_str()
                } else {
                    "V"
                }
            }
        };
        let is_voltage_controlled = item_type == "E" || item_type == "G";
        if !matches!(model_type_upper.as_str(), "BEHAVIORAL" | "=") {
            let mut known_owned: Vec<String> = spice_source_param_definitions(device, model_type)
                .iter()
                .map(|(name, _)| name.to_string())
                .collect();
            if matches!(model_type_upper.as_str(), "VCL" | "CCL") {
                known_owned.push("gain".to_string());
                known_owned.push("control".to_string());
            }
            let known_refs: Vec<&str> = known_owned.iter().map(String::as_str).collect();
            let template: &[&str] = if is_voltage_controlled {
                &["+", "-", "C+", "C-"]
            } else {
                &["+", "-"]
            };
            if spice_raw_applies(item, sim, &known_refs, Some(template)) {
                return spice_raw_fallback_line(item, sim);
            }
        }
        let (sequence, _) = spice_pin_sequence(
            item,
            sim,
            if is_voltage_controlled {
                Some(&["+", "-", "C+", "C-"][..])
            } else {
                Some(&["+", "-"][..])
            },
            false,
            false,
        );
        let pins_text = spice_pins_text(item, &sequence);
        let item_name = spice_item_name(item_type, &item.ref_name);
        let model_name = spice_source_model_name(sim, model_type);
        return format!("{}{} {}\n", item_name, pins_text, model_name);
    }

    // upstream: SPICE_GENERATOR_RAW_SPICE
    if is_raw {
        let type_value = spice_param_value(sim, "type").unwrap_or_default();
        let item_name = spice_item_name(type_value, &item.ref_name);
        let (sequence, _) = spice_pin_sequence(item, sim, None, true, false);
        let pins_text = if sequence.is_empty() {
            item.pins
                .iter()
                .map(|(_, net)| format!(" {}", net))
                .collect()
        } else {
            spice_pins_text(item, &sequence)
        };
        let model_value = spice_param_value(sim, "model")
            .map(sim_value_to_spice)
            .unwrap_or_default();
        return format!("{}{} {}\n", item_name, pins_text, model_value);
    }

    // upstream: library models via the generic SPICE_GENERATOR
    let resolved_token = sim
        .resolved_model_type
        .as_deref()
        .unwrap_or_default()
        .to_ascii_uppercase();
    let is_subckt = sim.resolved_kind == Some(crate::model::ResolvedSimModelKind::SpiceSubckt)
        || device_upper == "SUBCKT"
        || sim
            .resolved_kind
            .is_some_and(|kind| kind != crate::model::ResolvedSimModelKind::SpiceModel);
    let model_name = sim
        .name
        .clone()
        .filter(|name| !name.is_empty())
        .unwrap_or_else(|| format!("__{}", item.ref_name));

    if is_subckt {
        let generated: Vec<&str> = sim
            .generated_pin_names
            .iter()
            .map(|name| name.as_str())
            .collect();
        let unknown_pin = spice_has_unknown_pin(sim, &generated);
        let known_param_names: Vec<&str> = sim
            .generated_param_pairs
            .iter()
            .map(|(name, _)| name.as_str())
            .collect();
        let malformed = sim_params_grammar_malformed(sim.params.as_deref().unwrap_or(""));
        if sim.resolved_library.is_none()
            && (!item.pins_parse_ok
                || malformed
                || unknown_pin
                || sim
                    .param_pairs
                    .iter()
                    .any(|(name, _)| {
                        !known_param_names
                            .iter()
                            .any(|known| known.eq_ignore_ascii_case(name))
                    }))
        {
            return spice_raw_fallback_line(item, sim);
        }
        let (sequence, _) = if generated.is_empty() {
            spice_pin_sequence(item, sim, None, false, false)
        } else {
            let owned: Vec<String> = generated.iter().map(|s| s.to_string()).collect();
            let templates: Vec<&str> = owned.iter().map(|s| s.as_str()).collect();
            spice_pin_sequence(item, sim, Some(&templates), false, false)
        };
        let pins_text = spice_pins_text(item, &sequence);
        let item_name = spice_item_name("X", &item.ref_name);
        // upstream: ParseParams stops at the first unknown
        //   parameter; values after it stay unset
        let mut effective_pairs: Vec<(String, String)> = Vec::new();
        for pair in &sim.param_pairs {
            if !known_param_names
                .iter()
                .any(|known| known.eq_ignore_ascii_case(&pair.0))
            {
                break;
            }
            effective_pairs.push(pair.clone());
        }
        let subckt_params_ok =
            params_ok && !unknown_pin && !malformed && item.pins_parse_ok;
        let mut params_text = String::new();
        if subckt_params_ok {
            for (param_name, default) in &sim.generated_param_pairs {
                let value = effective_pairs
                    .iter()
                    .rev()
                    .find(|(name, _)| name.eq_ignore_ascii_case(param_name))
                    .map(|(_, value)| value.as_str())
                    .map(sim_value_to_spice)
                    .filter(|value| !value.is_empty())
                    .or_else(|| {
                        default
                            .as_deref()
                            .map(|d| sim_value_to_spice(d))
                            .filter(|value| !value.is_empty())
                    })
                    .unwrap_or_default();
                if !value.is_empty() {
                    params_text.push_str(&format!(" {}={}", param_name, value));
                }
            }
        }
        return format!("{}{} {}{}\n", item_name, pins_text, model_name, params_text);
    }

    let (item_type, template) =
        match spice_ngspice_template(&resolved_token, model_type, device) {
            Some((letter, pins)) => (letter.to_string(), Some(pins)),
            None => {
                let letter = match device_upper.as_str() {
                    "NMOS" | "PMOS" => "M",
                    "NPN" | "PNP" => "Q",
                    single if single.len() == 1 => single,
                    _ => "X",
                };
                (letter.to_string(), None)
            }
        };
    // upstream: the NGSPICE model type (hence pin template) is
    //   selected by the .model level: NPN/PNP level 4 = VBIC,
    //   level 8 = HICUM2, otherwise GUMMELPOON
    let template = spice_ngspice_bjt_pin_template(
        &resolved_token,
        model_type,
        sim_model_line_level(sim).as_deref(),
    )
    .map(|(_, pins)| pins)
    .or(template);
    let (sequence, sequence_ok) = match &template {
        Some(pins) => spice_pin_sequence(item, sim, Some(pins), false, true),
        None => spice_pin_sequence(item, sim, None, false, false),
    };
    let category = match item_type.as_str() {
        "M" => "MOS",
        "Q" => "BJT",
        "D" => "DIODE",
        "J" | "Z" => "JFET",
        _ => "",
    };
    let defs_key = spice_ngspice_key(sim, &resolved_token, model_type);
    let defs = defs_key.and_then(crate::ngspice_model_params::ngspice_param_defs);
    let unknown_pin = template
        .as_ref()
        .is_some_and(|pins| spice_has_unknown_pin(sim, pins));
    // upstream: SIM_MODEL::Create(fields) raw fallback when
    //   ReadDataFields throws and no base model exists
    if sim.resolved_library.is_none()
        && (!item.pins_parse_ok
            || sim_params_grammar_malformed(sim.params.as_deref().unwrap_or(""))
            || unknown_pin
            || defs.is_some_and(|defs| {
                sim.param_pairs
                    .iter()
                    .any(|(name, _)| !spice_def_name_known(defs, name))
            }))
    {
        return spice_raw_fallback_line(item, sim);
    }
    let effective_pairs = spice_effective_pairs(item, sim, defs, unknown_pin);
    let pins_text = spice_pins_text(item, &sequence);
    let item_name = spice_item_name(&item_type, &item.ref_name);
    // upstream: SPICE_GENERATOR::ModelName prefixes the reference
    //   when a .model line will be written for a based model
    let model_name = if !category.is_empty()
        && sim.name.as_deref().is_some_and(|name| !name.trim().is_empty())
        && spice_requires_model_line(
            sim,
            category,
            item.pins_parse_ok,
            defs,
            &effective_pairs,
        )
    {
        format!("{}.{}", item.ref_name, sim.name.as_deref().unwrap_or_default().trim())
    } else {
        model_name
    };
    let params_text = if params_ok && sequence_ok {
        spice_instance_params(sim, category, defs, &effective_pairs)
    } else {
        String::new()
    };
    format!("{}{} {}{}\n", item_name, pins_text, model_name, params_text)
}

fn spice_collect_directives(
    project: &SchematicProject,
    sheets: &[&crate::loader::LoadedSheetPath],
) -> Vec<String> {
    const DIRECTIVES: &[&str] = &[
        ".AC", ".CONTROL", ".CSPARAM", ".DISTO", ".DC", ".ELSE", ".ELSEIF", ".END", ".ENDC",
        ".ENDIF", ".ENDS", ".FOUR", ".FUNC", ".GLOBAL", ".IC", ".IF", ".INCLUDE", ".LIB",
        ".MEAS", ".MODEL", ".NODESET", ".NOISE", ".OP", ".OPTIONS", ".PARAM", ".PLOT", ".PRINT",
        ".PROBE", ".PZ", ".SAVE", ".SENS", ".SP", ".SUBCKT", ".TEMP", ".TF", ".TITLE", ".TRAN",
        ".WIDTH",
    ];
    let is_directive = |line: &str, dir: &str| line == dir || line.starts_with(&format!("{dir} "));
    let mut directives = Vec::new();
    for sheet_path in sheets {
        let Some(schematic) = project.schematic(&sheet_path.schematic_path) else {
            continue;
        };
        let index = crate::screen_rtree::ScreenItemIndex::new(&schematic.screen);
        for item_index in index.item_order().iter().copied() {
            let Some(item) = schematic.screen.items.get(item_index) else {
                continue;
            };
            let (text, excluded) = match item {
                SchItem::Text(text) => (text.text.as_str(), text.excluded_from_sim),
                SchItem::TextBox(text_box) => {
                    (text_box.text.as_str(), text_box.excluded_from_sim)
                }
                _ => continue,
            };
            if excluded
                || crate::connectivity::reduced_symbol_in_excluded_rule_area(
                    schematic,
                    sheet_path,
                    item_index,
                    crate::connectivity::ReducedRuleAreaExcludeFlag::Sim,
                )
            {
                continue;
            }
            let shown = crate::loader::resolve_text_variables(
                text,
                &|token| {
                    crate::loader::resolve_sheet_text_var(
                        &project.schematics,
                        &project.sheet_paths,
                        sheet_path,
                        project.project.as_ref(),
                        project.current_variant(),
                        token,
                        1,
                    )
                },
                0,
            );
            let mut found = false;
            for raw_line in shown.lines() {
                let line = raw_line.to_uppercase();
                if line.starts_with('.') {
                    if DIRECTIVES.iter().any(|dir| is_directive(&line, dir)) {
                        found = true;
                        break;
                    }
                } else if line.starts_with('K') {
                    let mut tokens = line.split([' ', '\t']).filter(|t| !t.is_empty());
                    let coupling = tokens.next().unwrap_or_default().starts_with('K');
                    let first = tokens.next().is_some_and(|t| t.starts_with('L'));
                    let second = tokens.next().is_some_and(|t| t.starts_with('L'));
                    if coupling && first && second && tokens.next().is_some() {
                        found = true;
                        break;
                    }
                }
            }
            if found {
                directives.push(shown);
            }
        }
    }
    directives
}

fn spice_project_name(project: &SchematicProject) -> String {
    // upstream: PROJECT::GetProjectName() (companion .kicad_pro file
    //   stem; empty when no project file was loaded for the
    //   schematic, even though the .kicad_sch has its own stem)
    project
        .project
        .as_ref()
        .and_then(|settings| settings.path.file_stem())
        .and_then(|stem| stem.to_str())
        .map(|stem| stem.to_string())
        .unwrap_or_default()
}

fn render_spice_body(
    project: &SchematicProject,
    port_names: &BTreeMap<String, String>,
    head: &str,
    tail: &str,
    include_sim_commands: bool,
) -> String {
    let pin_net_names = build_pin_net_names(project);
    let sheets: Vec<&crate::loader::LoadedSheetPath> = exporter_sheet_paths(project)
        .filter(|sheet_path| {
            !project
                .cached_resolved_sheet_text_state(sheet_path)
                .is_some_and(|state| state.excluded_from_sim)
        })
        .collect();
    let directives = spice_collect_directives(project, &sheets);
    let mut nc_counter = 1;
    let items = collect_spice_items(project, &pin_net_names, &mut nc_counter, port_names);

    let mut out = String::new();
    out.push_str(head);

    // .include lines: loaded spice libraries (sorted by path), then raw includes
    let mut library_paths: std::collections::BTreeSet<String> = std::collections::BTreeSet::new();
    for item in &items {
        if let Some(sim) = item.sim_model.as_ref() {
            // upstream: raw-spice models never register a library in
            //   the lib manager; their lib param goes to the raw
            //   includes set verbatim instead
            if sim.device.as_deref().map(str::to_ascii_uppercase).as_deref()
                == Some("SPICE")
                || sim.origin == Some(crate::model::SimModelOrigin::RawSpice)
            {
                continue;
            }
            if let Some(library) = sim.resolved_library.as_ref() {
                if let crate::model::SimLibrarySource::Filesystem(path) = &library.source {
                    library_paths.insert(path.to_string_lossy().replace('\\', "/"));
                }
            }
        }
    }
    for path in &library_paths {
        out.push_str(&format!(".include \"{}\"\n", path));
    }
    let mut raw_includes: std::collections::BTreeSet<String> = std::collections::BTreeSet::new();
    for item in &items {
        if let Some(sim) = item.sim_model.as_ref() {
            if sim.device.as_deref() == Some("SPICE") {
                if let Some(lib) = spice_param_value(sim, "lib") {
                    if !lib.is_empty() {
                        raw_includes.insert(expand_sim_env_vars(project, lib).replace('\\', "/"));
                    }
                }
            }
        }
    }
    for path in &raw_includes {
        out.push_str(&format!(".include \"{}\"\n", path));
    }

    // upstream: writeModels() runs before directives/items
    for item in &items {
        let line = spice_model_line(item);
        if !line.is_empty() {
            out.push_str(&line);
        }
    }

    if !items.is_empty() {
        for directive in &directives {
            // upstream: WriteDirectives only prints sim-command
            //   directives (.AC/.DC/.TRAN/.OP/.DISTO/.NOISE/.PZ/
            //   .SENS/.TF) when OPTION_SIM_COMMAND is set (CLI spice
            //   export); spicemodel export leaves it unset
            if !include_sim_commands && directive.starts_with('.') {
                let candidate = directive.to_ascii_uppercase();
                let is_sim_command = [".AC", ".DC", ".TRAN", ".OP", ".DISTO", ".NOISE", ".PZ", ".SENS", ".TF"]
                    .iter()
                    .any(|dir| {
                        candidate == *dir || candidate.starts_with(&format!("{dir} "))
                    });
                if is_sim_command {
                    continue;
                }
            }
            out.push_str(directive);
            out.push('\n');
        }
    }

    for item in &items {
        let line = spice_item_line(item);
        if !line.is_empty() {
            out.push_str(&line);
        }
    }

    out.push_str(tail);
    out
}

fn expand_sim_env_vars(project: &SchematicProject, path: &str) -> String {
    let mut expanded = path.to_string();
    expanded = expanded.replace(
        "${KIPRJMOD}",
        &project
            .root_path
            .parent()
            .map(|dir| dir.to_string_lossy().to_string())
            .unwrap_or_default(),
    );
    expanded
}

// upstream: NETLIST_EXPORTER_SPICE::DoWriteNetlist (CLI options:
//   OPTION_SIM_COMMAND only — sim directives kept, include paths
//   not adjusted)
// parity_status: partial
// local_kind: upstream-native
// divergence: items/models come from loader-synced SimModel snapshots
//   instead of live SIM_LIB_MGR::CreateModel; generic NGSPICE .model
//   lines follow Sim.Params order instead of ModelInfo definition
//   order; Sim.NodesFormat patterns are not applied; IBIS items fall
//   through the generic library path
// local_only_reason: none
// replaced_by: none
// remove_when: none
pub fn render_reduced_spice_netlist(project: &SchematicProject) -> String {
    render_spice_body(
        project,
        &BTreeMap::new(),
        ".title KiCad schematic\n",
        ".end\n",
        true,
    )
}

// upstream: NETLIST_EXPORTER_SPICE_MODEL (WriteHead ports header,
//   GenerateItemPinNetName port substitution, WriteTail .ends)
// parity_status: partial
// local_kind: upstream-native
// divergence: port map keyed by reduced net-map entry names instead
//   of live connection names; body shared with the SPICE exporter
// local_only_reason: none
// replaced_by: none
// remove_when: none
pub fn render_reduced_spice_model_netlist(project: &SchematicProject) -> String {
    let mut ports: BTreeMap<String, (String, String)> = BTreeMap::new();
    for sheet_path in exporter_sheet_paths(project) {
        let Some(schematic) = project.schematic(&sheet_path.schematic_path) else {
            continue;
        };
        for item in &schematic.screen.items {
            let SchItem::Label(label) = item else {
                continue;
            };
            if label.kind != crate::model::LabelKind::Hierarchical {
                continue;
            }
            let shown = crate::loader::resolve_text_variables(
                &label.text,
                &|token| {
                    crate::loader::resolve_sheet_text_var(
                        &project.schematics,
                        &project.sheet_paths,
                        sheet_path,
                        project.project.as_ref(),
                        project.current_variant(),
                        token,
                        1,
                    )
                },
                0,
            );
            let dir = match label.shape {
                crate::model::LabelShape::Input => "input",
                crate::model::LabelShape::Output => "output",
                crate::model::LabelShape::Bidirectional => "inout",
                crate::model::LabelShape::TriState => "tristate",
                _ => "passive",
            };
            // key by the connection's full net name for this occurrence
            if let Some(entry) = collect_reduced_project_net_map(project, false)
                .iter()
                .find(|entry| {
                    entry.name == shown
                        || entry
                            .name
                            .rsplit('/')
                            .next()
                            .is_some_and(|tail| tail == shown)
                })
            {
                ports
                    .entry(entry.name.clone())
                    .or_insert_with(|| (shown.clone(), dir.to_string()));
            }
        }
    }
    let mut head = String::from("*\n\n");
    head.push_str(&format!(".subckt {}\n", spice_project_name(project)));
    for (_, (name, dir)) in &ports {
        head.push_str(&format!("+       {} ; {}\n", name, dir));
    }
    head.push_str("\n\n");
    let port_names: BTreeMap<String, String> = ports
        .into_iter()
        .map(|(key, (name, _))| (key, name))
        .collect();
    return render_spice_body(project, &port_names, &head, "\n.ends\n", false);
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

// upstream: NETLIST_EXPORTER_ALLEGRO::formatText
fn allegro_format_text(text: &str) -> String {
    if text.is_empty() {
        return String::new();
    }
    let mut processed = String::new();
    for ch in text.chars() {
        if ch == 'µ' || ch == 'μ' {
            processed.push('u');
            continue;
        }
        // upstream std::regex over std::string bytes: every byte
        // outside [ -~] (and '!' / '\'') becomes one '?'
        let mut buf = [0u8; 4];
        for byte in ch.encode_utf8(&mut buf).as_bytes() {
            if *byte == b'!' || *byte == b'\'' || !(0x20..=0x7e).contains(byte) {
                processed.push('?');
            } else {
                processed.push(*byte as char);
            }
        }
    }
    if processed
        .chars()
        .any(|ch| !ch.is_ascii_alphanumeric() && ch != '_' && ch != '/')
    {
        format!("'{processed}'")
    } else {
        processed
    }
}

// upstream: NETLIST_EXPORTER_ALLEGRO::formatDevice
fn allegro_format_device(text: &str) -> String {
    let lowered = text.to_lowercase();
    let mut out = String::new();
    for byte in lowered.as_bytes() {
        // upstream std::regex over std::string bytes
        if byte.is_ascii_lowercase() || byte.is_ascii_digit() || *byte == b'_' || *byte == b'-' {
            out.push(*byte as char);
        } else {
            out.push('_');
        }
    }
    out
}

// upstream: NETLIST_EXPORTER_ALLEGRO::formatPin
fn allegro_format_pin(name: &str, number: &str) -> String {
    let combined = format!("{name}__{number}");
    let mut out = String::new();
    for byte in combined.as_bytes() {
        if byte.is_ascii_alphanumeric()
            || matches!(*byte, b'_' | b'+' | b'?' | b'/' | b'-')
        {
            out.push(*byte as char);
        } else {
            out.push('?');
        }
    }
    out
}

fn allegro_remove_tail_digits(text: &str) -> &str {
    let mut end = text.len();
    while end > 0 {
        let ch = text[..end].chars().last().unwrap();
        if ch.is_ascii_digit() {
            end -= ch.len_utf8();
        } else {
            break;
        }
    }
    &text[..end]
}

fn allegro_extract_tail_number(text: &str) -> u64 {
    let start = text.len()
        - text
            .chars()
            .rev()
            .take_while(|ch| ch.is_ascii_digit())
            .map(|ch| ch.len_utf8())
            .sum::<usize>();
    text[start..].parse::<u64>().unwrap_or(0)
}

// upstream: NETLIST_EXPORTER_ALLEGRO::CompareSymbolRef
fn allegro_compare_symbol_ref(a: &str, b: &str) -> std::cmp::Ordering {
    if allegro_remove_tail_digits(a) == allegro_remove_tail_digits(b) {
        allegro_extract_tail_number(a).cmp(&allegro_extract_tail_number(b))
    } else {
        a.cmp(b)
    }
}

fn allegro_raw_field(symbol: &crate::model::Symbol, key: &str) -> String {
    symbol
        .properties
        .iter()
        .find(|property| property.key.eq_ignore_ascii_case(key))
        .map(|property| property.value.clone())
        .unwrap_or_default()
}

fn allegro_lib_pin_list(
    lib_symbol: &crate::model::LibSymbol,
) -> Vec<(String, String)> {
    // upstream: LIB_SYMBOL::GetPins() (all units/body styles),
    //   stable-sorted by shown number (StrNumCmp, ignore case),
    //   then consecutive duplicate numbers erased
    let mut pins: Vec<(String, String)> = lib_symbol
        .units
        .iter()
        .flat_map(|unit| &unit.draw_items)
        .filter(|item| item.kind == "pin")
        .map(|item| {
            (
                item.number.clone().unwrap_or_default(),
                item.name.clone().unwrap_or_default(),
            )
        })
        .collect();
    pins.sort_by(|a, b| str_num_cmp(&a.0, &b.0, true));
    let mut deduped: Vec<(String, String)> = Vec::new();
    for pin in pins {
        if deduped.last().is_some_and(|(number, _)| *number == pin.0) {
            continue;
        }
        deduped.push(pin);
    }
    deduped
}

// upstream: NETLIST_EXPORTER_ALLEGRO::getGroupField
fn allegro_group_field(
    project: &SchematicProject,
    group: &[&AllegroQueueEntry],
    field_names: &[&str],
) -> String {
    for entry in group {
        for field_name in field_names {
            if let Some(property) = entry
                .symbol
                .properties
                .iter()
                .find(|property| property.key.eq_ignore_ascii_case(field_name))
            {
                // upstream: an empty field text yields an empty shown
                //   text here (no lib-default substitution, unlike the
                //   resolved-state helper), so the search continues
                if property.value.is_empty() {
                    continue;
                }
                let shown =
                    crate::loader::resolved_symbol_text_property_value_with_state(
                        &project.schematics,
                        &project.sheet_paths,
                        entry.sheet_path,
                        project.project.as_ref(),
                        project.current_variant(),
                        entry.symbol,
                        &project.cached_resolved_symbol_text_state(
                            entry.symbol,
                            &entry.sheet_path.instance_path,
                        ),
                        &property.key,
                        None,
                    )
                    .unwrap_or_default();
                if !shown.is_empty() {
                    return allegro_format_text(&shown);
                }
            }
        }
    }
    for entry in group {
        let Some(lib_symbol) = entry.symbol.lib_symbol.as_ref() else {
            continue;
        };
        for field_name in field_names {
            if let Some(property) = lib_symbol
                .properties
                .iter()
                .find(|property| property.key.eq_ignore_ascii_case(field_name))
            {
                if !property.value.is_empty() {
                    return allegro_format_text(&property.value);
                }
            }
            // ki2 stores lib-symbol user properties as field draw
            // items (upstream LIB_SYMBOL fields)
            if let Some(field) = lib_symbol
                .units
                .iter()
                .flat_map(|unit| &unit.draw_items)
                .find(|item| {
                    item.kind == "field"
                        && item
                            .name
                            .as_deref()
                            .is_some_and(|name| name.eq_ignore_ascii_case(field_name))
                })
            {
                let text = field.text.as_deref().unwrap_or_default();
                if !text.is_empty() {
                    return allegro_format_text(text);
                }
            }
        }
    }
    String::new()
}

struct AllegroQueueEntry<'a> {
    sheet_path: &'a crate::loader::LoadedSheetPath,
    symbol: &'a crate::model::Symbol,
    ref_text: String,
    value_raw: String,
    footprint_raw: String,
}

pub struct AllegroExport {
    pub text: String,
    pub device_files: Vec<(String, String)>,
}

// upstream: NETLIST_EXPORTER_ALLEGRO::WriteNetlist
//   (extractComponentsInfo + toAllegroPackages +
//    toAllegroPackageProperties + toAllegroNets)
// parity_status: partial
// local_kind: upstream-native
// divergence: symbol queue comes from the shared reduced ordered
//   symbol walk (per-sheet StrNumCmp primaries, smallest-uuid
//   primary per reference) instead of live SCH_SYMBOL objects;
//   board exclusion reads the carrier on_board flags; device
//   files are returned for the CLI layer to write under
//   <output-dir>/devices/ in group order (later groups overwrite
//   earlier files with the same device type, as upstream)
// local_only_reason: none
// replaced_by: none
// remove_when: none
pub fn render_reduced_allegro_netlist(project: &SchematicProject) -> AllegroExport {
    // --- extractComponentsInfo: ordered symbol queue ---
    let mut queue: Vec<AllegroQueueEntry> = Vec::new();
    let mut package_properties: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for ordered in collect_ordered_netlist_symbols(project, true, false) {
        let symbol = ordered.symbol;
        let Some(lib_symbol) = symbol.lib_symbol.as_ref() else {
            continue;
        };
        if !lib_symbol
            .units
            .iter()
            .flat_map(|unit| &unit.draw_items)
            .any(|item| item.kind == "pin")
        {
            continue;
        }
        let ref_text = symbol_reference_text_for_cadstar(project, ordered.sheet_path, symbol);
        let sheet_text = crate::loader::sheet_path_human_readable(
            &project.schematics,
            &project.sheet_paths,
            ordered.sheet_path,
            Some(ordered.sheet_path),
            project.project.as_ref(),
            project.current_variant(),
            true,
            false,
            false,
        );
        package_properties
            .entry(sheet_text)
            .or_default()
            .push(ref_text.clone());
        queue.push(AllegroQueueEntry {
            sheet_path: ordered.sheet_path,
            symbol,
            ref_text,
            value_raw: allegro_raw_field(symbol, "Value"),
            footprint_raw: allegro_raw_field(symbol, "Footprint"),
        });
    }

    // --- toAllegroPackages: grouping by shown value/footprint and
    //     reference prefix (removeTailDigits) ---
    let mut device_files: Vec<(String, String)> = Vec::new();
    let mut package_map: BTreeMap<String, (String, String, Vec<String>)> = BTreeMap::new();
    let mut pending: Vec<AllegroQueueEntry> = queue;
    while !pending.is_empty() {
        let leader = pending.remove(0);
        let mut group: Vec<AllegroQueueEntry> = vec![leader];
        let leader_prefix = allegro_remove_tail_digits(&group[0].ref_text).to_string();
        let mut index = 0;
        while index < pending.len() {
            let candidate = &pending[index];
            if candidate.value_raw != group[0].value_raw
                || candidate.footprint_raw != group[0].footprint_raw
                || allegro_remove_tail_digits(&candidate.ref_text) != leader_prefix
            {
                index += 1;
                continue;
            }
            group.push(pending.remove(index));
        }

        let leader_entry = &group[0];
        let mut device_type_raw = format!(
            "{}_{}",
            leader_entry.value_raw, leader_entry.footprint_raw
        );
        while device_type_raw.ends_with('_') {
            device_type_raw.pop();
        }
        let device_type = allegro_format_device(&device_type_raw);

        let group_refs: Vec<&AllegroQueueEntry> = group.iter().collect();
        let value =
            allegro_group_field(project, &group_refs, &["Spice_Model", "VALUE"]);
        let tolerance =
            allegro_group_field(project, &group_refs, &["TOLERANCE", "TOL"]);

        // device file body (written per group in group order)
        let lib_symbol = leader_entry.symbol.lib_symbol.as_ref().unwrap();
        let mut footprint_text = leader_entry
            .footprint_raw
            .rsplit(':')
            .next()
            .unwrap_or_default()
            .to_string();
        let mut footprint_alt: Vec<String> = lib_symbol
            .fp_filters
            .iter()
            .filter(|filter| !filter.contains('*') && !filter.contains('?'))
            .map(|filter| {
                filter
                    .rsplit(':')
                    .next()
                    .unwrap_or_default()
                    .to_string()
            })
            .collect();
        if footprint_text.is_empty() {
            if !footprint_alt.is_empty() {
                footprint_text = footprint_alt.remove(0);
            } else {
                footprint_text = device_type.clone();
            }
        }
        let pin_list = allegro_lib_pin_list(lib_symbol);
        let mut device_text = format!(
            "PACKAGE '{}'\nCLASS IC\nPINCOUNT {}\n",
            allegro_format_device(&footprint_text),
            pin_list.len()
        );
        if !pin_list.is_empty() {
            device_text.push_str("PINORDER MAIN ");
            for (number, name) in &pin_list {
                device_text.push_str(&format!(",\n\t{}", allegro_format_pin(name, number)));
            }
            device_text.push_str("\nFUNCTION MAIN MAIN ");
            for (number, _) in &pin_list {
                device_text.push_str(&format!(",\n\t{number}"));
            }
            device_text.push('\n');
        }
        if !value.is_empty() {
            device_text.push_str(&format!("PACKAGEPROP VALUE {value}\n"));
        }
        if !tolerance.is_empty() {
            device_text.push_str(&format!("PACKAGEPROP TOL {tolerance}\n"));
        }
        if !footprint_alt.is_empty() {
            device_text.push_str(&format!(
                "PACKAGEPROP ALT_SYMBOLS '({})'\n",
                footprint_alt.join(",")
            ));
        }
        let part_number = allegro_group_field(
            project,
            &group_refs,
            &["PART_NUMBER", "mpn", "mfr_pn"],
        );
        if !part_number.is_empty() {
            device_text.push_str(&format!("PACKAGEPROP PART_NUMBER {part_number}\n"));
        }
        let height = allegro_group_field(project, &group_refs, &["HEIGHT"]);
        if !height.is_empty() {
            device_text.push_str(&format!("PACKAGEPROP HEIGHT {height}\n"));
        }
        device_text.push_str("END\n");
        device_files.push((device_type.clone(), device_text));

        // std::map insert: first group wins per device type
        package_map.entry(device_type).or_insert_with(|| {
            let mut sorted_refs: Vec<(String, String)> = group
                .iter()
                .map(|entry| {
                    (
                        entry.ref_text.clone(),
                        crate::loader::sheet_path_human_readable(
                            &project.schematics,
                            &project.sheet_paths,
                            entry.sheet_path,
                            Some(entry.sheet_path),
                            project.project.as_ref(),
                            project.current_variant(),
                            true,
                            false,
                            false,
                        ),
                    )
                })
                .collect();
            sorted_refs.sort_by(|a, b| {
                allegro_compare_symbol_ref(&a.0, &b.0).then_with(|| a.1.cmp(&b.1))
            });
            (
                value,
                tolerance,
                sorted_refs.into_iter().map(|(ref_text, _)| ref_text).collect(),
            )
        });
    }

    // --- extractComponentsInfo: nets (GetNetMap order, then
    //     per-net node sort/dedup) ---
    let mut net_entries = collect_reduced_project_net_map(project, false);
    net_entries.sort_by(|a, b| str_num_cmp(&a.name, &b.name, false));
    let mut net_map: BTreeMap<String, Vec<(String, String)>> = BTreeMap::new();
    for entry in &net_entries {
        let mut nodes: Vec<(String, String)> = Vec::new();
        for base_pin in &entry.base_pins {
            let Some(sheet_path) = project.sheet_path(&base_pin.key.sheet_instance_path)
            else {
                continue;
            };
            let Some(symbol_uuid) = base_pin.key.symbol_uuid.as_deref() else {
                continue;
            };
            let Some(schematic) = project.schematic(&sheet_path.schematic_path) else {
                continue;
            };
            let Some(symbol) = schematic.screen.items.iter().find_map(|item| {
                let crate::model::SchItem::Symbol(symbol) = item else {
                    return None;
                };
                (symbol.uuid.as_deref() == Some(symbol_uuid)).then_some(symbol)
            }) else {
                continue;
            };
            let on_board = symbol
                .occurrence_base
                .as_ref()
                .map(|base| base.on_board)
                .unwrap_or(symbol.on_board);
            if !on_board {
                continue;
            }
            let ref_text = symbol_reference_text_for_cadstar(project, sheet_path, symbol);
            let shown = base_pin.number.clone().unwrap_or_default();
            nodes.push((ref_text, shown));
        }
        nodes.sort();
        nodes.dedup();
        for (ref_text, shown) in nodes {
            if ref_text.starts_with('#') {
                continue;
            }
            net_map
                .entry(entry.name.clone())
                .or_default()
                .push((ref_text, shown));
        }
    }

    // --- assemble main file ---
    let mut out = String::new();
    out.push_str("(NETLIST)\n");
    let source_path = std::fs::canonicalize(&project.root_path)
        .unwrap_or_else(|_| project.root_path.clone());
    out.push_str(&format!("(Source: {})\n", source_path.to_string_lossy()));
    out.push_str(&format!("(Date: {})\n", current_iso8601_datetime()));

    out.push_str("$PACKAGES\n");
    for (device_type, (value, tolerance, refs)) in &package_map {
        let mut value_text = value.clone();
        if value_text.starts_with('\'') && value_text.ends_with('\'') && value_text.len() >= 2 {
            value_text.remove(0);
            value_text.pop();
        }
        if value_text.is_empty() && tolerance.is_empty() {
            out.push_str(&format!("! '{device_type}' ; "));
        } else if tolerance.is_empty() {
            out.push_str(&format!("! '{device_type}' ! '{value_text}' ; "));
        } else {
            out.push_str(&format!(
                "! '{device_type}' ! '{value_text}' ! {tolerance} ; "
            ));
        }
        out.push_str(&refs.join(",\n\t"));
        out.push('\n');
    }

    out.push_str("$A_PROPERTIES\n");
    for (sheet_text, refs) in &mut package_properties {
        let mut sorted_refs = refs.clone();
        sorted_refs.sort_by(|a, b| allegro_compare_symbol_ref(a, b));
        out.push_str(&format!(
            "'ROOM' '{}' ; {}",
            allegro_format_text(sheet_text),
            sorted_refs.join(",\n\t")
        ));
        out.push('\n');
        let _ = &sheet_text;
    }

    out.push_str("$NETS\n");
    for (net_name, nodes) in &mut net_map {
        let mut sorted_nodes = nodes.clone();
        sorted_nodes.sort_by(|a, b| {
            // upstream: NET_NODE::operator< (CompareSymbolRef, then
            //   numeric shown number when both parse, else string)
            allegro_compare_symbol_ref(&a.0, &b.0).then_with(|| {
                match (
                    a.1.parse::<u64>(),
                    b.1.parse::<u64>(),
                ) {
                    (Ok(av), Ok(bv)) => av.cmp(&bv),
                    _ => a.1.cmp(&b.1),
                }
            })
        });
        let node_texts: Vec<String> = sorted_nodes
            .iter()
            .map(|(ref_text, shown)| format!("{ref_text}.{shown}"))
            .collect();
        out.push_str(&format!(
            "{}; {}",
            allegro_format_text(net_name).to_uppercase(),
            node_texts.join(",\n\t")
        ));
        out.push('\n');
    }

    out.push_str("$END\n");
    AllegroExport {
        text: out,
        device_files,
    }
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

// upstream: qa erc/test_erc_shared_pin_multiunit.cpp
//   Issue1768_NetlistPreferUserNet / _ReverseOrder — eraseDuplicatePins
//   keeps the user-assigned net over "unconnected-(" / "Net-(" regardless
//   of which duplicate the unit walk visits first.
#[cfg(test)]
mod create_base_pin_list_tests {
    use crate::core::SchematicProject;
    use crate::loader::load_schematic_tree;

    fn project_for(generator: &str, unit_order: &str) -> SchematicProject {
        let path = std::env::temp_dir().join(format!(
            "ki2_base_pin_list_{}_{}.kicad_sch",
            generator,
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .expect("clock")
                .as_nanos()
        ));
        let unit_first = r#"(symbol
    (lib_id "Device:DUP")
    (at 0 0 0)
    (unit 1)
    (uuid "33333333-3333-3333-3333-333333333331")
    (property "Reference" "U1" (at 0 0 0) (effects (font (size 1 1))))
    (property "Value" "DUP" (at 0 0 0) (effects (font (size 1 1))))
    (instances (project "p" (path "/11111111-1111-1111-1111-111111111111" (reference "U1") (unit 1)))))
  (symbol
    (lib_id "Device:DUP")
    (at 0 10 0)
    (unit 2)
    (uuid "33333333-3333-3333-3333-333333333332")
    (property "Reference" "U1" (at 0 0 0) (effects (font (size 1 1))))
    (property "Value" "DUP" (at 0 0 0) (effects (font (size 1 1))))
    (instances (project "p" (path "/11111111-1111-1111-1111-111111111111" (reference "U1") (unit 2)))))"#;
        let unit_second = r#"(symbol
    (lib_id "Device:DUP")
    (at 0 10 0)
    (unit 2)
    (uuid "33333333-3333-3333-3333-333333333332")
    (property "Reference" "U1" (at 0 0 0) (effects (font (size 1 1))))
    (property "Value" "DUP" (at 0 0 0) (effects (font (size 1 1))))
    (instances (project "p" (path "/11111111-1111-1111-1111-111111111111" (reference "U1") (unit 2)))))
  (symbol
    (lib_id "Device:DUP")
    (at 0 0 0)
    (unit 1)
    (uuid "33333333-3333-3333-3333-333333333331")
    (property "Reference" "U1" (at 0 0 0) (effects (font (size 1 1))))
    (property "Value" "DUP" (at 0 0 0) (effects (font (size 1 1))))
    (instances (project "p" (path "/11111111-1111-1111-1111-111111111111" (reference "U1") (unit 1)))))"#;
        let units = if unit_order == "auto_first" {
            unit_first
        } else {
            unit_second
        };
        std::fs::write(
            &path,
            format!(
                r#"(kicad_sch
  (version 20260306)
  (generator "{generator}")
  (paper "A4")
  (uuid "11111111-1111-1111-1111-111111111111")
  (lib_symbols
    (symbol "Device:DUP"
      (property "Reference" "U" (id 0) (at 0 0 0) (effects (font (size 1 1))))
      (property "Value" "DUP" (id 1) (at 0 0 0) (effects (font (size 1 1))))
      (symbol "DUP_1_1"
        (pin passive line (at 0 0 180) (length 2.54)
          (name "A" (effects (font (size 1 1))))
          (number "1" (effects (font (size 1 1))))))
      (symbol "DUP_2_1"
        (pin passive line (at 0 0 180) (length 2.54)
          (name "A" (effects (font (size 1 1))))
          (number "1" (effects (font (size 1 1))))))))
  {units}
  (sheet_instances (path "" (page "1"))))"#
            ),
        )
        .expect("write schematic");
        let loaded = load_schematic_tree(&path).expect("load tree");
        let _ = std::fs::remove_file(&path);
        SchematicProject::from_load_result(loaded)
    }

    fn run(order: &str, auto_prefix: &str) -> Vec<(String, String)> {
        let project = project_for("ki2", order);
        let sheet_path = &project.sheet_paths[0];
        let symbol = project.schematics[0]
            .screen
            .items
            .iter()
            .find_map(|item| match item {
                crate::model::SchItem::Symbol(symbol)
                    if symbol.instances.iter().any(|instance| {
                        instance.unit == Some(1) || instance.unit == Some(2)
                    }) =>
                {
                    Some(symbol.clone())
                }
                _ => None,
            })
            .expect("placed symbol");
        let mut pin_net_names = std::collections::BTreeMap::new();
        pin_net_names.insert(
            (
                sheet_path.instance_path.clone(),
                "33333333-3333-3333-3333-333333333331".to_string(),
                "1".to_string(),
            ),
            format!("{}(U1-Pad1)", auto_prefix),
        );
        pin_net_names.insert(
            (
                sheet_path.instance_path.clone(),
                "33333333-3333-3333-3333-333333333332".to_string(),
                "1".to_string(),
            ),
            "USER_NET".to_string(),
        );
        super::create_base_pin_list(&project, &pin_net_names, &symbol, sheet_path)
    }

    #[test]
    fn prefers_user_net_whether_visited_first_or_last() {
        for order in ["auto_first", "user_first"] {
            for auto_prefix in ["unconnected-", "Net-"] {
                let pins = run(order, auto_prefix);
                assert_eq!(
                    pins,
                    vec![("1".to_string(), "USER_NET".to_string())],
                    "order {order}, prefix {auto_prefix}"
                );
            }
        }
    }
}
