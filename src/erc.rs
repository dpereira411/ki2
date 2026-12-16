use crate::connectivity::{
    collect_reduced_project_net_map, point_key, reduced_project_bus_entry_conflicts,
    reduced_project_bus_to_bus_conflicts, reduced_project_bus_to_net_conflicts,
    reduced_project_dangling_directive_label_links, reduced_project_dangling_wire_endpoint_events,
    reduced_project_driver_conflicts, reduced_project_floating_wire_events,
    reduced_project_hierarchical_sheet_events,
    reduced_project_label_connectivity_diagnostics, reduced_project_label_multiple_wire_events,
    reduced_project_named_label_entries, reduced_project_no_connect_events,
    reduced_project_same_local_global_label_conflicts, reduced_project_single_global_labels,
    reduced_project_symbol_pin_inventories, reduced_project_symbol_pin_net_name,
};
use crate::core::SchematicProject;
use crate::diagnostic::{Diagnostic, Severity};
use crate::loader::{
    LoadedErcSeverity, resolve_cross_reference_text_var, resolve_label_connectivity_text_var,
    resolve_label_text_token_without_connectivity, resolve_sheet_text_var, resolve_text_variables,
};
use crate::model::{LabelKind, LibSymbol, Property, PropertyKind, SchItem};
use crate::parser::load_flattened_symbol_library_symbol;
use crate::symbol_library::{
    FootprintLibraryManager, FootprintLinkError, SymbolLibraryLocation, SymbolLibraryManager,
};
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

// Upstream parity: local entrypoint for the implemented `ERC_TESTER` slice. This is not a 1:1
// KiCad ERC runner because the current tree still lacks markers, the full pin-conflict matrix,
// and full `CONNECTION_GRAPH` ownership. It exists so ERC work can proceed in upstream routine
// order against real loaded schematic state instead of ad-hoc checks, and it now runs the
// collected diagnostics back through a reduced project-owned severity resolver instead of leaving
// rule severity hard-coded at every check site. Remaining divergence is the broader unported
// `ERC_TESTER` surface beyond the reduced rules currently implemented here.
pub fn run(project: &SchematicProject) -> Vec<Diagnostic> {
    let mut diagnostics = Vec::new();
    diagnostics.extend(check_duplicate_sheet_names(project));
    diagnostics.extend(check_text_assertions(project));
    diagnostics.extend(check_unresolved_text_variables(project));
    diagnostics.extend(check_multiunit_footprints(project));
    diagnostics.extend(check_missing_netclasses(project));
    diagnostics.extend(check_missing_units(project));
    diagnostics.extend(check_label_multiple_wires(project));
    diagnostics.extend(check_four_way_junction(project));
    diagnostics.extend(check_floating_wires(project));
    diagnostics.extend(check_dangling_wire_endpoints(project));
    diagnostics.extend(check_no_connect_pins(project));
    diagnostics.extend(check_no_connect_markers(project));
    diagnostics.extend(check_label_connectivity(project));
    diagnostics.extend(check_directive_labels(project));
    diagnostics.extend(check_hierarchical_sheets(project));
    diagnostics.extend(check_bus_to_net_conflicts(project));
    diagnostics.extend(check_bus_to_bus_conflicts(project));
    diagnostics.extend(check_bus_to_bus_entry_conflicts(project));
    diagnostics.extend(check_mult_unit_pin_conflicts(project));
    diagnostics.extend(check_pin_to_pin(project));
    diagnostics.extend(check_driver_conflicts(project));
    diagnostics.extend(check_duplicate_pin_nets(project));
    diagnostics.extend(check_single_global_labels(project));
    diagnostics.extend(check_similar_labels(project));
    diagnostics.extend(check_same_local_global_label(project));
    diagnostics.extend(check_lib_symbol_issues(project));
    diagnostics.extend(check_lib_symbol_mismatches(project));
    diagnostics.extend(check_footprint_link_issues(project));
    diagnostics.extend(check_footprint_filters(project));
    diagnostics.extend(check_stacked_pin_notation(project));
    diagnostics.extend(check_ground_pins(project));
    diagnostics.extend(check_off_grid_endpoints(project));
    diagnostics.extend(check_field_name_whitespace(project));
    diagnostics.extend(check_sim_model_issues(project));
    let diagnostics = apply_marker_equivalence_filter(project, diagnostics);
    apply_configured_rule_severities(project, diagnostics)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ReducedPinType {
    Input = 0,
    Output = 1,
    Bidirectional = 2,
    TriState = 3,
    Passive = 4,
    Free = 5,
    Unspecified = 6,
    PowerIn = 7,
    PowerOut = 8,
    OpenCollector = 9,
    OpenEmitter = 10,
    NoConnect = 11,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum PinConflict {
    Ok,
    Warning,
    Error,
}

struct ReducedErcPinContext {
    at: [f64; 2],
    visible: bool,
    is_power_symbol: bool,
    path: std::path::PathBuf,
    sheet_instance_path: String,
    reference: String,
    pin_number: String,
    pin_name: Option<String>,
    symbol_uuid: Option<String>,
    pin_type: ReducedPinType,
}

// Upstream parity: reduced local helper for the modulus test inside
// `ERC_TESTER::TestOffGridEndpoints()`. This is not a 1:1 KiCad IU check because the Rust tree
// stores schematic geometry in millimeters, but it exists so the typed project connection-grid
// setting can drive the same endpoint-on-grid rule without inventing an ad hoc tolerance per call.
fn point_is_on_grid(at: [f64; 2], grid_size_mm: f64) -> bool {
    // upstream: integer IU modulus `(pos % gridSize) != 0` in
    // TestOffGridEndpoints(); float division tolerance can misclassify
    // endpoints that round onto the grid in IU.
    let grid_iu = (grid_size_mm * 10000.0).round() as i32;
    if grid_iu <= 0 {
        return true;
    }
    [at[0], at[1]].into_iter().all(|coordinate| {
        let iu = (coordinate * 10000.0).round() as i32;
        iu % grid_iu == 0
    })
}

fn parse_reduced_pin_type(electrical_type: &str) -> Option<ReducedPinType> {
    Some(match electrical_type {
        "input" => ReducedPinType::Input,
        "output" => ReducedPinType::Output,
        "bidirectional" => ReducedPinType::Bidirectional,
        "tri_state" => ReducedPinType::TriState,
        "passive" => ReducedPinType::Passive,
        "free" => ReducedPinType::Free,
        "unspecified" => ReducedPinType::Unspecified,
        "power_in" => ReducedPinType::PowerIn,
        "power_out" => ReducedPinType::PowerOut,
        "open_collector" => ReducedPinType::OpenCollector,
        "open_emitter" => ReducedPinType::OpenEmitter,
        "no_connect" => ReducedPinType::NoConnect,
        _ => return None,
    })
}

fn reduced_pin_type_weight(pin_type: ReducedPinType) -> usize {
    match pin_type {
        ReducedPinType::NoConnect => 0,
        ReducedPinType::PowerOut => 1,
        ReducedPinType::PowerIn => 2,
        ReducedPinType::Output => 3,
        ReducedPinType::Bidirectional => 4,
        ReducedPinType::TriState => 5,
        ReducedPinType::Input => 6,
        ReducedPinType::OpenEmitter => 7,
        ReducedPinType::OpenCollector => 8,
        ReducedPinType::Passive => 9,
        ReducedPinType::Unspecified => 10,
        ReducedPinType::Free => 11,
    }
}

fn reduced_pin_type_text(pin_type: ReducedPinType) -> &'static str {
    match pin_type {
        ReducedPinType::Input => "Input",
        ReducedPinType::Output => "Output",
        ReducedPinType::Bidirectional => "Bidirectional",
        ReducedPinType::TriState => "Tri-state",
        ReducedPinType::Passive => "Passive",
        ReducedPinType::Free => "Free",
        ReducedPinType::Unspecified => "Unspecified",
        ReducedPinType::PowerIn => "Power input",
        ReducedPinType::PowerOut => "Power output",
        ReducedPinType::OpenCollector => "Open collector",
        ReducedPinType::OpenEmitter => "Open emitter",
        ReducedPinType::NoConnect => "Unconnected",
    }
}

// upstream: StrNumCmp(lhs, rhs, false) in ERC_TESTER::TestPinToPin()
// parity_status: partial
// local_kind: local-only-transitional
// divergence: recognizes ASCII digit runs and leaves the upstream SCH_PIN pointer/hash fallback to
// the caller's reduced-identity tie-break
// local_only_reason: sorts the reduced pin contexts before local ERC mismatch ranking
// replaced_by: live ERC_SCH_PIN_CONTEXT sort using StrNumCmp and its SCH_PIN fallback comparator
// remove_when: pin sorting uses live pin owners and their upstream ordering
#[cfg_attr(not(test), allow(dead_code))]
fn reduced_str_num_cmp(a: &str, b: &str) -> std::cmp::Ordering {
    use std::cmp::Ordering;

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

                let a_trimmed = a_digits.trim_start_matches('0');
                let b_trimmed = b_digits.trim_start_matches('0');
                let a_normalized = if a_trimmed.is_empty() { "0" } else { a_trimmed };
                let b_normalized = if b_trimmed.is_empty() { "0" } else { b_trimmed };
                let ordering = a_normalized
                    .len()
                    .cmp(&b_normalized.len())
                    .then_with(|| a_normalized.cmp(b_normalized));

                if ordering != Ordering::Equal {
                    return ordering;
                }
            }
            (Some(a_ch), Some(b_ch)) => {
                let ordering = a_ch.cmp(&b_ch);
                a_chars.next();
                b_chars.next();

                if ordering != Ordering::Equal {
                    return ordering;
                }
            }
        }
    }
}

// Decorate-sort key form of reduced_str_num_cmp: digit runs key by
// (normalized length, normalized digits) with the run's first digit
// retained for digit-vs-non-digit char comparisons, matching the
// comparator exactly (including equal numerics with different
// leading zeros continuing the scan).
#[derive(Clone)]
enum StrNumChunk {
    Char(char),
    Num(char, String),
}

impl PartialEq for StrNumChunk {
    fn eq(&self, other: &Self) -> bool {
        match (self, other) {
            (StrNumChunk::Char(a), StrNumChunk::Char(b)) => a == b,
            (StrNumChunk::Num(_, a), StrNumChunk::Num(_, b)) => a == b,
            _ => false,
        }
    }
}

impl Eq for StrNumChunk {}

impl PartialOrd for StrNumChunk {
    fn partial_cmp(&self, other: &Self) -> Option<std::cmp::Ordering> {
        Some(self.cmp(other))
    }
}

impl Ord for StrNumChunk {
    fn cmp(&self, other: &Self) -> std::cmp::Ordering {
        match (self, other) {
            (StrNumChunk::Char(a), StrNumChunk::Char(b)) => a.cmp(b),
            (StrNumChunk::Num(_, a), StrNumChunk::Num(_, b)) => {
                a.len().cmp(&b.len()).then_with(|| a.cmp(b))
            }
            (StrNumChunk::Num(first, _), StrNumChunk::Char(b)) => first.cmp(b),
            (StrNumChunk::Char(a), StrNumChunk::Num(first, _)) => a.cmp(first),
        }
    }
}

#[derive(Clone, PartialEq, Eq, PartialOrd, Ord)]
struct StrNumKey(Vec<StrNumChunk>);

fn str_num_key(text: &str) -> StrNumKey {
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
            let trimmed = digits.trim_start_matches('0');
            let normalized = if trimmed.is_empty() { "0" } else { trimmed };
            chunks.push(StrNumChunk::Num(first, normalized.to_string()));
        } else {
            chunks.push(StrNumChunk::Char(ch));
        }
    }
    StrNumKey(chunks)
}

// Upstream parity: reduced local helper for the pin-owned context KiCad keeps on `SCH_PIN` items
// while `ERC_TESTER::TestPinToPin()` runs. This still projects from reduced graph-owned base-pin
// payload instead of live `SCH_PIN` objects, but the exercised ERC pin context now comes from the
// shared graph owner instead of re-walking loaded symbols at report time. Remaining divergence is
// the still-missing live pin object and marker attachment.
fn reduced_erc_pin_context_from_base_pin(
    base_pin: &crate::connectivity::ReducedProjectBasePin,
) -> Option<ReducedErcPinContext> {
    let pin_number = base_pin.number.clone()?;
    let electrical_type = base_pin.electrical_type.clone()?;
    let pin_type = parse_reduced_pin_type(&electrical_type)?;
    let reference = base_pin.reference.clone()?;

    Some(ReducedErcPinContext {
        at: [
            f64::from_bits(base_pin.key.at.0),
            f64::from_bits(base_pin.key.at.1),
        ],
        visible: base_pin.visible,
        is_power_symbol: base_pin.is_power_symbol,
        path: base_pin.schematic_path.clone(),
        sheet_instance_path: base_pin.key.sheet_instance_path.clone(),
        reference,
        pin_number,
        pin_name: base_pin.key.name.clone(),
        symbol_uuid: base_pin.key.symbol_uuid.clone(),
        pin_type,
    })
}

fn pin_type_index(pin_type: ReducedPinType) -> usize {
    match pin_type {
        ReducedPinType::Input => 0,
        ReducedPinType::Output => 1,
        ReducedPinType::Bidirectional => 2,
        ReducedPinType::TriState => 3,
        ReducedPinType::Passive => 4,
        ReducedPinType::Free => 5,
        ReducedPinType::Unspecified => 6,
        ReducedPinType::PowerIn => 7,
        ReducedPinType::PowerOut => 8,
        ReducedPinType::OpenCollector => 9,
        ReducedPinType::OpenEmitter => 10,
        ReducedPinType::NoConnect => 11,
    }
}

// Upstream parity: reduced local helper for the `ERC_SETTINGS::GetPinMapValue()` branch used by
// `ERC_TESTER::TestPinToPin()`. This is not a 1:1 KiCad ERC settings object because the Rust tree
// still only carries the typed companion-project `erc.pin_map` matrix slice, but it keeps pin
// conflict severity on the same project-owned override path instead of hard-coding the default
// matrix for every project. Remaining divergence is the broader ERC settings surface and KiCad's
// richer pin-mismatch ranking/marker policy.
fn configured_pin_conflict(
    project: &SchematicProject,
    lhs: ReducedPinType,
    rhs: ReducedPinType,
) -> PinConflict {
    let lhs_index = pin_type_index(lhs);
    let rhs_index = pin_type_index(rhs);

    match project
        .project
        .as_ref()
        .and_then(|settings| settings.erc_pin_map_value(lhs_index, rhs_index))
    {
        Some(0) => PinConflict::Ok,
        Some(1) => PinConflict::Warning,
        Some(2 | 3) => PinConflict::Error,
        Some(_) | None => pin_conflict(lhs, rhs),
    }
}

// Upstream parity: reduced local helper for the `ERC_SETTINGS::GetSeverity()` lookups KiCad runs
// before marker emission. This is not a 1:1 KiCad settings object because the Rust tree still
// only carries the exercised typed rule-severity slice from companion project settings, but it
// keeps severity ownership on the project-loaded ERC settings path instead of hard-coding every
// rule default at the check site. Remaining divergence is the unported broader ERC settings table.
fn configured_rule_severity(
    project: &SchematicProject,
    settings_key: &'static str,
    default: Option<Severity>,
) -> Option<Severity> {
    match project
        .project
        .as_ref()
        .and_then(|settings| settings.erc_rule_severity(settings_key))
    {
        Some(LoadedErcSeverity::Warning) => Some(Severity::Warning),
        Some(LoadedErcSeverity::Error) => Some(Severity::Error),
        Some(LoadedErcSeverity::Ignore) => None,
        None => default,
    }
}

// Upstream parity: reduced local marker severity/default-ignore post-pass for the implemented
// `ERC_TESTER` rule slice. This is not a 1:1 KiCad marker pipeline because the Rust tree still
// emits local diagnostics instead of live ERC marker objects, but it keeps exercised rule-default
// policy on one project-owned pass rather than scattering severity decisions through each check.
fn apply_configured_rule_severity(
    project: &SchematicProject,
    mut diagnostic: Diagnostic,
) -> Option<Diagnostic> {
    let severity = match diagnostic.code {
        "erc-duplicate-sheet-name" => {
            configured_rule_severity(project, "duplicate_sheet_names", Some(Severity::Error))
        }
        "erc-missing-unit" | "erc-missing-units" => {
            configured_rule_severity(project, "missing_unit", Some(Severity::Warning))
        }
        "erc-missing-input-pin" => {
            configured_rule_severity(project, "missing_input_pin", Some(Severity::Warning))
        }
        "erc-missing-bidi-pin" => {
            configured_rule_severity(project, "missing_bidi_pin", Some(Severity::Warning))
        }
        "erc-missing-power-pin" => {
            configured_rule_severity(project, "missing_power_pin", Some(Severity::Error))
        }
        "erc-undefined-netclass" => {
            configured_rule_severity(project, "undefined_netclass", Some(Severity::Error))
        }
        "erc-label-multiple-wires" => {
            configured_rule_severity(project, "label_multiple_wires", Some(Severity::Warning))
        }
        "erc-four-way-junction" => configured_rule_severity(project, "four_way_junction", None),
        "erc-nc-pin-connected" | "erc-no-connect-connected" => {
            configured_rule_severity(project, "no_connect_connected", Some(Severity::Warning))
        }
        "erc-label-dangling" => {
            configured_rule_severity(project, "label_dangling", Some(Severity::Error))
        }
        "erc-isolated-pin-label" => {
            configured_rule_severity(project, "isolated_pin_label", Some(Severity::Warning))
        }
        "erc-unconnected-wire-endpoint" => configured_rule_severity(
            project,
            "unconnected_wire_endpoint",
            Some(Severity::Warning),
        ),
        "erc-wire-dangling" => {
            configured_rule_severity(project, "wire_dangling", Some(Severity::Error))
        }
        "erc-pin-not-connected" => {
            configured_rule_severity(project, "pin_not_connected", Some(Severity::Error))
        }
        "erc-hier-label-mismatch" => {
            configured_rule_severity(project, "hier_label_mismatch", Some(Severity::Error))
        }
        "erc-bus-to-net-conflict" => {
            configured_rule_severity(project, "bus_to_net_conflict", Some(Severity::Error))
        }
        "erc-bus-to-bus-conflict" => {
            configured_rule_severity(project, "bus_to_bus_conflict", Some(Severity::Error))
        }
        "erc-bus-entry-conflict" => {
            configured_rule_severity(project, "net_not_bus_member", Some(Severity::Warning))
        }
        "erc-pin-to-pin" => {
            configured_rule_severity(project, "pin_to_pin", Some(diagnostic.severity))
        }
        "erc-pin-not-driven" => {
            configured_rule_severity(project, "pin_not_driven", Some(Severity::Error))
        }
        "erc-power-pin-not-driven" => {
            configured_rule_severity(project, "power_pin_not_driven", Some(Severity::Error))
        }
        "erc-multiple-net-names" => {
            configured_rule_severity(project, "multiple_net_names", Some(Severity::Warning))
        }
        "erc-simulation-model-issue" => {
            configured_rule_severity(project, "simulation_model_issue", None)
        }
        "erc-single-global-label" => configured_rule_severity(project, "single_global_label", None),
        "erc-similar-labels" => {
            configured_rule_severity(project, "similar_labels", Some(Severity::Warning))
        }
        "erc-similar-power" => {
            configured_rule_severity(project, "similar_power", Some(Severity::Warning))
        }
        "erc-similar-label-and-power" => {
            configured_rule_severity(project, "similar_label_and_power", Some(Severity::Warning))
        }
        "erc-same-local-global-label" => {
            configured_rule_severity(project, "same_local_global_label", Some(Severity::Warning))
        }
        "erc-lib-symbol-mismatch" => {
            configured_rule_severity(project, "lib_symbol_mismatch", Some(Severity::Warning))
        }
        "erc-lib-symbol-issues" => {
            configured_rule_severity(project, "lib_symbol_issues", Some(Severity::Warning))
        }
        // upstream: footprint-filter findings carry
        // ERCE_FOOTPRINT_LINK_ISSUES (gated upstream by
        // ERCE_FOOTPRINT_FILTERS inside the check itself)
        "erc-footprint-link-issues" => {
            configured_rule_severity(project, "footprint_link_issues", Some(Severity::Warning))
        }
        "erc-ground-pin-not-ground" => {
            configured_rule_severity(project, "ground_pin_not_ground", Some(Severity::Warning))
        }
        "erc-endpoint-off-grid" => {
            configured_rule_severity(project, "endpoint_off_grid", Some(Severity::Warning))
        }
        "erc-field-name-whitespace" => {
            configured_rule_severity(project, "field_name_whitespace", Some(Severity::Warning))
        }
        "erc-no-connect-dangling" => {
            configured_rule_severity(project, "no_connect_dangling", Some(Severity::Warning))
        }
        "erc-stacked-pin-syntax" => {
            configured_rule_severity(project, "stacked_pin_name", Some(Severity::Warning))
        }
        "erc-duplicate-pin-nets" => {
            configured_rule_severity(project, "duplicate_pins", Some(Severity::Error))
        }
        "erc-different-unit-net" => {
            configured_rule_severity(project, "different_unit_net", Some(Severity::Error))
        }
        "erc-different-unit-footprint" => {
            configured_rule_severity(project, "different_unit_footprint", Some(Severity::Error))
        }
        "erc-unresolved-variable" => {
            configured_rule_severity(project, "unresolved_variable", Some(Severity::Error))
        }
        _ => Some(diagnostic.severity),
    }?;

    diagnostic.severity = severity;
    Some(diagnostic)
}

// upstream: SHEETLIST_ERC_ITEMS_PROVIDER::visitMarkers() orderedMarkers
// std::set<CompareMarkers> insertion equivalence
// parity_status: partial
// local_kind: upstream-native
// divergence: only diagnostics carrying marker position/identity take part;
// markers from checks without populated positions never block others here,
// whereas upstream every screen marker participates. Squared-length
// ordering uses wrapping i32 dot product, mirroring VECTOR2<int>
// operator* overflow in the upstream build.
pub(crate) fn marker_iu(at: [f64; 2]) -> (i32, i32) {
    (
        (at[0] * 10000.0).round() as i32,
        (at[1] * 10000.0).round() as i32,
    )
}

fn marker_iu_from_point_key(at: crate::connectivity::PointKey) -> (i32, i32) {
    marker_iu([f64::from_bits(at.0), f64::from_bits(at.1)])
}

fn apply_marker_equivalence_filter(
    project: &SchematicProject,
    diagnostics: Vec<Diagnostic>,
) -> Vec<Diagnostic> {
    // upstream: ERC_TESTER::RunTests() marker creation phases in
    //   call order: duplicate sheet names, CONNECTION_GRAPH::RunERC()
    //   (per-subgraph check order in subrank), multiunit footprints +
    //   missing units, mult-unit pin conflicts, duplicate pin nets,
    //   pin-to-pin, ground/stacked/similar/same-local/textvars/
    //   field-whitespace/no-connect-pins, lib symbol, footprint
    //   link, off-grid, four-way/label-multiple/netclass
    fn marker_creation_phase(code: &str) -> u8 {
        match code {
            "erc-duplicate-sheet-name" => 0,
            "erc-multiple-net-names"
            | "erc-bus-to-net-conflict"
            | "erc-bus-entry-conflict"
            | "erc-bus-to-bus-conflict"
            | "erc-wire-dangling"
            | "erc-unconnected-wire-endpoint"
            | "erc-pin-not-connected"
            | "erc-no-connect-connected"
            | "erc-no-connect-dangling"
            | "erc-label-dangling"
            | "erc-isolated-pin-label" => 1,
            "erc-different-unit-footprint"
            | "erc-missing-unit"
            | "erc-missing-units"
            | "erc-missing-input-pin"
            | "erc-missing-power-pin"
            | "erc-missing-bidi-pin" => 2,
            "erc-different-unit-net" => 3,
            "erc-duplicate-pin-nets" => 4,
            "erc-pin-to-pin" | "erc-pin-not-driven" | "erc-power-pin-not-driven" => 5,
            "erc-ground-pin-not-ground"
            | "erc-stacked-pin-syntax"
            | "erc-similar-labels"
            | "erc-similar-power"
            | "erc-similar-label-and-power"
            | "erc-same-local-global-label"
            | "erc-unresolved-variable"
            | "erc-generic-warning"
            | "erc-generic-error"
            | "erc-field-name-whitespace"
            | "erc-simulation-model-issue"
            | "erc-nc-pin-connected" => 6,
            "erc-lib-symbol-issues" | "erc-lib-symbol-mismatch" => 7,
            "erc-footprint-link-issues" => 8,
            "erc-endpoint-off-grid" => 9,
            "erc-four-way-junction"
            | "erc-label-multiple-wires"
            | "erc-undefined-netclass" => 10,
            _ => 11,
        }
    }
    // upstream: VECTOR2<int>::operator< compares squared lengths in
    // extended_type, which is int64_t for int (math/vector2d.h
    // VECTOR2_TRAITS<int>); wrapping in i32 would create false
    // equivalences modulo 2^32.
    fn len2(pos: (i32, i32)) -> i64 {
        let (x, y) = (i64::from(pos.0), i64::from(pos.1));
        x * x + y * y
    }
    fn serialized(diag: &Diagnostic, pos: (i32, i32)) -> String {
        format!(
            "{}|{}|{}|{}",
            diag.code,
            pos.0,
            pos.1,
            diag.marker_identity.as_deref().unwrap_or("")
        )
    }
    fn less(a_pos: (i32, i32), a_ser: &str, b_pos: (i32, i32), b_ser: &str) -> bool {
        if a_pos == b_pos {
            a_ser < b_ser
        } else {
            len2(a_pos) < len2(b_pos)
        }
    }
    // Group populated diagnostics by schematic path (upstream sets are
    // per-screen), then apply ordered-set equivalence (first kept wins).
    let mut groups: BTreeMap<Option<std::path::PathBuf>, Vec<usize>> = BTreeMap::new();
    for (index, diag) in diagnostics.iter().enumerate() {
        if diag.marker_position_iu.is_some() {
            if !groups.contains_key(&diag.path) {
                groups.insert(diag.path.clone(), Vec::new());
            }
            groups
                .get_mut(&diag.path)
                .expect("marker group just ensured")
                .push(index);
        }
    }
    let mut dropped: BTreeSet<usize> = BTreeSet::new();
    for (path, indexes) in groups {
        if indexes.len() < 2 {
            continue;
        }
        // Upstream insertion order into orderedMarkers is the report-side
        // EE_RTREE OfType(SCH_MARKER_T) traversal over the post-ERC tree
        // (ERC markers inserted in upstream creation order). Reproduce it
        // with the simulated screen tree: insert this screen's markers in
        // RunErc phase order (stable within a phase), with the exact
        // upstream marker box ([55,pos]..[55,pos+19500]).
        let order: Vec<usize> = {
            let schematic = path
                .as_ref()
                .and_then(|path| project.schematic(path));
            match schematic {
                Some(schematic) => {
                    // One screen index build serves both the symbol
                    // rank projection below and the marker traversal.
                    let screen_index = project.cached_screen_item_index(schematic);
                    let mut insert_order: Vec<usize> = indexes;
                    // upstream: TestLibSymbolIssues/TestFootprintLinkIssues
                    // append markers in screen symbol traversal order
                    // (OfType(SCH_SYMBOL_T)); insertion order into the
                    // simulated tree must follow it (symbol_iteration_order
                    // is the load-path traversal projection).
                    let symbol_rank = project.cached_symbol_uuid_ranks(schematic);
                    insert_order.sort_by_cached_key(|diag_index| {
                        let diag = &diagnostics[*diag_index];
                        let phase = marker_creation_phase(diag.code);
                        // Within the connection-graph phase upstream
                        // interleaves checks per subgraph in m_subgraphs
                        // creation order; marker_subgraph_rank carries
                        // that encounter rank for phase-1 producers.
                        let subrank = match diag.code {
                            "erc-multiple-net-names" => 0,
                            "erc-bus-to-net-conflict" => 1,
                            "erc-bus-entry-conflict" => 2,
                            "erc-bus-to-bus-conflict" => 3,
                            "erc-wire-dangling" => 4,
                            "erc-unconnected-wire-endpoint" => 5,
                            "erc-pin-not-connected" | "erc-no-connect-connected"
                            | "erc-no-connect-dangling" => 6,
                            "erc-label-dangling" | "erc-isolated-pin-label" => 7,
                            "erc-different-unit-footprint" => 0,
                            "erc-missing-unit" | "erc-missing-units" | "erc-missing-input-pin"
                            | "erc-missing-power-pin" | "erc-missing-bidi-pin" => 1,
                            "erc-ground-pin-not-ground" => 0,
                            "erc-stacked-pin-syntax" => 1,
                            "erc-similar-labels" | "erc-similar-power"
                            | "erc-similar-label-and-power" => 2,
                            "erc-same-local-global-label" => 3,
                            "erc-unresolved-variable" | "erc-generic-warning"
                            | "erc-generic-error" => 4,
                            "erc-field-name-whitespace" => 5,
                            "erc-nc-pin-connected" => 6,
                            "erc-four-way-junction" => 0,
                            "erc-label-multiple-wires" => 1,
                            "erc-undefined-netclass" => 2,
                            _ => 0,
                        };
                        let creation_rank = if phase == 1 {
                            diag.marker_subgraph_rank.unwrap_or(usize::MAX)
                        } else {
                            0
                        };
                        let rank = if phase == 7 || phase == 8 {
                            diag.marker_identity
                                .as_ref()
                                .and_then(|identity| symbol_rank.get(identity))
                                .copied()
                                .unwrap_or(usize::MAX)
                        } else {
                            0
                        };
                        (phase, creation_rank, subrank, rank)
                    });
                    let item_count = schematic.screen.items.len();
                    let inserts: Vec<(crate::screen_rtree::Rect, usize)> = insert_order
                        .iter()
                        .enumerate()
                        .map(|(ordinal, diag_index)| {
                            let (x, y) =
                                diagnostics[*diag_index].marker_position_iu.unwrap();
                            (
                                crate::screen_rtree::Rect {
                                    min: [55, x, y],
                                    max: [55, x + 19_500, y + 19_500],
                                },
                                item_count + ordinal,
                            )
                        })
                        .collect();
                    let traversal = screen_index.traversal_with_inserts(
                        &inserts,
                        crate::screen_rtree::Rect {
                            min: [55, i32::MIN, i32::MIN],
                            max: [55, i32::MAX, i32::MAX],
                        },
                    );
                    let mut ordered: Vec<usize> = traversal
                        .iter()
                        .filter_map(|data| data.checked_sub(item_count))
                        .map(|ordinal| insert_order[ordinal])
                        .collect();
                    let mut seen_ordered: std::collections::BTreeSet<usize> =
                        ordered.iter().copied().collect();
                    for diag_index in &insert_order {
                        if seen_ordered.insert(*diag_index) {
                            ordered.push(*diag_index);
                        }
                    }
                    ordered
                }
                None => indexes,
            }
        };
        let mut kept: Vec<usize> = Vec::new();
        // Serialize each group member once instead of per comparison.
        // `order` is a permutation of the group indexes in both
        // branches, so serializing from it covers the same set.
        let serials: BTreeMap<usize, String> = order
            .iter()
            .map(|&diag_index| {
                (
                    diag_index,
                    serialized(
                        &diagnostics[diag_index],
                        diagnostics[diag_index].marker_position_iu.unwrap(),
                    ),
                )
            })
            .collect();
        for diag_index in order {
            let diag = &diagnostics[diag_index];
            let pos = diag.marker_position_iu.unwrap();
            let ser = &serials[&diag_index];
            let equivalent = kept.iter().any(|kept_index| {
                let existing = &diagnostics[*kept_index];
                let existing_pos = existing.marker_position_iu.unwrap();
                let existing_ser = &serials[kept_index];
                // Same-position equivalence needs the exact serialized
                // string: sheet-specific markers (e.g. pin-to-pin) differ
                // per occurrence upstream and survive, but non-sheet-specific
                // footprint-link duplicates serialize identically and the
                // ordered set keeps only the first.
                if existing_pos == pos {
                    return diag.code == "erc-footprint-link-issues" && existing_ser == ser;
                }
                !less(pos, ser, existing_pos, existing_ser)
                    && !less(existing_pos, existing_ser, pos, ser)
            });
            if equivalent {
                dropped.insert(diag_index);
            } else {
                kept.push(diag_index);
            }
        }
    }
    diagnostics
        .into_iter()
        .enumerate()
        .filter(|(index, _)| !dropped.contains(index))
        .map(|(_, diag)| diag)
        .collect()
}

