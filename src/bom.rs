//! Reduced local analogue for KiCad's schematic BOM export
//! (`EESCHEMA_JOBS_HANDLER::JobExportBom()` driving
//! `FIELDS_EDITOR_GRID_DATA_MODEL`). This is not a 1:1 port of the grid data
//! model: the Rust tree still lacks live `SCH_REFERENCE_LIST` / data-store
//! objects, so rows are rebuilt from the same hierarchy + occurrence-aware
//! symbol-field owners the netlist exporter uses. Remaining divergence is
//! documented per routine below.

use std::collections::BTreeSet;

use crate::core::SchematicProject;
use crate::loader::LoadedSheetPath;
use crate::model::{SchItem, Symbol};
use crate::string_utils::value_string_compare;

const QUANTITY_VARIABLE: &str = "${QUANTITY}";
const ITEM_NUMBER_VARIABLE: &str = "${ITEM_NUMBER}";
const INDETERMINATE_STATE: &str = "-- mixed values --";

#[derive(Debug, Clone, PartialEq)]
pub struct BomField {
    pub name: String,
    pub label: String,
    pub show: bool,
    pub group_by: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub struct BomPreset {
    pub name: String,
    pub fields: Vec<BomField>,
    pub sort_field: String,
    pub sort_asc: bool,
    pub filter: String,
    pub group_symbols: bool,
    pub exclude_dnp: bool,
    pub include_excluded_from_bom: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub struct BomFormat {
    pub name: String,
    pub field_delimiter: String,
    pub string_delimiter: String,
    pub ref_delimiter: String,
    pub ref_range_delimiter: String,
    pub keep_tabs: bool,
    pub keep_line_breaks: bool,
}

impl Default for BomFormat {
    fn default() -> Self {
        Self {
            name: String::new(),
            field_delimiter: ",".to_string(),
            string_delimiter: "\"".to_string(),
            ref_delimiter: ",".to_string(),
            ref_range_delimiter: "-".to_string(),
            keep_tabs: false,
            keep_line_breaks: false,
        }
    }
}

// upstream: BOM_PRESET::BuiltInPresets() in common/settings/bom_settings.cpp
// parity_status: partial
// local_kind: upstream-native
// divergence: used only to recognize built-in preset names; JobExportBom's
//   use-after-free lookup makes upstream render empty output for them (see
//   run_bom_command). Schematic-settings presets are not loaded
// local_only_reason: none
// replaced_by: none
// remove_when: schematic settings own BOM preset lists
pub fn builtin_bom_preset(name: &str) -> Option<BomPreset> {
    let field = |name: &str, label: &str, show: bool, group_by: bool| BomField {
        name: name.to_string(),
        label: label.to_string(),
        show,
        group_by,
    };

    match name {
        "Default Editing" => Some(BomPreset {
            name: name.to_string(),
            fields: vec![
                field("Reference", "Reference", true, false),
                field("${QUANTITY}", "Qty", true, false),
                field("Value", "Value", true, true),
                field("${DNP}", "DNP", true, true),
                field("${EXCLUDE_FROM_BOM}", "Exclude from BOM", true, true),
                field("${EXCLUDE_FROM_BOARD}", "Exclude from Board", true, true),
                field("Footprint", "Footprint", true, true),
                field("Datasheet", "Datasheet", true, false),
            ],
            sort_field: "Reference".to_string(),
            sort_asc: true,
            filter: String::new(),
            group_symbols: true,
            exclude_dnp: false,
            include_excluded_from_bom: true,
        }),
        "Grouped By Value" => Some(BomPreset {
            name: name.to_string(),
            fields: vec![
                field("Reference", "Reference", true, false),
                field("Value", "Value", true, true),
                field("Datasheet", "Datasheet", true, false),
                field("Footprint", "Footprint", true, false),
                field("${QUANTITY}", "Qty", true, false),
                field("${DNP}", "DNP", true, true),
            ],
            sort_field: "Reference".to_string(),
            sort_asc: true,
            filter: String::new(),
            group_symbols: true,
            exclude_dnp: false,
            include_excluded_from_bom: false,
        }),
        "Grouped By Value and Footprint" => Some(BomPreset {
            name: name.to_string(),
            fields: vec![
                field("Reference", "Reference", true, false),
                field("Value", "Value", true, true),
                field("Datasheet", "Datasheet", true, false),
                field("Footprint", "Footprint", true, true),
                field("${QUANTITY}", "Qty", true, false),
                field("${DNP}", "DNP", true, true),
            ],
            sort_field: "Reference".to_string(),
            sort_asc: true,
            filter: String::new(),
            group_symbols: true,
            exclude_dnp: false,
            include_excluded_from_bom: false,
        }),
        "Attributes" => Some(BomPreset {
            name: name.to_string(),
            fields: vec![
                field("Reference", "Reference", true, false),
                field("Value", "Value", true, true),
                field("Datasheet", "Datasheet", false, false),
                field("Footprint", "Footprint", false, true),
                field("${DNP}", "Do Not Place", true, false),
                field("${EXCLUDE_FROM_BOM}", "Exclude from BOM", true, false),
                field("${EXCLUDE_FROM_BOARD}", "Exclude from Board", true, false),
                field("${EXCLUDE_FROM_SIM}", "Exclude from Simulation", true, false),
            ],
            sort_field: "Reference".to_string(),
            sort_asc: true,
            filter: String::new(),
            group_symbols: true,
            exclude_dnp: false,
            include_excluded_from_bom: true,
        }),
        _ => None,
    }
}

// upstream: BOM_FMT_PRESET::BuiltInPresets() in common/settings/bom_settings.cpp
// parity_status: partial
// local_kind: upstream-native
// divergence: schematic-settings format presets are resolved by the caller first;
//   upstream's dangling built-in pointer happens to survive for fmt presets on
//   the reference build (SSO strings), so built-ins render normally here
// local_only_reason: none
// replaced_by: none
// remove_when: none
pub fn builtin_bom_format_preset(name: &str) -> Option<BomFormat> {
    match name {
        "CSV" => Some(BomFormat::default()),
        "TSV" => Some(BomFormat {
            name: "TSV".to_string(),
            field_delimiter: "\t".to_string(),
            string_delimiter: String::new(),
            ref_delimiter: ",".to_string(),
            ref_range_delimiter: String::new(),
            keep_tabs: false,
            keep_line_breaks: false,
        }),
        "Semicolons" => Some(BomFormat {
            name: "Semicolons".to_string(),
            field_delimiter: ";".to_string(),
            string_delimiter: "'".to_string(),
            ref_delimiter: ",".to_string(),
            ref_range_delimiter: String::new(),
            keep_tabs: false,
            keep_line_breaks: false,
        }),
        _ => None,
    }
}

// upstream: IsGeneratedField( const wxString& ) in common/common.cpp
// parity_status: same
// local_kind: upstream-native
// divergence: none
// local_only_reason: none
// replaced_by: none
// remove_when: none
fn is_generated_field(source: &str) -> bool {
    let inner = source
        .strip_prefix("${")
        .and_then(|rest| rest.strip_suffix('}'));
    inner.is_some_and(|inner| inner.chars().all(|c| c.is_ascii_alphanumeric() || c == '_'))
}

// upstream: GetGeneratedFieldDisplayName( const wxString& ) in common/common.cpp
// parity_status: same
// local_kind: upstream-native
// divergence: none for the single-token generated fields the BOM model creates
// local_only_reason: none
// replaced_by: none
// remove_when: none
fn generated_field_display_name(source: &str) -> String {
    source
        .strip_prefix("${")
        .and_then(|rest| rest.strip_suffix('}'))
        .map(str::to_string)
        .unwrap_or_else(|| source.to_string())
}

fn is_attribute_field(name: &str) -> bool {
    matches!(
        name,
        "${DNP}"
            | "${EXCLUDE_FROM_BOM}"
            | "${EXCLUDE_FROM_BOARD}"
            | "${EXCLUDE_FROM_SIM}"
    )
}

#[derive(Clone)]
struct BomRef<'a> {
    sheet_path: &'a LoadedSheetPath,
    symbol: &'a Symbol,
    /// SCH_REFERENCE::GetRef() — reference prefix without the number.
    ref_prefix: String,
    /// SCH_REFERENCE::m_numRef (< 0 when unannotated).
    num_ref: i64,
    /// SCH_REFERENCE::m_numRefStr — original numeric string, empty when unannotated.
    num_ref_str: String,
    multi_unit: bool,
}

impl BomRef<'_> {
    fn ref_number(&self) -> &str {
        if self.num_ref < 0 {
            "?"
        } else {
            &self.num_ref_str
        }
    }

    fn full_ref_key(&self) -> String {
        format!("{}{}", self.ref_prefix, self.ref_number())
    }

    fn full_ref(&self) -> String {
        // SCH_REFERENCE::GetFullRef() appends the unit sub-reference for
        // multi-unit parts; the unit suffix follows project subpart settings,
        // which the loader already applies to occurrence references. The
        // stored reference text from the loader is used as the base instead.
        self.full_ref_key()
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum BomFlag {
    Dnp,
    ExcludedFromBom,
    ExcludedFromBoard,
    ExcludedFromSim,
}

fn symbol_flag_for_variant(
    project: &SchematicProject,
    symbol: &Symbol,
    sheet_path: &LoadedSheetPath,
    flag: BomFlag,
) -> bool {
    let base = symbol
        .occurrence_base
        .as_ref()
        .map(|base| (base.dnp, base.in_bom, base.on_board, base.excluded_from_sim))
        .unwrap_or((symbol.dnp, symbol.in_bom, symbol.on_board, symbol.excluded_from_sim));

    let pick = |dnp: bool, in_bom: bool, on_board: bool, excluded_from_sim: bool| match flag {
        BomFlag::Dnp => dnp,
        BomFlag::ExcludedFromBom => !in_bom,
        BomFlag::ExcludedFromBoard => !on_board,
        BomFlag::ExcludedFromSim => excluded_from_sim,
    };

    let own_flag = if let Some(variant_name) = project.current_variant() {
        if let Some(variant) = symbol
            .instances
            .iter()
            .find(|instance| instance.path == sheet_path.instance_path)
            .and_then(|instance| instance.variants.get(variant_name))
        {
            pick(
                variant.dnp,
                variant.in_bom,
                variant.on_board,
                variant.excluded_from_sim,
            )
        } else {
            pick(base.0, base.1, base.2, base.3)
        }
    } else {
        pick(base.0, base.1, base.2, base.3)
    };

    // upstream: SCH_ITEM::ResolveExcludedFromBOM/Board/Sim/DNP also
    //   consults rule areas in the item's rule-area cache
    own_flag
        || {
            let schematic = project.schematic(&sheet_path.schematic_path);
            let item_index = schematic.and_then(|schematic| {
                symbol
                    .uuid
                    .as_deref()
                    .and_then(|uuid| project.symbol_item_index_for_uuid(schematic, uuid))
            });
            match (schematic, item_index) {
                (Some(schematic), Some(item_index)) => {
                    crate::connectivity::reduced_symbol_in_excluded_rule_area(
                        schematic,
                        sheet_path,
                        item_index,
                        match flag {
                            BomFlag::Dnp => {
                                crate::connectivity::ReducedRuleAreaExcludeFlag::Dnp
                            }
                            BomFlag::ExcludedFromBom => {
                                crate::connectivity::ReducedRuleAreaExcludeFlag::Bom
                            }
                            BomFlag::ExcludedFromBoard => {
                                crate::connectivity::ReducedRuleAreaExcludeFlag::Board
                            }
                            BomFlag::ExcludedFromSim => {
                                crate::connectivity::ReducedRuleAreaExcludeFlag::Sim
                            }
                        },
                    )
                }
                _ => false,
            }
        }
}

// upstream: SCH_REFERENCE::Split() in eeschema/sch_reference_list.cpp
// parity_status: partial
// local_kind: upstream-native
// divergence: operates on the already-resolved reference text; upstream splits the
//   live GetRef() string, which the loader resolver approximates
// local_only_reason: none
// replaced_by: none
// remove_when: none
fn split_reference(text: &str) -> (String, i64, String) {
    let mut chars: Vec<char> = text.chars().collect();

    if chars.last() == Some(&'?') {
        chars.pop();
        return (chars.into_iter().collect(), -1, String::new());
    }

    if chars.last().is_none_or(|c| !c.is_ascii_digit()) {
        return (text.to_string(), -1, String::new());
    }

    let mut ll = chars.len() as i64 - 1;
    while ll >= 0 {
        let c = chars[ll as usize];
        if c <= ' ' || c.is_ascii_digit() {
            ll -= 1;
        } else {
            break;
        }
    }

    let num_start = (ll + 1) as usize;
    let num_str: String = chars[num_start..].iter().collect();
    let prefix: String = chars[..num_start].iter().collect();
    let num_ref: i64 = num_str.trim().parse().unwrap_or(-1);
    (prefix, num_ref, num_str)
}

// upstream: SCH_SHEET_PATH::GetSymbols() / AppendSymbol() with
//   (aIncludePowerSymbols=false, aForceIncludeOrphanSymbols=false)
// parity_status: partial
// local_kind: upstream-native
// divergence: walks reduced loaded sheet paths in exporter order and resolved
//   occurrence references instead of live SCH_SHEET_PATH objects; pseudo-symbol
//   skip and null-lib-ref skip follow AppendSymbol()
// local_only_reason: none
// replaced_by: none
// remove_when: none
fn collect_bom_refs<'a>(project: &'a SchematicProject) -> Vec<BomRef<'a>> {
    let mut refs = Vec::new();
    for sheet_path in crate::netlist::exporter_sheet_paths(project) {
        let Some(schematic) = project.schematic(&sheet_path.schematic_path) else {
            continue;
        };

        let symbol_order = project.cached_symbol_iteration_order(schematic);
        for item_index in symbol_order.iter().copied() {
            let SchItem::Symbol(symbol) = &schematic.screen.items[item_index] else {
                continue;
            };

            // AppendSymbol(): skip when the library symbol reference is null.
            if symbol.lib_symbol.is_none() {
                continue;
            }

            let Some(reference) =
                project.resolved_symbol_property_value(sheet_path, symbol, "Reference")
            else {
                continue;
            };

            // AppendSymbol(): skip pseudo-symbols (reference starting with '#').
            if reference.starts_with('#') {
                continue;
            }

            let (ref_prefix, num_ref, num_ref_str) = split_reference(&reference);
            let multi_unit = symbol
                .lib_symbol
                .as_ref()
                .is_some_and(|lib_symbol| lib_symbol.units.len() > 1);

            refs.push(BomRef {
                sheet_path,
                symbol,
                ref_prefix,
                num_ref,
                num_ref_str,
                multi_unit,
            });
        }
    }