// Upstream parity: reduced local analogue for the `ERC_SETTINGS::m_ERCSeverities` application
// path. This is not a 1:1 KiCad marker/report owner because the current tree still collects plain
// `Diagnostic`s instead of `SCH_MARKER`s linked to `ERC_ITEM`s, but it keeps the exercised
// severity/default-ignore policy in one project-owned post-pass instead of hard-coding rule policy
// at each call site. Remaining divergence is the broader ERC item registry and marker lifecycle.
fn apply_configured_rule_severities(
    project: &SchematicProject,
    diagnostics: Vec<Diagnostic>,
) -> Vec<Diagnostic> {
    diagnostics
        .into_iter()
        .filter_map(|diagnostic| apply_configured_rule_severity(project, diagnostic))
        .collect()
}

fn pin_conflict(lhs: ReducedPinType, rhs: ReducedPinType) -> PinConflict {
    use PinConflict::{Error as Err, Ok, Warning as Warn};

    const MAP: [[PinConflict; 12]; 12] = [
        [Ok, Ok, Ok, Ok, Ok, Ok, Warn, Ok, Ok, Ok, Ok, Err],
        [Ok, Err, Ok, Warn, Ok, Ok, Warn, Ok, Err, Err, Err, Err],
        [Ok, Ok, Ok, Ok, Ok, Ok, Warn, Ok, Warn, Ok, Warn, Err],
        [Ok, Warn, Ok, Ok, Ok, Ok, Warn, Warn, Err, Warn, Warn, Err],
        [Ok, Ok, Ok, Ok, Ok, Ok, Warn, Ok, Ok, Ok, Ok, Err],
        [Ok, Ok, Ok, Ok, Ok, Ok, Ok, Ok, Ok, Ok, Ok, Err],
        [
            Warn, Warn, Warn, Warn, Warn, Ok, Warn, Warn, Warn, Warn, Warn, Err,
        ],
        [Ok, Ok, Ok, Warn, Ok, Ok, Warn, Ok, Ok, Ok, Ok, Err],
        [Ok, Err, Warn, Err, Ok, Ok, Warn, Ok, Err, Err, Err, Err],
        [Ok, Err, Ok, Warn, Ok, Ok, Warn, Ok, Err, Ok, Ok, Err],
        [Ok, Err, Warn, Warn, Ok, Ok, Warn, Ok, Err, Ok, Ok, Err],
        [Err, Err, Err, Err, Err, Err, Err, Err, Err, Err, Err, Err],
    ];

    MAP[lhs as usize][rhs as usize]
}

// Upstream parity: reduced local helper for the generic connection-point net lookup that the
fn is_driven_pin_type(pin_type: ReducedPinType) -> bool {
    matches!(pin_type, ReducedPinType::Input | ReducedPinType::PowerIn)
}

fn is_normal_driver_pin_type(pin_type: ReducedPinType) -> bool {
    matches!(
        pin_type,
        ReducedPinType::Output
            | ReducedPinType::PowerOut
            | ReducedPinType::Passive
            | ReducedPinType::TriState
            | ReducedPinType::Bidirectional
    )
}

fn is_power_driver_pin_type(pin_type: ReducedPinType) -> bool {
    pin_type == ReducedPinType::PowerOut
}

// upstream: ERC_TESTER::TestPinToPin() nonPowerPinsNeedingDrivers.front() / needsDriver fallback
// parity_status: partial
// local_kind: local-only-transitional
// divergence: classifies power pins from reduced context and uses reduced identity order for ties
// local_only_reason: selects the projected pin context to receive a missing-driver diagnostic
// replaced_by: live ERC_SCH_PIN_CONTEXT selection and SCH_PIN::IsPower()
// remove_when: ERC consumes live sorted pin contexts and emits markers on their pin owners
fn reduced_missing_driver_marker_pin<'a>(
    pins: &'a [ReducedErcPinContext],
    is_power_net: bool,
) -> Option<&'a ReducedErcPinContext> {
    let needs_driver = pins
        .iter()
        .filter(|pin| is_driven_pin_type(pin.pin_type))
        .find(|pin| pin.visible && (!is_power_net || pin.pin_type == ReducedPinType::PowerIn))
        .or_else(|| {
            pins.iter().find(|pin| {
                is_driven_pin_type(pin.pin_type)
                    && (!is_power_net || pin.pin_type == ReducedPinType::PowerIn)
            })
        })
        .or_else(|| {
            pins.iter()
                .filter(|pin| is_driven_pin_type(pin.pin_type))
                .find(|pin| pin.visible)
        })
        .or_else(|| pins.iter().find(|pin| is_driven_pin_type(pin.pin_type)));

    let is_non_power_input = |pin: &&ReducedErcPinContext| {
        is_driven_pin_type(pin.pin_type)
            && !(pin.pin_type == ReducedPinType::PowerIn && (pin.is_power_symbol || !pin.visible))
    };
    pins.iter().find(is_non_power_input).or(needs_driver)
}

// Upstream parity: reduced local helper for the stacked-pin suppression branch inside
// `ERC_TESTER::TestPinToPin()` / `SCH_PIN::IsStacked()`. This is not a 1:1 KiCad identity test
// because the Rust tree still compares reduced projected pin context instead of live pin items,
// but it now matches the passive/PT_NIC type-compatibility branch and keeps sheet-instance identity
// so reused-screen occurrences do not collapse into one stacked-pin match. Remaining divergence is
// fuller live pin ownership and marker attachment.
fn reduced_erc_pins_are_stacked(lhs: &ReducedErcPinContext, rhs: &ReducedErcPinContext) -> bool {
    let is_passive_or_free =
        |pin_type| matches!(pin_type, ReducedPinType::Passive | ReducedPinType::Free);
    lhs.path == rhs.path
        && lhs.sheet_instance_path == rhs.sheet_instance_path
        && lhs.symbol_uuid == rhs.symbol_uuid
        && (lhs.pin_type == rhs.pin_type
            || is_passive_or_free(lhs.pin_type)
            || is_passive_or_free(rhs.pin_type))
        && lhs.pin_name == rhs.pin_name
        && lhs.at[0].to_bits() == rhs.at[0].to_bits()
        && lhs.at[1].to_bits() == rhs.at[1].to_bits()
}

// upstream: ERC_TESTER::TestPinToPin() compares `SCH_SHEET_PATH::Cmp()` before pin distance
// parity_status: partial
// local_kind: local-only-transitional
// divergence: compares the reduced occurrence UUID path instead of live sheet UUID objects
// local_only_reason: reduced ERC pin contexts retain occurrence strings but not live sheet objects
// replaced_by: direct comparison of live pin `Sheet()` paths
// remove_when: ERC marker ranking consumes live SCH_PIN contexts
fn reduced_erc_pins_share_sheet_occurrence(
    lhs: &ReducedErcPinContext,
    rhs: &ReducedErcPinContext,
) -> bool {
    lhs.sheet_instance_path == rhs.sheet_instance_path
}

// upstream: ERC_TESTER::TestPinToPin() nearest conflict selection in `pin_mismatches`
// parity_status: same
// local_kind: upstream-native
// divergence: none for same-sheet distance and cross-sheet ordering branches
// local_only_reason: none
// replaced_by: none
// remove_when: none
fn reduced_pin_conflict_replaces(
    best_same_sheet: bool,
    best_distance: f64,
    candidate_same_sheet: bool,
    candidate_distance: f64,
) -> bool {
    match (best_same_sheet, candidate_same_sheet) {
        (true, false) => false,
        (false, false) | (false, true) => true,
        (true, true) => candidate_distance < best_distance,
    }
}

// Upstream parity: reduced local analogue for the reused-screen power-symbol de-dup KiCad gets
// from live screen-owned pin identity during `ERC_TESTER::TestPinToPin()`. This is not a 1:1 live
// item pointer key because the Rust tree still projects through reduced pin context, but it now
// lets pin-to-pin checks collapse repeated power-symbol outputs that refer back to the same
// schematic pin owner instead of reporting one `Power output` conflict per reused instance on a
// merged project net. Remaining divergence is fuller live marker attachment and the still-missing
// `SCH_PIN` owner.
fn dedup_reused_screen_erc_pins(pins: &mut Vec<ReducedErcPinContext>) {
    let mut seen_reused_identities: std::collections::BTreeMap<
        std::path::PathBuf,
        std::collections::BTreeMap<
            String,
            std::collections::BTreeMap<String, std::collections::BTreeSet<(u64, u64)>>,
        >,
    > = std::collections::BTreeMap::new();
    let mut deduped = Vec::with_capacity(pins.len());

    for pin in pins.drain(..).rev() {
        if !pin.is_power_symbol || pin.pin_type != ReducedPinType::PowerOut {
            deduped.push(pin);
            continue;
        }

        let Some(symbol_uuid) = pin.symbol_uuid.as_deref() else {
            deduped.push(pin);
            continue;
        };

        let at_key = (pin.at[0].to_bits(), pin.at[1].to_bits());
        let already_seen = seen_reused_identities
            .get(pin.path.as_path())
            .and_then(|by_uuid| by_uuid.get(symbol_uuid))
            .and_then(|by_number| by_number.get(pin.pin_number.as_str()))
            .is_some_and(|points| points.contains(&at_key));
        if already_seen {
            continue;
        }
        if !seen_reused_identities.contains_key(pin.path.as_path()) {
            seen_reused_identities.insert(pin.path.clone(), BTreeMap::new());
        }
        let by_uuid = seen_reused_identities
            .get_mut(pin.path.as_path())
            .expect("reused-identity path bucket just ensured");
        if !by_uuid.contains_key(symbol_uuid) {
            by_uuid.insert(symbol_uuid.to_string(), BTreeMap::new());
        }
        let by_number = by_uuid
            .get_mut(symbol_uuid)
            .expect("reused-identity uuid bucket just ensured");
        if !by_number.contains_key(pin.pin_number.as_str()) {
            by_number.insert(pin.pin_number.clone(), BTreeSet::new());
        }
        by_number
            .get_mut(pin.pin_number.as_str())
            .expect("reused-identity number bucket just ensured")
            .insert(at_key);
        deduped.push(pin);
    }

    deduped.reverse();
    *pins = deduped;
}

#[derive(Clone, Debug)]
pub(crate) struct SymbolOccurrence {
    schematic_path: std::path::PathBuf,
    reference: String,
    footprint: String,
    unit: Option<i32>,
    lib_unit_count: Option<usize>,
    /// (lib unit number, electrical type) for every graphical lib pin;
    /// unit 0 pins are common to all units (LIB_SYMBOL::GetGraphicalPins).
    lib_graphical_pins: Vec<(i32, String)>,
    at: [f64; 2],
    uuid: Option<String>,
    sheet_ordinal: usize,
    traversal_rank: usize,
}

fn parse_text_assertion(text: &str) -> Option<(Severity, String)> {
    for (prefix, severity) in [
        ("${ERC_WARNING", Severity::Warning),
        ("${ERC_ERROR", Severity::Error),
    ] {
        let Some(rest) = text.strip_prefix(prefix) else {
            continue;
        };
        let Some((message, _tail)) = rest.split_once('}') else {
            continue;
        };
        return Some((severity, message.trim().to_string()));
    }

    None
}

fn text_assertion_diagnostic(
    path: &std::path::Path,
    severity: Severity,
    message: String,
    at: Option<[f64; 2]>,
    identity: String,
) -> Diagnostic {
    Diagnostic {
        severity,
        code: match severity {
            Severity::Warning => "erc-generic-warning",
            Severity::Error => "erc-generic-error",
        },
        kind: crate::diagnostic::DiagnosticKind::Validation,
        message,
        path: Some(path.to_path_buf()),
        span: None,
        line: None,
        column: None,
        marker_subgraph_rank: None,
        marker_position_iu: at.map(marker_iu),
        marker_identity: Some(identity),
    }
}

fn resolved_property_value(properties: &[Property], token: &str) -> Option<String> {
    properties
        .iter()
        .find(|property| crate::loader::property_matches_upper_name(property, token))
        .map(|property| property.value.clone())
}

fn collect_symbol_occurrences(
    project: &SchematicProject,
) -> std::rc::Rc<Vec<SymbolOccurrence>> {
    if let Some(cached) = project.cached_symbol_occurrences() {
        return cached;
    }
    let mut occurrences = Vec::new();

    for (sheet_ordinal, sheet_path) in project.sheet_paths.iter().enumerate() {
        let Some(schematic) = project.schematic(&sheet_path.schematic_path) else {
            continue;
        };

        // upstream: SCH_SHEET_PATH::GetMultiUnitSymbols() walks
        //   Items().OfType(SCH_SYMBOL_T) in R-tree traversal order; the
        //   reference list's first entry (base_ref) is the first symbol in
        //   that order per sheet.
        let traversal_ranks = project.cached_symbol_traversal_ranks(schematic);

        for (item_index, item) in schematic.screen.items.iter().enumerate() {
            let SchItem::Symbol(symbol) = item else {
                continue;
            };

            let state =
                project.cached_resolved_symbol_text_state(symbol, &sheet_path.instance_path);
            let Some(reference) = resolved_property_value(&state.properties, "Reference") else {
                continue;
            };
            let footprint =
                resolved_property_value(&state.properties, "Footprint").unwrap_or_default();
            let lib_unit_count = symbol.lib_symbol.as_ref().map(|lib_symbol| {
                lib_symbol
                    .units
                    .iter()
                    .map(|unit| unit.unit_number)
                    .collect::<std::collections::BTreeSet<_>>()
                    .len()
            });
            let lib_graphical_pins: Vec<(i32, String)> = symbol
                .lib_symbol
                .as_ref()
                .map(|lib_symbol| {
                    lib_symbol
                        .units
                        .iter()
                        .flat_map(|unit| unit.draw_items.iter())
                        .filter(|item| item.kind == "pin")
                        .filter_map(|item| {
                            item.electrical_type
                                .as_ref()
                                .map(|kind| (item.unit_number, kind.clone()))
                        })
                        .collect()
                })
                .unwrap_or_default();

            occurrences.push(SymbolOccurrence {
                schematic_path: schematic.path.clone(),
                reference,
                footprint,
                unit: symbol.unit,
                lib_unit_count,
                lib_graphical_pins,
                at: symbol.at,
                uuid: symbol.uuid.clone(),
                sheet_ordinal,
                traversal_rank: traversal_ranks
                    .get(&item_index)
                    .copied()
                    .unwrap_or(usize::MAX),
            });
        }
    }

    let cached = std::rc::Rc::new(occurrences);
    project.store_symbol_occurrences(cached.clone());
    cached
}

// Upstream parity: reduced local analogue for the duplicate-pin-number pre-check KiCad runs
// before `LIB_SYMBOL::Compare()` inside `ERC_TESTER::TestLibSymbolIssues()`. This is not a 1:1
// KiCad message builder because the Rust tree only needs the exercised skip/no-skip branch here,
// but it preserves the important "don't compare duplicate-pin symbols directly" gate.
fn lib_symbol_has_nonjumper_duplicate_pins(lib_symbol: &LibSymbol) -> bool {
    if lib_symbol.duplicate_pin_numbers_are_jumpers {
        return false;
    }

    let mut seen = BTreeSet::new();

    for unit in &lib_symbol.units {
        for draw_item in &unit.draw_items {
            if draw_item.kind != "pin" {
                continue;
            }

            let Some(number) = draw_item.number.as_deref() else {
                continue;
            };

            if !seen.insert(number) {
                return true;
            }
        }
    }

    false
}

fn erc_compare_f64_bits(value: f64) -> u64 {
    if value == 0.0 {
        0.0f64.to_bits()
    } else {
        value.to_bits()
    }
}

// upstream: LIB_SYMBOL::Compare(...) with COMPARE_FLAGS::EQUALITY|ERC (as passed by
//   ERC_TESTER::TestLibSymbolIssues) + SCH_FIELD::compare/SCH_ITEM::compare field branch
// parity_status: partial
// local_kind: upstream-native
// divergence: reduced structural signature instead of live compare flags; fields are matched
//   by identity (kind for mandatory, name for user fields) as multisets regardless of ordinal
//   order and across the local properties/field-item carriers, comparing text (case-sensitive
//   under EQUALITY), privacy, and position — the LIB_SYMBOL field loop calls
//   SCH_ITEM::compare directly, so SKIP_TST_POS from SCH_FIELD::compare does not apply and
//   position is compared. SCH_TEXT drawings are excluded like upstream. Shape matching
//   follows SCH_SHAPE::compare + EDA_SHAPE::Compare in integer IU (exact start, 2-IU
//   epsilon elsewhere; visibility is not compared), with greedy first-match pairing
//   instead of upstream's sorted-set pairwise walk.
// local_only_reason: none
// replaced_by: none
// remove_when: none
fn erc_lib_symbols_match(lhs: &LibSymbol, rhs: &LibSymbol) -> bool {
    // upstream LIB_SYMBOL::Compare field loop: mandatory fields are matched by id
    // (GetField(id)), user fields by name (GetField(name)); ordinal order does not matter.
    // The local carriers split this set: the legacy parser keeps every field in
    // `properties`, while the sexpr parser keeps mandatory fields there and user
    // fields as "field" draw items — unify both carriers into one signature set.
    let field_signatures = |symbol: &LibSymbol| -> Vec<String> {
        // upstream: field positions compare as VECTOR2I (integer IU),
        //   so -0.0mm and 0.0mm are the same position
        let at_signature = |at: Option<[f64; 2]>| {
            at.map(|at| {
                [
                    (at[0] * 10000.0).round() as i64,
                    (at[1] * 10000.0).round() as i64,
                ]
            })
        };
        let mut signatures: Vec<String> = symbol
            .properties
            .iter()
            .map(|property| {
                let identity = if property.kind.is_mandatory() {
                    format!("kind:{:?}", property.kind)
                } else {
                    format!("key:{:?}", property.key)
                };
                format!(
                    "{identity}|{:?}|{:?}|{:?}",
                    property.value,
                    property.is_private,
                    at_signature(property.at),
                )
            })
            .collect();
        signatures.extend(
            symbol
                .units
                .iter()
                .flat_map(|unit| unit.draw_items.iter())
                .filter(|item| item.kind == "field")
                .map(|item| {
                    // "field" items are always user fields in the sexpr carrier
                    // (mandatory fields remain properties); field_id there holds
                    // the file ordinal, not the field kind
                    let identity =
                        format!("key:{:?}", item.name.as_deref().unwrap_or_default());
                    format!(
                        "{identity}|{:?}|{:?}|{:?}",
                        item.text.as_deref().unwrap_or_default(),
                        item.is_private,
                        at_signature(item.at),
                    )
                }),
        );
        signatures.sort();
        signatures
    };
    let pin_signature = |draw_item: &crate::model::LibDrawItem| {
        let position = draw_item
            .at
            .map(|at| [erc_compare_f64_bits(at[0]), erc_compare_f64_bits(at[1])]);
        // LIB_SYMBOL::Compare identifies pins by number, unit and body style,
        // then calls the base SCH_ITEM comparison for position and privacy.
        format!(
            "pin|{:?}|{:?}|{:?}|{:?}|{:?}",
            draw_item.number,
            draw_item.unit_number,
            draw_item.body_style,
            position,
            draw_item.is_private,
        )
    };
    // upstream: SCH_SHAPE::compare -> SCH_ITEM::compare (exact start position, unit,
    //   body style, privacy) + EDA_SHAPE::Compare (TEST_E epsilons: end, arc mid,
    //   bezier control points, polyline vertices past the first, stroke width).
    //   SCH_IU_PER_MM = 1e4, so EPSILON 2 IU = 0.0002mm; quantize to integer IU like
    //   the native comparison instead of comparing f64 millimeters.
    let to_iu = |mm: f64| (mm * 10000.0).round() as i64;
    let within_epsilon = |a: f64, b: f64| (to_iu(a) - to_iu(b)).abs() <= 2;
    let point_exact =
        |a: [f64; 2], b: [f64; 2]| to_iu(a[0]) == to_iu(b[0]) && to_iu(a[1]) == to_iu(b[1]);
    let point_within =
        |a: [f64; 2], b: [f64; 2]| within_epsilon(a[0], b[0]) && within_epsilon(a[1], b[1]);
    let shape_matches = |a: &crate::model::LibDrawItem, b: &crate::model::LibDrawItem| -> bool {
        let option_point = |x: Option<[f64; 2]>, y: Option<[f64; 2]>| match (x, y) {
            (None, None) => true,
            (Some(p), Some(q)) => point_within(p, q),
            _ => false,
        };
        let option_value = |x: Option<f64>, y: Option<f64>| match (x, y) {
            (None, None) => true,
            (Some(p), Some(q)) => within_epsilon(p, q),
            _ => false,
        };
        a.kind == b.kind
            && a.is_private == b.is_private
            && a.unit_number == b.unit_number
            && a.body_style == b.body_style
            && a.points.len() == b.points.len()
            && a.points.iter().zip(b.points.iter()).enumerate().all(
                |(index, (p, q))| {
                    // first point is the SCH_ITEM position: exact; the TEST_PT
                    // epsilon in EDA_SHAPE::Compare never sees it
                    if index == 0 {
                        point_exact(*p, *q)
                    } else {
                        point_within(*p, *q)
                    }
                },
            )
            && option_point(a.end, b.end)
            && option_value(a.radius, b.radius)
            && option_point(a.arc_center, b.arc_center)
            && a.arc_start_angle.map(erc_compare_f64_bits)
                == b.arc_start_angle.map(erc_compare_f64_bits)
            && a.arc_end_angle.map(erc_compare_f64_bits)
                == b.arc_end_angle.map(erc_compare_f64_bits)
            && a.length == b.length
            && a.text == b.text
            && a.name == b.name
            && a.number == b.number
            && a.electrical_type == b.electrical_type
            && a.graphic_shape == b.graphic_shape
            && a.alternates == b.alternates
            && match (&a.stroke, &b.stroke) {
                (None, None) => true,
                (Some(sa), Some(sb)) => sa.style == sb.style && option_value(sa.width, sb.width),
                _ => false,
            }
            && a.fill.as_ref().map(|fill| &fill.fill_type)
                == b.fill.as_ref().map(|fill| &fill.fill_type)
    };
    let compared_item_matches =
        |a: &crate::model::LibDrawItem, b: &crate::model::LibDrawItem| -> bool {
            if a.kind == "pin" || b.kind == "pin" {
                a.kind == b.kind && pin_signature(a) == pin_signature(b)
            } else {
                shape_matches(a, b)
            }
        };

    lhs.lib_id == rhs.lib_id
        && lhs.name == rhs.name
        && lhs.extends == rhs.extends
        && lhs.power == rhs.power
        && lhs.local_power == rhs.local_power
        && lhs.body_styles_specified == rhs.body_styles_specified
        && lhs.body_style_names == rhs.body_style_names
        && lhs.has_demorgan == rhs.has_demorgan
        && lhs
            .pin_name_offset
            .map(|offset| (offset * 10000.0).round() as i64)
            == rhs
                .pin_name_offset
                .map(|offset| (offset * 10000.0).round() as i64)
        && lhs.duplicate_pin_numbers_are_jumpers == rhs.duplicate_pin_numbers_are_jumpers
        && lhs.jumper_pin_groups == rhs.jumper_pin_groups
        && lhs.keywords == rhs.keywords
        && lhs.description == rhs.description
        && lhs.fp_filters_specified == rhs.fp_filters_specified
        && lhs.fp_filters == rhs.fp_filters
        && lhs.locked_units == rhs.locked_units
        && field_signatures(lhs) == field_signatures(rhs)
        && lhs.units.len() == rhs.units.len()
        && lhs
            .units
            .iter()
            .zip(&rhs.units)
            .all(|(lhs_unit, rhs_unit)| {
                // upstream LIB_SYMBOL::Compare separates drawings into shapes, pins, and
                // fields and never compares SCH_TEXT drawings; fields are compared above,
                // so compare only shape/pin items here
                let lhs_items: Vec<_> = lhs_unit
                    .draw_items
                    .iter()
                    .filter(|item| !matches!(item.kind.as_str(), "field" | "text" | "text_box"))
                    .collect();
                let rhs_items: Vec<_> = rhs_unit
                    .draw_items
                    .iter()
                    .filter(|item| !matches!(item.kind.as_str(), "field" | "text" | "text_box"))
                    .collect();
                // upstream sorts both shape sets and compares pairwise; greedy
                // first-match against the same draw order is the local analogue
                let mut used = vec![false; rhs_items.len()];
                let items_match = lhs_items.len() == rhs_items.len()
                    && lhs_items.iter().all(|lhs_item| {
                        match (0..rhs_items.len()).find(|&index| {
                            !used[index] && compared_item_matches(lhs_item, rhs_items[index])
                        }) {
                            Some(index) => {
                                used[index] = true;
                                true
                            }
                            None => false,
                        }
                    });
                lhs_unit.name == rhs_unit.name
                    && lhs_unit.unit_number == rhs_unit.unit_number
                    && lhs_unit.body_style == rhs_unit.body_style
                    && lhs_unit.unit_name == rhs_unit.unit_name
                    && items_match
            })
}