    refs
}


// upstream: SCH_SYMBOL::ResolveTextVar() attribute tokens (${DNP} and friends),
//   reached through FIELDS_EDITOR_GRID_DATA_MODEL::getFieldShownText()
// parity_status: partial
// local_kind: upstream-native
// divergence: sheet-path-level flags are not consulted
// local_only_reason: none
// replaced_by: none
// remove_when: none
fn attribute_shown_text(
    project: &SchematicProject,
    bom_ref: &BomRef<'_>,
    field_name: &str,
) -> String {
    let flag = match field_name {
        "${DNP}" => BomFlag::Dnp,
        "${EXCLUDE_FROM_BOM}" => BomFlag::ExcludedFromBom,
        "${EXCLUDE_FROM_BOARD}" => BomFlag::ExcludedFromBoard,
        "${EXCLUDE_FROM_SIM}" => BomFlag::ExcludedFromSim,
        _ => return String::new(),
    };
    if symbol_flag_for_variant(project, bom_ref.symbol, bom_ref.sheet_path, flag) {
        match flag {
            BomFlag::Dnp => "DNP".to_string(),
            BomFlag::ExcludedFromBom => "Excluded from BOM".to_string(),
            BomFlag::ExcludedFromBoard => "Excluded from board".to_string(),
            BomFlag::ExcludedFromSim => "Excluded from simulation".to_string(),
        }
    } else {
        String::new()
    }
}

// upstream: FIELDS_EDITOR_GRID_DATA_MODEL::updateDataStoreSymbolField() stored-value
//   branch (field present, non-private) plus GetValue() variable expansion
// parity_status: partial
// local_kind: upstream-native
// divergence: variable expansion goes through the loader symbol-context chain
//   (field loop, SCH_SYMBOL special tokens, pin functions with the project graph);
//   OP(...) operating-point tokens remain unexpanded
// local_only_reason: none
// replaced_by: none
// remove_when: symbol text resolution gains the full ResolveTextVar stack
fn field_present_and_value(
    project: &SchematicProject,
    bom_ref: &BomRef<'_>,
    field_name: &str,
) -> Option<String> {
    let state = project
        .cached_resolved_symbol_text_state(bom_ref.symbol, &bom_ref.sheet_path.instance_path);
    let present = state.properties.iter().any(|property| {
        crate::loader::property_matches_upper_name(property, field_name)
    });

    if !present {
        return None;
    }

    crate::loader::resolved_symbol_text_property_value_with_state(
        &project.schematics,
        &project.sheet_paths,
        bom_ref.sheet_path,
        project.project.as_ref(),
        project.current_variant(),
        bom_ref.symbol,
        &state,
        field_name,
        Some(&project.reduced_project_net_graph(false)),
    )
}