// Upstream parity: reduced local analogue for the `ERCE_LIB_SYMBOL_MISMATCH` branch inside
// `ERC_TESTER::TestLibSymbolIssues()`. This is not a 1:1 KiCad library-marker pass because the
// Rust tree still lacks the full symbol-library subsystem, adapter lookup path, and live marker
// objects, but it now compares schematic lib-symbol copies against parser-loaded library symbols
// on the same screen-owned branch shape instead of leaving the exercised mismatch unimplemented.
// Library lookup and symbol comparison still cover a subset of KiCad's library stack.
pub fn check_lib_symbol_mismatches(project: &SchematicProject) -> Vec<Diagnostic> {
    let libraries = SymbolLibraryManager::load(&project.root_path);
    // upstream: EESCHEMA_JOBS_HANDLER ERC job runs
    //   adapter->AsyncLoad(); adapter->BlockUntilLoaded(); before RunTests.
    libraries.async_load();
    libraries.block_until_loaded();
    let mut diagnostics = Vec::new();
    let mut library_cache =
        BTreeMap::<std::path::PathBuf, BTreeMap<String, Option<LibSymbol>>>::new();

    for schematic in &project.schematics {
        for item in &schematic.screen.items {
            let SchItem::Symbol(symbol) = item else {
                continue;
            };

            let Some(lib_symbol_in_schematic) = symbol.lib_symbol.as_ref() else {
                continue;
            };

            let Some((lib_nickname, item_name)) = symbol.lib_id.split_once(':') else {
                continue;
            };

            if lib_symbol_has_nonjumper_duplicate_pins(lib_symbol_in_schematic) {
                continue;
            }

            let SymbolLibraryLocation::Available(library_path) = libraries.resolve(lib_nickname)
            else {
                continue;
            };

            if !library_cache.contains_key(&library_path) {
                library_cache.insert(library_path.clone(), BTreeMap::new());
            }
            let cache_entry = library_cache
                .get_mut(&library_path)
                .expect("library cache entry just ensured");

            if !cache_entry.contains_key(item_name) {
                let loaded =
                    load_flattened_symbol_library_symbol(&library_path, lib_nickname, item_name)
                        .ok()
                        .flatten();
                cache_entry.insert(item_name.to_string(), loaded);
            }

            let Some(library_symbol) = cache_entry.get(item_name).cloned().flatten() else {
                continue;
            };

            if !erc_lib_symbols_match(&library_symbol, lib_symbol_in_schematic) {
                let symbol_name = symbol
                    .lib_id
                    .rsplit(':')
                    .next()
                    .unwrap_or(symbol.lib_id.as_str());

                diagnostics.push(Diagnostic {
                    severity: Severity::Warning,
                    code: "erc-lib-symbol-mismatch",
                    kind: crate::diagnostic::DiagnosticKind::Validation,
                    message: format!(
                        "Symbol '{symbol_name}' doesn't match copy in library '{lib_nickname}'"
                    ),
                    path: Some(schematic.path.clone()),
                    span: None,
                    line: None,
                    column: None,
                    marker_subgraph_rank: None,
                    marker_position_iu: Some(marker_iu(symbol.at)),
                    marker_identity: Some(
                        symbol
                            .uuid
                            .clone()
                            .unwrap_or_else(|| symbol.lib_id.clone()),
                    ),
                });
            }
        }
    }

    diagnostics
}

// upstream: ERC_TESTER::TestLibSymbolIssues
// parity_status: partial
// local_kind: local-only-transitional
// divergence: parsed embedded-copy presence approximates live GetLibSymbolRef(); project rows
// and local files still lack KiCad's full adapter stack
// local_only_reason: the Rust tree still lacks KiCad's full symbol-library table and adapter stack
// replaced_by: upstream-shaped symbol-library-table ownership feeding ERC library checks
// remove_when: library resolution and URI-backed symbol loading move onto the upstream-shaped owner
pub fn check_lib_symbol_issues(project: &SchematicProject) -> Vec<Diagnostic> {
    let libraries = SymbolLibraryManager::load(&project.root_path);
    libraries.async_load();
    libraries.block_until_loaded();
    let mut diagnostics = Vec::new();
    let mut library_cache =
        BTreeMap::<std::path::PathBuf, BTreeMap<String, Option<LibSymbol>>>::new();

    for schematic in &project.schematics {
        for item in &schematic.screen.items {
            let SchItem::Symbol(symbol) = item else {
                continue;
            };

            // `ERC_TESTER::TestLibSymbolIssues()` skips symbols whose schematic-side
            // `GetLibSymbolRef()` is null before consulting the project library table.
            if symbol.lib_symbol.is_none() {
                continue;
            }

            let Some((lib_nickname, item_name)) = symbol.lib_id.split_once(':') else {
                continue;
            };

            let message = match libraries.resolve(lib_nickname) {
                SymbolLibraryLocation::Unconfigured => format!(
                    "The current configuration does not include the symbol library '{lib_nickname}'"
                ),
                SymbolLibraryLocation::Missing(uri) => format!(
                    "The symbol library '{lib_nickname}' was not found at '{uri}'"
                ),
                SymbolLibraryLocation::Available(library_path) => {
                    if !library_cache.contains_key(&library_path) {
                        library_cache.insert(library_path.clone(), BTreeMap::new());
                    }
                    let cache_entry = library_cache
                        .get_mut(&library_path)
                        .expect("library cache entry just ensured");
                    let loaded = match cache_entry.get_mut(item_name) {
                        Some(loaded) => loaded,
                        None => cache_entry.entry(item_name.to_owned()).or_insert_with(|| {
                            load_flattened_symbol_library_symbol(
                                &library_path,
                                lib_nickname,
                                item_name,
                            )
                            .ok()
                            .flatten()
                        }),
                    };
                    if loaded.is_some() {
                        continue;
                    }
                    format!("Symbol '{item_name}' not found in symbol library '{lib_nickname}'")
                }
            };
            diagnostics.push(Diagnostic {
                severity: Severity::Warning,
                code: "erc-lib-symbol-issues",
                kind: crate::diagnostic::DiagnosticKind::Validation,
                message,
                path: Some(schematic.path.clone()),
                span: None,
                line: None,
                column: None,
                marker_subgraph_rank: None,
                marker_position_iu: Some(marker_iu(symbol.at)),
                marker_identity: Some(symbol.uuid.clone().unwrap_or_else(|| symbol.lib_id.clone())),
            });
        }
    }

    diagnostics
}

fn unresolved_variable_diagnostic(
    path: &std::path::Path,
    message: String,
    at: Option<[f64; 2]>,
    identity: String,
) -> Diagnostic {
    Diagnostic {
        severity: Severity::Error,
        code: "erc-unresolved-variable",
        kind: crate::diagnostic::DiagnosticKind::Validation,
        message,
        path: Some(path.to_path_buf()),
        span: None,
        line: None,
        column: None,
        marker_subgraph_rank: None,
        marker_position_iu: at.map(marker_iu),
        marker_identity: Some(identity),
    }
}

fn label_property_is_intersheet_refs(property: &Property) -> bool {
    if property.kind == PropertyKind::GlobalLabelIntersheetRefs {
        return true;
    }

    // ASCII-alphanumeric-filtered, lowercased key compared without
    // allocating the normalized string.
    let normalized_eq = |expected: &[u8]| {
        property
            .key
            .bytes()
            .filter(|byte| byte.is_ascii_alphanumeric())
            .map(|byte| byte.to_ascii_lowercase())
            .eq(expected.iter().copied())
    };
    normalized_eq(b"intersheetreferences") || normalized_eq(b"intersheetrefs")
}

fn child_sheet_path_for_sheet<'a>(
    project: &'a SchematicProject,
    parent_path: &crate::loader::LoadedSheetPath,
    sheet: &crate::model::Sheet,
) -> Option<&'a crate::loader::LoadedSheetPath> {
    project.child_sheet_path_for_uuid(
        &parent_path.instance_path,
        sheet.uuid.as_deref(),
    )
}

fn shown_symbol_property_text(
    project: &SchematicProject,
    sheet_path: &crate::loader::LoadedSheetPath,
    symbol: &crate::model::Symbol,
    property: &Property,
) -> String {
    let state = project.cached_resolved_symbol_text_state(symbol, &sheet_path.instance_path);
    shown_symbol_property_text_with_state(project, sheet_path, symbol, &state, property)
}

// upstream: SCH_SYMBOL::ResolveTextVar() chain as consulted by
//   SCH_FIELD::GetShownText() during ERC_TESTER::TestTextVars —
//   cross-reference, field loop, special tokens, sheet fallback
// parity_status: partial
// local_kind: upstream-native
// divergence: field values return raw (single-pass expansion); OP(...)
//   tokens resolve via the no-operating-point-data placeholder rules
// local_only_reason: none
// replaced_by: none
// remove_when: none
fn shown_symbol_property_text_with_state(
    project: &SchematicProject,
    sheet_path: &crate::loader::LoadedSheetPath,
    symbol: &crate::model::Symbol,
    state: &crate::loader::ResolvedSymbolTextState,
    property: &Property,
) -> String {

    resolve_text_variables(
        &property.value,
        &|token| {
            if let Some(value) =
                crate::loader::resolve_symbol_op_text_var(symbol, state, sheet_path, token)
            {
                return Some(value);
            }
            if token.contains(':') {
                if let Some(value) = resolve_cross_reference_text_var(
                    &project.schematics,
                    &project.sheet_paths,
                    sheet_path,
                    project.project.as_ref(),
                    project.current_variant(),
                    token,
                ) {
                    return Some(value);
                }
            }

            resolved_property_value(&state.properties, token)
                .or_else(|| {
                    crate::loader::resolve_symbol_special_text_var(
                        &project.schematics,
                        &project.sheet_paths,
                        sheet_path,
                        project.project.as_ref(),
                        project.current_variant(),
                        symbol,
                        state,
                        token,
                    )
                })
                .or_else(|| {
                    if crate::loader::is_symbol_pin_function_token(token) {
                        let graph = project.reduced_project_net_graph(false);
                        crate::loader::resolve_symbol_pin_function_text_var(
                            &project.schematics,
                            &project.sheet_paths,
                            sheet_path,
                            project.project.as_ref(),
                            project.current_variant(),
                            Some(&graph),
                            symbol,
                            state,
                            token,
                        )
                    } else {
                        None
                    }
                })
                .or_else(|| {
                    resolve_sheet_text_var(
                        &project.schematics,
                        &project.sheet_paths,
                        sheet_path,
                        project.project.as_ref(),
                        project.current_variant(),
                        token,
                        1,
                    )
                })
        },
        0,
    )
}

fn shown_lib_draw_text_with_state(
    project: &SchematicProject,
    sheet_path: &crate::loader::LoadedSheetPath,
    symbol: &crate::model::Symbol,
    state: &crate::loader::ResolvedSymbolTextState,
    text: &str,
) -> String {

    resolve_text_variables(
        text,
        &|token| {
            if let Some(value) =
                crate::loader::resolve_symbol_op_text_var(symbol, state, sheet_path, token)
            {
                return Some(value);
            }
            if token.contains(':') {
                if let Some(value) = resolve_cross_reference_text_var(
                    &project.schematics,
                    &project.sheet_paths,
                    sheet_path,
                    project.project.as_ref(),
                    project.current_variant(),
                    token,
                ) {
                    return Some(value);
                }
            }

            resolved_property_value(&state.properties, token)
                .or_else(|| {
                    crate::loader::resolve_symbol_special_text_var(
                        &project.schematics,
                        &project.sheet_paths,
                        sheet_path,
                        project.project.as_ref(),
                        project.current_variant(),
                        symbol,
                        state,
                        token,
                    )
                })
                .or_else(|| {
                    if crate::loader::is_symbol_pin_function_token(token) {
                        let graph = project.reduced_project_net_graph(false);
                        crate::loader::resolve_symbol_pin_function_text_var(
                            &project.schematics,
                            &project.sheet_paths,
                            sheet_path,
                            project.project.as_ref(),
                            project.current_variant(),
                            Some(&graph),
                            symbol,
                            state,
                            token,
                        )
                    } else {
                        None
                    }
                })
                .or_else(|| {
                    resolve_sheet_text_var(
                        &project.schematics,
                        &project.sheet_paths,
                        sheet_path,
                        project.project.as_ref(),
                        project.current_variant(),
                        token,
                        1,
                    )
                })
        },
        0,
    )
}

fn shown_sheet_property_text(
    project: &SchematicProject,
    sheet_path: &crate::loader::LoadedSheetPath,
    property: &Property,
) -> String {
    let Some(state) = project.cached_resolved_sheet_text_state(sheet_path) else {
        return property.value.clone();
    };

    resolve_text_variables(
        &property.value,
        &|token| {
            resolved_property_value(&state.properties, token).or_else(|| {
                resolve_sheet_text_var(
                    &project.schematics,
                    &project.sheet_paths,
                    sheet_path,
                    project.project.as_ref(),
                    project.current_variant(),
                    token,
                    1,
                )
            })
        },
        0,
    )
}

fn shown_label_property_text(
    project: &SchematicProject,
    sheet_path: &crate::loader::LoadedSheetPath,
    label: &crate::model::Label,
    property: &Property,
) -> String {
    resolve_text_variables(
        &property.value,
        &|token| {
            resolve_label_connectivity_text_var(
                &project.schematics,
                &project.sheet_paths,
                sheet_path,
                project.project.as_ref(),
                project.current_variant(),
                label,
                token,
            )
            .or_else(|| {
                if token.contains(':') {
                    resolve_cross_reference_text_var(
                        &project.schematics,
                        &project.sheet_paths,
                        sheet_path,
                        project.project.as_ref(),
                        project.current_variant(),
                        token,
                    )
                } else {
                    None
                }
            })
            .or_else(|| {
                resolve_label_text_token_without_connectivity(
                    &project.schematics,
                    &project.sheet_paths,
                    sheet_path,
                    project.project.as_ref(),
                    project.current_variant(),
                    label,
                    token,
                )
            })
        },
        0,
    )
}

// Upstream parity: reduced local analogue for the power-label `GetValue( true, &sheet, false )`
// path used by `ERC_TESTER::TestSimilarLabels()`. This is not a 1:1 placed-pin/value resolver
// because the Rust tree still lacks live power-pin items, but it keeps power-symbol comparisons on
// the same shown-value semantics already used elsewhere in the reduced text stack.
fn shown_symbol_value_text(
    project: &SchematicProject,
    sheet_path: &crate::loader::LoadedSheetPath,
    symbol: &crate::model::Symbol,
) -> Option<String> {
    symbol
        .properties
        .iter()
        .find(|property| property.kind == PropertyKind::SymbolValue)
        .map(|property| shown_symbol_property_text(project, sheet_path, symbol, property))
}

// Upstream parity: reduced local analogue for the wildcard matching KiCad uses in
// `ERC_TESTER::TestFootprintFilters()`. This is not a 1:1 `wxString::Matches()` replacement
// because it only carries the exercised `*` and `?` glob semantics, but it is enough to keep
// footprint-filter ERC on the same pattern language instead of a repo-local exact-string check.
fn wildcard_matches(pattern: &str, text: &str) -> bool {
    fn inner(pattern: &[u8], text: &[u8]) -> bool {
        match pattern.split_first() {
            None => text.is_empty(),
            Some((b'*', rest)) => {
                inner(rest, text) || (!text.is_empty() && inner(pattern, &text[1..]))
            }
            Some((b'?', rest)) => !text.is_empty() && inner(rest, &text[1..]),
            Some((head, rest)) => {
                !text.is_empty()
                    && head.eq_ignore_ascii_case(&text[0])
                    && inner(rest, &text[1..])
            }
        }
    }

    inner(pattern.as_bytes(), text.as_bytes())
}

fn shown_text_item_text(
    project: &SchematicProject,
    sheet_path: &crate::loader::LoadedSheetPath,
    text: &str,
) -> String {
    resolve_text_variables(
        text,
        &|token| {
            resolve_sheet_text_var(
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
    )
}

// Upstream parity: reduced local analogue for the exercised unresolved-variable half of
// `ERC_TESTER::TestTextVars()`. This is not a 1:1 KiCad marker pass because the current tree still
// reports plain diagnostics and only covers the reduced worksheet `tbtext` slice instead of the
// full drawing-sheet draw-item model. It exists so ERC now checks the real loaded
// symbol/sheet/label/text/textbox/sheet-pin, linked-lib-text, and reduced current drawing-sheet
// shown-text paths. Remaining divergence is the fuller worksheet/default-drawing-sheet surface.
pub fn check_unresolved_text_variables(project: &SchematicProject) -> Vec<Diagnostic> {
    let mut diagnostics = Vec::new();

    for sheet_path in &project.sheet_paths {
        let Some(schematic) = project.schematic(&sheet_path.schematic_path) else {
            continue;
        };

        for item in &schematic.screen.items {
            match item {
                SchItem::Symbol(symbol) => {
                    let state = project
                        .cached_resolved_symbol_text_state(symbol, &sheet_path.instance_path);
                    for property in &symbol.properties {
                        let shown =
                            shown_symbol_property_text_with_state(project, sheet_path, symbol, &state, property);

                        if shown.contains("${") {
                            // upstream: ERC_ITEM default message, marker
                            // at the field position
                            diagnostics.push(unresolved_variable_diagnostic(
                                &schematic.path,
                                "Unresolved text variable".to_string(),
                                property.at,
                                format!(
                                    "{}#{}#{}",
                                    symbol.uuid.clone().unwrap_or_default(),
                                    property.key,
                                    schematic.path.display()
                                ),
                            ));
                        }
                    }

                    if let Some(lib_symbol) = symbol.lib_symbol.as_ref() {
                        for draw_item in lib_symbol
                            .units
                            .iter()
                            .flat_map(|unit| unit.draw_items.iter())
                            .filter(|draw_item| {
                                matches!(draw_item.kind.as_str(), "text" | "text_box")
                            })
                        {
                            let Some(text) = draw_item.text.as_deref() else {
                                continue;
                            };
                            let shown =
                                shown_lib_draw_text_with_state(project, sheet_path, symbol, &state, text);

                            if shown.contains("${") {
                                diagnostics.push(unresolved_variable_diagnostic(
                                    &schematic.path,
                                    "Unresolved text variable".to_string(),
                                    draw_item.at.map(|at| {
                                        crate::connectivity::project_symbol_pin_at(symbol, at)
                                    }),
                                    format!(
                                        "{}#{}#{}",
                                        symbol.uuid.clone().unwrap_or_default(),
                                        draw_item.kind,
                                        schematic.path.display()
                                    ),
                                ));
                            }
                        }
                    }
                }
                SchItem::Label(label) => {
                    for property in &label.properties {
                        if !property.visible || label_property_is_intersheet_refs(property) {
                            continue;
                        }
                        let shown = shown_label_property_text(project, sheet_path, label, property);

                        if shown.contains("${") {
                            diagnostics.push(unresolved_variable_diagnostic(
                                &schematic.path,
                                "Unresolved text variable".to_string(),
                                property.at,
                                format!(
                                    "{}#{}#{}",
                                    label.uuid.clone().unwrap_or_default(),
                                    property.key,
                                    schematic.path.display()
                                ),
                            ));
                        }
                    }
                }
                SchItem::Sheet(sheet) => {
                    for property in &sheet.properties {
                        let shown = shown_sheet_property_text(project, sheet_path, property);

                        if shown.contains("${") {
                            diagnostics.push(unresolved_variable_diagnostic(
                                &schematic.path,
                                "Unresolved text variable".to_string(),
                                property.at,
                                format!(
                                    "{}#{}#{}",
                                    sheet.uuid.clone().unwrap_or_default(),
                                    property.key,
                                    schematic.path.display()
                                ),
                            ));
                        }
                    }

                    if let Some(child_sheet_path) =
                        child_sheet_path_for_sheet(project, sheet_path, sheet)
                    {
                        for pin in &sheet.pins {
                            let shown = shown_text_item_text(project, child_sheet_path, &pin.name);

                            if shown.contains("${") {
                                diagnostics.push(unresolved_variable_diagnostic(
                                    &schematic.path,
                                    "Unresolved text variable".to_string(),
                                    Some(pin.at),
                                    format!(
                                        "{}#{}#{}",
                                        sheet.uuid.clone().unwrap_or_default(),
                                        pin.name,
                                        schematic.path.display()
                                    ),
                                ));
                            }
                        }
                    }
                }
                SchItem::Text(text) => {
                    let shown = shown_text_item_text(project, sheet_path, &text.text);

                    if shown.contains("${") {
                        diagnostics.push(unresolved_variable_diagnostic(
                            &schematic.path,
                            "Unresolved text variable".to_string(),
                            Some([text.at[0], text.at[1]]),
                            format!(
                                "{}#{}#{}",
                                text.uuid.clone().unwrap_or_default(),
                                text.text,
                                schematic.path.display()
                            ),
                        ));
                    }
                }
                SchItem::TextBox(text_box) => {
                    let shown = shown_text_item_text(project, sheet_path, &text_box.text);

                    if shown.contains("${") {
                        diagnostics.push(unresolved_variable_diagnostic(
                            &schematic.path,
                            "Unresolved text variable".to_string(),
                            Some(text_box.at),
                            format!(
                                "{}#{}#{}",
                                text_box.uuid.clone().unwrap_or_default(),
                                text_box.text,
                                schematic.path.display()
                            ),
                        ));
                    }
                }
                _ => {}
            }
        }
    }

    // upstream: ERC_TESTER::TestTextVars() drawing-sheet branch — the
    //   worksheet items are tested once per sheet in m_sheetList (markers
    //   appended to every sheet's screen), testAssertion (raw text) runs
    //   first and suppresses the unresolved check for that item.
    // upstream: the CLI jobs handler never loads the custom worksheet into
    //   the DS_DATA_MODEL singleton for ERC (only the GUI frame and plot
    //   InitRenderSettings do), so BuildDrawItemsList walks the built-in
    //   default worksheet — verified against kicad-cli with custom
    //   page_layout_descr_file fixtures (no DS markers emitted)
    if let Ok(raw_items) = project.default_drawing_sheet_text_items_for_erc() {
        if let Ok(shown_items) = project.default_drawing_sheet_shown_text_items_for_erc() {
            // Both lists come from the same parse in the same order.
            let paired_items: Vec<(&crate::worksheet::WorksheetTextItem, &str)> = raw_items
                .iter()
                .zip(shown_items.iter())
                .map(|(raw, shown)| (raw, shown.text.as_str()))
                .collect();
            for sheet_path in &project.sheet_paths {
                let Some(schematic) = project.schematic(&sheet_path.schematic_path) else {
                    continue;
                };
                for (item, shown) in &paired_items {
                    if parse_text_assertion(&item.text).is_some() {
                        continue;
                    }
                    if shown.contains("${") {
                        let diagnostic = unresolved_variable_diagnostic(
                            &schematic.path,
                            "Unresolved text variable in drawing sheet".to_string(),
                            Some(item.at),
                            format!("drawing-sheet:{}:{}", item.at[0].to_bits(), item.at[1].to_bits()),
                        );
                        diagnostics.push(diagnostic);
                    }
                }
            }
        }
    }

    diagnostics
}

fn shown_sheet_name(sheet: &crate::model::Sheet) -> Option<&str> {
    sheet.properties.iter().find_map(|property| {
        (property.kind == crate::model::PropertyKind::SheetName)
            .then_some(property.value.as_str())
            .or_else(|| {
                property
                    .key
                    .eq_ignore_ascii_case("Sheetname")
                    .then_some(property.value.as_str())
            })
    })
}

// Upstream parity: reduced local analogue for `ERC_TESTER::TestDuplicateSheetNames()`. This is
// not a 1:1 KiCad marker pass because the Rust tree still reports plain diagnostics and still
// reads the already-loaded sheet-name field text instead of the full `GetShownName()` display
// stack, but it preserves the exercised same-screen duplicate-name comparison and case-insensitive
// matching. Remaining divergence is path-sensitive shown-name exactness.
pub fn check_duplicate_sheet_names(project: &SchematicProject) -> Vec<Diagnostic> {
    let mut diagnostics = Vec::new();

    for schematic in &project.schematics {
        let sheets = schematic
            .screen
            .items
            .iter()
            .filter_map(|item| match item {
                SchItem::Sheet(sheet) => Some(sheet),
                _ => None,
            })
            .collect::<Vec<_>>();

        for (index, sheet) in sheets.iter().enumerate() {
            let Some(name) = shown_sheet_name(sheet) else {
                continue;
            };

            for other in sheets.iter().skip(index + 1) {
                let Some(other_name) = shown_sheet_name(other) else {
                    continue;
                };

                if !name.eq_ignore_ascii_case(other_name) {
                    continue;
                }

                diagnostics.push(Diagnostic {
                    severity: Severity::Error,
                    code: "erc-duplicate-sheet-name",
                    kind: crate::diagnostic::DiagnosticKind::Validation,
                    // upstream: ERC_ITEM default message; marker at
                    // the first sheet's position
                    message: "Duplicate sheet names within a given sheet".to_string(),
                    path: Some(schematic.path.clone()),
                    span: None,
                    line: None,
                    column: None,
                    marker_subgraph_rank: None,
                    marker_position_iu: Some(marker_iu(sheet.at)),
                    marker_identity: Some(format!(
                        "{}#{}#{}",
                        sheet.uuid.clone().unwrap_or_default(),
                        name,
                        schematic.path.display()
                    )),
                });
            }
        }
    }

    diagnostics
}

// Upstream parity: reduced local analogue for the exercised assertion-marker half of
// `ERC_TESTER::TestTextVars()`. This is not a 1:1 KiCad marker pass because the current tree
// still reports plain diagnostics and only covers the reduced worksheet `tbtext` slice instead of
// the full drawing-sheet draw-item model, but it preserves `${ERC_WARNING ...}` / `${ERC_ERROR
// ...}` handling on the exercised item families the local text-var walker now visits, including
// reduced drawing-sheet text. Remaining divergence is the broader unported assertion surface
// outside those item families.
pub fn check_text_assertions(project: &SchematicProject) -> Vec<Diagnostic> {
    let mut diagnostics = Vec::new();

    for schematic in &project.schematics {
        for item in &schematic.screen.items {
            match item {
                SchItem::Symbol(symbol) => {
                    for property in &symbol.properties {
                        if let Some((severity, message)) = parse_text_assertion(&property.value) {
                            diagnostics.push(text_assertion_diagnostic(
                                &schematic.path,
                                severity,
                                message,
                                property.at,
                                format!(
                                    "{}#{}#{}",
                                    symbol.uuid.clone().unwrap_or_default(),
                                    property.key,
                                    schematic.path.display()
                                ),
                            ));
                        }
                    }

                    if let Some(lib_symbol) = symbol.lib_symbol.as_ref() {
                        for draw_item in lib_symbol
                            .units
                            .iter()
                            .flat_map(|unit| unit.draw_items.iter())
                            .filter(|draw_item| {
                                matches!(draw_item.kind.as_str(), "text" | "text_box")
                            })
                        {
                            let Some(text) = draw_item.text.as_deref() else {
                                continue;
                            };

                            if let Some((severity, message)) = parse_text_assertion(text) {
                                diagnostics.push(text_assertion_diagnostic(
                                    &schematic.path,
                                    severity,
                                    message,
                                    Some(symbol.at),
                                    format!(
                                        "{}#{}#{}",
                                        symbol.uuid.clone().unwrap_or_default(),
                                        draw_item.kind,
                                        schematic.path.display()
                                    ),
                                ));
                            }
                        }
                    }
                }
                SchItem::Label(label) => {
                    for property in &label.properties {
                        if let Some((severity, message)) = parse_text_assertion(&property.value) {
                            diagnostics.push(text_assertion_diagnostic(
                                &schematic.path,
                                severity,
                                message,
                                property.at,
                                format!(
                                    "{}#{}#{}",
                                    label.uuid.clone().unwrap_or_default(),
                                    property.key,
                                    schematic.path.display()
                                ),
                            ));
                        }
                    }
                }
                SchItem::Sheet(sheet) => {
                    for property in &sheet.properties {
                        if let Some((severity, message)) = parse_text_assertion(&property.value) {
                            diagnostics.push(text_assertion_diagnostic(
                                &schematic.path,
                                severity,
                                message,
                                property.at,
                                format!(
                                    "{}#{}#{}",
                                    sheet.uuid.clone().unwrap_or_default(),
                                    property.key,
                                    schematic.path.display()
                                ),
                            ));
                        }
                    }
                }
                SchItem::Text(text) => {
                    if let Some((severity, message)) = parse_text_assertion(&text.text) {
                        diagnostics.push(text_assertion_diagnostic(
                            &schematic.path,
                            severity,
                            message,
                            Some([text.at[0], text.at[1]]),
                            format!(
                                "{}#{}#{}",
                                text.uuid.clone().unwrap_or_default(),
                                text.text,
                                schematic.path.display()
                            ),
                        ));
                    }
                }
                SchItem::TextBox(text_box) => {
                    if let Some((severity, message)) = parse_text_assertion(&text_box.text) {
                        diagnostics.push(text_assertion_diagnostic(
                            &schematic.path,
                            severity,
                            message,
                            Some(text_box.at),
                            format!(
                                "{}#{}#{}",
                                text_box.uuid.clone().unwrap_or_default(),
                                text_box.text,
                                schematic.path.display()
                            ),
                        ));
                    }
                }
                _ => {}
            }
        }
    }

    // upstream: testAssertion( nullptr, sheet, screen, ... ) per sheet —
    //   message gains the " (in drawing sheet)" suffix and the marker sits
    //   at the worksheet text position on every sheet's screen.
    if let Ok(items) = project.default_drawing_sheet_text_items_for_erc() {
        for sheet_path in &project.sheet_paths {
            let Some(schematic) = project.schematic(&sheet_path.schematic_path) else {
                continue;
            };
            for item in &items {
                if let Some((severity, message)) = parse_text_assertion(&item.text) {
                    let diagnostic = text_assertion_diagnostic(
                        &schematic.path,
                        severity,
                        format!("{message} (in drawing sheet)"),
                        Some(item.at),
                        format!(
                            "drawing-sheet:{}:{}",
                            item.at[0].to_bits(),
                            item.at[1].to_bits()
                        ),
                    );
                    diagnostics.push(diagnostic);
                }
            }
        }
    }

    diagnostics
}

// Upstream parity: reduced local analogue for `ERC_TESTER::TestMultiunitFootprints()`. This is
// not a 1:1 KiCad marker/ref-map pass because the current tree still groups through reduced loaded
// symbol occurrence snapshots instead of `SCH_REFERENCE_LIST`, but it preserves the exercised
// same-reference footprint mismatch rule. Remaining divergence is richer unit-name/sheet-path
// marker context.
pub fn check_multiunit_footprints(project: &SchematicProject) -> Vec<Diagnostic> {
    let mut diagnostics = Vec::new();
    let all_occurrences = collect_symbol_occurrences(project);
    let mut by_reference: BTreeMap<&str, Vec<&SymbolOccurrence>> = BTreeMap::new();

    for occurrence in all_occurrences.iter() {
        by_reference
            .entry(occurrence.reference.as_str())
            .or_default()
            .push(occurrence);
    }

    // upstream: SCH_SYMBOL::GetRef(sheet, true) appends the unit
    // sub-reference when the symbol has more than one unit
    let display_ref = |occurrence: &SymbolOccurrence| -> String {
        let mut name = occurrence.reference.clone();
        if occurrence.lib_unit_count.unwrap_or(0) > 1 {
            if let Some(unit) = occurrence.unit {
                if unit >= 1 {
                    name.push_str(&crate::model::letter_sub_reference(unit, 'A'));
                }
            }
        }
        name
    };

    for (reference, occurrences) in by_reference {
        let Some(first_with_footprint) = occurrences
            .iter()
            .find(|occurrence| !occurrence.footprint.is_empty())
        else {
            continue;
        };
        let _ = reference;

        for occurrence in occurrences.iter().skip(1) {
            if occurrence.footprint.is_empty()
                || occurrence.footprint == first_with_footprint.footprint
            {
                continue;
            }

            diagnostics.push(Diagnostic {
                severity: Severity::Error,
                code: "erc-different-unit-footprint",
                kind: crate::diagnostic::DiagnosticKind::Validation,
                message: format!(
                    "Different footprints assigned to {} and {}",
                    display_ref(first_with_footprint),
                    display_ref(occurrence)
                ),
                path: Some(occurrence.schematic_path.clone()),
                span: None,
                line: None,
                column: None,
                marker_subgraph_rank: None,
                // upstream: marker at the second unit's position
                marker_position_iu: Some(marker_iu(occurrence.at)),
                marker_identity: Some(format!(
                    "{}#{}#{}",
                    occurrence.uuid.clone().unwrap_or_default(),
                    display_ref(occurrence),
                    occurrence.schematic_path.display()
                )),
            });
        }
    }

    diagnostics
}

// Upstream parity: reduced local analogue for `ERC_TESTER::TestMissingUnits()`. This is not a 1:1
// KiCad reference-list pass because the current tree still groups through reduced loaded symbol
// occurrence snapshots and reports a simpler diagnostic message, but it preserves the exercised
// same-reference missing-unit check against linked library unit counts. Remaining divergence is
// richer unit-display-name/sheet-path marker context.
// upstream: ERC_TESTER::TestMissingUnits()
// parity_status: partial
// local_kind: upstream-native
// divergence: groups come from reduced symbol occurrences instead of the live
//   `m_refMap`; unit display names use the project subpart first-id letter
//   without the separator (GetUnitDisplayName with aAddSeparator=false)
// local_only_reason: none
// replaced_by: none
// remove_when: none
pub fn check_missing_units(project: &SchematicProject) -> Vec<Diagnostic> {
    fn unit_display_name(project: &SchematicProject, unit: i32) -> String {
        let first_id = project
            .project
            .as_ref()
            .map(|settings| settings.schematic.subpart_first_id)
            .unwrap_or(i32::from(b'A'));
        char::from_u32((first_id + unit - 1) as u32)
            .map(|c| c.to_string())
            .unwrap_or_default()
    }

    fn format_unit_list(project: &SchematicProject, units: &std::collections::BTreeSet<i32>) -> String {
        let mut list = String::from("[ ");
        for (index, unit) in units.iter().enumerate() {
            if index == 3 {
                list.push_str("...");
                break;
            }
            list.push_str(&unit_display_name(project, *unit));
            list.push_str(", ");
        }
        // Upstream truncates the final ", " (or trailing dots) by two chars.
        let truncate_to = list.len().saturating_sub(2);
        list.truncate(truncate_to);
        list.push_str(" ]");
        list
    }

    let mut diagnostics = Vec::new();
    let all_occurrences = collect_symbol_occurrences(project);
    let mut by_reference: BTreeMap<&str, Vec<&SymbolOccurrence>> = BTreeMap::new();

    for occurrence in all_occurrences.iter() {
        by_reference
            .entry(occurrence.reference.as_str())
            .or_default()
            .push(occurrence);
    }

    for (reference, occurrences) in by_reference {
        // AppendMultiUnitSymbol() skips unannotated references.
        if reference.ends_with('?') {
            continue;
        }

        let Some(lib_unit_count) = occurrences
            .iter()
            .find_map(|occurrence| occurrence.lib_unit_count)
        else {
            continue;
        };

        if lib_unit_count <= 1 {
            continue;
        }

        // Upstream skips the reference when the placed-unit count equals the
        // library unit count, even if the placed units are duplicated.
        if occurrences.len() == lib_unit_count {
            continue;
        }

        let present_units = occurrences
            .iter()
            .filter_map(|occurrence| occurrence.unit)
            .collect::<std::collections::BTreeSet<_>>();
        let missing_units: std::collections::BTreeSet<i32> = (1..=lib_unit_count as i32)
            .filter(|unit| !present_units.contains(unit))
            .collect();

        if missing_units.is_empty() {
            continue;
        }

        let first_path = occurrences
            .first()
            .map(|occurrence| occurrence.schematic_path.clone());

        // upstream: TestMissingUnits() markers sit at
        //   refList.GetItem(0).GetSymbol()->GetPosition(), i.e. the first
        //   occurrence in sheet order + R-tree traversal order
        let base_occurrence = occurrences
            .iter()
            .min_by_key(|occurrence| (occurrence.sheet_ordinal, occurrence.traversal_rank));

        let report = |diagnostics: &mut Vec<Diagnostic>,
                      code: &'static str,
                      severity: Severity,
                      message: String| {
            diagnostics.push(Diagnostic {
                severity,
                code,
                kind: crate::diagnostic::DiagnosticKind::Validation,
                message,
                path: first_path.clone(),
                span: None,
                line: None,
                column: None,
                marker_subgraph_rank: None,
                marker_position_iu: base_occurrence.map(|occurrence| marker_iu(occurrence.at)),
                marker_identity: base_occurrence.map(|occurrence| {
                    occurrence
                        .uuid
                        .clone()
                        .unwrap_or_else(|| occurrence.reference.clone())
                }),
            });
        };

        let mut diagnostics_for_ref = Vec::new();
        report(
            &mut diagnostics_for_ref,
            "erc-missing-unit",
            Severity::Warning,
            format!(
                "Symbol {reference} has unplaced units {}",
                format_unit_list(project, &missing_units)
            ),
        );

        let mut missing_power = std::collections::BTreeSet::new();
        let mut missing_input = std::collections::BTreeSet::new();
        let mut missing_bidi = std::collections::BTreeSet::new();

        for occurrence in &occurrences {
            for (pin_unit, electrical_type) in &occurrence.lib_graphical_pins {
                if *pin_unit != 0 && !missing_units.contains(pin_unit) {
                    continue;
                }
                let units_to_mark: Vec<i32> = if *pin_unit == 0 {
                    missing_units.iter().copied().collect()
                } else {
                    vec![*pin_unit]
                };
                for unit in units_to_mark {
                    match electrical_type.as_str() {
                        "power_in" => {
                            missing_power.insert(unit);
                        }
                        "input" => {
                            missing_input.insert(unit);
                        }
                        "bidirectional" => {
                            missing_bidi.insert(unit);
                        }
                        _ => {}
                    }
                }
            }
        }

        if !missing_power.is_empty() {
            report(
                &mut diagnostics_for_ref,
                "erc-missing-power-pin",
                Severity::Error,
                format!(
                    "Symbol {reference} has input power pins in units {} that are not placed",
                    format_unit_list(project, &missing_power)
                ),
            );
        }
        if !missing_input.is_empty() {
            report(
                &mut diagnostics_for_ref,
                "erc-missing-input-pin",
                Severity::Warning,
                format!(
                    "Symbol {reference} has input pins in units {} that are not placed",
                    format_unit_list(project, &missing_input)
                ),
            );
        }
        if !missing_bidi.is_empty() {
            report(
                &mut diagnostics_for_ref,
                "erc-missing-bidi-pin",
                Severity::Warning,
                format!(
                    "Symbol {reference} has bidirectional pins in units {} that are not placed",
                    format_unit_list(project, &missing_bidi)
                ),
            );
        }

        diagnostics.extend(diagnostics_for_ref);
    }

    diagnostics
}

// upstream: ERC_TESTER::TestMissingNetclasses()
// parity_status: partial
// local_kind: upstream-native
// divergence: item iteration is project sheet paths x screen file order
//   instead of m_sheetList x EE_RTREE order; marker rows carry the item
//   position but no subgraph rank (upstream markers enter visitMarkers
//   without graph ranks either); defined-netclass lookup uses the reduced
//   companion-project netclass set instead of full NET_SETTINGS patterns
// local_only_reason: none
// replaced_by: none
// remove_when: none
pub fn check_missing_netclasses(project: &SchematicProject) -> Vec<Diagnostic> {
    let mut diagnostics = Vec::new();
    let default_netclass = project
        .project
        .as_ref()
        .map(|project| project.default_netclass().to_string())
        .unwrap_or_else(|| "Default".to_string());

    for sheet_path in &project.sheet_paths {
        let Some(schematic) = project.schematic(&sheet_path.schematic_path) else {
            continue;
        };

        for item in &schematic.screen.items {
            // upstream: SCH_MARKER( ercItem, item->GetPosition() )
            let item_position = match item {
                SchItem::Symbol(symbol) => symbol.at,
                SchItem::Label(label) => label.at,
                SchItem::Sheet(sheet) => sheet.at,
                _ => [0.0, 0.0],
            };
            let mut check_value = |value: String| {
                if value.is_empty() || value == default_netclass {
                    return;
                }

                if project
                    .project
                    .as_ref()
                    .is_some_and(|project| project.has_netclass(&value))
                {
                    return;
                }

                diagnostics.push(Diagnostic {
                    severity: Severity::Error,
                    code: "erc-undefined-netclass",
                    kind: crate::diagnostic::DiagnosticKind::Validation,
                    message: format!("Netclass {value} is not defined"),
                    path: Some(schematic.path.clone()),
                    span: None,
                    line: None,
                    column: None,
                    marker_subgraph_rank: None,
                    marker_position_iu: Some(marker_iu(item_position)),
                    marker_identity: None,
                });
            };

            // upstream: RunOnChildren( NO_RECURSE ) over SCH_FIELD_T children
            //   with GetCanonicalName() == "Netclass" (label-parent
            //   "Net Class" maps to "Netclass" upstream).
            match item {
                SchItem::Symbol(symbol) => {
                    for property in &symbol.properties {
                        if property.canonical_name(false) != "Netclass" {
                            continue;
                        }
                        check_value(shown_symbol_property_text(
                            project, sheet_path, symbol, property,
                        ));
                    }
                }
                SchItem::Label(label) => {
                    for property in &label.properties {
                        if property.canonical_name(true) != "Netclass" {
                            continue;
                        }
                        check_value(shown_label_property_text(
                            project, sheet_path, label, property,
                        ));
                    }
                }
                SchItem::Sheet(sheet) => {
                    for property in &sheet.properties {
                        if property.canonical_name(false) != "Netclass" {
                            continue;
                        }
                        check_value(shown_sheet_property_text(project, sheet_path, property));
                    }
                }
                _ => {}
            }
        }
    }

    diagnostics
}

// Upstream parity: reduced local analogue for `ERC_TESTER::TestLabelMultipleWires()`. This is not
// a 1:1 KiCad overlapping-item pass because the current tree still uses reduced graph label links
// instead of live graph-owned text items, but it preserves the exercised local-label rule: a label
// touching more than one non-endpoint wire segment is an ERC error. Remaining divergence is the
// fuller live label item owner and marker attachment.
pub fn check_label_multiple_wires(project: &SchematicProject) -> Vec<Diagnostic> {
    let mut diagnostics = Vec::new();
    let graph = project.reduced_project_net_graph(false);

    for event in reduced_project_label_multiple_wire_events(&graph) {
        let (report_x, report_y) = marker_iu_from_point_key(event.at);
        let identity = format!(
            "label-multiple:{}:{},{}:{}",
            event.diagnostic_path.display(),
            report_x,
            report_y,
            event.at.0
        );
        diagnostics.push(Diagnostic {
            severity: Severity::Error,
            code: "erc-label-multiple-wires",
            kind: crate::diagnostic::DiagnosticKind::Validation,
            message: format!(
                "Label connects more than one wire at {}, {}",
                report_x, report_y
            ),
            path: Some(event.diagnostic_path),
            span: None,
            line: None,
            column: None,
            marker_subgraph_rank: None,
            // upstream: marker at the label connection point
            marker_position_iu: Some((report_x, report_y)),
            marker_identity: Some(identity),
        });
    }

    diagnostics
}

// upstream: ERC_TESTER::TestFourWayJunction() — per sheet occurrence, a
//   connection map from each point to its items: symbol pins (one per
//   pin stack per parent symbol, visible pin preferred) plus every
//   non-graphic SCH_LINE connection point (wires and buses both count).
//   Four or more items at a point is an error. (Upstream does not call
//   JUNCTION_HELPERS::AnalyzePoint here; that port lives in
//   crate::junction_helpers for its PreviewJunctions-side semantics.)
// parity_status: partial
// local_kind: upstream-native
// divergence: markers are reduced diagnostics instead of live
//   SCH_MARKER/ERC_ITEM owners; marker item selection (first four
//   entries) is not carried on the diagnostic. Pin iteration uses the
//   occurrence-projected pin list in screen order.
// local_only_reason: none
// replaced_by: none
// remove_when: none
pub fn check_four_way_junction(project: &SchematicProject) -> Vec<Diagnostic> {
    #[derive(Clone, Copy)]
    enum ConnItem {
        Pin { parent: usize, visible: bool },
        Line,
    }

    let mut diagnostics = Vec::new();

    for sheet_path in &project.sheet_paths {
        let Some(schematic) = project.schematic(&sheet_path.schematic_path) else {
            continue;
        };

        let mut conn_map: std::collections::BTreeMap<
            crate::connectivity::PointKey,
            Vec<ConnItem>,
        > = std::collections::BTreeMap::new();

        for (index, item) in schematic.screen.items.iter().enumerate() {
            let SchItem::Symbol(symbol) = item else {
                continue;
            };
            for pin in crate::connectivity::projected_symbol_pin_info_for_sheet(symbol, sheet_path) {
                let entry = conn_map.entry(point_key(pin.at)).or_default();
                // Only one pin per pin stack (per parent symbol); an
                // invisible incumbent is replaced by a visible pin.
                if let Some(existing) = entry.iter_mut().find(|existing| {
                    matches!(existing, ConnItem::Pin { parent, .. } if *parent == index)
                }) {
                    if let ConnItem::Pin { visible, .. } = existing
                        && !*visible
                        && pin.visible
                    {
                        *visible = true;
                    }
                    continue;
                }
                entry.push(ConnItem::Pin {
                    parent: index,
                    visible: pin.visible,
                });
            }
        }

        for item in &schematic.screen.items {
            let points: &[Vec<[f64; 2]>] = match item {
                SchItem::Wire(line) => std::slice::from_ref(&line.points),
                SchItem::Bus(line) => std::slice::from_ref(&line.points),
                _ => continue,
            };
            for points in points {
                if points.len() == 1 {
                    // upstream SCH_LINE connection points are {start, end}
                    // even for a degenerate segment.
                    conn_map
                        .entry(point_key(points[0]))
                        .or_default()
                        .push(ConnItem::Line);
                    conn_map
                        .entry(point_key(points[0]))
                        .or_default()
                        .push(ConnItem::Line);
                    continue;
                }
                for pair in points.windows(2) {
                    for point in pair {
                        conn_map
                            .entry(point_key(*point))
                            .or_default()
                            .push(ConnItem::Line);
                    }
                }
            }
        }

        for (at, items) in &conn_map {
            if items.len() >= 4 {
                // upstream: message carries IU integer coordinates (%d, %d)
                let (report_x, report_y) = marker_iu_from_point_key(*at);
                diagnostics.push(Diagnostic {
                    severity: Severity::Error,
                    code: "erc-four-way-junction",
                    kind: crate::diagnostic::DiagnosticKind::Validation,
                    message: format!("Four items connected at {}, {}", report_x, report_y),
                    path: Some(sheet_path.schematic_path.clone()),
                    span: None,
                    line: None,
                    column: None,
                    marker_subgraph_rank: None,
                    // upstream: marker at the junction point
                    marker_position_iu: Some((report_x, report_y)),
                    marker_identity: Some(format!(
                        "four-way:{}:{},{}",
                        sheet_path.schematic_path.display(),
                        report_x,
                        report_y
                    )),
                });
            }
        }
    }

    diagnostics
}

// Upstream parity: reduced local analogue for `ERC_TESTER::TestNoConnectPins()`. This is not a
// 1:1 KiCad connectable-item walk because the Rust tree still lacks the full item connectivity API,
// but it now uses graph-owned symbol-pin inventories, graph-owned point ownership, and
// graph-carried sheet-instance identity instead of re-entering loaded sheet traversal just to
// recover occurrence ownership. Remaining divergence is fuller connectable-item coverage and
// marker attachment beyond the exercised rule.
pub fn check_no_connect_pins(project: &SchematicProject) -> Vec<Diagnostic> {
    let mut diagnostics = Vec::new();
    let graph = project.reduced_project_net_graph(false);
    let mut seen: std::collections::BTreeMap<
        String,
        std::collections::BTreeSet<crate::connectivity::PointKey>,
    >
        = std::collections::BTreeMap::new();

    // upstream: ERC_TESTER::TestNoConnectPins() geometric point map —
    // NC pins seed the map, connectable items join existing points; a
    // point with any non-NC item yields exactly one error. Qualified
    // points are computed by the graph builder over final components.
    let qualified_points =
        crate::connectivity::reduced_project_nc_pin_connected_points(&graph);

    for pin in reduced_project_symbol_pin_inventories(&graph)
        .iter()
        .flat_map(|inventory| inventory.pins.iter())
    {
        if pin.electrical_type.as_deref() != Some("no_connect")
            || !qualified_points
                .get(pin.sheet_instance_path.as_str())
                .is_some_and(|points| points.contains(&pin.at))
            || seen
                .get(pin.sheet_instance_path.as_str())
                .is_some_and(|points| points.contains(&pin.at))
        {
            continue;
        }
        if !seen.contains_key(pin.sheet_instance_path.as_str()) {
            seen.insert(pin.sheet_instance_path.clone(), BTreeSet::new());
        }
        seen.get_mut(pin.sheet_instance_path.as_str())
            .expect("nc-seen sheet bucket just ensured")
            .insert(pin.at);

        diagnostics.push(Diagnostic {
            severity: Severity::Error,
            code: "erc-nc-pin-connected",
            kind: crate::diagnostic::DiagnosticKind::Validation,
            message: "Pin with 'no connection' type is connected".to_string(),
            path: Some(pin.schematic_path.clone()),
            span: None,
            line: None,
            column: None,
            marker_subgraph_rank: None,
            marker_position_iu: Some(marker_iu_from_point_key(pin.at)),
            marker_identity: Some(format!(
                "{}#{}#{}",
                pin.symbol_uuid.clone().unwrap_or_default(),
                pin.number.clone().unwrap_or_default(),
                pin.schematic_path.display()
            )),
        });
    }

    diagnostics
}

// Upstream parity: reduced local analogue for `CONNECTION_GRAPH::ercCheckNoConnects()`. This is
// not a 1:1 KiCad subgraph/item-marker pass because the Rust tree still lacks full
// `CONNECTION_SUBGRAPH` objects and hier-port child-subgraph traversal. It now starts from shared
// graph-owned no-connect-item identity plus same-name grouping instead of rebuilding the rule from
// per-sheet connection components, and now also follows `RunERC()`-style reused-screen
// de-duplication through the shared reduced driver owner. It covers both exercised upstream
// branches:
// - connected no-connect markers on same-name nets
// - dangling no-connect markers with no pins or labels
// - plain one-pin dangling subgraphs without a no-connect marker
// instead of leaving the reduced ERC path on the older connected-only point-local check. Same-name
// grouping on the real graph path now also keys from the graph-owned reduced driver connection
// name instead of the parallel reduced subgraph `name` field, and no-connect pin presence plus the
// exercised dangling-pin and multi-pin power-symbol branches now read graph-owned base-pin payload
// instead of re-walking projected symbol pins at report time. The remaining dangling-pin
// same-name label cache now also comes from graph-owned label links instead of rescanning
// schematics. Remaining divergence is the fuller hier-pin traversal and marker attachment path.
pub fn check_no_connect_markers(project: &SchematicProject) -> Vec<Diagnostic> {
    let mut diagnostics = Vec::new();
    let graph = project.reduced_project_net_graph(false);

    for event in reduced_project_no_connect_events(&graph) {
        match event {
            crate::connectivity::ReducedProjectNoConnectEvent::MarkerDangling {
                diagnostic_path,
            } => diagnostics.push(Diagnostic {
                severity: Severity::Warning,
                code: "erc-no-connect-dangling",
                kind: crate::diagnostic::DiagnosticKind::Validation,
                message: "Unconnected \"no connection\" flag".to_string(),
                path: Some(diagnostic_path),
                span: None,
                line: None,
                column: None,
                marker_subgraph_rank: None,
                marker_position_iu: None,
                marker_identity: None,
            }),
            crate::connectivity::ReducedProjectNoConnectEvent::MarkerConnected {
                diagnostic_path,
            } => diagnostics.push(Diagnostic {
                severity: Severity::Error,
                code: "erc-no-connect-connected",
                kind: crate::diagnostic::DiagnosticKind::Validation,
                message: "A pin with a \"no connection\" flag is connected".to_string(),
                path: Some(diagnostic_path),
                span: None,
                line: None,
                column: None,
                marker_subgraph_rank: None,
                marker_position_iu: None,
                marker_identity: None,
            }),
            crate::connectivity::ReducedProjectNoConnectEvent::PinNotConnected {
                diagnostic_path,
                pin_at,
                pin_identity,
                subgraph_rank,
            } => diagnostics.push(Diagnostic {
                severity: Severity::Error,
                code: "erc-pin-not-connected",
                kind: crate::diagnostic::DiagnosticKind::Validation,
                message: "Pin not connected".to_string(),
                path: Some(diagnostic_path),
                span: None,
                line: None,
                column: None,
                marker_subgraph_rank: Some(subgraph_rank),
                marker_position_iu: Some(marker_iu_from_point_key(pin_at)),
                marker_identity: Some(pin_identity),
            }),
        }
    }

    diagnostics
}

// upstream: CONNECTION_GRAPH::ercCheckLabels diagnostic presentation branch
// parity_status: partial
// local_kind: upstream-native
// divergence: connectivity emits reduced-owner events; full marker attachment and live SCH_TEXT
// identity are not implemented
pub fn check_label_connectivity(project: &SchematicProject) -> Vec<Diagnostic> {
    let mut diagnostics = Vec::new();
    let graph = project.reduced_project_net_graph(false);

    for event in reduced_project_label_connectivity_diagnostics(&graph) {
        let (severity, code, message) = match event.kind {
            crate::connectivity::ReducedProjectLabelConnectivityDiagnosticKind::NotConnected => {
                (Severity::Error, "erc-label-dangling", "Label not connected")
            }
            crate::connectivity::ReducedProjectLabelConnectivityDiagnosticKind::SinglePin => (
                Severity::Warning,
                "erc-isolated-pin-label",
                "Label connected to only one pin",
            ),
        };

        diagnostics.push(Diagnostic {
            severity,
            code,
            kind: crate::diagnostic::DiagnosticKind::Validation,
            message: message.to_string(),
            path: Some(event.diagnostic_path),
            span: None,
            line: None,
            column: None,
            marker_subgraph_rank: Some(event.subgraph_rank),
            marker_position_iu: Some(marker_iu_from_point_key(event.at)),
            marker_identity: Some(event.identity),
        });
    }

    diagnostics
}

// Upstream parity: reduced local analogue for `CONNECTION_GRAPH::ercCheckDirectiveLabels()`. This
// is not a 1:1 KiCad `SCH_TEXT::IsDangling()`/marker path because the Rust tree still runs through
// reduced graph-owned directive-label links instead of live graph-owned text items. It exists so
// directive labels now participate in the same shared connectivity owner as the other graph-backed
// label checks instead of remaining an uncovered `RunERC()` branch.
pub fn check_directive_labels(project: &SchematicProject) -> Vec<Diagnostic> {
    let mut diagnostics = Vec::new();
    let graph = project.reduced_project_net_graph(false);

    for label in reduced_project_dangling_directive_label_links(&graph) {
        diagnostics.push(Diagnostic {
            severity: Severity::Error,
            code: "erc-label-dangling",
            kind: crate::diagnostic::DiagnosticKind::Validation,
            message: "Label not connected".to_string(),
            path: Some(label.schematic_path.clone()),
            span: None,
            line: None,
            column: None,
            marker_subgraph_rank: None,
            marker_position_iu: None,
            marker_identity: None,
        });
    }

    diagnostics
}

// Upstream parity: reduced local analogue for the wire/bus-entry part of
// `CONNECTION_GRAPH::ercCheckDanglingWireEndpoints()`. This is not a 1:1 KiCad endpoint-owner path
// because the Rust tree still uses reduced stored wire-item endpoints instead of live dangling
// flags on `SCH_LINE` / bus-entry items. It now runs on shared reduced project subgraphs instead
// of rebuilding from a per-sheet point snapshot, and now also follows `RunERC()`-style
// reused-screen driver de-duplication through the shared graph owner. Remaining divergence is
// fuller bus-layer/item ownership beyond the current reduced endpoint carrier.
pub fn check_dangling_wire_endpoints(project: &SchematicProject) -> Vec<Diagnostic> {
    let mut diagnostics = Vec::new();

    let graph = project.reduced_project_net_graph(false);
    for endpoint in reduced_project_dangling_wire_endpoint_events(&graph) {
        diagnostics.push(Diagnostic {
            severity: Severity::Warning,
            code: "erc-unconnected-wire-endpoint",
            kind: crate::diagnostic::DiagnosticKind::Validation,
            message: if endpoint.is_bus_entry {
                "Unconnected wire to bus entry".to_string()
            } else {
                "Unconnected wire endpoint".to_string()
            },
            path: Some(endpoint.diagnostic_path.clone()),
            span: None,
            line: None,
            column: None,
            marker_subgraph_rank: Some(endpoint.subgraph_rank),
            marker_position_iu: Some(marker_iu_from_point_key(endpoint.at)),
            marker_identity: Some(endpoint.identity.clone()),
        });
    }

    diagnostics
}

// Upstream parity: reduced local analogue for the wire/bus-entry part of
// `CONNECTION_GRAPH::ercCheckFloatingWires()`. This is not a 1:1 KiCad subgraph-driver pass
// because the Rust tree still treats "floating" as a reduced shared subgraph with wire-item
// membership but without a full graph-owned driver object. It now runs on shared reduced project
// subgraphs instead of rebuilding wire components per sheet, and now also follows `RunERC()`-style
// reused-screen driver de-duplication through that shared owner. Remaining divergence is fuller
// driver ownership and bus-layer semantics beyond the current reduced wire-item carrier.
pub fn check_floating_wires(project: &SchematicProject) -> Vec<Diagnostic> {
    let mut diagnostics = Vec::new();

    let graph = project.reduced_project_net_graph(false);

    for floating_wire in reduced_project_floating_wire_events(&graph) {
        diagnostics.push(Diagnostic {
            severity: Severity::Error,
            code: "erc-wire-dangling",
            kind: crate::diagnostic::DiagnosticKind::Validation,
            message: "Wires not connected to anything".to_string(),
            path: floating_wire.diagnostic_path,
            span: None,
            line: None,
            column: None,
            marker_subgraph_rank: Some(floating_wire.subgraph_rank),
            marker_position_iu: Some(marker_iu_from_point_key(floating_wire.at)),
            marker_identity: Some(floating_wire.identity),
        });
    }

    diagnostics
}

// Upstream parity: reduced local helper for the parent-sheet-pin query inside
// Upstream parity: reduced local analogue for `CONNECTION_GRAPH::ercCheckHierSheets()`. This is
// not a 1:1 KiCad marker/`GetShownText()` path because the Rust tree still uses reduced sheet-path
// helpers and lacks full sheet-pin / marker owners, but it now compares both parent sheet pins and
// child hierarchical labels through shared graph-owned hierarchy-link payload instead of rescanning
// child schematics and recomputing shown text inside ERC. Root-sheet hierarchical-label diagnostics
// are emitted in simulated OfType traversal order (upstream iterates
// Items().OfType(SCH_HIER_LABEL_T) in ercCheckHierSheets). It also asks a
// shared graph-owned helper whether parent sheet pins belong to a broader subgraph instead of
// embedding the reduced subgraph-membership test inside ERC. Remaining divergence is fuller marker
// attachment and item ownership parity.
pub fn check_hierarchical_sheets(project: &SchematicProject) -> Vec<Diagnostic> {
    let mut diagnostics = Vec::new();
    let graph = project.reduced_project_net_graph(false);

    for event in reduced_project_hierarchical_sheet_events(project, &graph) {
        match event {
            crate::connectivity::ReducedProjectHierarchicalSheetEvent::RootHierLabel {
                name,
                diagnostic_path,
                at,
            } => diagnostics.push(Diagnostic {
                severity: Severity::Error,
                code: "erc-pin-not-connected",
                kind: crate::diagnostic::DiagnosticKind::Validation,
                message: format!(
                    "Hierarchical label '{}' in root sheet cannot be connected to non-existent parent sheet",
                    name
                ),
                path: Some(diagnostic_path.clone()),
                span: None,
                line: None,
                column: None,
                marker_subgraph_rank: None,
                // upstream: marker at the label position (ercCheckHierSheets)
                marker_position_iu: Some(marker_iu_from_point_key(at)),
                marker_identity: Some(format!("{:?}:{:?}:{}", diagnostic_path, at, name)),
            }),
            crate::connectivity::ReducedProjectHierarchicalSheetEvent::DanglingSheetPin {
                name,
                diagnostic_path,
                at,
            } => diagnostics.push(Diagnostic {
                severity: Severity::Error,
                code: "erc-pin-not-connected",
                kind: crate::diagnostic::DiagnosticKind::Validation,
                // upstream: ERCE_PIN_NOT_CONNECTED default message
                message: "Pin not connected".to_string(),
                path: Some(diagnostic_path.clone()),
                span: None,
                line: None,
                column: None,
                marker_subgraph_rank: None,
                marker_position_iu: Some(marker_iu_from_point_key(at)),
                marker_identity: Some(format!("{:?}:{:?}:{}", diagnostic_path, at, name)),
            }),
            crate::connectivity::ReducedProjectHierarchicalSheetEvent::MissingChildLabel {
                name,
                diagnostic_path,
                at,
            } => diagnostics.push(Diagnostic {
                severity: Severity::Error,
                code: "erc-hier-label-mismatch",
                kind: crate::diagnostic::DiagnosticKind::Validation,
                message: format!(
                    "Sheet pin {name} has no matching hierarchical label inside the sheet"
                ),
                path: Some(diagnostic_path.clone()),
                span: None,
                line: None,
                column: None,
                marker_subgraph_rank: None,
                marker_position_iu: Some(marker_iu_from_point_key(at)),
                marker_identity: Some(format!("{:?}:{:?}:{}", diagnostic_path, at, name)),
            }),
            crate::connectivity::ReducedProjectHierarchicalSheetEvent::MissingParentPin {
                name,
                diagnostic_path,
                at,
            } => diagnostics.push(Diagnostic {
                severity: Severity::Error,
                code: "erc-hier-label-mismatch",
                kind: crate::diagnostic::DiagnosticKind::Validation,
                message: format!(
                    "Hierarchical label {name} has no matching sheet pin in the parent sheet"
                ),
                path: Some(diagnostic_path.clone()),
                span: None,
                line: None,
                column: None,
                marker_subgraph_rank: None,
                marker_position_iu: Some(marker_iu_from_point_key(at)),
                marker_identity: Some(format!("{:?}:{:?}:{}", diagnostic_path, at, name)),
            }),
        }
    }

    // upstream: CONNECTION_GRAPH::ercCheckHierSheets() iterates the top-level
    // sheet's hierarchical labels via Items().OfType(SCH_HIER_LABEL_T) —
    // EE_RTREE iterator order — not graph-event order. Reorder the
    // RootHierLabel diagnostics among themselves by simulated traversal
    // rank on the load tree (the set is unchanged; generation order now
    // follows the upstream iteration owner).
    {
        use std::collections::HashMap;
        let mut traversal_rank: HashMap<
            std::path::PathBuf,
            std::rc::Rc<HashMap<(i32, i32), usize>>,
        > = HashMap::new();
        for schematic in &project.schematics {
            traversal_rank.insert(
                schematic.path.clone(),
                project.cached_label_traversal_ranks(schematic),
            );
        }
        let is_root_hier = |diag: &Diagnostic| {
            diag.code == "erc-pin-not-connected"
                && diag
                    .message
                    .starts_with("Hierarchical label '")
        };
        let mut positions: Vec<usize> = diagnostics
            .iter()
            .enumerate()
            .filter(|(_, diag)| is_root_hier(diag))
            .map(|(index, _)| index)
            .collect();
        if positions.len() > 1 {
            let mut ordered: Vec<Diagnostic> = positions
                .iter()
                .map(|&index| diagnostics[index].clone())
                .collect();
            ordered.sort_by_cached_key(|diag| {
                diag.marker_position_iu
                    .and_then(|pos| {
                        diag.path
                            .as_ref()
                            .and_then(|path| {
                                traversal_rank
                                    .get(path)
                                    .and_then(|by_pos| by_pos.get(&pos))
                            })
                    })
                    .copied()
                    .unwrap_or(usize::MAX)
            });
            for (slot, diag) in positions.drain(..).zip(ordered) {
                diagnostics[slot] = diag;
            }
        }
    }

    diagnostics
}

// Upstream parity: reduced local analogue for `CONNECTION_GRAPH::ercCheckBusToNetConflicts()`.
// This is not a 1:1 KiCad subgraph/`SCH_CONNECTION` pass because the Rust tree still keeps
// reduced text-item and bus-member snapshots instead of live item-owned connections. It now
// classifies bus-vs-net ownership from shared reduced subgraph item membership instead of
// rescanning labels and sheet pins out of the schematic, and it still follows `RunERC()`-style
// reused-screen driver de-duplication through the shared reduced graph owner. Remaining divergence
// is fuller member-aware bus semantics plus the still-missing live item pointers on subgraphs.
pub fn check_bus_to_net_conflicts(project: &SchematicProject) -> Vec<Diagnostic> {
    let mut diagnostics = Vec::new();

    let graph = project.reduced_project_net_graph(false);

    for conflict in reduced_project_bus_to_net_conflicts(&graph) {
        let identity_path = conflict
            .diagnostic_path
            .as_ref()
            .map(|path| path.display().to_string())
            .unwrap_or_default();
        diagnostics.push(Diagnostic {
            severity: Severity::Error,
            code: "erc-bus-to-net-conflict",
            kind: crate::diagnostic::DiagnosticKind::Validation,
            message: "Invalid connection between bus and net items".to_string(),
            path: conflict.diagnostic_path,
            span: None,
            line: None,
            column: None,
            marker_subgraph_rank: None,
            // upstream: marker at the first net item's position
            marker_position_iu: Some(marker_iu_from_point_key(conflict.at)),
            marker_identity: Some(format!(
                "bus-to-net:{}:{}:{}",
                identity_path, conflict.at.0, conflict.at.1
            )),
        });
    }

    diagnostics
}

// Upstream parity: reduced local analogue for `CONNECTION_GRAPH::ercCheckBusToBusConflicts()`.
// This is not a 1:1 KiCad bus-member connection pass because the Rust tree still keeps reduced
// per-text connection objects instead of full live `SCH_CONNECTION` ownership. It now picks the
// bus label and port from shared reduced connection owners on the subgraph instead of rescanning
// schematic items, and still compares direct shared member `Name()` values from those reduced
// member objects instead of bare repo-local string rescans. It also follows `RunERC()`-style
// reused-screen driver de-duplication through the shared reduced graph owner. Remaining divergence
// is fuller resolved member-object ownership beyond this reduced direct-member-name overlap check.
pub fn check_bus_to_bus_conflicts(project: &SchematicProject) -> Vec<Diagnostic> {
    let mut diagnostics = Vec::new();

    let graph = project.reduced_project_net_graph(false);

    for conflict in reduced_project_bus_to_bus_conflicts(&graph) {
        let identity_path = conflict
            .diagnostic_path
            .as_ref()
            .map(|path| path.display().to_string())
            .unwrap_or_default();
        diagnostics.push(Diagnostic {
            severity: Severity::Error,
            code: "erc-bus-to-bus-conflict",
            kind: crate::diagnostic::DiagnosticKind::Validation,
            // upstream: ERCE_BUS_TO_BUS_CONFLICT default message
            message: "Buses are graphically connected but share no bus members".to_string(),
            path: conflict.diagnostic_path,
            span: None,
            line: None,
            column: None,
            marker_subgraph_rank: None,
            // upstream: marker at the bus label's position
            marker_position_iu: Some(marker_iu(conflict.label_at)),
            marker_identity: Some(format!(
                "bus-to-bus:{}:{}:{}",
                identity_path,
                conflict.label_at[0].to_bits(),
                conflict.label_at[1].to_bits()
            )),
        });
    }

    diagnostics
}

// Upstream parity: reduced local analogue for `CONNECTION_GRAPH::ercCheckBusToBusEntryConflicts()`.
// This is not a 1:1 KiCad driver/subgraph pass because the Rust tree still lacks live
// `SCH_CONNECTION` plus connected-bus-item ownership, but the exercised real graph path now reads
// bus, member, and fallback net-name state through the graph-owned reduced `driver_connection`
// owners instead of mixing those checks across parallel reduced boundary carriers. It also now
// keeps the reported net name stable by sorting the reduced wire-side candidates before picking
// the first mismatch, which is closer to KiCad's connected-wire-label minimum-name behavior on
// this check. It still compares flattened reduced `FullLocalName()` values and still diverges on
// fuller resolved bus-object ownership plus cached live driver connections.
pub fn check_bus_to_bus_entry_conflicts(project: &SchematicProject) -> Vec<Diagnostic> {
    let mut diagnostics = Vec::new();
    let graph = project.reduced_project_net_graph(false);

    for conflict in reduced_project_bus_entry_conflicts(project, &graph) {
        diagnostics.push(Diagnostic {
            severity: Severity::Warning,
            code: "erc-bus-entry-conflict",
            kind: crate::diagnostic::DiagnosticKind::Validation,
            message: format!(
                "Net {net_name} is graphically connected to bus {} but is not a member of that bus",
                conflict.bus_name,
                net_name = conflict.net_name
            ),
            path: Some(conflict.bus_entry_path.clone()),
            span: None,
            line: None,
            column: None,
            marker_subgraph_rank: None,
            // upstream: marker at the bus entry position
            marker_position_iu: Some(marker_iu(conflict.entry_at)),
            marker_identity: Some(format!(
                "bus-entry:{}:{}:{}",
                conflict.bus_entry_path.display(),
                conflict.entry_at[0].to_bits(),
                conflict.entry_at[1].to_bits()
            )),
        });
    }

    diagnostics
}

// Upstream parity: reduced local analogue for `ERC_TESTER::TestPinToPin()`. This is not a 1:1
// KiCad pin-matrix runner because the Rust tree still lacks full `ERC_SETTINGS`, marker
// placement/ranking exactness, and the fuller live `SCH_CONNECTION` / `CONNECTION_SUBGRAPH`
// ownership model. It now runs over the shared reduced project net map like upstream `m_nets`
// instead of per-sheet connection components, applies the typed companion-project `erc.pin_map`
// override slice on top of the upstream default matrix instead of hard-coding only the defaults,
// reads exercised per-pin ERC context from shared graph-owned pin payload instead of re-walking
// symbols at report time, keeps `needsDriver` visibility ranking distinct from the first
// non-power marker target, skips same-symbol stacked pins before pin-map conflict checks, reports
// the conflicting pin-type pair like upstream instead of dropping that branch detail into a
// generic point-only message, and now also emits separate reduced missing-driver codes for ordinary versus power-input
// nets so severity policy follows KiCad's owning ERC item split instead of message text. Nearest
// conflict ranking also compares reduced full sheet occurrences, matching KiCad's
// `SCH_SHEET_PATH::Cmp()` boundary. Missing-driver emission is grouped by net name
// across subgraphs like upstream `TestPinToPin()` (one marker per name: first
// non-power needing-driver pin, or the upgraded needsDriver pin).
// Remaining divergence is richer settings, multi-marker emission,
// and the fuller live graph ownership behind the reduced carrier.
pub fn check_pin_to_pin(project: &SchematicProject) -> Vec<Diagnostic> {
    let mut diagnostics = Vec::new();

    // upstream: ERC_TESTER::TestPinToPin() iterates GetNetMap() entries by
    //   net name, aggregating pins across every subgraph of that name, and
    //   emits at most one missing-driver marker per name (the first
    //   non-power needing-driver pin, or the upgraded needsDriver pin).
    //   The reduced net map carries one entry per subgraph, so group here.
    //   m_nets is an unordered_map: simulate its iteration order over the
    //   collected entries (same codes as TestMultUnitPinConflicts) so
    //   marker generation order matches upstream.
    let collected_entries = collect_reduced_project_net_map(project, false);
    let entry_keys: Vec<(String, i32)> = collected_entries
        .iter()
        .enumerate()
        .map(|(index, entry)| (entry.name.clone(), (index + 1) as i32))
        .collect();
    let simulated_order = simulated_net_map_order(&entry_keys);
    let mut name_order: Vec<String> = Vec::new();
    for entry_index in simulated_order {
        let name = &collected_entries[entry_index].name;
        if !name_order.contains(name) {
            name_order.push(name.clone());
        }
    }
    let mut entries_by_name: std::collections::BTreeMap<
        String,
        Vec<crate::connectivity::ReducedProjectNetEntry>,
    > = std::collections::BTreeMap::new();
    for entry in collected_entries {
        entries_by_name.entry(entry.name.clone()).or_default().push(entry);
    }

    for name in &name_order {
        let nets = &entries_by_name[name];
        // KiCad omits pin-driven nets whose only references are unannotated.
        // The graph retains those pins for point and occurrence queries.
        if nets.iter().all(|net| net.nodes.is_empty())
            && nets.iter().flat_map(|net| net.base_pins.iter()).all(|pin| {
                pin.reference
                    .as_deref()
                    .is_some_and(|reference| reference.ends_with('?'))
            })
        {
            continue;
        }

        struct PinMismatch {
            lhs: usize,
            rhs: usize,
            conflict: PinConflict,
        }

        let pins = nets
            .iter()
            .flat_map(|net| net.base_pins.iter())
            .filter_map(reduced_erc_pin_context_from_base_pin)
            .collect::<Vec<_>>();

        if pins.is_empty() {
            continue;
        }

        // Decorate with natural-num keys computed once per pin
        // instead of re-scanning both strings per comparison.
        let mut decorated_pins: Vec<(
            StrNumKey,
            StrNumKey,
            u64,
            u64,
            ReducedErcPinContext,
        )> = pins
            .into_iter()
            .map(|pin| {
                (
                    str_num_key(&pin.reference),
                    str_num_key(&pin.pin_number),
                    pin.at[0].to_bits(),
                    pin.at[1].to_bits(),
                    pin,
                )
            })
            .collect();
        decorated_pins.sort_by(|lhs, rhs| {
            lhs.0.cmp(&rhs.0)
                .then_with(|| lhs.1.cmp(&rhs.1))
                .then_with(|| lhs.2.cmp(&rhs.2))
                .then_with(|| lhs.3.cmp(&rhs.3))
        });
        let mut pins: Vec<ReducedErcPinContext> = decorated_pins
            .into_iter()
            .map(|(_reference, _pin_number, _at0, _at1, pin)| pin)
            .collect();
        dedup_reused_screen_erc_pins(&mut pins);

        let is_power_net = pins
            .iter()
            .any(|pin| pin.pin_type == ReducedPinType::PowerIn);
        let has_driver = pins.iter().any(|pin| {
            if is_power_net {
                is_power_driver_pin_type(pin.pin_type)
            } else {
                is_normal_driver_pin_type(pin.pin_type)
            }
        });
        let preferred_missing_driver = reduced_missing_driver_marker_pin(&pins, is_power_net);
        let mut mismatches = Vec::<PinMismatch>::new();
        let mut mismatch_weights = BTreeMap::<usize, usize>::new();

        if pins.len() >= 2 {
            for (index, lhs_pin) in pins.iter().enumerate() {
                for (rhs_index, rhs_pin) in pins.iter().enumerate().skip(index + 1) {
                    if reduced_erc_pins_are_stacked(lhs_pin, rhs_pin) {
                        continue;
                    }

                    let conflict =
                        configured_pin_conflict(project, lhs_pin.pin_type, rhs_pin.pin_type);
                    if conflict == PinConflict::Ok {
                        continue;
                    }

                    mismatches.push(PinMismatch {
                        lhs: index,
                        rhs: rhs_index,
                        conflict,
                    });
                    mismatch_weights.insert(index, reduced_pin_type_weight(lhs_pin.pin_type));
                    mismatch_weights.insert(rhs_index, reduced_pin_type_weight(rhs_pin.pin_type));
                }
            }
        }

        let mut ranked_pins = mismatch_weights.into_iter().collect::<Vec<_>>();
        ranked_pins.sort_by(|(lhs_index, lhs_weight), (rhs_index, rhs_weight)| {
            rhs_weight.cmp(lhs_weight).then(lhs_index.cmp(rhs_index))
        });

        for (pin_index, _) in ranked_pins {
            if mismatches.is_empty() {
                break;
            }

            let pin = &pins[pin_index];
            let mut nearest_conflict: Option<(PinConflict, usize, bool, f64)> = None;

            mismatches.retain(|mismatch| {
                let other_index = if mismatch.lhs == pin_index {
                    mismatch.rhs
                } else if mismatch.rhs == pin_index {
                    mismatch.lhs
                } else {
                    return true;
                };

                let other = &pins[other_index];
                let same_sheet = reduced_erc_pins_share_sheet_occurrence(pin, other);
                let distance = if same_sheet {
                    let dx = pin.at[0] - other.at[0];
                    let dy = pin.at[1] - other.at[1];
                    (dx * dx + dy * dy).sqrt()
                } else {
                    f64::INFINITY
                };

                let replace_nearest = nearest_conflict.as_ref().is_none_or(
                    |(_, _, best_same_sheet, best_distance)| {
                        reduced_pin_conflict_replaces(
                            *best_same_sheet,
                            *best_distance,
                            same_sheet,
                            distance,
                        )
                    },
                );
                if replace_nearest {
                    nearest_conflict = Some((mismatch.conflict, other_index, same_sheet, distance));
                }

                false
            });

            let Some((conflict, other_index, _, _)) = nearest_conflict else {
                continue;
            };
            let other = &pins[other_index];

            diagnostics.push(Diagnostic {
                severity: match conflict {
                    PinConflict::Warning => Severity::Warning,
                    PinConflict::Error => Severity::Error,
                    PinConflict::Ok => continue,
                },
                code: "erc-pin-to-pin",
                kind: crate::diagnostic::DiagnosticKind::Validation,
                message: format!(
                    "Pins of type {} and {} are connected",
                    reduced_pin_type_text(pin.pin_type),
                    reduced_pin_type_text(other.pin_type)
                ),
                path: Some(pin.path.clone()),
                span: None,
                line: None,
                column: None,
                marker_subgraph_rank: None,
                marker_position_iu: Some(marker_iu(pin.at)),
                marker_identity: Some(format!(
                    "{}#{}#{}",
                    pin.symbol_uuid.clone().unwrap_or_default(),
                    pin.pin_number,
                    pin.path.display()
                )),
            });
        }

        if has_driver || nets.iter().any(|net| net.has_no_connect) {
            continue;
        }

        if let Some(pin) = preferred_missing_driver {
            let article = if is_power_net {
                "Input Power pin not driven by any Output Power pins"
            } else {
                "Input pin not driven by any Output pins"
            };

            diagnostics.push(Diagnostic {
                severity: Severity::Warning,
                code: if is_power_net {
                    "erc-power-pin-not-driven"
                } else {
                    "erc-pin-not-driven"
                },
                kind: crate::diagnostic::DiagnosticKind::Validation,
                message: article.to_string(),
                path: Some(pin.path.clone()),
                span: None,
                line: None,
                column: None,
                marker_subgraph_rank: None,
                marker_position_iu: Some(marker_iu(pin.at)),
                marker_identity: Some(format!(
                    "{}#{}#{}",
                    pin.symbol_uuid.clone().unwrap_or_default(),
                    pin.pin_number,
                    pin.path.display()
                )),
            });
        }
    }

    diagnostics
}

// Upstream parity: reduced local analogue for `CONNECTION_GRAPH::ercCheckMultipleDrivers()`. This
// is not a 1:1 KiCad subgraph-marker pass because the Rust tree still lacks full subgraph objects
// and marker-owned item identity, but it now reads reduced strong-driver conflicts from the shared
// project subgraph owner instead of rebuilding them from per-sheet connection components, now also
// preserves KiCad's "labels and power pins only" secondary-driver filter instead of warning on
// sheet-pin-only name differences, and now also follows `RunERC()`-style reused-screen driver
// de-duplication through the shared graph driver owner. Production conflict selection now reads
// live subgraph driver-owner snapshots so hierarchical-label shown driver names stay attached
// before ERC formats diagnostics. Remaining divergence is fuller bus/power subgraph coverage,
// final driver-item identity, and exact marker attachment.
pub fn check_driver_conflicts(project: &SchematicProject) -> Vec<Diagnostic> {
    let mut diagnostics = Vec::new();
    let mut reported_global_power_conflicts = BTreeSet::new();

    let graph = project.reduced_project_net_graph(false);

    for conflict in reduced_project_driver_conflicts(&graph) {
        if let Some(key) = global_power_conflict_key(&conflict) {
            if !reported_global_power_conflicts.insert(key) {
                continue;
            }
        }

        let path = conflict
            .diagnostic_path
            .unwrap_or_else(|| project.root_path.clone());
        let primary_name = conflict.primary_name;
        let secondary_name = conflict.secondary_name;

        diagnostics.push(Diagnostic {
            severity: Severity::Error,
            code: "erc-multiple-net-names",
            kind: crate::diagnostic::DiagnosticKind::Validation,
            message: format!(
                "Both {primary_name} and {secondary_name} are attached to the same items; {primary_name} will be used in the netlist"
            ),
            path: Some(path),
            span: None,
            line: None,
            column: None,
            marker_subgraph_rank: Some(conflict.subgraph_rank),
            marker_position_iu: conflict
                .secondary_at
                .map(marker_iu_from_point_key),
            marker_identity: if conflict.secondary_identity.is_empty() {
                None
            } else {
                Some(conflict.secondary_identity.clone())
            },
        });
    }

    diagnostics
}

// KiCad's project graph joins global power names before `RunERC` visits subgraphs. Until the
// reduced graph has that same project-wide owner, collapse repeated conflicts for the same pair
// of global power-pin names; retain sheet-scoped power and label conflicts independently.
fn global_power_conflict_key(
    conflict: &crate::connectivity::ReducedProjectDriverConflict,
) -> Option<(String, String)> {
    if !conflict.primary_global_power_pin || !conflict.secondary_global_power_pin {
        return None;
    }

    Some(if conflict.primary_name <= conflict.secondary_name {
        (
            conflict.primary_name.clone(),
            conflict.secondary_name.clone(),
        )
    } else {
        (
            conflict.secondary_name.clone(),
            conflict.primary_name.clone(),
        )
    })
}

// upstream: std::__1::__hash_table (libc++) mechanics + std::hash<wstring>
//   (CityHash64 over UTF-32LE bytes) keyed by NET_NAME_CODE_CACHE_KEY
//   {name, netcode} with hash = wxhash(name) ^ netcode*19937, as used by
//   CONNECTION_GRAPH::m_net_code_to_subgraphs_map (GetNetMap()).
// parity_status: partial
// local_kind: upstream-native
// divergence: simulates the two buildConnectionGraph insertion waves
//   (first build, clear retaining bucket count, rebuild) with the
//   rebuild insertion sequence and sequential key codes taken from the
//   collected net entries; validated exactly (24/24 positions) against
//   the captured final m_nets iteration order on test_multiunit_reannotate_5.
fn cityhash64(bytes: &[u8]) -> u64 {
    fn load64(b: &[u8], off: usize) -> u64 {
        u64::from_le_bytes(b[off..off + 8].try_into().unwrap())
    }
    fn load32(b: &[u8], off: usize) -> u64 {
        u32::from_le_bytes(b[off..off + 4].try_into().unwrap()) as u64
    }
    fn rotate(v: u64, s: u32) -> u64 {
        if s == 0 {
            v
        } else {
            (v >> s) | v.wrapping_shl(64 - s)
        }
    }
    fn rotate1(v: u64, s: u64) -> u64 {
        rotate(v, s as u32)
    }
    fn shift_mix(v: u64) -> u64 {
        v ^ (v >> 47)
    }
    const K0: u64 = 0xc3a5c85c97cb3127;
    const K1: u64 = 0xb492b66fbe98f273;
    const K2: u64 = 0x9ae16a3b2f90404f;
    const K3: u64 = 0xc949d7c7509e6557;
    fn hash_len_16(u: u64, v: u64) -> u64 {
        const MUL: u64 = 0x9ddfea08eb382d69;
        let mut a = (u ^ v).wrapping_mul(MUL);
        a ^= a >> 47;
        let mut b = (v ^ a).wrapping_mul(MUL);
        b ^= b >> 47;
        b = b.wrapping_mul(MUL);
        b
    }
    fn hash_len_0_to_16(s: &[u8]) -> u64 {
        let len = s.len() as u64;
        if s.len() > 8 {
            let a = load64(s, 0);
            let b = load64(s, s.len() - 8);
            return hash_len_16(a, rotate1(b.wrapping_add(len), len)) ^ b;
        }
        if s.len() >= 4 {
            let a = load32(s, 0);
            let b = load32(s, s.len() - 4);
            return hash_len_16(len.wrapping_add(a << 3), b);
        }
        if !s.is_empty() {
            let a = s[0] as u32;
            let b = s[s.len() >> 1] as u32;
            let c = s[s.len() - 1] as u32;
            let y = a.wrapping_add(b << 8);
            let z = (s.len() as u32).wrapping_add(c << 2);
            return shift_mix((y as u64).wrapping_mul(K2) ^ (z as u64).wrapping_mul(K3))
                .wrapping_mul(K2);
        }
        K2
    }
    fn hash_len_17_to_32(s: &[u8]) -> u64 {
        let len = s.len() as u64;
        let a = load64(s, 0).wrapping_mul(K1);
        let b = load64(s, 8);
        let c = load64(s, s.len() - 8).wrapping_mul(K2);
        let d = load64(s, s.len() - 16).wrapping_mul(K0);
        hash_len_16(
            rotate(a.wrapping_sub(b), 43)
                .wrapping_add(rotate(c, 30))
                .wrapping_add(d),
            a.wrapping_add(rotate(b ^ K3, 20))
                .wrapping_sub(c)
                .wrapping_add(len),
        )
    }
    fn weak32(w: u64, x: u64, y: u64, z: u64, a0: u64, b0: u64) -> (u64, u64) {
        let mut a = a0.wrapping_add(w);
        let mut b = rotate(b0.wrapping_add(a).wrapping_add(z), 21);
        let c = a;
        a = a.wrapping_add(x);
        a = a.wrapping_add(y);
        b = b.wrapping_add(rotate(a, 44));
        (a.wrapping_add(z), b.wrapping_add(c))
    }
    fn weak32s(s: &[u8], off: usize, a: u64, b: u64) -> (u64, u64) {
        weak32(
            load64(s, off),
            load64(s, off + 8),
            load64(s, off + 16),
            load64(s, off + 24),
            a,
            b,
        )
    }
    fn hash_len_33_to_64(s: &[u8]) -> u64 {
        let len = s.len() as u64;
        let mut z = load64(s, 24);
        let mut a = load64(s, 0).wrapping_add(len.wrapping_add(load64(s, s.len() - 16)).wrapping_mul(K0));
        let mut b = rotate(a.wrapping_add(z), 52);
        let mut c = rotate(a, 37);
        a = a.wrapping_add(load64(s, 8));
        c = c.wrapping_add(rotate(a, 7));
        a = a.wrapping_add(load64(s, 16));
        let vf = a.wrapping_add(z);
        let vs = b.wrapping_add(rotate(a, 31)).wrapping_add(c);
        a = load64(s, 16).wrapping_add(load64(s, s.len() - 32));
        z = z.wrapping_add(load64(s, s.len() - 8));
        b = rotate(a.wrapping_add(z), 52);
        c = rotate(a, 37);
        a = a.wrapping_add(load64(s, s.len() - 24));
        c = c.wrapping_add(rotate(a, 7));
        a = a.wrapping_add(load64(s, s.len() - 16));
        let wf = a.wrapping_add(z);
        let ws = b.wrapping_add(rotate(a, 31)).wrapping_add(c);
        let r = shift_mix(
            vf.wrapping_add(ws)
                .wrapping_mul(K2)
                .wrapping_add(wf.wrapping_add(vs).wrapping_mul(K0)),
        );
        shift_mix(r.wrapping_mul(K0).wrapping_add(vs)).wrapping_mul(K2)
    }
    let len = bytes.len();
    if len <= 32 {
        if len <= 16 {
            return hash_len_0_to_16(bytes);
        }
        return hash_len_17_to_32(bytes);
    }
    if len <= 64 {
        return hash_len_33_to_64(bytes);
    }
    let mut x = load64(bytes, len - 40);
    let mut y = load64(bytes, len - 16).wrapping_add(load64(bytes, len - 56));
    let mut z = hash_len_16(
        load64(bytes, len - 48).wrapping_add(len as u64),
        load64(bytes, len - 24),
    );
    let mut v = weak32s(bytes, len - 64, len as u64, z);
    let mut w = weak32s(bytes, len - 32, y.wrapping_add(K1), x);
    x = x.wrapping_mul(K1).wrapping_add(load64(bytes, 0));
    let mut remaining = (len - 1) & !63usize;
    let mut off = 0usize;
    loop {
        x = rotate(
            x.wrapping_add(y)
                .wrapping_add(v.0)
                .wrapping_add(load64(bytes, off + 8)),
            37,
        )
        .wrapping_mul(K1);
        y = rotate(
            y.wrapping_add(v.1)
                .wrapping_add(load64(bytes, off + 48)),
            42,
        )
        .wrapping_mul(K1);
        x ^= w.1;
        y = y.wrapping_add(v.0).wrapping_add(load64(bytes, off + 40));
        z = rotate(z.wrapping_add(w.0), 33).wrapping_mul(K1);
        v = weak32s(bytes, off, v.1.wrapping_mul(K1), x.wrapping_add(w.0));
        w = weak32s(
            bytes,
            off + 32,
            z.wrapping_add(w.1),
            y.wrapping_add(load64(bytes, off + 16)),
        );
        std::mem::swap(&mut z, &mut x);
        off += 64;
        remaining -= 64;
        if remaining == 0 {
            break;
        }
    }
    hash_len_16(
        hash_len_16(v.0, w.0)
            .wrapping_add(shift_mix(y).wrapping_mul(K1))
            .wrapping_add(z),
        hash_len_16(v.1, w.1).wrapping_add(x),
    )
}

pub(crate) fn wx_net_name_hash(name: &str) -> u64 {
    let mut bytes = Vec::with_capacity(name.len() * 4);
    for ch in name.chars() {
        bytes.extend_from_slice(&(ch as u32).to_le_bytes());
    }
    cityhash64(&bytes)
}

struct LibcxxHashNode {
    hash: u64,
    key_index: usize,
    next: Option<usize>,
}

// upstream: std::__1::__hash_table insertion/rehash mechanics (modern
// __node_insert_unique_prepare/__do_rehash scheme) over explicit keys
// (shared by the m_nets simulation below and the netclass sweep map
// iteration in connectivity.rs)
pub(crate) struct LibcxxHashTableSim {
    bucket_count: usize,
    size: usize,
    buckets: Vec<Option<usize>>,
    nodes: Vec<LibcxxHashNode>,
}

impl LibcxxHashTableSim {
    pub(crate) fn new() -> Self {
        Self {
            bucket_count: 0,
            size: 0,
            buckets: Vec::new(),
            // node 0 = sentinel (__first_node_)
            nodes: vec![LibcxxHashNode {
                hash: 0,
                key_index: usize::MAX,
                next: None,
            }],
        }
    }
    fn constrain(hash: u64, bc: usize) -> usize {
        if bc & (bc - 1) == 0 {
            (hash as usize) & (bc - 1)
        } else {
            (hash % bc as u64) as usize
        }
    }
    fn is_hash_pow2(bc: usize) -> bool {
        bc > 2 && (bc & (bc - 1)) == 0
    }
    fn next_prime_ge(n: usize) -> usize {
        if n <= 2 {
            return 2;
        }
        let mut x = n;
        loop {
            if (2..x).filter(|p| x % p == 0).take(1).next().is_none() {
                return x;
            }
            x += 1;
        }
    }
    fn do_rehash(&mut self, new_bc: usize) {
        self.buckets = vec![None; new_bc];
        self.bucket_count = new_bc;
        let mut pp: usize = 0;
        let Some(cp) = self.nodes[pp].next else { return };
        let chash = Self::constrain(self.nodes[cp].hash, new_bc);
        self.buckets[chash] = Some(pp);
        let mut phash = chash;
        pp = cp;
        let mut cp = self.nodes[pp].next;
        while let Some(cur) = cp {
            let chash = Self::constrain(self.nodes[cur].hash, new_bc);
            if chash == phash {
                pp = cur;
            } else if self.buckets[chash].is_none() {
                self.buckets[chash] = Some(pp);
                pp = cur;
                phash = chash;
            } else {
                let bp = self.buckets[chash].unwrap();
                let np_next = self.nodes[cur].next;
                self.nodes[pp].next = np_next;
                let bp_next = self.nodes[bp].next;
                self.nodes[cur].next = bp_next;
                self.nodes[bp].next = Some(cur);
            }
            cp = self.nodes[pp].next;
        }
    }
    fn rehash(&mut self, mut n: usize) {
        if n == 1 {
            n = 2;
        } else if n & (n - 1) != 0 {
            n = Self::next_prime_ge(n);
        }
        if n > self.bucket_count {
            self.do_rehash(n);
        }
    }
    fn prepare(&mut self) {
        let bc = self.bucket_count;
        if bc == 0 || (self.size + 1) as f32 > bc as f32 * 1.0 {
            let target = (2 * bc + usize::from(!Self::is_hash_pow2(bc))).max(self.size + 1);
            self.rehash(target);
        }
    }
    pub(crate) fn insert(&mut self, hash: u64, key_index: usize) {
        self.prepare();
        let bc = self.bucket_count;
        let chash = Self::constrain(hash, bc);
        let nd = self.nodes.len();
        self.nodes.push(LibcxxHashNode {
            hash,
            key_index,
            next: None,
        });
        match self.buckets[chash] {
            None => {
                let head = self.nodes[0].next;
                self.nodes[nd].next = head;
                self.nodes[0].next = Some(nd);
                self.buckets[chash] = Some(0);
                if let Some(next_node) = head {
                    let nb = Self::constrain(self.nodes[next_node].hash, bc);
                    self.buckets[nb] = Some(nd);
                }
            }
            Some(pn) => {
                let pn_next = self.nodes[pn].next;
                self.nodes[nd].next = pn_next;
                self.nodes[pn].next = Some(nd);
            }
        }
        self.size += 1;
    }
    fn clear(&mut self) {
        self.nodes.truncate(1);
        self.nodes[0].next = None;
        self.buckets = vec![None; self.bucket_count];
        self.size = 0;
    }
    pub(crate) fn iteration_order(&self) -> Vec<usize> {
        let mut out = Vec::new();
        let mut cur = self.nodes[0].next;
        while let Some(node) = cur {
            out.push(self.nodes[node].key_index);
            cur = self.nodes[node].next;
        }
        out
    }
}

// Simulate m_nets (NET_MAP) iteration order for the given insertion
// sequence of (name, sequential netcode): first build wave, clear
// retaining bucket count, rebuild wave — matching the captured
// native order on test_multiunit_reannotate_5 exactly.
fn simulated_net_map_order(keys: &[(String, i32)]) -> Vec<usize> {
    let mut table = LibcxxHashTableSim::new();
    for pass in 0..2 {
        if pass == 1 {
            table.clear();
        }
        for (index, (name, code)) in keys.iter().enumerate() {
            let hash = wx_net_name_hash(name) ^ ((*code as u64).wrapping_mul(19937));
            table.insert(hash, index);
        }
    }
    table.iteration_order()
}

// Upstream parity: reduced local analogue for `ERC_TESTER::TestMultUnitPinConflicts()`. This is
// not a 1:1 KiCad marker pass because the Rust tree still uses reduced graph-owned symbol-pin
// inventory plus reduced subgraph ownership instead of live `CONNECTION_SUBGRAPH`-owned `SCH_PIN`
// items. It now consumes the shared graph-owned symbol-pin inventory, including unconnected pins,
// instead of re-projecting lib pins at report time. Remaining divergence is fuller graph
// ownership and KiCad marker attachment.
// divergence: upstream iterates the unordered_map m_nets (hash order);
// ki2 now simulates that iteration order (see simulated_net_map_order)
// over collected net entries with sequential insertion codes, walked
// in simulated order. Unannotated (unit-less) symbols are still
// skipped, as before.
pub fn check_mult_unit_pin_conflicts(project: &SchematicProject) -> Vec<Diagnostic> {
    let mut diagnostics = Vec::new();
    let mut pin_to_net = BTreeMap::<String, String>::new();
    let graph = project.reduced_project_net_graph(false);

    // upstream: SCH_PIN::GetParentSymbol()->IsMultiUnit() per placed symbol
    let mut multiunit_by_symbol = BTreeMap::<String, BTreeMap<String, bool>>::new();
    for pin_inventory in reduced_project_symbol_pin_inventories(&graph).iter() {
        if pin_inventory.unit.is_none() {
            continue;
        }
        for pin in &pin_inventory.pins {
            if !multiunit_by_symbol.contains_key(pin.sheet_instance_path.as_str()) {
                multiunit_by_symbol.insert(pin.sheet_instance_path.clone(), BTreeMap::new());
            }
            let by_uuid = multiunit_by_symbol
                .get_mut(pin.sheet_instance_path.as_str())
                .expect("multiunit sheet bucket just ensured");
            let uuid = pin.symbol_uuid.as_deref().unwrap_or_default();
            if !by_uuid.contains_key(uuid) {
                by_uuid.insert(uuid.to_string(), pin_inventory.unit_count >= 2);
            }
        }
    }

    // upstream: TestMultUnitPinConflicts() iterates m_nets (NET_MAP) in
    //   unordered_map iteration order, then subgraph items. Simulate that
    //   order over collected net entries keyed by their real net codes
    //   (the upstream hash combines the name with the assigned Netcode).
    let entries = collect_reduced_project_net_map(project, false);
    let keys: Vec<(String, i32)> = entries
        .iter()
        .map(|entry| (entry.name.clone(), entry.code as i32))
        .collect();
    let order = simulated_net_map_order(&keys);

    for entry_index in order {
        let entry = &entries[entry_index];
        for pin in &entry.base_pins {
            let Some(ref pin_number) = pin.number else {
                continue;
            };
            let Some(reference) = pin.reference.clone() else {
                continue;
            };
            if !multiunit_by_symbol
                .get(pin.key.sheet_instance_path.as_str())
                .and_then(|by_uuid| {
                    by_uuid.get(pin.key.symbol_uuid.as_deref().unwrap_or_default())
                })
                .copied()
                .unwrap_or(false)
            {
                continue;
            }

            let net_name = &entry.name;
            let key = format!("{reference}:{pin_number}");

            if let Some(existing_net) = pin_to_net.get(&key) {
                if *existing_net != *net_name {
                    diagnostics.push(Diagnostic {
                        severity: Severity::Error,
                        code: "erc-different-unit-net",
                        kind: crate::diagnostic::DiagnosticKind::Validation,
                        message: format!(
                            "Pin {} is connected to both {} and {}",
                            pin_number, net_name, existing_net
                        ),
                        path: Some(pin.schematic_path.clone()),
                        span: None,
                        line: None,
                        column: None,
                        marker_subgraph_rank: None,
                        marker_position_iu: Some(marker_iu_from_point_key(pin.key.at)),
                        marker_identity: Some(format!(
                            "{}#{}#{}",
                            pin.key.symbol_uuid.clone().unwrap_or_default(),
                            pin_number,
                            pin.schematic_path.display()
                        )),
                    });
                }
            } else {
                pin_to_net.insert(key, net_name.clone());
            }
        }
    }

    diagnostics
}

// upstream: SCH_CONNECTION::GetNetName() for ERC pin checks — an
//   unnamed subgraph reads empty here even though ki2's graph assigns
//   it a synthetic default name (unconnected-(...) / Net-(...) as the
//   last path segment)
// parity_status: partial
// local_kind: upstream-native
// divergence: a user label literally named Net-(...) as the last
//   segment would also read empty (ki2 cannot distinguish it from a
//   synthetic default in the reduced driver name either)
fn upstream_pin_net_name(net_name: &str) -> String {
    let last_segment = net_name.rsplit('/').next().unwrap_or(net_name);
    if last_segment.starts_with("unconnected-(") || last_segment.starts_with("Net-(") {
        String::new()
    } else {
        net_name.to_string()
    }
}

// Upstream parity: reduced local analogue for `ERC_TESTER::TestDuplicatePinNets()`. This is not a
// 1:1 KiCad marker pass because the Rust tree still groups reduced graph-owned symbol-pin
// inventory instead of live `SCH_PIN::Connection()` objects, but it now consumes the shared
// graph-owned symbol-pin inventory, including unconnected pins, instead of re-projecting lib pins
// at report time. It preserves the exercised rule: duplicate numbered pins on the same placed
// symbol must not resolve to different nets unless the lib symbol explicitly treats duplicate
// numbers as jumper pins. The error message follows upstream literally: the second displayed
// net is pinNetPairs[1]'s net (not the first differing pin's), empty nets render as
// "<no net>", and the marker sits at the first pin's position. Remaining divergence is fuller
// connection-graph ownership and KiCad marker/item attachment.
pub fn check_duplicate_pin_nets(project: &SchematicProject) -> Vec<Diagnostic> {
    let mut diagnostics = Vec::new();
    let graph = project.reduced_project_net_graph(false);

    for pin_inventory in reduced_project_symbol_pin_inventories(&graph).iter() {
        if pin_inventory.duplicate_pin_numbers_are_jumpers {
            continue;
        }

        let reference = pin_inventory
            .pins
            .iter()
            .find_map(|pin| pin.reference.clone())
            .unwrap_or_else(|| "?".to_string());

        let mut pins_by_number =
            BTreeMap::<String, Vec<(Option<String>, String, crate::connectivity::PointKey, Option<String>)>>::new();

        for pin in &pin_inventory.pins {
            let Some(ref pin_number) = pin.number else {
                continue;
            };

            let net_name = upstream_pin_net_name(&reduced_project_symbol_pin_net_name(
                &graph, pin,
            ));

            if !pins_by_number.contains_key(pin_number.as_str()) {
                pins_by_number.insert(pin_number.clone(), Vec::new());
            }
            pins_by_number
                .get_mut(pin_number.as_str())
                .expect("pins-by-number bucket just ensured")
                .push((pin.name.clone(), net_name, pin.at, pin.symbol_uuid.clone()));
        }

        for (pin_number, pin_net_pairs) in pins_by_number {
            if pin_net_pairs.len() < 2 {
                continue;
            }

            let first_net = pin_net_pairs[0].1.clone();
            let first_display = if first_net.is_empty() {
                "<no net>".to_string()
            } else {
                first_net.clone()
            };

            let has_conflict = pin_net_pairs[1..]
                .iter()
                .any(|(_, net_name, _, _)| *net_name != first_net);

            if !has_conflict {
                continue;
            }

            // upstream: message prints pinNetPairs[1]'s net even when it
            //   equals the first net (conflict found at a later pin)
            let second_net = pin_net_pairs[1].1.clone();
            let second_display = if second_net.is_empty() {
                "<no net>".to_string()
            } else {
                second_net
            };

            diagnostics.push(Diagnostic {
                severity: Severity::Error,
                code: "erc-duplicate-pin-nets",
                kind: crate::diagnostic::DiagnosticKind::Validation,
                message: format!(
                    "Pin {} on symbol '{}' is connected to different nets: {} and {}",
                    pin_number, reference, first_display, second_display
                ),
                path: pin_inventory
                    .pins
                    .first()
                    .map(|pin| pin.schematic_path.clone()),
                span: None,
                line: None,
                column: None,
                marker_subgraph_rank: None,
                marker_position_iu: Some(marker_iu_from_point_key(pin_net_pairs[0].2)),
                marker_identity: Some(format!(
                    "{}#{}#{}",
                    pin_net_pairs[0]
                        .3
                        .clone()
                        .unwrap_or_default(),
                    pin_number,
                    pin_inventory
                        .pins
                        .first()
                        .map(|pin| pin.schematic_path.display().to_string())
                        .unwrap_or_default()
                )),
            });
        }
    }

    diagnostics
}

// Upstream parity: reduced local analogue for `CONNECTION_GRAPH::ercCheckSingleGlobalLabel()`.
// This is not a 1:1 KiCad marker/severity path because the Rust tree still lacks ERC settings and
// marker-owned item attachment. It now reads shown global-label names from shared graph-owned
// label links instead of rescanning schematics for text the graph already owns, while preserving
// the same loaded-occurrence uniqueness rule. Remaining divergence is configurable
// severity/default-ignore handling.
pub fn check_single_global_labels(project: &SchematicProject) -> Vec<Diagnostic> {
    let mut diagnostics = Vec::new();
    let graph = project.reduced_project_net_graph(false);

    for label in reduced_project_single_global_labels(&graph) {
        let identity_path = label.schematic_path.display().to_string();
        diagnostics.push(Diagnostic {
            severity: Severity::Warning,
            code: "erc-single-global-label",
            kind: crate::diagnostic::DiagnosticKind::Validation,
            // upstream: ERC_ITEM default message (no SetErrorMessage)
            message: "Global label only appears once in the schematic".to_string(),
            path: Some(label.schematic_path),
            span: None,
            line: None,
            column: None,
            marker_subgraph_rank: None,
            // upstream: marker at the sole global label's position
            marker_position_iu: Some(marker_iu_from_point_key(label.at)),
            marker_identity: Some(format!(
                "{}#{}#{}",
                label.label_uuid.clone().unwrap_or_default(),
                label.local_name,
                identity_path
            )),
        });
    }

    diagnostics
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum SimilarLabelItemKind {
    LocalLabel,
    Label,
    Power,
}

#[derive(Clone, Debug)]
struct SimilarLabelEntry {
    kind: SimilarLabelItemKind,
    shown_text: String,
    #[allow(dead_code)]
    path: std::path::PathBuf,
    sheet_instance_path: String,
    #[allow(dead_code)]
    at: crate::connectivity::PointKey,
    #[allow(dead_code)]
    identity: String,
}

// Upstream parity: reduced local analogue for `ERC_TESTER::TestSimilarLabels()`. This is not a
// 1:1 KiCad marker pass because the Rust tree still compares reduced label/power snapshots instead
// of `CONNECTION_SUBGRAPH` items and marker objects, but it now reads label names from shared
// graph-owned label links while preserving the exercised normalized label/power collision rules,
// including the "similar local labels on different sheets are fine" exception (sheet occurrence
// inequality). Processing follows the simulated m_nets order over unified label+power-pin
// items, matching upstream marker direction across nets; within a net, items follow
// subgraph order then screen R-tree traversal rank (upstream m_items order). Remaining
// divergence: subgraph sequence namespaces (live vs reduced) and marker sheet-path
// metadata are reduced.
pub fn check_similar_labels(project: &SchematicProject) -> Vec<Diagnostic> {
    let mut diagnostics = Vec::new();
    let graph = project.reduced_project_net_graph(false);

    // upstream: TestSimilarLabels iterates m_nets (unordered_map) then
    // subgraph items; simulate that net order over the collected net
    // map (same codes as TestMultUnitPinConflicts) and process labels
    // and power pins interleaved in that order
    let entries = collect_reduced_project_net_map(project, false);
    let keys: Vec<(String, i32)> = entries
        .iter()
        .enumerate()
        .map(|(index, entry)| (entry.name.clone(), (index + 1) as i32))
        .collect();
    let order = simulated_net_map_order(&keys);
    let mut rank_by_entry = vec![usize::MAX; entries.len()];
    for (rank, entry_index) in order.iter().enumerate() {
        rank_by_entry[*entry_index] = rank;
    }
    let net_rank = |net_name: &str| -> usize {
        entries
            .iter()
            .position(|entry| entry.name == net_name)
            .map(|index| rank_by_entry[index])
            .unwrap_or(usize::MAX)
    };

    // upstream: within one subgraph, m_items follow the screen
    // R-tree traversal (updateItemConnectivity walks Items()); rank
    // every screen item index in that traversal per schematic
    let mut traversal_ranks: BTreeMap<std::path::PathBuf, BTreeMap<usize, usize>> =
        BTreeMap::new();
    for sheet_path in &project.sheet_paths {
        if let Some(schematic) = project.schematic(&sheet_path.schematic_path) {
            traversal_ranks
                .entry(sheet_path.schematic_path.clone())
                .or_insert_with(|| {
                    crate::screen_rtree::screen_item_traversal_order(&schematic.screen)
                        .into_iter()
                        .enumerate()
                        .map(|(rank, item_index)| (item_index, rank))
                        .collect()
                });
        }
    }
    let traversal_rank = |path: &std::path::Path, item_index: usize| -> usize {
        traversal_ranks
            .get(path)
            .and_then(|ranks| ranks.get(&item_index))
            .copied()
            .unwrap_or(usize::MAX / 2)
    };

    struct SimilarItem {
        kind: SimilarLabelItemKind,
        shown_text: String,
        path: std::path::PathBuf,
        sheet_instance_path: String,
        at: crate::connectivity::PointKey,
        identity: String,
        rank: usize,
        subgraph_seq: usize,
        traversal_rank: usize,
        seq: usize,
    }
    let mut items: Vec<SimilarItem> = Vec::new();
    let mut seq = 0usize;

    for label in reduced_project_named_label_entries(&graph)
        .iter()
        .filter(|label| {
            matches!(
                label.kind,
                LabelKind::Local | LabelKind::Global | LabelKind::Hierarchical
            )
        })
    {
        items.push(SimilarItem {
            kind: if label.kind == LabelKind::Local {
                SimilarLabelItemKind::LocalLabel
            } else {
                SimilarLabelItemKind::Label
            },
            shown_text: label.local_name.clone(),
            path: label.schematic_path.clone(),
            sheet_instance_path: label.sheet_instance_path.clone(),
            at: label.at,
            identity: format!(
                "{}#{}#{}",
                label.label_uuid.clone().unwrap_or_default(),
                label.local_name,
                label.schematic_path.display()
            ),
            rank: net_rank(&label.net_name),
            subgraph_seq: label.subgraph_seq,
            traversal_rank: traversal_rank(
                &label.schematic_path,
                label.source_item_index,
            ),
            seq,
        });
        seq += 1;
    }

    // upstream: power entries are per SCH_PIN item (pin->IsPower())
    let mut power_pins_by_symbol: BTreeMap<
        (String, String),
        Vec<crate::connectivity::ReducedProjectSymbolPin>,
    > = BTreeMap::new();
    for pin_inventory in reduced_project_symbol_pin_inventories(&graph).iter() {
        for pin in &pin_inventory.pins {
            if !pin.is_power_symbol {
                continue;
            }
            power_pins_by_symbol
                .entry((
                    pin.sheet_instance_path.clone(),
                    pin.symbol_uuid.clone().unwrap_or_default(),
                ))
                .or_default()
                .push(pin.clone());
        }
    }

    for sheet_path in &project.sheet_paths {
        let Some(schematic) = project.schematic(&sheet_path.schematic_path) else {
            continue;
        };
        for (item_index, item) in schematic.screen.items.iter().enumerate() {
            match item {
                SchItem::Symbol(symbol)
                    if symbol
                        .lib_symbol
                        .as_ref()
                        .is_some_and(|lib_symbol| lib_symbol.power) =>
                {
                    let Some(shown_text) = shown_symbol_value_text(project, sheet_path, symbol)
                    else {
                        continue;
                    };
                    let symbol_uuid = symbol.uuid.clone().unwrap_or_default();
                    let pins = power_pins_by_symbol
                        .get(&(sheet_path.instance_path.clone(), symbol_uuid.clone()))
                        .cloned()
                        .filter(|pins| !pins.is_empty());
                    match pins {
                        Some(pins) => {
                            for pin in pins {
                                let net_name =
                                    reduced_project_symbol_pin_net_name(&graph, &pin);
                                items.push(SimilarItem {
                                    kind: SimilarLabelItemKind::Power,
                                    shown_text: shown_text.clone(),
                                    path: sheet_path.schematic_path.clone(),
                                    sheet_instance_path: sheet_path.instance_path.clone(),
                                    at: pin.at,
                                    identity: format!(
                                        "{}#{}#{}",
                                        symbol_uuid,
                                        pin.number.clone().unwrap_or_default(),
                                        sheet_path.schematic_path.display()
                                    ),
                                    rank: net_rank(&net_name),
                                    subgraph_seq: pin.subgraph_index.unwrap_or(usize::MAX / 4),
                                    traversal_rank: traversal_rank(
                                        &sheet_path.schematic_path,
                                        item_index,
                                    ),
                                    seq,
                                });
                                seq += 1;
                            }
                        }
                        None => {
                            items.push(SimilarItem {
                                kind: SimilarLabelItemKind::Power,
                                shown_text,
                                path: sheet_path.schematic_path.clone(),
                                sheet_instance_path: sheet_path.instance_path.clone(),
                                at: crate::connectivity::PointKey(
                                    symbol.at[0].to_bits(),
                                    symbol.at[1].to_bits(),
                                ),
                                identity: format!(
                                    "{}#{}#{}",
                                    symbol_uuid,
                                    "",
                                    sheet_path.schematic_path.display()
                                ),
                                rank: usize::MAX,
                                subgraph_seq: usize::MAX / 4,
                                traversal_rank: traversal_rank(
                                    &sheet_path.schematic_path,
                                    item_index,
                                ),
                                seq,
                            });
                            seq += 1;
                        }
                    }
                }
                _ => {}
            }
        }
    }

    items.sort_by_key(|item| (item.rank, item.subgraph_seq, item.traversal_rank, item.seq));

    let mut seen: BTreeMap<String, Vec<SimilarLabelEntry>> = BTreeMap::new();
    for item in items {
        let normalized = item.shown_text.to_ascii_lowercase();
        if let Some(existing) = seen.get(&normalized) {
            for other in existing {
                if item.shown_text == other.shown_text {
                    continue;
                }

                // upstream: similar local labels on different sheet
                // paths (occurrences) are fine
                if item.kind == SimilarLabelItemKind::LocalLabel
                    && other.kind == SimilarLabelItemKind::LocalLabel
                    && item.sheet_instance_path != other.sheet_instance_path
                {
                    continue;
                }

                let (code, message) = match (item.kind, other.kind) {
                    (SimilarLabelItemKind::Power, SimilarLabelItemKind::Power) => (
                        "erc-similar-power",
                        "Power pins are similar (lower/upper case difference only)".to_string(),
                    ),
                    (SimilarLabelItemKind::Power, _) | (_, SimilarLabelItemKind::Power) => (
                        "erc-similar-label-and-power",
                        "Power pin and label are similar (lower/upper case difference only)"
                            .to_string(),
                    ),
                    _ => (
                        "erc-similar-labels",
                        "Labels are similar (lower/upper case difference only)".to_string(),
                    ),
                };

                // upstream: marker at the current item's position
                diagnostics.push(Diagnostic {
                    severity: Severity::Warning,
                    code,
                    kind: crate::diagnostic::DiagnosticKind::Validation,
                    message,
                    path: Some(item.path.clone()),
                    span: None,
                    line: None,
                    column: None,
                    marker_subgraph_rank: None,
                    marker_position_iu: Some(marker_iu_from_point_key(item.at)),
                    marker_identity: Some(item.identity.clone()),
                });
            }
        }

        seen.entry(normalized).or_default().push(SimilarLabelEntry {
            kind: item.kind,
            shown_text: item.shown_text,
            path: item.path,
            sheet_instance_path: item.sheet_instance_path,
            at: item.at,
            identity: item.identity,
        });
    }

    diagnostics
}

// Upstream parity: reduced local analogue for `ERC_TESTER::TestSameLocalGlobalLabel()`. This is
// not a 1:1 KiCad marker pass because the Rust tree still compares reduced shown-text snapshots
// instead of live marker-owned label items, but it now reads current label names from shared
// graph-owned label links instead of rescanning schematics. It preserves the exercised
// local-vs-global name collision rule across the loaded hierarchy. Remaining divergence is fuller
// connection-graph ownership and marker sheet-path metadata.
pub fn check_same_local_global_label(project: &SchematicProject) -> Vec<Diagnostic> {
    let graph = project.reduced_project_net_graph(false);

    reduced_project_same_local_global_label_conflicts(&graph)
        .into_iter()
        .map(|conflict| Diagnostic {
            severity: Severity::Error,
            code: "erc-same-local-global-label",
            kind: crate::diagnostic::DiagnosticKind::Validation,
            message: "Local and global labels have same name".to_string(),
            path: Some(conflict.diagnostic_path.clone()),
            span: None,
            line: None,
            column: None,
            marker_subgraph_rank: None,
            // upstream: marker at the global label's position
            marker_position_iu: Some(marker_iu_from_point_key(conflict.at)),
            marker_identity: Some(format!(
                "{}#{}#{}",
                conflict.global_label_uuid.clone().unwrap_or_default(),
                conflict.local_name,
                conflict.diagnostic_path.display()
            )),
        })
        .collect()
}

// Upstream parity: reduced local analogue for `ERC_TESTER::TestFootprintFilters()`. This is not a
// 1:1 KiCad marker pass because the Rust tree still lacks full `LIB_ID` parsing and marker-owned
// symbol metadata, but it preserves the exercised footprint-filter matching flow on shown
// footprint text and library filters instead of dropping the rule entirely.
pub fn check_footprint_filters(project: &SchematicProject) -> Vec<Diagnostic> {
    let mut diagnostics = Vec::new();

    // upstream: RunTests gates TestFootprintFilters on
    // ERCE_FOOTPRINT_FILTERS being enabled (default ignore); the
    // findings themselves carry ERCE_FOOTPRINT_LINK_ISSUES
    if configured_rule_severity(project, "footprint_filter", None).is_none() {
        return diagnostics;
    }

    for sheet_path in &project.sheet_paths {
        let Some(schematic) = project.schematic(&sheet_path.schematic_path) else {
            continue;
        };
        for item in &schematic.screen.items {
            let SchItem::Symbol(symbol) = item else {
                continue;
            };

            let Some(lib_symbol) = symbol.lib_symbol.as_ref() else {
                continue;
            };

            if lib_symbol.fp_filters.is_empty() {
                continue;
            }

            let Some(footprint_property) = symbol
                .properties
                .iter()
                .find(|property| property.kind == PropertyKind::SymbolFootprint)
            else {
                continue;
            };

            let footprint =
                shown_symbol_property_text(project, sheet_path, symbol, footprint_property);
            let lower_id = footprint.to_ascii_lowercase();
            let Some((_, item_name)) = lower_id.rsplit_once(':') else {
                continue;
            };

            let found = lib_symbol.fp_filters.iter().any(|filter| {
                if filter.contains(':') {
                    wildcard_matches(filter, &lower_id)
                } else {
                    wildcard_matches(filter, item_name)
                }
            });

            if found {
                continue;
            }

            diagnostics.push(Diagnostic {
                severity: Severity::Warning,
                // upstream: ERCE_FOOTPRINT_LINK_ISSUES items with the
                // symbol as the sole item — identical code/items/
                // position to footprint-link findings, so the
                // visitMarkers equivalence filter keeps only the
                // first when both fire at the same symbol
                code: "erc-footprint-link-issues",
                kind: crate::diagnostic::DiagnosticKind::Validation,
                message: format!(
                    "Assigned footprint ({}) doesn't match footprint filters ({})",
                    item_name,
                    lib_symbol.fp_filters.join(" ")
                ),
                path: Some(sheet_path.schematic_path.clone()),
                span: None,
                line: None,
                column: None,
                marker_subgraph_rank: None,
                marker_position_iu: Some(marker_iu(symbol.at)),
                marker_identity: Some(
                    symbol
                        .uuid
                        .clone()
                        .unwrap_or_else(|| symbol.lib_id.clone()),
                ),
            });
        }
    }

    diagnostics
}

// upstream: ERC_TESTER::TestFootprintLinkIssues / CV::testFootprintLink
// parity_status: partial
// local_kind: local-only-transitional
// divergence: checks filesystem-backed KiCad .pretty libraries only; non-KiCad PCB_IO plugins
//   and their URI/options semantics are not implemented. Reused-screen de-duplication keys on
//   (schematic path, symbol UUID, message) instead of live marker item identity
// local_only_reason: no PCB_IO plugin registry or footprint-library cache exists in ki2
// replaced_by: full FOOTPRINT_LIBRARY_ADAPTER plugin lookup
// remove_when: footprint IDs resolve through the shared PCB library adapter
pub fn check_footprint_link_issues(project: &SchematicProject) -> Vec<Diagnostic> {
    let libraries = FootprintLibraryManager::load(&project.root_path);
    let mut diagnostics = Vec::new();
    // upstream: markers are appended to the shared screen, so a symbol on a
    //   reused sheet is reported once per unique screen item, not per occurrence
    let mut seen: std::collections::BTreeMap<
        String,
        std::collections::BTreeMap<String, std::collections::BTreeSet<String>>,
    > = std::collections::BTreeMap::new();

    for sheet_path in &project.sheet_paths {
        let Some(schematic) = project.schematic(&sheet_path.schematic_path) else {
            continue;
        };
        for item in &schematic.screen.items {
            let SchItem::Symbol(symbol) = item else {
                continue;
            };
            let Some(property) = symbol
                .properties
                .iter()
                .find(|property| property.kind == PropertyKind::SymbolFootprint)
            else {
                continue;
            };
            let footprint = shown_symbol_property_text(project, sheet_path, symbol, property);
            if footprint.is_empty() {
                continue;
            }

            let message = match libraries.check(&footprint) {
                Ok(()) => continue,
                Err(FootprintLinkError::InvalidIdentifier(identifier)) => {
                    format!("'{identifier}' is not a valid footprint identifier")
                }
                Err(FootprintLinkError::MissingLibrary(library)) => format!(
                    "The current configuration does not include the footprint library '{library}'"
                ),
                Err(FootprintLinkError::DisabledLibrary(library)) => format!(
                    "The footprint library '{library}' is not enabled in the current configuration"
                ),
                Err(FootprintLinkError::MissingFootprint { library, footprint }) => {
                    format!("Footprint '{footprint}' not found in library '{library}'")
                }
            };
            let symbol_uuid = symbol.uuid.as_deref().unwrap_or_default();
            let already_seen = seen
                .get(sheet_path.instance_path.as_str())
                .and_then(|by_uuid| by_uuid.get(symbol_uuid))
                .is_some_and(|messages| messages.contains(message.as_str()));
            if already_seen {
                continue;
            }
            if !seen.contains_key(sheet_path.instance_path.as_str()) {
                seen.insert(sheet_path.instance_path.clone(), BTreeMap::new());
            }
            let by_uuid = seen
                .get_mut(sheet_path.instance_path.as_str())
                .expect("footprint-seen sheet bucket just ensured");
            if !by_uuid.contains_key(symbol_uuid) {
                by_uuid.insert(symbol_uuid.to_string(), BTreeSet::new());
            }
            by_uuid
                .get_mut(symbol_uuid)
                .expect("footprint-seen uuid bucket just ensured")
                .insert(message.clone());
            diagnostics.push(Diagnostic {
                severity: Severity::Warning,
                code: "erc-footprint-link-issues",
                kind: crate::diagnostic::DiagnosticKind::Validation,
                message,
                path: Some(sheet_path.schematic_path.clone()),
                span: None,
                line: None,
                column: None,
                marker_subgraph_rank: None,
                marker_position_iu: Some(marker_iu(symbol.at)),
                marker_identity: Some(
                    symbol
                        .uuid
                        .clone()
                        .unwrap_or_else(|| symbol.lib_id.clone()),
                ),
            });
        }
    }

    diagnostics
}

// Upstream parity: reduced local analogue for `ERC_TESTER::TestStackedPinNotation()`. This is not
// a 1:1 KiCad marker pass because the Rust tree still validates reduced graph-owned pin payloads
// instead of live `SCH_PIN` objects, but it now consumes the shared graph-owned per-symbol pin
// inventory instead of re-projecting symbol pins ad hoc on the ERC path, preserves the exercised
// bracketed stacked-pin syntax rule, and only warns on numbers that resemble stacked notation but
// do not parse like KiCad's helper. Remaining divergence is the fuller live pin object layer and
// marker attachment path.
pub fn check_stacked_pin_notation(project: &SchematicProject) -> Vec<Diagnostic> {
    let mut diagnostics = Vec::new();
    let graph = project.reduced_project_net_graph(false);

    for pin_inventory in reduced_project_symbol_pin_inventories(&graph).iter() {
        for pin in &pin_inventory.pins {
            let Some(number) = pin.number.as_deref() else {
                continue;
            };

            if crate::string_utils::stacked_pin_notation_valid(number) {
                continue;
            }

            // upstream: one marker per invalid pin (no break), default
            // ERC_ITEM message, marker at the pin's position
            diagnostics.push(Diagnostic {
                severity: Severity::Warning,
                code: "erc-stacked-pin-syntax",
                kind: crate::diagnostic::DiagnosticKind::Validation,
                message: "Pin name resembles stacked pin".to_string(),
                path: Some(pin.schematic_path.clone()),
                span: None,
                line: None,
                column: None,
                marker_subgraph_rank: None,
                marker_position_iu: Some(marker_iu_from_point_key(pin.at)),
                marker_identity: Some(format!(
                    "{}#{}#{}",
                    pin.symbol_uuid.clone().unwrap_or_default(),
                    number,
                    pin.schematic_path.display()
                )),
            });
        }
    }

    diagnostics
}

// Upstream parity: reduced local analogue for `ERC_TESTER::TestGroundPins()`. This is not a 1:1
// KiCad marker pass because the Rust tree still checks reduced graph-owned symbol-pin inventory
// through reduced subgraph ownership instead of live `SCH_PIN` connections, but it now consumes
// the shared graph-owned symbol-pin inventory, including unconnected pins, instead of
// re-projecting lib pins at report time. It preserves the exercised rule: once a symbol has a
// real ground net, any `GND`-named power pin on a different net is an ERC error. Remaining
// divergence is fuller connection-graph ownership and richer pin metadata.
fn contains_ascii_case_insensitive(haystack: &str, needle: &str) -> bool {
    let (haystack, needle) = (haystack.as_bytes(), needle.as_bytes());
    needle.is_empty()
        || (haystack.len() >= needle.len()
            && haystack
                .windows(needle.len())
                .any(|window| window.eq_ignore_ascii_case(needle)))
}

pub fn check_ground_pins(project: &SchematicProject) -> Vec<Diagnostic> {
    let mut diagnostics = Vec::new();
    let graph = project.reduced_project_net_graph(false);

    for pin_inventory in reduced_project_symbol_pin_inventories(&graph).iter() {
        let mut has_ground_net = false;
        let mut mismatched_pins = Vec::new();

        for pin in &pin_inventory.pins {
            let Some(pin_type) = pin.electrical_type.as_deref() else {
                continue;
            };

            if !matches!(pin_type, "power_in" | "power_out") {
                continue;
            }

            let net_name =
                upstream_pin_net_name(&reduced_project_symbol_pin_net_name(&graph, pin));
            let net_is_ground = contains_ascii_case_insensitive(&net_name, "GND");

            if net_is_ground {
                has_ground_net = true;
            }

            if pin
                .name
                .as_deref()
                .is_some_and(|name| contains_ascii_case_insensitive(name, "GND"))
                && !net_is_ground
            {
                mismatched_pins.push((
                    pin.name.clone().unwrap_or_default(),
                    [f64::from_bits(pin.at.0), f64::from_bits(pin.at.1)],
                    pin.symbol_uuid.clone().unwrap_or_default(),
                    pin.number.clone().unwrap_or_default(),
                    pin.schematic_path.display().to_string(),
                ));
            }
        }

        if !has_ground_net {
            continue;
        }

        for (pin_name, pin_at, pin_symbol_uuid, pin_number, pin_path) in mismatched_pins {
            diagnostics.push(Diagnostic {
                severity: Severity::Error,
                code: "erc-ground-pin-not-ground",
                kind: crate::diagnostic::DiagnosticKind::Validation,
                message: format!("Pin {} not connected to ground net", pin_name),
                path: pin_inventory
                    .pins
                    .first()
                    .map(|pin| pin.schematic_path.clone()),
                span: None,
                line: None,
                column: None,
                marker_subgraph_rank: None,
                // upstream: marker at the mismatched pin's position
                marker_position_iu: Some(marker_iu(pin_at)),
                marker_identity: Some(format!(
                    "{}#{}#{}",
                    pin_symbol_uuid, pin_number, pin_path
                )),
            });
        }
    }

    diagnostics
}

// upstream: ERC_TESTER::TestOffGridEndpoints()
// parity_status: partial
// local_kind: local-only-transitional
// divergence: uses reduced mm endpoints/pin inventory and diagnostics instead of native IU items and markers
// local_only_reason: keeps exercised grid validation on shared graph-derived state
// replaced_by: native SCH_MARKER ownership and integer-IU graph items
// remove_when: ERC marker creation and off-grid checks use native graph items
pub fn check_off_grid_endpoints(project: &SchematicProject) -> Vec<Diagnostic> {
    let mut diagnostics = Vec::new();
    let graph = project.reduced_project_net_graph(false);
    let mut checked_schematic_paths = BTreeSet::new();
    // upstream: at most one marker per symbol (first off-grid non-NC
    // pin, then break), per unique screen.
    let mut reported_pin_symbols = BTreeSet::new();
    let grid_size_mm = project
        .project
        .as_ref()
        .map(|project| project.schematic.connection_grid_size_mm)
        .unwrap_or(1.27);

    for sheet_path in &project.sheet_paths {
        if !checked_schematic_paths.insert(sheet_path.schematic_path.clone()) {
            continue;
        }

        let Some(schematic) = project.schematic(&sheet_path.schematic_path) else {
            continue;
        };

        for item in &schematic.screen.items {
            match item {
                SchItem::Wire(line) | SchItem::Bus(line) => {
                    let off_grid_point = line
                        .points
                        .first()
                        .copied()
                        .filter(|point| !point_is_on_grid(*point, grid_size_mm))
                        .or_else(|| {
                            line.points
                                .last()
                                .copied()
                                .filter(|point| !point_is_on_grid(*point, grid_size_mm))
                        });
                    if let Some(point) = off_grid_point {
                        diagnostics.push(Diagnostic {
                            severity: Severity::Warning,
                            code: "erc-endpoint-off-grid",
                            kind: crate::diagnostic::DiagnosticKind::Validation,
                            message: "Symbol pin or wire end off connection grid".to_string(),
                            path: Some(schematic.path.clone()),
                            span: None,
                            line: None,
                            column: None,
                            marker_subgraph_rank: None,
                            marker_position_iu: Some(marker_iu(point)),
                            marker_identity: Some(format!(
                                "wire:{}:{:?}:{:?}",
                                schematic.path.display(),
                                line.points.first(),
                                line.points.last()
                            )),
                        });
                    }
                }
                SchItem::BusEntry(entry) => {
                    let end = crate::connectivity::bus_entry_end_point(entry);
                    for point in [entry.at, end] {
                        if point_is_on_grid(point, grid_size_mm) {
                            continue;
                        }

                        diagnostics.push(Diagnostic {
                            severity: Severity::Warning,
                            code: "erc-endpoint-off-grid",
                            kind: crate::diagnostic::DiagnosticKind::Validation,
                            message: "Symbol pin or wire end off connection grid".to_string(),
                            path: Some(schematic.path.clone()),
                            span: None,
                            line: None,
                            column: None,
                            marker_subgraph_rank: None,
                            marker_position_iu: Some(marker_iu(point)),
                            marker_identity: Some(format!(
                                "wire:{}:{:?}:{:?}",
                                schematic.path.display(),
                                entry.at,
                                end
                            )),
                        });
                    }
                }
                SchItem::Symbol(symbol) => {
                    let _ = symbol;
                }
                _ => {}
            }
        }
    }

    for pin_inventory in reduced_project_symbol_pin_inventories(&graph).iter() {
        let Some(pin) = pin_inventory.pins.iter().find(|pin| {
            pin.electrical_type.as_deref() != Some("no_connect")
                && !point_is_on_grid(
                    [f64::from_bits(pin.at.0), f64::from_bits(pin.at.1)],
                    grid_size_mm,
                )
        }) else {
            continue;
        };

        // upstream breaks after the first off-grid pin per symbol and
        // iterates unique screens, so dedup by (screen file, symbol),
        // not by occurrence or by file alone.
        let symbol_key = (
            pin.schematic_path.clone(),
            pin.symbol_uuid
                .clone()
                .unwrap_or_else(|| pin.sheet_instance_path.clone()),
        );
        if !reported_pin_symbols.insert(symbol_key) {
            continue;
        }

        diagnostics.push(Diagnostic {
            severity: Severity::Warning,
            code: "erc-endpoint-off-grid",
            kind: crate::diagnostic::DiagnosticKind::Validation,
            message: "Symbol pin or wire end off connection grid".to_string(),
            path: Some(pin.schematic_path.clone()),
            span: None,
            line: None,
            column: None,
            marker_subgraph_rank: None,
            marker_position_iu: Some(marker_iu_from_point_key(pin.at)),
            marker_identity: Some(format!(
                "{}#{}#{}",
                pin.symbol_uuid.clone().unwrap_or_default(),
                pin.number.clone().unwrap_or_default(),
                pin.schematic_path.display()
            )),
        });
    }

    diagnostics
}

// Upstream parity: reduced local analogue for `ERC_TESTER::TestFieldNameWhitespace()`. This is
// not a 1:1 KiCad marker pass because the Rust tree still reports plain diagnostics instead of
// `SCH_MARKER` / `ERC_ITEM`, but it preserves the same exercised symbol/sheet field-name
// whitespace rule and message text. Remaining divergence is richer sheet-path marker context.
// upstream: ERC_TESTER::TestSimModelIssues() — one marker per
//   symbol at the symbol position carrying the trimmed
//   SIM_LIB_MGR::CreateModel reporter messages; most
//   ReadDataFields failures are swallowed by the raw-spice
//   fallback in SIM_MODEL::Create(fields) when resolving, so only
//   library-resolution failures and Sim.Pins grammar failures
//   (which also fail the fallback re-parse) surface
// parity_status: partial
// local_kind: upstream-native
// divergence: library existence/model presence come from the
//   loader-synced resolution snapshots; SPICE library file parse
//   errors (pegtl) are not reproduced; embedded-library display
//   paths use the embedded file name
// local_only_reason: none
// replaced_by: none
// remove_when: none
pub fn check_sim_model_issues(project: &SchematicProject) -> Vec<Diagnostic> {
    if configured_rule_severity(project, "simulation_model_issue", None).is_none() {
        return Vec::new();
    }
    let mut diagnostics = Vec::new();
    let mut seen: std::collections::BTreeSet<(std::path::PathBuf, String)> =
        std::collections::BTreeSet::new();
    for sheet_path in &project.sheet_paths {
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
            let uuid = symbol.uuid.clone().unwrap_or_default();
            if !seen.insert((sheet_path.schematic_path.clone(), uuid.clone())) {
                continue;
            }
            let reference = crate::loader::resolved_symbol_text_property_value_with_state(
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
            .unwrap_or_default();
            if reference.starts_with('#') {
                continue;
            }
            let excluded_from_sim = symbol.excluded_from_sim
                || crate::connectivity::reduced_symbol_in_excluded_rule_area(
                    schematic,
                    sheet_path,
                    item_index,
                    crate::connectivity::ReducedRuleAreaExcludeFlag::Sim,
                );
            if excluded_from_sim {
                continue;
            }
            let messages = sim_model_issue_messages(project, sheet_path, symbol);
            if messages.is_empty() {
                continue;
            }
            diagnostics.push(Diagnostic {
                severity: Severity::Error,
                code: "erc-simulation-model-issue",
                kind: crate::diagnostic::DiagnosticKind::Validation,
                message: messages.join("\n").trim().to_string(),
                path: Some(sheet_path.schematic_path.clone()),
                span: None,
                line: None,
                column: None,
                marker_subgraph_rank: None,
                marker_position_iu: Some(marker_iu(symbol.at)),
                marker_identity: Some(uuid),
            });
        }
    }
    diagnostics
}

fn sim_model_shown_field(
    project: &SchematicProject,
    sheet_path: &crate::loader::LoadedSheetPath,
    symbol: &crate::model::Symbol,
    key: &str,
) -> String {
    crate::loader::resolved_symbol_text_property_value_with_state(
        &project.schematics,
        &project.sheet_paths,
        sheet_path,
        project.project.as_ref(),
        project.current_variant(),
        symbol,
        &project.cached_resolved_symbol_text_state(symbol, &sheet_path.instance_path),
        key,
        None,
    )
    .unwrap_or_default()
}

fn sim_expand_env_vars(project: &SchematicProject, path: &str) -> String {
    let project_dir = project
        .root_path
        .parent()
        .map(|dir| dir.to_string_lossy().to_string())
        .unwrap_or_default();
    let mut expanded = path.replace("${KIPRJMOD}", &project_dir).replace("$KIPRJMOD", &project_dir);
    if let Some(settings) = project.project.as_ref() {
        for (key, value) in &settings.text_variables {
            expanded = expanded.replace(&format!("${{{key}}}"), value);
        }
    }
    crate::loader::resolve_text_variables(&expanded, &|token| {
        std::env::var(token).ok()
    }, 0)
}

fn sim_normalize_path(path: &str) -> String {
    let absolute = path.starts_with('/');
    let mut parts: Vec<&str> = Vec::new();
    for part in path.split('/') {
        match part {
            "" | "." => {}
            ".." => {
                if matches!(parts.last(), Some(last) if *last != "..") {
                    parts.pop();
                } else if !absolute {
                    parts.push(part);
                }
            }
            other => parts.push(other),
        }
    }
    let joined = parts.join("/");
    if absolute {
        format!("/{joined}")
    } else {
        joined
    }
}

// upstream: SIM_LIB_MGR::ResolveLibraryPath not-found report
// upstream: SPICE_LIBRARY_PARSER::parseFile reporter accumulation for
//   a filesystem library tree: this file's parse_error is reported and
//   the whole file contributes no models (parse throws before any
//   node is delivered), then each root-level dotInclude node is
//   visited in document order — the pathResolver failure report
//   (ResolveEmbeddedLibraryPath's second ResolveLibraryPath call) and
//   the SafeReadFile IO_ERROR report are followed by a recursive visit
//   of the resolved file; a failed include never stops the outer loop.
//   The visited guard is local safety: upstream recurses unguarded, so
//   cyclic includes abort upstream where ki2 stops visiting.
// parity_status: same
// local_kind: upstream-native
// divergence: include existence checks resolve through
//   resolve_spice_include_path (ResolveEmbeddedLibraryPath +
//   ResolveLibraryPath); embedded-file kicad_embed sources are not walked
// local_only_reason: none
// replaced_by: none
// remove_when: none
fn collect_spice_library_reading_messages(
    project: &SchematicProject,
    source_path: &Path,
    visited: &mut Vec<PathBuf>,
    messages: &mut Vec<String>,
) {
    if visited.iter().any(|visited_path| visited_path == source_path) {
        return;
    }

    visited.push(source_path.to_path_buf());

    // upstream: SafeReadFile reports "File '<path>' does not exist." when
    //   the resolved path is not an existing file (wxFileExists); read
    //   failures on existing files do not occur upstream (ToStdString
    //   converts lossily), so byte reads are converted lossily here too
    if !source_path.is_file() {
        messages.push(format!("File '{}' does not exist.", source_path.display()));
        return;
    }

    let text = match std::fs::read(source_path) {
        Ok(bytes) => String::from_utf8_lossy(&bytes).into_owned(),
        Err(_) => {
            messages.push(format!("File '{}' does not exist.", source_path.display()));
            return;
        }
    };

    if let Some((line, col, message)) = crate::sim::spice_library_grammar_error(&text) {
        messages.push(format!("{}:{line}:{col}: {message}", source_path.display()));
        return;
    }

    let Ok(nodes) = crate::spice_grammar::library_nodes(&text) else {
        return;
    };

    for node in nodes {
        let crate::spice_grammar::LibraryNode::Include { path } = node else {
            continue;
        };

        match resolve_spice_include_path(project, source_path, &path) {
            Some(resolved) => {
                collect_spice_library_reading_messages(project, &resolved, visited, messages);
            }
            None => {
                messages.push(sim_library_not_found_message(project, &path));
                messages.push(format!("File '{path}' does not exist."));
            }
        }
    }
}

// upstream: SIM_LIB_MGR::ResolveEmbeddedLibraryPath + ResolveLibraryPath
//   (include-side path resolution, SPICE_LIBRARY_PARSER::parseFile's
//   m_pathResolver): a relative include is first made absolute against the
//   resolved including library's directory (ResolveLibraryPath of the
//   including path returns it unchanged, so its directory is the join
//   base); the raw path is restored when the joined file does not exist.
//   ResolveLibraryPath then tries FILENAME_RESOLVER::ResolvePath (the
//   env-expanded name as-given — absolute or CWD-relative — then the
//   project-dir search path), the env-expanded absolute path, the
//   project-relative path, and SPICE_LIB_DIR before reporting not-found
//   (sim_library_not_found_message) and returning the raw path, which the
//   caller's SafeReadFile report turns into "File '<raw>' does not exist."
// parity_status: same
// local_kind: upstream-native
// divergence: none (kicad_embed URI sources are not reachable from the
//   filesystem walk; the CWD-relative check matches ResolvePath's
//   wxFileName::FileExists on the process working directory)
fn resolve_spice_include_path(
    project: &SchematicProject,
    source_path: &Path,
    raw_path: &str,
) -> Option<PathBuf> {
    // ResolveEmbeddedLibraryPath: relative includes join against the
    // including library's directory before any resolver runs
    if !Path::new(raw_path).is_absolute() {
        let base_dir = source_path.parent().unwrap_or_else(|| Path::new(""));
        let joined = base_dir.join(raw_path);
        if joined.is_file() {
            return Some(joined);
        }
    }

    // ResolveLibraryPath on the raw path: FILENAME_RESOLVER::ResolvePath
    // env-expands first, then checks the name as-given (absolute or
    // CWD-relative) and the project-dir search path
    let expanded = sim_expand_env_vars(project, raw_path).replace('\\', "/");
    let as_given = Path::new(&expanded);
    if as_given.is_file() {
        return Some(PathBuf::from(sim_normalize_path(&expanded)));
    }

    let project_dir = project
        .root_path
        .parent()
        .map(|dir| dir.to_path_buf())
        .unwrap_or_default();
    let beside_project = project_dir.join(&expanded);
    if beside_project.is_file() {
        return Some(PathBuf::from(sim_normalize_path(
            &beside_project.to_string_lossy(),
        )));
    }

    // SPICE_LIB_DIR fallback
    if let Ok(spice_lib_dir) = std::env::var("SPICE_LIB_DIR") {
        if !spice_lib_dir.is_empty() {
            let beside_spice = Path::new(&spice_lib_dir).join(&expanded);
            if beside_spice.is_file() {
                return Some(beside_spice);
            }
        }
    }

    None
}

fn sim_library_not_found_message(project: &SchematicProject, library_path: &str) -> String {
    let expanded = sim_expand_env_vars(project, library_path).replace('\\', "/");
    let project_dir = project
        .root_path
        .parent()
        .map(|dir| dir.to_string_lossy().to_string())
        .unwrap_or_default();
    // upstream: PROJECT::AbsolutePath returns the string unchanged when it
    //   starts with an unresolved "${" reference, and wxFileName::GetFullPath
    //   applies no normalization to already-absolute paths
    let project_abs = if expanded.starts_with("${") || expanded.starts_with('/') {
        expanded.clone()
    } else {
        sim_normalize_path(&format!("{project_dir}/{expanded}"))
    };
    if let Ok(spice_lib_dir) = std::env::var("SPICE_LIB_DIR") {
        if !spice_lib_dir.is_empty() {
            // upstream: spiceLibFn is expandedPath MakeAbsolute'd against
            //   SPICE_LIB_DIR regardless of the "${" prefix
            let spice_abs = if expanded.starts_with('/') {
                expanded.clone()
            } else {
                sim_normalize_path(&format!("{spice_lib_dir}/{expanded}"))
            };
            if spice_abs != project_abs {
                return format!(
                    "Simulation model library not found at '{project_abs}' or '{spice_abs}'"
                );
            }
        }
    }
    format!("Simulation model library not found at '{project_abs}'")
}

// upstream: SIM_MODEL_SERIALIZER::ParsePins grammar (name=value
//   assignments separated by whitespace); returns the 1-based
//   line/column of the first offending token
fn sim_pins_grammar_error(text: &str) -> Option<(usize, usize)> {
    let mut line = 1usize;
    let mut line_start = 0usize;
    let mut token_start: Option<(usize, usize)> = None;
    let mut token_pair_valid = true;
    let check_token = |line: usize,
                           line_start: usize,
                           token_start: Option<(usize, usize)>,
                           pair_valid: bool|
     -> Option<(usize, usize)> {
        let _ = line_start;
        if token_start.is_some() && !pair_valid {
            return Some((line, token_start.unwrap().1));
        }
        None
    };
    let mut chars = text.char_indices().peekable();
    let mut index = 0usize;
    while let Some((byte_index, ch)) = chars.next() {
        index = byte_index;
        if ch == '\n' {
            if let Some(err) = check_token(line, line_start, token_start, token_pair_valid) {
                return Some(err);
            }
            token_start = None;
            token_pair_valid = true;
            line += 1;
            line_start = byte_index + 1;
            continue;
        }
        if ch == ' ' || ch == '\t' || ch == '\r' {
            if let Some(err) = check_token(line, line_start, token_start, token_pair_valid) {
                return Some(err);
            }
            token_start = None;
            token_pair_valid = true;
            continue;
        }
        if token_start.is_none() {
            token_start = Some((byte_index, text[line_start..byte_index].chars().count() + 1));
            token_pair_valid = false;
        }
        if ch == '=' && !token_pair_valid {
            // valid only with a non-empty name before '=' and a
            // non-empty value after it (checked at token end by
            // requiring a following non-separator char)
            let name_non_empty = token_start.is_some_and(|(start, _)| byte_index > start);
            let next_is_value = chars
                .peek()
                .is_some_and(|(_, next)| !matches!(next, ' ' | '\t' | '\r' | '\n'));
            token_pair_valid = name_non_empty && next_is_value;
        }
    }
    let _ = index;
    check_token(line, line_start, token_start, token_pair_valid)
}

// upstream: SIM_MODEL_SERIALIZER fieldParamValuePairsGrammar
//   first-error position for the malformed-params branch of
//   ParseParams (identifier failures surface as
//   "expected end of string" after opt backtracking; a missing
//   '=' surfaces as "expected '='")
fn sim_params_reading_error(text: &str) -> Option<(usize, usize, &'static str)> {
    let chars: Vec<(char, usize, usize)> = text
        .char_indices()
        .map(|(byte_index, ch)| {
            let before = &text[..byte_index];
            let line = before.matches('\n').count() + 1;
            let col = before.rsplit('\n').next().unwrap_or("").chars().count() + 1;
            (ch, line, col)
        })
        .collect();
    let eof_pos = {
        let line = text.matches('\n').count() + 1;
        let col = text.rsplit('\n').next().unwrap_or("").chars().count() + 1;
        (line, col)
    };
    let is_space = |ch: char| matches!(ch, ' ' | '\t' | '\n' | '\r' | '\u{b}' | '\u{c}');
    let mut pos = 0usize;
    let skip_spaces = |pos: &mut usize| {
        while *pos < chars.len() && is_space(chars[*pos].0) {
            *pos += 1;
        }
    };
    skip_spaces(&mut pos);
    while pos < chars.len() {
        // flagParam words
        let rest: String = chars[pos..].iter().take(9).map(|(ch, _, _)| *ch).collect::<String>().to_ascii_lowercase();
        let mut is_flag = false;
        for flag in ["off", "thermal", "xpart"] {
            if rest.starts_with(flag)
                && chars
                    .get(pos + flag.len())
                    .is_none_or(|(ch, _, _)| !ch.is_ascii_alphanumeric())
            {
                pos += flag.len();
                is_flag = true;
                break;
            }
        }
        if is_flag {
            skip_spaces(&mut pos);
            continue;
        }
        let (tok_line, tok_col) = (chars[pos].1, chars[pos].2);
        let first = chars[pos].0;
        if !(first.is_ascii_alphabetic() || first == '_') {
            return Some((tok_line, tok_col, "expected end of string"));
        }
        while pos < chars.len()
            && (chars[pos].0.is_ascii_alphanumeric() || chars[pos].0 == '_')
        {
            pos += 1;
        }
        skip_spaces(&mut pos);
        if pos >= chars.len() || chars[pos].0 != '=' {
            let (line, col) = if pos < chars.len() {
                (chars[pos].1, chars[pos].2)
            } else {
                eof_pos
            };
            return Some((line, col, "expected '='"));
        }
        pos += 1;
        skip_spaces(&mut pos);
        if pos >= chars.len() {
            break;
        }
        if chars[pos].0 == '"' {
            match chars[pos + 1..].iter().position(|(ch, _, _)| *ch == '"') {
                Some(end) => pos += end + 2,
                None => {
                    // unterminated quote falls back to unquotedString
                    while pos < chars.len() && !is_space(chars[pos].0) {
                        pos += 1;
                    }
                }
            }
        } else {
            while pos < chars.len() && !is_space(chars[pos].0) {
                pos += 1;
            }
        }
        skip_spaces(&mut pos);
    }
    None
}

fn sim_model_issue_messages(
    project: &SchematicProject,
    sheet_path: &crate::loader::LoadedSheetPath,
    symbol: &crate::model::Symbol,
) -> Vec<String> {
    let mut messages = Vec::new();
    let has_library_field = symbol
        .properties
        .iter()
        .any(|property| property.key == "Sim.Library");
    let mut library_path_nonempty = false;
    if has_library_field {
        let library_path = sim_model_shown_field(project, sheet_path, symbol, "Sim.Library");
        if !library_path.is_empty() {
            library_path_nonempty = true;
            let name = sim_model_shown_field(project, sheet_path, symbol, "Sim.Name");
            let sim = symbol.sim_model.as_ref();
            // upstream: SIM_LIB_MGR::ResolveLibraryPath reports when
            //   the file cannot be found (and returns the original
            //   path); the loader-synced carrier may still record a
            //   resolved library for a missing file, so existence of
            //   the filesystem source decides the branch
            let resolved_library = sim.and_then(|sim| sim.resolved_library.as_ref()).filter(
                |resolved| match &resolved.source {
                    crate::model::SimLibrarySource::Filesystem(path) => path.exists(),
                    _ => true,
                },
            );
            match resolved_library {
                None => {
                    messages.push(sim_library_not_found_message(project, &library_path));
                    messages.push(format!("File '{library_path}' does not exist."));
                    if name.is_empty() {
                        messages.push(
                            "Error loading simulation model: no 'Sim.Name' field".to_string(),
                        );
                    } else {
                        messages.push(format!(
                            "Error loading simulation model: could not find base model '{name}' in library '{library_path}'"
                        ));
                    }
                }
                Some(resolved) => {
                    // upstream: SIM_LIBRARY::Create branches on the file
                    //   extension — SPICE libraries run
                    //   SPICE_LIBRARY_PARSER::ReadFile during
                    //   SIM_LIBRARY::Create, before the Sim.Name/base-model
                    //   checks; parseFile reports this file's parse error
                    //   and each root-level include's pathResolver/read
                    //   failures in document order. IBIS libraries run
                    //   SIM_LIBRARY_IBIS::ReadFile (KIBIS parse) instead,
                    //   whose invalid-file reporter messages are not
                    //   ported yet (see PARITY_BACKLOG.md)
                    if resolved.kind == crate::sim::SimLibraryKind::Spice {
                        if let crate::model::SimLibrarySource::Filesystem(path) = &resolved.source {
                            let mut visited = Vec::new();
                            collect_spice_library_reading_messages(
                                project,
                                path,
                                &mut visited,
                                &mut messages,
                            );
                        }
                    }
                    if name.is_empty() {
                        messages.push(
                            "Error loading simulation model: no 'Sim.Name' field".to_string(),
                        );
                    } else if sim.is_some_and(|sim| sim.resolved_kind.is_none()) {
                        let library_display = match &resolved.source {
                            crate::model::SimLibrarySource::Filesystem(path) => {
                                path.to_string_lossy().to_string()
                            }
                            crate::model::SimLibrarySource::SchematicEmbedded { name }
                            | crate::model::SimLibrarySource::SymbolEmbedded { name } => {
                                name.clone()
                            }
                        };
                        messages.push(format!(
                            "Error loading simulation model: could not find base model '{name}' in library '{library_display}'"
                        ));
                    }
                }
            }
        }
    }
    // upstream: without a resolved library path CreateModel
    //   selects SIM_MODEL::Create(fields...) whose
    //   ReadTypeFromFields reports when a non-empty Sim.Type
    //   matches no (Sim.Device, Sim.Type) pair; with a library
    //   path the base-model overload ignores the fields for typing
    if !library_path_nonempty {
        let device_field = sim_model_shown_field(project, sheet_path, symbol, "Sim.Device");
        let type_field = sim_model_shown_field(project, sheet_path, symbol, "Sim.Type");
        if !type_field.is_empty()
            && !crate::sim::sim_type_resolves_from_fields(&device_field, &type_field)
        {
            messages.push("No simulation model definition found.".to_string());
        }
    }
    // upstream: SIM_MODEL::ReadDataFields order — ParsePins
    //   (grammar, then assignments) before ParseParams (grammar,
    //   then sequential SetParamValue); the first throw wins. With
    //   a Sim.Library the Create(baseModel) overload reports it;
    //   without one the raw fallback swallows everything after
    //   the pins-grammar double failure.
    let pins_text = sim_model_shown_field(project, sheet_path, symbol, "Sim.Pins");
    if let Some((line, col)) = sim_pins_grammar_error(&pins_text) {
        messages.push(format!(
            "Error reading simulation model from symbol '':\nSim.Pins field:{line}:{col}: expected end of string"
        ));
        return messages;
    }
    if library_path_nonempty {
        if let Some(message) =
            sim_library_reading_message(project, sheet_path, symbol, &pins_text)
        {
            messages.push(message);
        }
    }
    messages
}

// upstream: SIM_MODEL::Create(baseModel, ...) ReadDataFields
//   throws reported for library-based models (unknown pin,
//   malformed Sim.Params, unknown parameter — in that order)
fn sim_library_reading_message(
    project: &SchematicProject,
    sheet_path: &crate::loader::LoadedSheetPath,
    symbol: &crate::model::Symbol,
    pins_text: &str,
) -> Option<String> {
    let sim = symbol.sim_model.as_ref()?;
    let device = sim.device.as_deref().unwrap_or_default();
    let model_type = sim.model_type.as_deref().unwrap_or_default();
    let resolved_token = sim.resolved_model_type.as_deref().unwrap_or_default();

    // unknown model pin (only when a base model was found; the
    //   fallback model appends unknown pins instead of throwing)
    if sim.resolved_kind.is_some() {
        let template: Vec<String> = match sim.resolved_kind {
            Some(crate::model::ResolvedSimModelKind::SpiceSubckt) => {
                sim.generated_pin_names.clone()
            }
            Some(crate::model::ResolvedSimModelKind::SpiceModel) => {
                // upstream: the .model line's level selects the
                //   NGSPICE MODEL_TYPE (NPN/PNP: GUMMELPOON default/1,
                //   VBIC 4, HICUM2 8) whose pinNames are the known
                //   model pins (probe229)
                crate::netlist::spice_ngspice_bjt_pin_template(
                    resolved_token,
                    model_type,
                    crate::netlist::sim_model_line_level(sim).as_deref(),
                )
                .or_else(|| {
                    crate::netlist::spice_ngspice_template(resolved_token, model_type, device)
                })
                .map(|(_, pins)| pins.iter().map(|p| p.to_string()).collect())
                .unwrap_or_default()
            }
            _ => Vec::new(),
        };
        if !template.is_empty() {
            let template_refs: Vec<&str> = template.iter().map(String::as_str).collect();
            for token in pins_text.split_whitespace() {
                let Some((_, model_pin)) = token.split_once('=') else {
                    continue;
                };
                let model_pin = model_pin.trim();
                let known =
                    crate::netlist::spice_model_pin_known(&template_refs, model_pin);
                if !known {
                    return Some(format!(
                        "Error reading simulation model from symbol '':\nUnknown simulation model pin '{model_pin}'"
                    ));
                }
            }
        }
    }

    let params_text = sim_model_shown_field(project, sheet_path, symbol, "Sim.Params");
    if let Some((line, col, message)) = sim_params_reading_error(&params_text) {
        return Some(format!(
            "Error reading simulation model from symbol '':\nSim.Params field:{line}:{col}: {message}"
        ));
    }

    // unknown parameter: first name (in Sim.Params order) that the
    //   model definition does not know; a library .model whose own
    //   params are unknown to the NGSPICE definitions degraded to
    //   a zero-param fallback model upstream, making every user
    //   parameter unknown
    let key = crate::netlist::spice_ngspice_key(sim, resolved_token, model_type);
    let defs = key.and_then(crate::ngspice_model_params::ngspice_param_defs);
    // upstream: level/version in a .model line are consumed by
    //   ReadTypeFromSpiceStrings, not model parameters, so they do
    //   not indicate a fallback base model
    let base_is_fallback = defs.is_some_and(|defs| {
        sim.generated_param_pairs.iter().any(|(name, _)| {
            !name.eq_ignore_ascii_case("level")
                && !name.eq_ignore_ascii_case("version")
                && !crate::netlist::spice_def_name_known(defs, name)
        })
    });
    for (name, _) in &sim.param_pairs {
        let known = if sim.resolved_kind
            == Some(crate::model::ResolvedSimModelKind::SpiceSubckt)
        {
            sim.generated_param_pairs
                .iter()
                .any(|(known_name, _)| known_name.eq_ignore_ascii_case(name))
        } else {
            defs.is_some_and(|defs| {
                !base_is_fallback && crate::netlist::spice_def_name_known(defs, name)
            })
        };
        if !known {
            return Some(format!(
                "Error reading simulation model from symbol '':\nUnknown simulation model parameter '{name}'"
            ));
        }
    }
    None
}

pub fn check_field_name_whitespace(project: &SchematicProject) -> Vec<Diagnostic> {
    let mut diagnostics = Vec::new();

    for schematic in &project.schematics {
        for item in &schematic.screen.items {
            match item {
                SchItem::Symbol(symbol) => {
                    for property in &symbol.properties {
                        let trimmed = property.key.trim();

                        if property.key != trimmed {
                            diagnostics.push(Diagnostic {
                                severity: Severity::Warning,
                                code: "erc-field-name-whitespace",
                                kind: crate::diagnostic::DiagnosticKind::Validation,
                                message: format!(
                                    "Field name has leading or trailing whitespace: '{}'",
                                    property.key
                                ),
                                path: Some(schematic.path.clone()),
                                span: None,
                                line: None,
                                column: None,
                                marker_subgraph_rank: None,
                                marker_position_iu: property.at.map(marker_iu),
                                marker_identity: Some(format!(
                                    "{}#{}",
                                    symbol.uuid.clone().unwrap_or_default(),
                                    property.key
                                )),
                            });
                        }
                    }
                }
                SchItem::Sheet(sheet) => {
                    for property in &sheet.properties {
                        let trimmed = property.key.trim();

                        if property.key != trimmed {
                            diagnostics.push(Diagnostic {
                                severity: Severity::Warning,
                                code: "erc-field-name-whitespace",
                                kind: crate::diagnostic::DiagnosticKind::Validation,
                                message: format!(
                                    "Field name has leading or trailing whitespace: '{}'",
                                    property.key
                                ),
                                path: Some(schematic.path.clone()),
                                span: None,
                                line: None,
                                column: None,
                                marker_subgraph_rank: None,
                                marker_position_iu: property.at.map(marker_iu),
                                marker_identity: Some(format!(
                                    "{}#{}",
                                    sheet.uuid.clone().unwrap_or_default(),
                                    property.key
                                )),
                            });
                        }
                    }
                }
                _ => {}
            }
        }
    }

    diagnostics
}

#[cfg(test)]
mod tests {
    use super::{
        ReducedErcPinContext, ReducedPinType, dedup_reused_screen_erc_pins,
        reduced_missing_driver_marker_pin, simulated_net_map_order, wx_net_name_hash,
    };
    use crate::core::SchematicProject;
    use crate::loader::load_schematic_tree;
    fn test_pin(
        reference: &str,
        pin_number: &str,
        pin_type: ReducedPinType,
        visible: bool,
        is_power_symbol: bool,
    ) -> ReducedErcPinContext {
        ReducedErcPinContext {
            at: [0.0, 0.0],
            visible,
            is_power_symbol,
            path: std::path::PathBuf::from("root.kicad_sch"),
            sheet_instance_path: "/".to_string(),
            reference: reference.to_string(),
            pin_number: pin_number.to_string(),
            pin_name: Some(pin_number.to_string()),
            symbol_uuid: Some("sym".to_string()),
            pin_type,
        }
    }

    // upstream: std::__1::__hash_table + std::hash<wstring> mechanics;
    // expected values captured from the shipped binary under LLDB
    // (test_multiunit_reannotate_5 final m_nets iteration order) and
    // system std::hash<wstring> for the hash values.
    #[test]
    fn simulated_net_map_order_matches_captured_libcxx_order() {
        assert_eq!(wx_net_name_hash("NET_A"), 7350155935196059556);
        assert_eq!(
            wx_net_name_hash("unconnected-(U2B-+-Pad5)_1"),
            7979841678400694210
        );
        let wave2 = [
            "unconnected-(U2-Pad1)_1",
            "unconnected-(U2A---Pad2)_1",
            "unconnected-(U2A-+-Pad3)_1",
            "unconnected-(U2C-V--Pad4)_1",
            "unconnected-(U2C-V+-Pad8)_1",
            "unconnected-(U1C-V--Pad4)",
            "unconnected-(U1C-V+-Pad8)",
            "unconnected-(U1-Pad1)",
            "unconnected-(U1A---Pad2)",
            "unconnected-(U1A-+-Pad3)",
            "unconnected-(U2B-+-Pad5)_1",
            "unconnected-(U2B-_-Pad6)_1",
            "unconnected-(U2-Pad7)_1",
            "unconnected-(U1B-+-Pad5)",
            "unconnected-(U1B-_-Pad6)",
            "unconnected-(U1-Pad7)",
            "unconnected-(U2B-+-Pad5)",
            "unconnected-(U2B-_-Pad6)",
            "unconnected-(U2-Pad7)",
            "unconnected-(U2-Pad1)",
            "unconnected-(U2A---Pad2)",
            "unconnected-(U2A-+-Pad3)",
            "unconnected-(U2C-V--Pad4)",
            "unconnected-(U2C-V+-Pad8)",
        ];
        let keys: Vec<(String, i32)> = wave2
            .iter()
            .enumerate()
            .map(|(i, name)| (name.to_string(), (i + 1) as i32))
            .collect();
        let order = simulated_net_map_order(&keys);
        let names: Vec<&str> = order.iter().map(|i| wave2[*i]).collect();
        assert_eq!(
            names,
            [
                "unconnected-(U2C-V+-Pad8)",
                "unconnected-(U2A---Pad2)",
                "unconnected-(U2-Pad7)",
                "unconnected-(U2C-V--Pad4)",
                "unconnected-(U2B-_-Pad6)",
                "unconnected-(U2B-+-Pad5)",
                "unconnected-(U1-Pad7)",
                "unconnected-(U1B-_-Pad6)",
                "unconnected-(U1B-+-Pad5)",
                "unconnected-(U2A-+-Pad3)",
                "unconnected-(U2-Pad7)_1",
                "unconnected-(U2B-_-Pad6)_1",
                "unconnected-(U1A-+-Pad3)",
                "unconnected-(U1A---Pad2)",
                "unconnected-(U1C-V+-Pad8)",
                "unconnected-(U1C-V--Pad4)",
                "unconnected-(U2C-V+-Pad8)_1",
                "unconnected-(U2-Pad1)",
                "unconnected-(U2C-V--Pad4)_1",
                "unconnected-(U2A-+-Pad3)_1",
                "unconnected-(U2A---Pad2)_1",
                "unconnected-(U2B-+-Pad5)_1",
                "unconnected-(U1-Pad1)",
                "unconnected-(U2-Pad1)_1",
            ]
        );
    }

    #[test]
    fn missing_driver_marker_uses_first_non_power_pin_before_needs_driver() {
        let pins = vec![
            test_pin("U1", "1", ReducedPinType::Input, false, false),
            test_pin("U2", "1", ReducedPinType::Input, true, false),
            test_pin("#PWR1", "1", ReducedPinType::PowerIn, true, true),
        ];

        let chosen =
            reduced_missing_driver_marker_pin(&pins, false).expect("missing-driver marker pin");

        assert_eq!(chosen.reference, "U1");
        assert_eq!(chosen.pin_number, "1");
        assert!(!chosen.visible);
        assert!(!chosen.is_power_symbol);
    }

    #[test]
    fn stacked_pin_helper_uses_upstream_compatible_type_rule() {
        let mut lhs = ReducedErcPinContext {
            at: [10.0, 20.0],
            visible: true,
            is_power_symbol: false,
            path: std::path::PathBuf::from("root.kicad_sch"),
            sheet_instance_path: "/".to_string(),
            reference: "U1".to_string(),
            pin_number: "1".to_string(),
            pin_name: Some("IO".to_string()),
            symbol_uuid: Some("sym".to_string()),
            pin_type: ReducedPinType::Output,
        };
        let mut rhs = ReducedErcPinContext {
            at: lhs.at,
            visible: lhs.visible,
            is_power_symbol: lhs.is_power_symbol,
            path: lhs.path.clone(),
            sheet_instance_path: lhs.sheet_instance_path.clone(),
            reference: lhs.reference.clone(),
            pin_number: "2".to_string(),
            pin_name: lhs.pin_name.clone(),
            symbol_uuid: lhs.symbol_uuid.clone(),
            pin_type: lhs.pin_type,
        };

        assert!(super::reduced_erc_pins_are_stacked(&lhs, &rhs));

        rhs.pin_name = Some("ALT".to_string());
        assert!(!super::reduced_erc_pins_are_stacked(&lhs, &rhs));

        rhs.pin_name = lhs.pin_name.clone();
        rhs.pin_type = ReducedPinType::Input;
        assert!(!super::reduced_erc_pins_are_stacked(&lhs, &rhs));

        rhs.pin_type = ReducedPinType::Free;
        assert!(super::reduced_erc_pins_are_stacked(&lhs, &rhs));

        rhs.pin_type = ReducedPinType::Passive;
        lhs.pin_type = ReducedPinType::Input;
        assert!(super::reduced_erc_pins_are_stacked(&lhs, &rhs));
    }

    #[test]
    fn stacked_pin_helper_keeps_reused_screen_occurrences_distinct() {
        let lhs = ReducedErcPinContext {
            at: [10.0, 20.0],
            visible: true,
            is_power_symbol: false,
            path: std::path::PathBuf::from("shared_child.kicad_sch"),
            sheet_instance_path: "/A".to_string(),
            reference: "U1".to_string(),
            pin_number: "2".to_string(),
            pin_name: Some("OUT".to_string()),
            symbol_uuid: Some("shared-sym".to_string()),
            pin_type: ReducedPinType::Output,
        };
        let rhs = ReducedErcPinContext {
            at: lhs.at,
            visible: lhs.visible,
            is_power_symbol: lhs.is_power_symbol,
            path: lhs.path.clone(),
            sheet_instance_path: "/B".to_string(),
            reference: "U2".to_string(),
            pin_number: lhs.pin_number.clone(),
            pin_name: lhs.pin_name.clone(),
            symbol_uuid: lhs.symbol_uuid.clone(),
            pin_type: lhs.pin_type,
        };

        assert!(!super::reduced_erc_pins_are_stacked(&lhs, &rhs));
    }

    #[test]
    fn pin_to_pin_distance_ranking_distinguishes_reused_screen_occurrences() {
        let lhs = test_pin("U1", "1", ReducedPinType::Output, true, false);
        let mut rhs = test_pin("U2", "1", ReducedPinType::Input, true, false);
        rhs.sheet_instance_path = "/reused-A".to_string();
        let mut same_occurrence = test_pin("U2", "1", ReducedPinType::Input, true, false);
        same_occurrence.sheet_instance_path = lhs.sheet_instance_path.clone();
        let mut different_screen = test_pin("U3", "1", ReducedPinType::Input, true, false);
        different_screen.path = std::path::PathBuf::from("other.kicad_sch");

        assert!(!super::reduced_erc_pins_share_sheet_occurrence(&lhs, &rhs));
        assert!(super::reduced_erc_pins_share_sheet_occurrence(
            &lhs,
            &same_occurrence
        ));
        assert!(super::reduced_erc_pins_share_sheet_occurrence(
            &lhs,
            &different_screen
        ));
    }

    #[test]
    fn pin_to_pin_nearest_conflict_matches_cross_sheet_and_distance_ties() {
        let replace = super::reduced_pin_conflict_replaces;

        // KiCad keeps the closest same-sheet conflict, retaining the first exact-distance tie.
        assert!(replace(true, f64::INFINITY, true, 10.0));
        assert!(replace(true, 10.0, true, 9.0));
        assert!(!replace(true, 10.0, true, 10.0));
        assert!(!replace(true, 10.0, false, f64::INFINITY));

        // Cross-sheet conflicts have no distance; KiCad keeps replacing them until a local
        // same-sheet conflict appears, so the last cross-sheet conflict wins.
        assert!(replace(false, f64::INFINITY, false, f64::INFINITY));
        assert!(replace(false, f64::INFINITY, true, 5.0));
    }

    #[test]
    fn reduced_pin_sort_matches_case_sensitive_numeric_str_num_cmp() {
        use std::cmp::Ordering;

        assert_eq!(super::reduced_str_num_cmp("U2", "U10"), Ordering::Less);
        assert_eq!(super::reduced_str_num_cmp("U01", "U1"), Ordering::Equal);
        assert_eq!(super::reduced_str_num_cmp("U2", "u2"), Ordering::Less);
    }

    #[test]
    fn reused_screen_pin_dedup_keeps_last_occurrence() {
        let mut pins = vec![
            ReducedErcPinContext {
                at: [10.0, 20.0],
                visible: true,
                is_power_symbol: true,
                path: std::path::PathBuf::from("shared_child.kicad_sch"),
                sheet_instance_path: "/A".to_string(),
                reference: "#FLG1".to_string(),
                pin_number: "1".to_string(),
                pin_name: Some("pwr".to_string()),
                symbol_uuid: Some("shared-flag".to_string()),
                pin_type: ReducedPinType::PowerOut,
            },
            ReducedErcPinContext {
                at: [10.0, 20.0],
                visible: true,
                is_power_symbol: true,
                path: std::path::PathBuf::from("shared_child.kicad_sch"),
                sheet_instance_path: "/B".to_string(),
                reference: "#FLG2".to_string(),
                pin_number: "1".to_string(),
                pin_name: Some("pwr".to_string()),
                symbol_uuid: Some("shared-flag".to_string()),
                pin_type: ReducedPinType::PowerOut,
            },
            ReducedErcPinContext {
                at: [30.0, 40.0],
                visible: true,
                is_power_symbol: false,
                path: std::path::PathBuf::from("shared_child.kicad_sch"),
                sheet_instance_path: "/B".to_string(),
                reference: "R2".to_string(),
                pin_number: "2".to_string(),
                pin_name: Some("2".to_string()),
                symbol_uuid: Some("shared-r".to_string()),
                pin_type: ReducedPinType::Passive,
            },
        ];

        dedup_reused_screen_erc_pins(&mut pins);

        assert_eq!(pins.len(), 2);
        assert_eq!(pins[0].reference, "#FLG2");
        assert_eq!(pins[1].reference, "R2");
    }

    #[test]
    fn pin_to_pin_skips_reused_screen_power_output_conflicts_in_dynamic_power_fixture() {
        let path = crate::test_support::upstream_fixture("ERC_dynamic_power_symbol_test.kicad_sch");

        let loaded = load_schematic_tree(&path).expect("load tree");
        let project = SchematicProject::from_load_result(loaded);
        let diagnostics = super::check_pin_to_pin(&project);

        assert!(
            !diagnostics
                .iter()
                .any(|diagnostic| diagnostic.code == "erc-pin-to-pin"),
            "{diagnostics:#?}"
        );
    }

    #[test]
    fn label_connectivity_skips_single_pin_warning_when_driver_conflict_exists() {
        let path = crate::test_support::upstream_fixture(
            "erc_test_dynamic_power_symbol_subsheet.kicad_sch",
        );

        let loaded = load_schematic_tree(&path).expect("load tree");
        let project = SchematicProject::from_load_result(loaded);
        let diagnostics = super::run(&project);

        assert!(
            diagnostics.iter().any(|diagnostic| {
                diagnostic.code == "erc-multiple-net-names"
                    && diagnostic.message.contains(
                        "Both ${param} and REF_NODE are attached to the same items; ${param} will be used in the netlist"
                    )
            }),
            "{diagnostics:#?}"
        );
        assert!(
            diagnostics
                .iter()
                .all(|diagnostic| diagnostic.code != "erc-isolated-pin-label"),
            "{diagnostics:#?}"
        );
    }

    #[test]
    fn lib_symbol_issues_skips_symbol_with_null_embedded_reference() {
        let nickname = format!("NoSuchKi2BacklogTest{}", uuid::Uuid::new_v4().simple());
        let lib_id = format!("{nickname}:R");
        let schematic = include_str!("../tests/fixtures/sample.kicad_sch")
            .replace("Device:R", &lib_id)
            .replace(
                &format!("(lib_symbols (symbol \"{lib_id}\"))"),
                "(lib_symbols (symbol \"Unrelated:Definition\"))",
            )
            .replace("(future_sch 1 2)", "");
        let path = std::env::temp_dir().join(format!(
            "ki2-erc-null-lib-ref-{}.kicad_sch",
            uuid::Uuid::new_v4()
        ));
        std::fs::write(&path, schematic).expect("write temporary schematic");

        let loaded = load_schematic_tree(&path).expect("load schematic");
        let project = SchematicProject::from_load_result(loaded);
        assert!(project.schematics[0].screen.items.iter().any(|item| {
            matches!(item, crate::model::SchItem::Symbol(symbol) if symbol.lib_symbol.is_none())
        }));

        let diagnostics = super::check_lib_symbol_issues(&project);
        assert!(
            diagnostics
                .iter()
                .all(|diagnostic| diagnostic.code != "erc-lib-symbol-issues"),
            "{diagnostics:#?}"
        );

        std::fs::remove_file(path).expect("remove temporary schematic");
    }
}