// upstream: FIELDS_EDITOR_GRID_DATA_MODEL::GetValue( group, col, ..., resolveVars, listMixedValues )
// parity_status: partial
// local_kind: upstream-native
// divergence: stored values come from the loader shown-text resolver instead of the
//   data store; generated-token expansion beyond the attribute tokens is approximated
// local_only_reason: none
// replaced_by: none
// remove_when: none
fn group_field_value(
    project: &SchematicProject,
    refs: &[&BomRef<'_>],
    field_name: &str,
    resolve_vars: bool,
    list_mixed: bool,
) -> String {
    if field_name == "Reference" || field_name == QUANTITY_VARIABLE || field_name == ITEM_NUMBER_VARIABLE {
        unreachable!("handled by caller");
    }

    let mut mixed: BTreeSet<String> = BTreeSet::new();
    let mut field_value = String::new();

    for (index, bom_ref) in refs.iter().enumerate() {
        // updateDataStoreSymbolField() stores "" for fields a symbol does not
        // carry (every preset column is populated for every ref when added),
        // so a missing field exports as empty on the CLI path.
        let value = if is_attribute_field(field_name) {
            if resolve_vars {
                attribute_shown_text(project, bom_ref, field_name)
            } else {
                // updateDataStoreSymbolField stores getAttributeValue() ("1"/"0")
                // for attribute fields; grouping/sorting reads the store.
                let flag = match field_name {
                    "${DNP}" => BomFlag::Dnp,
                    "${EXCLUDE_FROM_BOM}" => BomFlag::ExcludedFromBom,
                    "${EXCLUDE_FROM_BOARD}" => BomFlag::ExcludedFromBoard,
                    _ => BomFlag::ExcludedFromSim,
                };
                if symbol_flag_for_variant(project, bom_ref.symbol, bom_ref.sheet_path, flag) {
                    "1".to_string()
                } else {
                    "0".to_string()
                }
            }
        } else if is_generated_field(field_name) {
            if resolve_vars {
                // getFieldShownText(): a real field with the generated name wins,
                // otherwise the token is expanded against the symbol. The local
                // resolver only knows sheet/project variables, so unknown tokens
                // expand to empty, matching ExpandTextVars' unresolved behavior
                // for tokens the symbol resolver does not claim.
                field_present_and_value(project, bom_ref, field_name).unwrap_or_default()
            } else {
                field_name.to_string()
            }
        } else {
            field_present_and_value(project, bom_ref, field_name).unwrap_or_default()
        };

        if list_mixed {
            mixed.insert(value);
        } else if index == 0 {
            field_value = value;
        } else if field_value != value {
            return INDETERMINATE_STATE.to_string();
        }
    }

    if list_mixed {
        let mut joined = String::new();
        for value in mixed {
            if value.is_empty() {
                continue;
            } else if joined.is_empty() {
                joined = value;
            } else {
                joined.push(',');
                joined.push_str(&value);
            }
        }
        joined
    } else {
        field_value
    }
}

// upstream: SCH_REFERENCE_LIST::Shorthand() in eeschema/sch_reference_list.cpp
// parity_status: same
// local_kind: upstream-native
// divergence: none
// local_only_reason: none
// replaced_by: none
// remove_when: none
fn shorthand_refs(refs: &[&BomRef<'_>], ref_delimiter: &str, ref_range_delimiter: &str) -> String {
    let mut ret = String::new();
    let mut i = 0;

    while i < refs.len() {
        let reference = &refs[i].ref_prefix;
        let num_ref = refs[i].num_ref;
        let mut range = 1usize;

        while i + range < refs.len()
            && refs[i + range].ref_prefix == *reference
            && refs[i + range].num_ref == num_ref + range as i64
        {
            range += 1;
            if range == 2 && ref_range_delimiter.is_empty() {
                break;
            }
        }

        if !ret.is_empty() {
            ret.push_str(ref_delimiter);
        }

        if range == 1 {
            ret.push_str(reference);
            ret.push_str(&refs[i].ref_number());
        } else if range == 2 || ref_range_delimiter.is_empty() {
            ret.push_str(reference);
            ret.push_str(&refs[i].ref_number());
            ret.push_str(ref_delimiter);
            ret.push_str(reference);
            ret.push_str(&refs[i + 1].ref_number());
        } else {
            ret.push_str(reference);
            ret.push_str(&refs[i].ref_number());
            ret.push_str(ref_range_delimiter);
            ret.push_str(reference);
            ret.push_str(&refs[i + range - 1].ref_number());
        }

        i += range;
    }

    ret
}

// upstream: FIELDS_EDITOR_GRID_DATA_MODEL::GetValue() reference/quantity/item-number
//   branch (deduplication plus Shorthand)
// parity_status: same
// local_kind: upstream-native
// divergence: none
// local_only_reason: none
// replaced_by: none
// remove_when: none
fn dedup_refs<'a>(refs: &[&'a BomRef<'_>]) -> Vec<&'a BomRef<'a>> {
    let mut decorated_refs: Vec<(crate::netlist::NetlistStrNumKey, &BomRef<'_>)> = refs
        .iter()
        .map(|bom_ref| {
            (
                crate::netlist::netlist_str_num_key(
                    &format!("{}{}", bom_ref.ref_prefix, bom_ref.ref_number()),
                    true,
                ),
                *bom_ref,
            )
        })
        .collect();
    decorated_refs.sort_by(|(lhs_key, _), (rhs_key, _)| lhs_key.cmp(rhs_key));
    let mut sorted: Vec<&BomRef<'_>> =
        decorated_refs.into_iter().map(|(_key, bom_ref)| bom_ref).collect();
    sorted.dedup_by(|a, b| {
        if a.num_ref < 0 {
            return false;
        }
        a.full_ref_key() == b.full_ref_key()
    });
    sorted
}

#[derive(Clone)]
struct BomRow<'a> {
    refs: Vec<&'a BomRef<'a>>,
    item_number: usize,
}

// upstream: FIELDS_EDITOR_GRID_DATA_MODEL::unitMatch() / groupMatch()
// parity_status: partial
// local_kind: upstream-native
// divergence: group value comparison uses loader-resolved values instead of the
//   data store; sheet-path flags are not consulted
// local_only_reason: none
// replaced_by: none
// remove_when: none
fn unit_match(lhs: &BomRef<'_>, rhs: &BomRef<'_>) -> bool {
    if lhs.num_ref < 0 {
        return false;
    }
    lhs.ref_prefix == rhs.ref_prefix && lhs.ref_number() == rhs.ref_number()
}

fn group_match(
    project: &SchematicProject,
    fields: &[BomField],
    lhs: &BomRef<'_>,
    rhs: &BomRef<'_>,
    // Nested by symbol identity, then instance path, then field
    // name, so cache hits borrow &str keys instead of cloning
    // the path and field strings on every comparison.
    group_value_cache: &std::cell::RefCell<
        std::collections::HashMap<
            usize,
            std::collections::HashMap<
                String,
                std::collections::HashMap<String, String>,
            >,
        >,
    >,
) -> bool {
    let ref_col = fields.iter().position(|f| f.name == "Reference");
    let Some(ref_col) = ref_col else {
        return false;
    };

    let mut matched = false;

    if fields[ref_col].group_by {
        if lhs.ref_prefix != rhs.ref_prefix {
            return false;
        }
        matched = true;
    }

    for (index, field) in fields.iter().enumerate() {
        if index == ref_col || !field.group_by {
            continue;
        }

        let group_value = |bom_ref: &BomRef<'_>| -> String {
            let symbol_key = bom_ref.symbol as *const crate::model::Symbol as usize;
            if let Some(value) = group_value_cache
                .borrow()
                .get(&symbol_key)
                .and_then(|by_path| {
                    by_path.get(bom_ref.sheet_path.instance_path.as_str())
                })
                .and_then(|by_field| by_field.get(field.name.as_str()))
            {
                return value.clone();
            }
            let value = if is_generated_field(&field.name) {
                if is_attribute_field(&field.name) {
                    attribute_shown_text(project, bom_ref, &field.name)
                } else {
                    field_present_and_value(project, bom_ref, &field.name)
                        .unwrap_or_else(|| field.name.clone())
                }
            } else {
                field_present_and_value(project, bom_ref, &field.name).unwrap_or_default()
            };
            group_value_cache
                .borrow_mut()
                .entry(symbol_key)
                .or_default()
                .entry(bom_ref.sheet_path.instance_path.clone())
                .or_default()
                .insert(field.name.clone(), value.clone());
            value
        };

        if group_value(lhs) != group_value(rhs) {
            return false;
        }
        matched = true;
    }

    matched
}

// upstream: FIELDS_EDITOR_GRID_DATA_MODEL::RebuildRows() (CLI scope = whole hierarchy,
//   filter/exclude branches) followed by Sort()
// parity_status: partial
// local_kind: upstream-native
// divergence: filter uses a case-insensitive substring/wildcard approximation of
//   EDA_COMBINED_MATCHER; sheet-path DNP/excluded flags are not consulted
// local_only_reason: none
// replaced_by: none
// remove_when: none
fn rebuild_rows<'a>(
    project: &SchematicProject,
    refs: &'a [BomRef<'a>],
    preset: &BomPreset,
) -> Vec<BomRow<'a>> {
    let mut rows: Vec<BomRow<'a>> = Vec::new();
    let group_value_cache = std::cell::RefCell::new(
        std::collections::HashMap::<
            usize,
            std::collections::HashMap<String, std::collections::HashMap<String, String>>,
        >::new(),
    );
    let filter_lower = preset.filter.to_lowercase();

    for bom_ref in refs {
        if !preset.filter.is_empty() && !wildcard_contains(&bom_ref.full_ref().to_lowercase(), &filter_lower) {
            continue;
        }

        if preset.exclude_dnp
            && symbol_flag_for_variant(project, bom_ref.symbol, bom_ref.sheet_path, BomFlag::Dnp)
        {
            continue;
        }

        if !preset.include_excluded_from_bom
            && symbol_flag_for_variant(
                project,
                bom_ref.symbol,
                bom_ref.sheet_path,
                BomFlag::ExcludedFromBom,
            )
        {
            continue;
        }

        if !preset.group_symbols && !bom_ref.multi_unit {
            rows.push(BomRow {
                refs: vec![bom_ref],
                item_number: 0,
            });
            continue;
        }

        let mut matched = false;
        for row in rows.iter_mut() {
            let row_ref = row.refs[0];
            if unit_match(bom_ref, row_ref) {
                row.refs.push(bom_ref);
                matched = true;
                break;
            } else if preset.group_symbols
                && group_match(project, &preset.fields, bom_ref, row_ref, &group_value_cache)
            {
                row.refs.push(bom_ref);
                matched = true;
                break;
            }
        }

        if !matched {
            rows.push(BomRow {
                refs: vec![bom_ref],
                item_number: 0,
            });
        }
    }

    sort_rows(project, &mut rows, preset);
    rows
}

// upstream: libc++ __introsort (pdqsort-based std::sort in __algorithm/sort.h)
// divergence: the sort below is a faithful port of the branching
//   __introsort (verified permutation-identical to system libc++
//   std::sort on tagged random inputs and against KiCad's built-in
//   instantiation by disassembly); rows are built in EE_RTREE symbol
//   traversal order per sheet occurrence. The earlier
//   `--sort-field Value` divergence inside comparator-equivalence
//   classes (e.g. "22uF" vs "22uH") on video traced to the screen
//   R-tree pass model (one applied pass per sheet-path occurrence,
//   `UpdateAllScreenReferences`), not the sort: with that corrected,
//   video BOM output is byte-identical to native.
//   The depth-zero heap-sort fallback is approximated with a stable sort
//   (unreachable for realistic row counts at depth 2*log2(n)).
// local_only_reason: none
// replaced_by: none
// remove_when: none
pub(crate) fn libcpp_sort<T: Clone, F: FnMut(&T, &T) -> bool>(values: &mut [T], comp: &mut F) {
    fn sort3<T: Clone, F: FnMut(&T, &T) -> bool>(v: &mut [T], x: usize, y: usize, z: usize, c: &mut F) {
        if !c(&v[y].clone(), &v[x].clone()) {
            if !c(&v[z].clone(), &v[y].clone()) {
                return;
            }
            v.swap(y, z);
            if c(&v[y].clone(), &v[x].clone()) {
                v.swap(x, y);
            }
            return;
        }
        if c(&v[z].clone(), &v[y].clone()) {
            v.swap(x, z);
            return;
        }
        v.swap(x, y);
        if c(&v[z].clone(), &v[y].clone()) {
            v.swap(y, z);
        }
    }
    fn sort4<T: Clone, F: FnMut(&T, &T) -> bool>(
        v: &mut [T],
        x1: usize,
        x2: usize,
        x3: usize,
        x4: usize,
        c: &mut F,
    ) {
        sort3(v, x1, x2, x3, c);
        if c(&v[x4].clone(), &v[x3].clone()) {
            v.swap(x3, x4);
            if c(&v[x3].clone(), &v[x2].clone()) {
                v.swap(x2, x3);
                if c(&v[x2].clone(), &v[x1].clone()) {
                    v.swap(x1, x2);
                }
            }
        }
    }
    fn sort5<T: Clone, F: FnMut(&T, &T) -> bool>(
        v: &mut [T],
        x1: usize,
        x2: usize,
        x3: usize,
        x4: usize,
        x5: usize,
        c: &mut F,
    ) {
        sort4(v, x1, x2, x3, x4, c);
        if c(&v[x5].clone(), &v[x4].clone()) {
            v.swap(x4, x5);
            if c(&v[x4].clone(), &v[x3].clone()) {
                v.swap(x3, x4);
                if c(&v[x3].clone(), &v[x2].clone()) {
                    v.swap(x2, x3);
                    if c(&v[x2].clone(), &v[x1].clone()) {
                        v.swap(x1, x2);
                    }
                }
            }
        }
    }
    fn insertion_shift<T: Clone, F: FnMut(&T, &T) -> bool>(
        v: &mut [T],
        first: i64,
        i: usize,
        c: &mut F,
    ) {
        let mut j = i as i64;
        while j > first && c(&v[j as usize].clone(), &v[(j - 1) as usize].clone()) {
            v.swap(j as usize, (j - 1) as usize);
            j -= 1;
        }
    }
    fn insertion_sort<T: Clone, F: FnMut(&T, &T) -> bool>(
        v: &mut [T],
        first: i64,
        last: i64,
        c: &mut F,
    ) {
        if first == last {
            return;
        }
        for i in (first + 1)..last {
            insertion_shift(v, first, i as usize, c);
        }
    }
    fn insertion_sort_unguarded<T: Clone, F: FnMut(&T, &T) -> bool>(
        v: &mut [T],
        first: i64,
        last: i64,
        c: &mut F,
    ) {
        if first == last {
            return;
        }
        for i in (first + 1)..last {
            // Invariant: v[first-1] <= every element in range (left
            // neighbor is the previous partition pivot or sorted prefix),
            // so the shift stops at or after first.
            insertion_shift(v, first - 1, i as usize, c);
        }
    }
    fn insertion_sort_incomplete<T: Clone, F: FnMut(&T, &T) -> bool>(
        v: &mut [T],
        first_: i64,
        last_: i64,
        c: &mut F,
    ) -> bool {
        let len = last_ - first_;
        match len {
            0 | 1 => return true,
            2 => {
                if c(&v[(last_ - 1) as usize].clone(), &v[first_ as usize].clone()) {
                    v.swap(first_ as usize, (last_ - 1) as usize);
                }
                return true;
            }
            3 => {
                sort3(v, first_ as usize, (first_ + 1) as usize, (last_ - 1) as usize, c);
                return true;
            }
            4 => {
                sort4(
                    v,
                    first_ as usize,
                    (first_ + 1) as usize,
                    (first_ + 2) as usize,
                    (last_ - 1) as usize,
                    c,
                );
                return true;
            }
            5 => {
                sort5(
                    v,
                    first_ as usize,
                    (first_ + 1) as usize,
                    (first_ + 2) as usize,
                    (first_ + 3) as usize,
                    (last_ - 1) as usize,
                    c,
                );
                return true;
            }
            _ => {}
        }
        let mut j = first_ + 2;
        sort3(v, first_ as usize, (first_ + 1) as usize, j as usize, c);
        const LIMIT: usize = 8;
        let mut count = 0usize;
        let mut i = j + 1;
        while i != last_ {
            if c(&v[i as usize].clone(), &v[j as usize].clone()) {
                insertion_shift(v, first_, i as usize, c);
                count += 1;
                if count == LIMIT {
                    return i + 1 == last_;
                }
            }
            j = i;
            i += 1;
        }
        true
    }
    fn partition_with_equals_on_right<T: Clone, F: FnMut(&T, &T) -> bool>(
        v: &mut [T],
        first_: i64,
        last_: i64,
        c: &mut F,
    ) -> (i64, bool) {
        let begin = first_;
        let mut first = first_;
        let mut last = last_;
        let pivot = v[first as usize].clone();
        loop {
            first += 1;
            if !c(&v[first as usize].clone(), &pivot) {
                break;
            }
        }
        if begin == first - 1 {
            while first < last {
                last -= 1;
                if c(&v[last as usize].clone(), &pivot) {
                    break;
                }
            }
        } else {
            loop {
                last -= 1;
                if c(&v[last as usize].clone(), &pivot) {
                    break;
                }
            }
        }
        let mut already_partitioned = first >= last;
        while first < last {
            v.swap(first as usize, last as usize);
            loop {
                first += 1;
                if !c(&v[first as usize].clone(), &pivot) {
                    break;
                }
            }
            loop {
                last -= 1;
                if c(&v[last as usize].clone(), &pivot) {
                    break;
                }
            }
        }
        let pivot_pos = first - 1;
        if begin != pivot_pos {
            v[begin as usize] = v[pivot_pos as usize].clone();
        }
        v[pivot_pos as usize] = pivot;
        (pivot_pos, already_partitioned)
    }
    fn partition_with_equals_on_left<T: Clone, F: FnMut(&T, &T) -> bool>(
        v: &mut [T],
        first_: i64,
        last_: i64,
        c: &mut F,
    ) -> i64 {
        let begin = first_;
        let mut first = first_;
        let mut last = last_;
        let pivot = v[first as usize].clone();
        if c(&pivot, &v[(last - 1) as usize].clone()) {
            loop {
                first += 1;
                if c(&pivot, &v[first as usize].clone()) {
                    break;
                }
            }
        } else {
            while {
                first += 1;
                first < last && !c(&pivot, &v[first as usize].clone())
            } {}
        }
        if first < last {
            loop {
                last -= 1;
                if !c(&pivot, &v[last as usize].clone()) {
                    break;
                }
            }
        }
        while first < last {
            v.swap(first as usize, last as usize);
            loop {
                first += 1;
                if c(&pivot, &v[first as usize].clone()) {
                    break;
                }
            }
            loop {
                last -= 1;
                if !c(&pivot, &v[last as usize].clone()) {
                    break;
                }
            }
        }
        let pivot_pos = first - 1;
        if begin != pivot_pos {
            v[begin as usize] = v[pivot_pos as usize].clone();
        }
        v[pivot_pos as usize] = pivot;
        first
    }
    fn introsort<T: Clone, F: FnMut(&T, &T) -> bool>(
        v: &mut [T],
        mut first: i64,
        mut last: i64,
        comp: &mut F,
        mut depth: i64,
        mut leftmost: bool,
    ) {
        const LIMIT: i64 = 24;
        const NINTHER_THRESHOLD: i64 = 128;
        loop {
            let len = last - first;
            match len {
                0 | 1 => return,
                2 => {
                    last -= 1;
                    if comp(&v[last as usize].clone(), &v[first as usize].clone()) {
                        v.swap(first as usize, last as usize);
                    }
                    return;
                }
                3 => {
                    sort3(
                        v,
                        first as usize,
                        (first + 1) as usize,
                        (last - 1) as usize,
                        comp,
                    );
                    return;
                }
                4 => {
                    sort4(
                        v,
                        first as usize,
                        (first + 1) as usize,
                        (first + 2) as usize,
                        (last - 1) as usize,
                        comp,
                    );
                    return;
                }
                5 => {
                    sort5(
                        v,
                        first as usize,
                        (first + 1) as usize,
                        (first + 2) as usize,
                        (first + 3) as usize,
                        (last - 1) as usize,
                        comp,
                    );
                    return;
                }
                _ => {}
            }
            if len < LIMIT {
                if leftmost {
                    insertion_sort(v, first, last, comp);
                } else {
                    insertion_sort_unguarded(v, first, last, comp);
                }
                return;
            }
            if depth == 0 {
                // libc++ falls back to heapsort here; unreachable for
                // realistic sizes at depth 2*log2(n). Stable sort keeps
                // the range ordered regardless.
                v[first as usize..last as usize]
                    .sort_by(|a, b| match (comp(a, b), comp(b, a)) {
                        (true, false) => std::cmp::Ordering::Less,
                        (false, true) => std::cmp::Ordering::Greater,
                        _ => std::cmp::Ordering::Equal,
                    });
                return;
            }
            depth -= 1;
            let half_len = len / 2;
            if len > NINTHER_THRESHOLD {
                sort3(v, first as usize, (first + half_len) as usize, (last - 1) as usize, comp);
                sort3(
                    v,
                    (first + 1) as usize,
                    (first + half_len - 1) as usize,
                    (last - 2) as usize,
                    comp,
                );
                sort3(
                    v,
                    (first + 2) as usize,
                    (first + half_len + 1) as usize,
                    (last - 3) as usize,
                    comp,
                );
                sort3(
                    v,
                    (first + half_len - 1) as usize,
                    (first + half_len) as usize,
                    (first + half_len + 1) as usize,
                    comp,
                );
                v.swap(first as usize, (first + half_len) as usize);
            } else {
                sort3(
                    v,
                    (first + half_len) as usize,
                    first as usize,
                    (last - 1) as usize,
                    comp,
                );
            }
            if !leftmost && !comp(&v[(first - 1) as usize].clone(), &v[first as usize].clone()) {
                first = partition_with_equals_on_left(v, first, last, comp);
                continue;
            }
            let (pivot_pos, already_partitioned) =
                partition_with_equals_on_right(v, first, last, comp);
            if already_partitioned {
                let fs = insertion_sort_incomplete(v, first, pivot_pos, comp);
                if insertion_sort_incomplete(v, pivot_pos + 1, last, comp) {
                    if fs {
                        return;
                    }
                    last = pivot_pos;
                    continue;
                } else if fs {
                    first = pivot_pos + 1;
                    continue;
                }
            }
            introsort(v, first, pivot_pos, comp, depth, leftmost);
            leftmost = false;
            first = pivot_pos + 1;
        }
    }

    let n = values.len() as i64;
    if n < 2 {
        return;
    }
    let depth = 2 * (63 - (n as u64).leading_zeros() as i64);
    introsort(values, 0, n, comp, depth, true);
}

// upstream: FIELDS_EDITOR_GRID_DATA_MODEL::Sort() + cmp()
// parity_status: partial
// local_kind: upstream-native
// divergence: sort-column values use the non-export GetValue() branch (first-ref
//   value or INDETERMINATE_STATE); ValueStringCompare is ported in string_utils.
//   Keys equivalent under ValueStringCompare modifiers (e.g. "22uF" vs "22uH", both
//   22e-6) are ordered upstream only by implementation-defined std::sort instability
//   over data-model rows built in SCH_SHEET_PATH::GetSymbols EE_RTREE traversal
//   order; `libcpp_sort` above emulates that permutation, and with the
//   occurrence-aware R-tree pass model the video `--sort-field Value`
//   output (including the 22u equivalence class) is byte-identical to
//   native.
// local_only_reason: none
// replaced_by: none
// remove_when: none
fn sort_rows<'a>(project: &SchematicProject, rows: &mut [BomRow<'a>], preset: &BomPreset) {
    for row in rows.iter_mut() {
        let mut decorated_refs: Vec<(crate::netlist::NetlistStrNumKey, &BomRef<'_>)> = row
            .refs
            .iter()
            .map(|bom_ref| {
                (
                    crate::netlist::netlist_str_num_key(&bom_ref.full_ref_key(), true),
                    *bom_ref,
                )
            })
            .collect();
        decorated_refs.sort_by(|(lhs_key, _), (rhs_key, _)| lhs_key.cmp(rhs_key));
        row.refs = decorated_refs.into_iter().map(|(_key, bom_ref)| bom_ref).collect();
    }

    let sort_field = if preset.fields.iter().any(|f| f.name == preset.sort_field) {
        preset.sort_field.clone()
    } else {
        "Reference".to_string()
    };
    let ascending = preset.sort_asc;

    let sort_value = |row: &BomRow<'a>| -> String {
        if sort_field == "Reference" {
            shorthand_refs(&dedup_refs(&row.refs), ", ", "-")
        } else if sort_field == QUANTITY_VARIABLE {
            dedup_refs(&row.refs).len().to_string()
        } else if sort_field == ITEM_NUMBER_VARIABLE {
            row.item_number.to_string()
        } else {
            group_field_value(project, &row.refs, &sort_field, false, false)
        }
    };

    // Decorate rows with their sort values once (the comparator below
    // is a pure function of these), instead of recomputing and
    // re-trimming sort values on every comparison.
    let mut decorated_rows: Vec<(String, String, BomRow<'a>)> = rows
        .iter()
        .cloned()
        .map(|row| {
            (
                sort_value(&row).trim().to_string(),
                row.refs[0].full_ref_key(),
                row,
            )
        })
        .collect();

    // upstream: std::sort (libc++ __introsort) over rows in
    // SCH_SHEET_PATH::GetSymbols EE_RTREE traversal order (collect_bom_refs
    // already follows symbol_iteration_order); emulate the build's sort
    // permutation exactly, including inside comparator-equivalence classes.
    let mut bom_less = |lhs: &(String, String, BomRow<'a>), rhs: &(String, String, BomRow<'a>)| -> bool {
        let lhs_value = &lhs.0;
        let rhs_value = &rhs.0;
        let ordering = if lhs_value == rhs_value || sort_field == "Reference" {
            crate::netlist::str_num_cmp(&lhs.1, &rhs.1, true)
        } else {
            value_string_compare(lhs_value, rhs_value)
        };
        if ascending {
            ordering == std::cmp::Ordering::Less
        } else {
            ordering == std::cmp::Ordering::Greater
        }
    };
    libcpp_sort(&mut decorated_rows, &mut bom_less);
    for (dst, (_value, _ref_key, src)) in rows.iter_mut().zip(decorated_rows) {
        *dst = src;
    }

    for (index, row) in rows.iter_mut().enumerate() {
        row.item_number = index + 1;
    }
}

// upstream: EDA_COMBINED_MATCHER::Find() approximation for the BOM filter string
// parity_status: partial
// local_kind: local-only-transitional
// divergence: only '*'/'?' glob wildcards over a case-insensitive substring search;
//   upstream tokenizes on whitespace and case-folds with locale rules
// local_only_reason: the filter is empty in the default CLI preset
// replaced_by: EDA_COMBINED_MATCHER port
// remove_when: the matcher is ported for its other consumers
fn wildcard_contains(haystack: &str, pattern: &str) -> bool {
    if !pattern.contains(['*', '?']) {
        return haystack.contains(pattern);
    }

    fn glob_match(text: &[char], pattern: &[char]) -> bool {
        let (mut t, mut p) = (0usize, 0usize);
        let (mut star, mut retry) = (usize::MAX, 0usize);
        while t < text.len() {
            if p < pattern.len() && (pattern[p] == '?' || pattern[p] == text[t]) {
                p += 1;
                t += 1;
            } else if p < pattern.len() && pattern[p] == '*' {
                star = p;
                retry = t;
                p += 1;
            } else if star != usize::MAX {
                p = star + 1;
                retry += 1;
                t = retry;
            } else {
                return false;
            }
        }
        while p < pattern.len() && pattern[p] == '*' {
            p += 1;
        }
        p == pattern.len()
    }

    // Substring search: try the glob at every offset.
    let chars: Vec<char> = haystack.chars().collect();
    let pattern: Vec<char> = pattern.chars().collect();
    (0..=chars.len()).any(|start| glob_match(&chars[start..], &pattern))
}

// upstream: EESCHEMA_JOBS_HANDLER::JobExportBom() preset construction (no-preset branch)
//   plus FIELDS_EDITOR_GRID_DATA_MODEL::Export()
// parity_status: partial
// local_kind: upstream-native
// divergence: schematic-settings presets and template field names are not loaded;
//   __-prefixed field hiding and the wildcard label-index quirk are reproduced
// local_only_reason: none
// replaced_by: none
// remove_when: none
pub fn render_bom(
    project: &SchematicProject,
    preset: &BomPreset,
    format: &BomFormat,
) -> String {
    let refs = collect_bom_refs(project);
    let rows = rebuild_rows(project, &refs, preset);

    let shown_fields: Vec<&BomField> = preset.fields.iter().filter(|f| f.show).collect();
    if shown_fields.is_empty() {
        return String::new();
    }
    let last_index = shown_fields.len() - 1;

    let format_field = |field: &str, last: bool| -> String {
        let mut field = field.to_string();
        if !format.keep_line_breaks {
            field = field.replace(['\r', '\n'], "");
        }
        if !format.keep_tabs {
            field = field.replace('\t', "");
        }
        if !format.string_delimiter.is_empty() {
            field = field.replace(
                &format.string_delimiter,
                &format.string_delimiter.repeat(2),
            );
        }
        let mut out = format!(
            "{}{}{}",
            format.string_delimiter, field, format.string_delimiter
        );
        out.push_str(if last { "\n" } else { &format.field_delimiter });
        out
    };

    let mut out = String::new();
    for (index, field) in shown_fields.iter().enumerate() {
        out.push_str(&format_field(&field.label, index == last_index));
    }

    for row in &rows {
        for (index, field) in shown_fields.iter().enumerate() {
            let value = export_value(project, row, field, format);
            out.push_str(&format_field(&value, index == last_index));
        }
    }

    out
}

fn export_value(
    project: &SchematicProject,
    row: &BomRow<'_>,
    field: &BomField,
    format: &BomFormat,
) -> String {
    if field.name == "Reference" {
        shorthand_refs(
            &dedup_refs(&row.refs),
            &format.ref_delimiter,
            &format.ref_range_delimiter,
        )
    } else if field.name == QUANTITY_VARIABLE {
        dedup_refs(&row.refs).len().to_string()
    } else if field.name == ITEM_NUMBER_VARIABLE {
        row.item_number.to_string()
    } else {
        group_field_value(project, &row.refs, &field.name, true, true)
    }
}

// upstream: EESCHEMA_JOBS_HANDLER::JobExportBom() no-preset BOM_FIELD construction
// parity_status: partial
// local_kind: upstream-native
// divergence: the data-model column list used by the "*" wildcard is synthesized
//   from mandatory/generated/attribute/user fields in JobExportBom AddColumn order;
//   template field names from schematic settings are not loaded
// local_only_reason: none
// replaced_by: none
// remove_when: schematic settings own template field names
pub fn build_cli_preset(
    project: &SchematicProject,
    fields_ordered: &[String],
    fields_labels: &[String],
    fields_group_by: &[String],
    sort_field: &str,
    sort_asc: bool,
    filter: &str,
    exclude_dnp: bool,
) -> BomPreset {
    let normalize = |name: &str| -> String {
        if name.is_empty() {
            return String::new();
        }
        if is_generated_field(name) {
            return name.to_string();
        }
        let wrapped = format!("${{{name}}}");
        if is_generated_field(&wrapped)
            && bom_model_field_names(project).contains(&wrapped)
        {
            return wrapped;
        }
        name.to_string()
    };

    let mut fields: Vec<BomField> = Vec::new();
    let mut i = 0usize;

    for raw in fields_ordered {
        let name = normalize(raw);

        if name.is_empty() {
            i += 1;
            continue;
        }

        if name == "*" {
            for model_field in bom_model_field_names(project) {
                if fields.iter().any(|f| f.name == model_field) {
                    continue;
                }
                if fields_ordered.iter().any(|f| normalize(f) == model_field) {
                    continue;
                }
                fields.push(BomField {
                    name: model_field.clone(),
                    label: model_field,
                    show: true,
                    group_by: false,
                });
            }
            continue;
        }

        let (show, field_name) = if let Some(stripped) = name.strip_prefix("__") {
            (false, stripped.to_string())
        } else {
            (true, name.clone())
        };
        let group_by = fields_group_by.iter().any(|g| g == &field_name || g == raw.as_str());
        let label = if i < fields_labels.len() && !fields_labels[i].is_empty() {
            fields_labels[i].clone()
        } else if is_generated_field(&field_name) {
            generated_field_display_name(&field_name)
        } else {
            field_name.clone()
        };

        fields.push(BomField {
            name: field_name,
            label,
            show,
            group_by,
        });
        i += 1;
    }

    BomPreset {
        name: String::new(),
        fields,
        sort_field: normalize(sort_field),
        sort_asc,
        filter: filter.to_string(),
        group_symbols: true,
        exclude_dnp,
        include_excluded_from_bom: false,
    }
}

// upstream: JobExportBom() AddColumn sequence (mandatory, generated, attributes,
//   user fields) used by the "*" wildcard and normalizeFieldName existence checks
// parity_status: partial
// local_kind: upstream-native
// divergence: template field names from schematic settings are not included
// local_only_reason: none
// replaced_by: none
// remove_when: none
fn bom_model_field_names(project: &SchematicProject) -> Vec<String> {
    let mut names: Vec<String> = vec![
        "Reference".to_string(),
        "Value".to_string(),
        "Footprint".to_string(),
        "Datasheet".to_string(),
        "Description".to_string(),
        QUANTITY_VARIABLE.to_string(),
        ITEM_NUMBER_VARIABLE.to_string(),
        "${DNP}".to_string(),
        "${EXCLUDE_FROM_BOM}".to_string(),
        "${EXCLUDE_FROM_BOARD}".to_string(),
        "${EXCLUDE_FROM_SIM}".to_string(),
    ];

    let mut user_fields: BTreeSet<String> = BTreeSet::new();
    for bom_ref in collect_bom_refs(project) {
        let state = crate::loader::resolved_symbol_text_state(
            bom_ref.symbol,
            &bom_ref.sheet_path.instance_path,
            project.current_variant(),
        );
        for property in &state.properties {
            if property.kind.is_mandatory() {
                continue;
            }
            user_fields.insert(property.key.clone());
        }
    }
    names.extend(user_fields);

    // upstream: JobExportBom template-field AddColumn pass (names not already
    //   present as user fields; AddColumn dedups against every earlier column);
    //   the settings carrier already contains the resolved project+global list
    //   (SCHEMATIC_SETTINGS loader merge in loader.rs)
    // parity_status: partial
    // local_kind: upstream-native
    // divergence: template visible/url flags are not carried locally; BOM column
    //   presence does not read them upstream either
    // local_only_reason: none
    // replaced_by: none
    // remove_when: none
    let template_names = project
        .project
        .as_ref()
        .map(|settings| settings.schematic.template_field_names.clone())
        .filter(|names| !names.is_empty())
        .or_else(|| {
            project
                .project_local_settings
                .as_ref()
                .map(|settings| settings.schematic.template_field_names.clone())
        })
        .unwrap_or_default();
    for name in template_names {
        if !names.contains(&name) {
            names.push(name);
        }
    }

    names
}

#[cfg(test)]
mod libcpp_sort_tests {
    use super::libcpp_sort;

    #[test]
    fn libcpp_sort_orders_random_inputs() {
        let mut seed = 0x12345678u64;
        let mut next = || {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            seed
        };
        for n in [0usize, 1, 2, 3, 4, 5, 6, 23, 24, 25, 100, 127, 128, 129, 190, 300] {
            for _trial in 0..20 {
                let mut v: Vec<u64> = (0..n).map(|_| next() % 50).collect();
                let original = v.clone();
                libcpp_sort(&mut v, &mut |a, b| a < b);
                let mut expected = original.clone();
                expected.sort_unstable();
                assert_eq!(v, expected, "n={n}");
            }
            let mut v: Vec<u64> = (0..n as u64).collect();
            libcpp_sort(&mut v, &mut |a, b| a < b);
            assert!(v.windows(2).all(|w| w[0] <= w[1]), "sorted n={n}");
            let mut v: Vec<u64> = (0..n as u64).rev().collect();
            libcpp_sort(&mut v, &mut |a, b| a < b);
            assert!(v.windows(2).all(|w| w[0] <= w[1]), "reversed n={n}");
            let mut v = vec![7u64; n];
            libcpp_sort(&mut v, &mut |a, b| a < b);
            assert!(v.iter().all(|x| *x == 7), "equal n={n}");
        }
    }
}
