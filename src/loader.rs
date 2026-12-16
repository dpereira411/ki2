use std::cell::OnceCell;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use crate::connectivity::{
    ReducedProjectNetGraph, collect_reduced_project_net_graph, project_symbol_pin_at,
    resolve_reduced_net_name_at, resolve_reduced_net_name_for_symbol_pin,
    resolve_reduced_netclass_at, resolve_reduced_project_driver_name_at,
    resolve_reduced_project_driver_name_for_label,
    resolve_reduced_project_driver_name_for_sheet_pin,
    resolve_reduced_project_driver_name_for_symbol_pin, resolve_reduced_project_net_at,
    resolve_reduced_project_net_for_label, resolve_reduced_project_net_for_sheet_pin,
    resolve_reduced_project_net_for_symbol_pin,
};
use crate::diagnostic::Diagnostic;
use crate::error::Error;
use crate::model::{
    EmbeddedFile, EmbeddedFileType, ItemVariant, Property, PropertyKind, RootSheet, SchItem,
    Schematic, Screen, SimLibrarySource, Symbol,
};
use crate::parser::parse_schematic_file;
use crate::sim::{
    expected_missing_sim_library_locations, load_symbol_sim_library_content_from_embedded_files,
    resolve_symbol_sim_library_from_embedded_files, resolve_symbol_sim_model_from_embedded_files,
};
use crate::worksheet::{
    WorksheetTextItem, default_reduced_worksheet_text_items, parse_reduced_worksheet_text_items,
    replace_worksheet_backslash_sequences,
};
use serde_json::Value;
use time::{OffsetDateTime, macros::format_description};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HierarchyLink {
    pub parent_path: PathBuf,
    pub child_path: PathBuf,
    pub sheet_uuid: Option<String>,
    pub sheet_name: Option<String>,
    pub filename: String,
    pub reused_existing_child: bool,
}

// upstream: TOP_LEVEL_SHEET_INFO (include/project/project_file.h:49-68)
// parity_status: same
// local_kind: upstream-native
// divergence: `uuid: None` models the upstream niluuid used for the
//   migrated default first sheet (PROJECT_FILE::LoadFromFile); ki2 models
//   KIIDs as optional strings throughout the loader
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TopLevelSheetInfo {
    pub uuid: Option<String>,
    pub name: String,
    pub filename: String,
}

// upstream: SCHEMATIC::GetTopLevelSheets() entries under the virtual root
// parity_status: partial
// local_kind: upstream-native
// divergence: upstream returns live `SCH_SHEET*` objects parented to the
//   virtual root; ki2 records the loaded root occurrence identity (canonical
//   path + root-sheet uuid). `name` is the loaded root sheet's file stem, as
//   upstream's root `SCH_SHEET` has no SHEET_NAME field text (see
//   `root_sheet_fields`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LoadedTopLevelSheet {
    pub schematic_path: PathBuf,
    pub uuid: Option<String>,
    pub name: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LoadedSheetPath {
    pub schematic_path: PathBuf,
    pub instance_path: String,
    pub symbol_path: String,
    pub sheet_uuid: Option<String>,
    pub sheet_name: Option<String>,
    pub page: Option<String>,
    pub sheet_number: usize,
    pub sheet_count: usize,
}

// upstream: SCH_SHEET_PATH::PathHumanReadable( aUseShortRootName = true, ... )
// parity_status: partial
// local_kind: upstream-native
// divergence: reads reduced loaded sheet paths instead of live
//   `SCH_SHEET_PATH` nodes; sheet names resolve through the reduced
//   sheet-field shown-text chain instead of live SCH_FIELD objects
// local_only_reason: none
// replaced_by: none
// remove_when: none
pub(crate) fn sheet_path_human_readable(
    schematics: &[Schematic],
    sheet_paths: &[LoadedSheetPath],
    loaded_path: &LoadedSheetPath,
    current_sheet_context: Option<&LoadedSheetPath>,
    project: Option<&LoadedProjectSettings>,
    current_variant: Option<&str>,
    use_short_root_name: bool,
    strip_trailing_separator: bool,
    escape_sheet_names: bool,
) -> String {
    sheet_path_human_readable_at_depth(
        schematics,
        sheet_paths,
        loaded_path,
        current_sheet_context,
        project,
        current_variant,
        use_short_root_name,
        strip_trailing_separator,
        escape_sheet_names,
        0,
    )
}

// upstream: SCH_SHEET_PATH::PathHumanReadable( aUseShortRootName, aStripTrailingSeparator,
//   aEscapeSheetNames )
// parity_status: partial
// local_kind: upstream-native
// divergence: uses loaded occurrence records and a reduced SCH_FIELD::GetShownText resolver
// local_only_reason: none
// replaced_by: live SCH_SHEET_PATH and SCH_FIELD objects
// remove_when: none
fn sheet_path_human_readable_at_depth(
    schematics: &[Schematic],
    sheet_paths: &[LoadedSheetPath],
    loaded_path: &LoadedSheetPath,
    current_sheet_context: Option<&LoadedSheetPath>,
    project: Option<&LoadedProjectSettings>,
    current_variant: Option<&str>,
    use_short_root_name: bool,
    strip_trailing_separator: bool,
    escape_sheet_names: bool,
    depth: usize,
) -> String {
    if depth > 8 {
        return String::from("/");
    }

    // upstream: short root name is just "/"; the long form prefixes the
    //   root screen's file name stem (wxFileName::GetName())
    let mut s = if use_short_root_name {
        String::from("/")
    } else {
        let root_name = sheet_paths
            .iter()
            .find(|path| {
                path.instance_path
                    .trim_start_matches('/')
                    .split('/')
                    .filter(|segment| !segment.is_empty())
                    .count()
                    == 1
            })
            .and_then(|path| path.schematic_path.file_stem())
            .map(|stem| stem.to_string_lossy().into_owned())
            .unwrap_or_default();
        format!("{root_name}/")
    };
    let mut cumulative = String::new();

    // The loaded instance path keeps the root sheet's UUID as its first segment, which
    // PathHumanReadable() never names.
    for (index, segment) in loaded_path
        .instance_path
        .trim_start_matches('/')
        .split('/')
        .filter(|segment| !segment.is_empty())
        .enumerate()
    {
        cumulative.push('/');
        cumulative.push_str(segment);

        if index == 0 {
            continue;
        }

        let sheet_path = sheet_paths
            .iter()
            .find(|sheet_path| sheet_path.instance_path == cumulative);
        let sheet_name = sheet_path
            .and_then(|sheet_path| sheet_path.sheet_name.as_deref())
            .unwrap_or(segment);
        let shown_sheet_name = sheet_path.map_or_else(
            || sheet_name.to_string(),
            |sheet_path| {
                resolve_sheet_field_text(
                    schematics,
                    sheet_paths,
                    sheet_path,
                    current_sheet_context,
                    project,
                    current_variant,
                    sheet_name,
                    depth + 1,
                )
            },
        );

        if escape_sheet_names {
            s.push_str(&crate::string_utils::escape_string_netname(
                &shown_sheet_name,
            ));
        } else {
            s.push_str(&shown_sheet_name);
        }
        s.push('/');
    }

    if strip_trailing_separator && s.ends_with('/') {
        s.pop();
    }

    s
}

// upstream: SCH_SHEET_PATH::PathAsString
// parity_status: same
// local_kind: upstream-native
// divergence: none; the root sheet's UUID is skipped and every other sheet UUID is followed by `/`
// local_only_reason: none
// replaced_by: none
// remove_when: none
pub(crate) fn sheet_path_as_string(loaded_path: &LoadedSheetPath) -> String {
    let mut s = String::from("/");

    for segment in loaded_path
        .instance_path
        .trim_start_matches('/')
        .split('/')
        .filter(|segment| !segment.is_empty())
        .skip(1)
    {
        s.push_str(segment);
        s.push('/');
    }

    s
}

// upstream: SCH_SHEET_PATH::PathHumanReadable( true, false, true ) on the net-name path
// parity_status: same
// local_kind: upstream-native
// divergence: none beyond `sheet_path_human_readable`
// local_only_reason: none
// replaced_by: none
// remove_when: none
pub(crate) fn reduced_net_name_sheet_path_prefix(
    schematics: &[Schematic],
    sheet_paths: &[LoadedSheetPath],
    loaded_path: &LoadedSheetPath,
    project: Option<&LoadedProjectSettings>,
    current_variant: Option<&str>,
) -> String {
    sheet_path_human_readable(
        schematics,
        sheet_paths,
        loaded_path,
        Some(loaded_path),
        project,
        current_variant,
        true,
        false,
        true,
    )
}

#[derive(Debug, Clone, PartialEq)]
pub struct LoadedProjectSettings {
    pub path: PathBuf,
    pub json: Value,
    pub schematic: LoadedSchematicSettings,
    pub text_variables: BTreeMap<String, String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DrawingSheetSource {
    Default,
    Filesystem(PathBuf),
    SchematicEmbedded { name: String, text: String },
}

#[derive(Debug, Clone, PartialEq)]
pub struct LoadedSchematicSettings {
    pub intersheet_refs: LoadedIntersheetRefsSettings,
    pub page_layout_descr_file: Option<String>,
    pub connection_grid_size_mm: f64,
    pub subpart_id_separator: i32,
    pub subpart_first_id: i32,
    pub variant_descriptions: BTreeMap<String, String>,
    pub netclasses: BTreeSet<String>,
    pub default_netclass: String,
    pub erc_pin_map: Option<Vec<Vec<u8>>>,
    pub erc_rule_severities: BTreeMap<String, LoadedErcSeverity>,
    pub bom_presets: Vec<crate::bom::BomPreset>,
    pub bom_fmt_presets: Vec<crate::bom::BomFormat>,
    pub template_field_names: Vec<String>,
    // upstream: SCHEMATIC_SETTINGS::m_TextOffsetRatio (drawing.text_offset_ratio)
    pub text_offset_ratio: f64,
    // upstream: NET_SETTINGS::GetEffectiveNetClass("<NO NET>") — the cached
    //   Name() of a just-Reset label connection during driver naming;
    //   naming-time ${NET_CLASS} resolution reads this instead of
    //   recomputing the pattern merge per label
    pub no_net_effective_netclass: String,
    // upstream: PROJECT_FILE param "schematic.top_level_sheets"
    //   (PARAM_LIST<TOP_LEVEL_SHEET_INFO>, project_file.cpp:58-60)
    pub top_level_sheets: Vec<TopLevelSheetInfo>,
}

impl Default for LoadedSchematicSettings {
    fn default() -> Self {
        Self {
            intersheet_refs: LoadedIntersheetRefsSettings::default(),
            page_layout_descr_file: None,
            connection_grid_size_mm: 1.27,
            subpart_id_separator: 0,
            subpart_first_id: i32::from(b'A'),
            variant_descriptions: BTreeMap::new(),
            netclasses: BTreeSet::from(["Default".to_string()]),
            default_netclass: "Default".to_string(),
            erc_pin_map: None,
            erc_rule_severities: BTreeMap::new(),
            bom_presets: Vec::new(),
            bom_fmt_presets: Vec::new(),
            template_field_names: Vec::new(),
            text_offset_ratio: 0.15,
            no_net_effective_netclass: "Default".to_string(),
            top_level_sheets: Vec::new(),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LoadedErcSeverity {
    Warning,
    Error,
    Ignore,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LoadedIntersheetRefsSettings {
    pub show: bool,
    pub own_page: bool,
    pub short: bool,
    pub prefix: String,
    pub suffix: String,
}

impl Default for LoadedIntersheetRefsSettings {
    fn default() -> Self {
        Self {
            show: false,
            own_page: true,
            short: false,
            prefix: "[".to_string(),
            suffix: "]".to_string(),
        }
    }
}

// upstream: PATHS::CalculateUserSettingsPath + EESCHEMA_SETTINGS drawing.field_names
// parity_status: partial
// local_kind: upstream-native
// divergence: version segment is the port target's "10.0" (upstream embeds its build
//   version); only the eeschema.json carrier is read, not the full app-settings stack
// local_only_reason: none
// replaced_by: none
// remove_when: none
fn global_eeschema_settings_path() -> Option<PathBuf> {
    Some(crate::symbol_library::user_settings_path()?.join("eeschema.json"))
}

// upstream: TEMPLATES::AddTemplateFieldNames / TEMPLATE_FIELDNAME::Parse over the
//   serialized "(templatefields (field (name ...) ...) ...)" global setting
// parity_status: partial
// local_kind: upstream-native
// divergence: extracts (name ...) atoms only (visible/url flags dropped, see the
//   loader header); malformed tails are skipped leniently instead of aborting the
//   parse at the first IO_ERROR like upstream
// local_only_reason: none
// replaced_by: none
// remove_when: none
fn parse_global_template_field_names(serialized: &str) -> Vec<String> {
    let chars: Vec<char> = serialized.chars().collect();
    let mut names = Vec::new();
    let mut index = 0usize;
    let read_atom = |chars: &Vec<char>, index: &mut usize| -> Option<String> {
        while *index < chars.len() && chars[*index].is_whitespace() {
            *index += 1;
        }
        match chars.get(*index) {
            Some('"') => {
                *index += 1;
                let mut out = String::new();
                while *index < chars.len() {
                    let ch = chars[*index];
                    *index += 1;
                    match ch {
                        '"' => return Some(out),
                        '\\' => {
                            if *index < chars.len() {
                                out.push(chars[*index]);
                                *index += 1;
                            }
                        }
                        other => out.push(other),
                    }
                }
                None
            }
            Some(_) => {
                let start = *index;
                while *index < chars.len()
                    && !chars[*index].is_whitespace()
                    && chars[*index] != '('
                    && chars[*index] != ')'
                {
                    *index += 1;
                }
                if *index == start {
                    None
                } else {
                    Some(chars[start..*index].iter().collect())
                }
            }
            None => None,
        }
    };
    while index < chars.len() {
        if chars[index] == '(' {
            // look for a "(field" head followed by "(name <atom>)"
            let mut probe = index + 1;
            while probe < chars.len() && chars[probe].is_whitespace() {
                probe += 1;
            }
            let head_start = probe;
            while probe < chars.len()
                && !chars[probe].is_whitespace()
                && chars[probe] != '('
                && chars[probe] != ')'
            {
                probe += 1;
            }
            if chars[head_start..probe].iter().collect::<String>() == "field" {
                index = probe;
                while index < chars.len() && chars[index] != ')' {
                    if chars[index] == '(' {
                        let mut inner = index + 1;
                        while inner < chars.len() && chars[inner].is_whitespace() {
                            inner += 1;
                        }
                        let inner_start = inner;
                        while inner < chars.len()
                            && !chars[inner].is_whitespace()
                            && chars[inner] != '('
                            && chars[inner] != ')'
                        {
                            inner += 1;
                        }
                        if chars[inner_start..inner].iter().collect::<String>() == "name" {
                            index = inner;
                            if let Some(name) = read_atom(&chars, &mut index) {
                                if !name.is_empty() {
                                    names.push(name);
                                }
                            }
                            break;
                        }
                    }
                    index += 1;
                }
                continue;
            }
        }
        index += 1;
    }
    names
}

// upstream: SCHEMATIC_SETTINGS drawing.field_names PARAM_LAMBDA global tail
//   (GetAppSettings<EESCHEMA_SETTINGS> drawing.field_names via
//   TEMPLATES::AddTemplateFieldNames with aGlobal=true)
// parity_status: partial
// local_kind: upstream-native
// divergence: missing/unreadable global settings yield no templates, matching
//   upstream's empty default wxString
// local_only_reason: none
// replaced_by: none
// remove_when: none
fn global_template_field_names() -> Vec<String> {
    let Some(path) = global_eeschema_settings_path() else {
        return Vec::new();
    };
    let Ok(raw) = std::fs::read_to_string(path) else {
        return Vec::new();
    };
    let Ok(json) = serde_json::from_str::<Value>(&raw) else {
        return Vec::new();
    };
    let Some(serialized) = json
        .get("drawing")
        .and_then(Value::as_object)
        .and_then(|drawing| drawing.get("field_names"))
        .and_then(Value::as_str)
    else {
        return Vec::new();
    };
    parse_global_template_field_names(serialized)
}

impl LoadedProjectSettings {
    pub fn meta_version(&self) -> Option<i32> {
        self.json
            .get("meta")
            .and_then(Value::as_object)
            .and_then(|meta| meta.get("version"))
            .and_then(Value::as_i64)
            .and_then(|value| i32::try_from(value).ok())
    }

    // Upstream parity: typed local analogue for the exercised companion-project settings slice.
    // This is not a 1:1 KiCad settings object because the current tree still preserves raw
    // companion project JSON too, but loader/current-sheet refresh and the current ERC owner now
    // read one typed carrier for the exercised `SCHEMATIC_SETTINGS` subset: intersheet refs,
    // drawing-sheet source path, connection grid size, project text vars, schematic variant
    // descriptions, reduced ERC pin-map overrides, typed ERC rule severities, and the reduced
    // ERC-visible netclass-name set. Remaining divergence is the missing worksheet/page-layout
    // object model behind that path plus the broader ERC settings surface beyond the typed
    // pin-map/rule-severity slices.
    pub fn from_json(path: PathBuf, json: Value) -> Self {
        let mut schematic = LoadedSchematicSettings::default();
        let mut text_variables = BTreeMap::new();

        if let Some(drawing) = json.get("drawing").and_then(Value::as_object) {
            if let Some(show) = drawing.get("intersheets_ref_show").and_then(Value::as_bool) {
                schematic.intersheet_refs.show = show;
            }

            if let Some(own_page) = drawing
                .get("intersheets_ref_own_page")
                .and_then(Value::as_bool)
            {
                schematic.intersheet_refs.own_page = own_page;
            }

            if let Some(short) = drawing
                .get("intersheets_ref_short")
                .and_then(Value::as_bool)
            {
                schematic.intersheet_refs.short = short;
            }

            if let Some(prefix) = drawing
                .get("intersheets_ref_prefix")
                .and_then(Value::as_str)
            {
                schematic.intersheet_refs.prefix = prefix.to_string();
            }

            if let Some(suffix) = drawing
                .get("intersheets_ref_suffix")
                .and_then(Value::as_str)
            {
                schematic.intersheet_refs.suffix = suffix.to_string();
            }
        }

        if let Some(schematic_json) = json.get("schematic").and_then(Value::as_object) {
            // upstream: PARAM_LIST<TOP_LEVEL_SHEET_INFO>::from_json reads each
            //   key only when present (project_file.cpp:854-874)
            if let Some(entries) = schematic_json
                .get("top_level_sheets")
                .and_then(Value::as_array)
            {
                schematic.top_level_sheets = entries
                    .iter()
                    .filter_map(|entry| entry.as_object())
                    .map(|entry| TopLevelSheetInfo {
                        uuid: entry
                            .get("uuid")
                            .and_then(Value::as_str)
                            .map(str::to_string),
                        name: entry
                            .get("name")
                            .and_then(Value::as_str)
                            .unwrap_or_default()
                            .to_string(),
                        filename: entry
                            .get("filename")
                            .and_then(Value::as_str)
                            .unwrap_or_default()
                            .to_string(),
                    })
                    .collect();
            }

            schematic.page_layout_descr_file = schematic_json
                .get("page_layout_descr_file")
                .and_then(Value::as_str)
                .filter(|value| !value.is_empty())
                .map(str::to_string);

            if let Some(grid_size_mils) = schematic_json
                .get("connection_grid_size")
                .and_then(Value::as_f64)
                .filter(|value| *value > 0.0)
            {
                schematic.connection_grid_size_mm = grid_size_mils * 0.0254;
            }

            if let Some(separator) = schematic_json
                .get("subpart_id_separator")
                .and_then(Value::as_i64)
                .and_then(|value| i32::try_from(value).ok())
            {
                schematic.subpart_id_separator = separator.clamp(0, 126);
            }

            if let Some(first_id) = schematic_json
                .get("subpart_first_id")
                .and_then(Value::as_i64)
                .and_then(|value| i32::try_from(value).ok())
            {
                schematic.subpart_first_id = first_id.clamp(i32::from(b'1'), i32::from(b'z'));
            }

            // upstream: BOM_PRESET::from_json / BOM_FMT_PRESET::from_json in
            //   common/settings/bom_settings.cpp, loaded into SCHEMATIC_SETTINGS
            // parity_status: partial
            // local_kind: upstream-native
            // divergence: upstream from_json requires every key except
            //   include_excluded_from_bom; missing keys default here instead of
            //   failing the settings load
            // local_only_reason: none
            // replaced_by: none
            // remove_when: none
            // upstream: SCHEMATIC_SETTINGS drawing.field_names PARAM_LAMBDA loader
            //   (TEMPLATE_FIELDNAME entries; mandatory names rejected, duplicates
            //   overwritten in place by AddTemplateFieldName) followed by the global
            //   app-settings merge (TEMPLATES::resolveTemplates: project entries
            //   first, then globals not overridden by name; unconditional because
            //   the lambda also fires with its {} default when the key is absent)
            // parity_status: partial
            // local_kind: upstream-native
            // divergence: template entries carry names only locally; the upstream
            //   visible/url flags are not retained (no local consumer reads them)
            // local_only_reason: none
            // replaced_by: none
            // remove_when: none
            if let Some(drawing) = schematic_json.get("drawing").and_then(Value::as_object) {
                // upstream: SCHEMATIC_SETTINGS drawing.text_offset_ratio PARAM
                // (range 0..2, default 0.15), read by SCH_TEXT::GetTextOffset()
                if let Some(ratio) = drawing.get("text_offset_ratio").and_then(Value::as_f64) {
                    schematic.text_offset_ratio = ratio.clamp(0.0, 2.0);
                }

                const MANDATORY: [&str; 5] =
                    ["Reference", "Value", "Footprint", "Datasheet", "Description"];
                if let Some(field_names) =
                    drawing.get("field_names").and_then(Value::as_array)
                {
                    for entry in field_names {
                        let Some(entry) = entry.as_object() else {
                            continue;
                        };
                        if !entry.contains_key("name")
                            || !entry.contains_key("url")
                            || !entry.contains_key("visible")
                        {
                            continue;
                        }
                        let Some(name) = entry.get("name").and_then(Value::as_str) else {
                            continue;
                        };
                        if MANDATORY.contains(&name) {
                            continue;
                        }
                        if let Some(existing) = schematic
                            .template_field_names
                            .iter_mut()
                            .find(|existing| existing.as_str() == name)
                        {
                            *existing = name.to_string();
                        } else {
                            schematic.template_field_names.push(name.to_string());
                        }
                    }
                }
            }

            if let Some(presets) = schematic_json.get("bom_presets").and_then(Value::as_array) {
                for preset in presets {
                    let Some(preset) = preset.as_object() else {
                        continue;
                    };
                    let Some(name) = preset.get("name").and_then(Value::as_str) else {
                        continue;
                    };
                    let fields = preset
                        .get("fields_ordered")
                        .and_then(Value::as_array)
                        .map(|fields| {
                            fields
                                .iter()
                                .filter_map(|field| {
                                    let field = field.as_object()?;
                                    Some(crate::bom::BomField {
                                        name: field.get("name")?.as_str()?.to_string(),
                                        label: field
                                            .get("label")
                                            .and_then(Value::as_str)
                                            .unwrap_or_default()
                                            .to_string(),
                                        show: field
                                            .get("show")
                                            .and_then(Value::as_bool)
                                            .unwrap_or(false),
                                        group_by: field
                                            .get("group_by")
                                            .and_then(Value::as_bool)
                                            .unwrap_or(false),
                                    })
                                })
                                .collect()
                        })
                        .unwrap_or_default();
                    schematic.bom_presets.push(crate::bom::BomPreset {
                        name: name.to_string(),
                        fields,
                        sort_field: preset
                            .get("sort_field")
                            .and_then(Value::as_str)
                            .unwrap_or_default()
                            .to_string(),
                        sort_asc: preset
                            .get("sort_asc")
                            .and_then(Value::as_bool)
                            .unwrap_or(true),
                        filter: preset
                            .get("filter_string")
                            .and_then(Value::as_str)
                            .unwrap_or_default()
                            .to_string(),
                        group_symbols: preset
                            .get("group_symbols")
                            .and_then(Value::as_bool)
                            .unwrap_or(false),
                        exclude_dnp: preset
                            .get("exclude_dnp")
                            .and_then(Value::as_bool)
                            .unwrap_or(false),
                        include_excluded_from_bom: preset
                            .get("include_excluded_from_bom")
                            .and_then(Value::as_bool)
                            .unwrap_or(false),
                    });
                }
            }

            if let Some(presets) = schematic_json.get("bom_fmt_presets").and_then(Value::as_array) {
                for preset in presets {
                    let Some(preset) = preset.as_object() else {
                        continue;
                    };
                    let Some(name) = preset.get("name").and_then(Value::as_str) else {
                        continue;
                    };
                    schematic.bom_fmt_presets.push(crate::bom::BomFormat {
                        name: name.to_string(),
                        field_delimiter: preset
                            .get("field_delimiter")
                            .and_then(Value::as_str)
                            .unwrap_or_default()
                            .to_string(),
                        string_delimiter: preset
                            .get("string_delimiter")
                            .and_then(Value::as_str)
                            .unwrap_or_default()
                            .to_string(),
                        ref_delimiter: preset
                            .get("ref_delimiter")
                            .and_then(Value::as_str)
                            .unwrap_or_default()
                            .to_string(),
                        ref_range_delimiter: preset
                            .get("ref_range_delimiter")
                            .and_then(Value::as_str)
                            .unwrap_or_default()
                            .to_string(),
                        keep_tabs: preset
                            .get("keep_tabs")
                            .and_then(Value::as_bool)
                            .unwrap_or(false),
                        keep_line_breaks: preset
                            .get("keep_line_breaks")
                            .and_then(Value::as_bool)
                            .unwrap_or(false),
                    });
                }
            }

            if let Some(variants) = schematic_json.get("variants").and_then(Value::as_array) {
                for variant in variants {
                    let Some(variant) = variant.as_object() else {
                        continue;
                    };
                    let Some(name) = variant.get("name").and_then(Value::as_str) else {
                        continue;
                    };
                    let description = variant
                        .get("description")
                        .and_then(Value::as_str)
                        .unwrap_or_default();
                    schematic
                        .variant_descriptions
                        .insert(name.to_string(), description.to_string());
                }
            }
        }

        // upstream: drawing.field_names PARAM_LAMBDA global tail — the setter also
        //   fires with the {} default when the project key is absent, so the global
        //   merge is unconditional (verified against kicad-cli)
        {
            const MANDATORY: [&str; 5] =
                ["Reference", "Value", "Footprint", "Datasheet", "Description"];
            for name in global_template_field_names() {
                if MANDATORY.contains(&name.as_str()) {
                    continue;
                }
                if !schematic.template_field_names.contains(&name) {
                    schematic.template_field_names.push(name);
                }
            }
        }

        if let Some(vars) = json.get("text_variables").and_then(Value::as_object) {
            for (name, value) in vars {
                if let Some(value) = value.as_str() {
                    text_variables.insert(name.clone(), value.to_string());
                }
            }
        }

        if let Some(pin_map) = json
            .get("erc")
            .and_then(Value::as_object)
            .and_then(|erc| erc.get("pin_map"))
            .and_then(Value::as_array)
            .filter(|rows| rows.len() == 12)
        {
            let mut parsed = Vec::new();

            for row in pin_map {
                let Some(columns) = row.as_array().filter(|columns| columns.len() == 12) else {
                    parsed.clear();
                    break;
                };

                let Some(values) = columns
                    .iter()
                    .map(|value| {
                        value
                            .as_u64()
                            .and_then(|value| u8::try_from(value).ok())
                            .filter(|value| *value <= 3)
                    })
                    .collect::<Option<Vec<_>>>()
                else {
                    parsed.clear();
                    break;
                };

                parsed.push(values);
            }

            if parsed.len() == 12 {
                schematic.erc_pin_map = Some(parsed);
            }
        }

        if let Some(rule_severities) = json
            .get("erc")
            .and_then(Value::as_object)
            .and_then(|erc| erc.get("rule_severities"))
            .and_then(Value::as_object)
        {
            for (key, value) in rule_severities {
                let Some(value) = value.as_str() else {
                    continue;
                };

                let Some(severity) = (match value {
                    "warning" => Some(LoadedErcSeverity::Warning),
                    "error" => Some(LoadedErcSeverity::Error),
                    "ignore" => Some(LoadedErcSeverity::Ignore),
                    _ => None,
                }) else {
                    continue;
                };

                schematic.erc_rule_severities.insert(key.clone(), severity);
            }
        }

        if let Some(classes) = json
            .get("net_settings")
            .and_then(Value::as_object)
            .and_then(|net_settings| net_settings.get("classes"))
            .and_then(Value::as_array)
        {
            schematic.netclasses.clear();

            for class in classes {
                if let Some(name) = class
                    .as_object()
                    .and_then(|class| class.get("name"))
                    .and_then(Value::as_str)
                {
                    schematic.netclasses.insert(name.to_string());
                }
            }

            if schematic.netclasses.is_empty() {
                schematic
                    .netclasses
                    .insert(schematic.default_netclass.clone());
            }
        }

        // upstream: NET_SETTINGS::GetEffectiveNetClass("<NO NET>") — the
        //   cached Name() of a just-Reset label connection during driver
        //   naming; pattern assignments matching "<NO NET>" plus the
        //   default class. Label assignments are not loaded from the
        //   project file in ki2's NetSettings (existing divergence), so
        //   the assignments map is empty here.
        schematic.no_net_effective_netclass =
            crate::net_settings::NetSettings::from_project_json(&json)
                .get_effective_net_class("<NO NET>", &std::collections::BTreeMap::new())
                .name();

        Self {
            path,
            json,
            schematic,
            text_variables,
        }
    }

    pub fn intersheet_refs(&self) -> &LoadedIntersheetRefsSettings {
        &self.schematic.intersheet_refs
    }

    pub fn raw_local_value(&self, path: &[&str]) -> Option<&Value> {
        let mut current = &self.json;

        for segment in path {
            current = current.get(*segment)?;
        }

        Some(current)
    }

    pub fn project_name(&self) -> String {
        self.path
            .file_stem()
            .and_then(|stem| stem.to_str())
            .unwrap_or_default()
            .to_string()
    }

    pub fn text_variable(&self, name: &str) -> Option<&str> {
        self.text_variables.get(name).map(String::as_str)
    }

    pub fn variant_description(&self, name: &str) -> Option<&str> {
        self.schematic
            .variant_descriptions
            .get(name)
            .map(String::as_str)
    }

    pub fn default_netclass(&self) -> &str {
        &self.schematic.default_netclass
    }

    pub fn has_netclass(&self, name: &str) -> bool {
        self.schematic.netclasses.contains(name)
    }

    pub fn erc_pin_map_value(&self, row: usize, column: usize) -> Option<u8> {
        self.schematic
            .erc_pin_map
            .as_ref()
            .and_then(|rows| rows.get(row))
            .and_then(|row_values| row_values.get(column))
            .copied()
    }

    // Upstream parity: reduced local analogue for `ERC_SETTINGS::m_ERCSeverities` lookup through
    // the companion-project JSON `erc.rule_severities` object. This is not a 1:1 KiCad settings
    // owner because the current tree still does not expose the full ERC item registry or nested
    // settings object graph, but it keeps the exercised severity override path on the same
    // project-owned JSON field instead of hard-coding policy in each ERC check.
    pub fn erc_rule_severity(&self, key: &str) -> Option<LoadedErcSeverity> {
        self.schematic.erc_rule_severities.get(key).copied()
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct ActiveSchematicSettings {
    pub intersheet_refs: LoadedIntersheetRefsSettings,
    pub page_layout_descr_file: Option<String>,
    pub connection_grid_size_mm: f64,
}

impl Default for ActiveSchematicSettings {
    fn default() -> Self {
        Self {
            intersheet_refs: LoadedIntersheetRefsSettings::default(),
            page_layout_descr_file: None,
            connection_grid_size_mm: 1.27,
        }
    }
}

impl ActiveSchematicSettings {
    // Upstream parity: reduced typed settings carrier for loader/current-sheet refresh. This is
    // not KiCad's full `SCHEMATIC_SETTINGS`, but it carries the currently exercised ERC-visible
    // settings in one typed object instead of scattered scalar lookups. Remaining divergence is
    // that the drawing-sheet file is only a typed source path here; there is still no worksheet
    // object model or draw-item list equivalent behind it yet.
    pub(crate) fn from_project_settings(project: Option<&LoadedProjectSettings>) -> Self {
        project
            .map(|project| Self {
                intersheet_refs: project.intersheet_refs().clone(),
                page_layout_descr_file: project.schematic.page_layout_descr_file.clone(),
                connection_grid_size_mm: project.schematic.connection_grid_size_mm,
            })
            .unwrap_or_default()
    }
}

impl LoadResult {
    fn schematic_settings(&self) -> ActiveSchematicSettings {
        ActiveSchematicSettings::from_project_settings(self.project.as_ref())
    }

    // upstream: SCHEMATIC::RootScreen() — the first top-level sheet's screen
    //   (eeschema/schematic.cpp:407-415)
    pub fn root_screen(&self) -> Option<&Schematic> {
        self.top_level_sheets
            .first()
            .and_then(|sheet| {
                self.schematics
                    .iter()
                    .find(|schematic| schematic.path == sheet.schematic_path)
            })
    }
}

impl LoadedProjectSettings {
    pub fn legacy_json(&self) -> &Value {
        &self.json
    }
}

#[derive(Debug)]
pub struct LoadResult {
    pub root_path: PathBuf,
    pub project: Option<LoadedProjectSettings>,
    pub project_local_settings: Option<LoadedProjectSettings>,
    pub schematics: Vec<Schematic>,
    pub links: Vec<HierarchyLink>,
    pub sheet_paths: Vec<LoadedSheetPath>,
    pub top_level_sheets: Vec<LoadedTopLevelSheet>,
    pub current_sheet_instance_path: String,
    pub current_variant: Option<String>,
    pub intersheet_ref_values: HashMap<String, String>,
    pub intersheet_ref_pages_by_label: HashMap<String, BTreeSet<usize>>,
    pub sheet_pages_by_virtual_page: HashMap<usize, String>,
    sheet_paths_by_instance: HashMap<String, usize>,
    sheet_paths_by_symbol_path: HashMap<String, Vec<usize>>,
    sheet_parent_by_instance: HashMap<String, String>,
    sheet_children_by_parent: HashMap<String, Vec<usize>>,
}
impl LoadResult {
    pub fn root_sheet_path(&self) -> Option<&LoadedSheetPath> {
        self.sheet_path("")
    }

    pub fn current_sheet_path(&self) -> Option<&LoadedSheetPath> {
        self.sheet_path(&self.current_sheet_instance_path)
    }

    pub fn current_page_number(&self) -> Option<&str> {
        self.current_sheet_path()
            .and_then(|sheet_path| sheet_path.page.as_deref())
    }

    pub fn current_page_count(&self) -> Option<usize> {
        self.current_sheet_path()
            .map(|sheet_path| sheet_path.sheet_count)
    }

    pub fn current_virtual_page_number(&self) -> Option<usize> {
        self.current_sheet_path()
            .map(|sheet_path| sheet_path.sheet_number)
    }

    pub fn current_schematic(&self) -> Option<&Schematic> {
        let current_sheet_path = self.current_sheet_path()?;
        self.schematics
            .iter()
            .find(|schematic| schematic.path == current_sheet_path.schematic_path)
    }

    pub fn current_variant(&self) -> Option<&str> {
        self.current_variant.as_deref()
    }

    pub fn project(&self) -> Option<&LoadedProjectSettings> {
        self.project.as_ref()
    }

    pub fn project_local_settings(&self) -> Option<&LoadedProjectSettings> {
        self.project_local_settings.as_ref()
    }

    // Upstream parity: reduced local analogue for KiCad's `LoadDrawingSheet()` source-selection
    // step before `DS_DATA_MODEL::LoadDrawingSheet(...)` builds draw items. This is not 1:1 yet:
    // the local tree still has no worksheet object model, and it falls back through the current
    // loaded schematic's embedded files because there is no schematic-global embedded-file owner
    // equivalent to `SCHEMATIC::GetEmbeddedFiles()`.
    pub fn current_drawing_sheet_source(&self) -> DrawingSheetSource {
        self.current_schematic()
            .map(|schematic| {
                resolve_drawing_sheet_source_from_embedded_files(
                    &schematic.path,
                    self.project.as_ref(),
                    &schematic.screen.embedded_files,
                )
            })
            .unwrap_or(DrawingSheetSource::Default)
    }

    // Upstream parity: reduced local analogue for the drawing-sheet `DS_DRAW_ITEM_TEXT` list that
    // `ERC_TESTER::TestTextVars()` walks after `DS_DRAW_ITEM_LIST::BuildDrawItemsList()`. This is
    // not 1:1 yet because the local tree still bypasses the full worksheet model and only parses
    // reduced `tbtext` items, so non-text worksheet items and fuller draw-item/styling state are
    // absent. It does cover both the reduced built-in default worksheet text slice and
    // custom/embedded worksheet text items, including the exercised first-page/subsequent-page
    // filtering KiCad applies before draw items reach ERC.
    pub fn current_drawing_sheet_text_items(&self) -> Result<Vec<WorksheetTextItem>, Error> {
        let Some(current) = self.current_schematic() else {
            return Ok(Vec::new());
        };
        let current_virtual_page_number = self.current_virtual_page_number();
        let current_paper = current.screen.paper.as_ref();

        match self.current_drawing_sheet_source() {
            DrawingSheetSource::Default => {
                default_reduced_worksheet_text_items(current_virtual_page_number, current_paper)
            }
            DrawingSheetSource::Filesystem(path) => {
                let raw = fs::read_to_string(&path).map_err(|source| Error::Io {
                    path: path.clone(),
                    source,
                })?;
                parse_reduced_worksheet_text_items(
                    &path,
                    &raw,
                    current_virtual_page_number,
                    current_paper,
                )
            }
            DrawingSheetSource::SchematicEmbedded { name, text } => {
                parse_reduced_worksheet_text_items(
                    &current
                        .path
                        .parent()
                        .unwrap_or_else(|| Path::new("."))
                        .join(name),
                    &text,
                    current_virtual_page_number,
                    current_paper,
                )
            }
        }
    }

    // upstream: DS_DRAW_ITEM_LIST::BuildFullText() under the
    //   ERC_TESTER::TestTextVars() dummy context (see
    //   resolve_drawing_sheet_text_var_for_erc)
    // parity_status: partial
    // local_kind: upstream-native
    // divergence: same fallthrough divergences as the for_erc resolver
    // local_only_reason: none
    // replaced_by: none
    // remove_when: none
    pub fn current_drawing_sheet_shown_text_items_for_erc(
        &self,
    ) -> Result<Vec<WorksheetTextItem>, Error> {
        let Some(loaded_path) = self.current_sheet_path() else {
            return Ok(Vec::new());
        };

        let raw_items = self.current_drawing_sheet_text_items()?;

        Ok(raw_items
            .into_iter()
            .map(|mut item| {
                item.text = resolve_text_variables(
                    &item.text,
                    &|token| {
                        resolve_drawing_sheet_text_var_for_erc(
                            &self.schematics,
                            &self.sheet_paths,
                            loaded_path,
                            self.project.as_ref(),
                            self.current_variant.as_deref(),
                            token,
                        )
                    },
                    0,
                );
                item.text = replace_worksheet_backslash_sequences(&item.text);
                item
            })
            .collect())
    }

    // Upstream parity: reduced local analogue for `DS_DRAW_ITEM_TEXT::GetShownText()` on the
    // exercised drawing-sheet ERC path. This is not 1:1 because the local tree still lacks the
    // full worksheet painter/title-block resolver stack, but it now reuses the existing
    // sheet/schematic/project text resolver plus the reduced worksheet backslash-sequence handling
    // for the exercised worksheet token slice.
    pub fn current_drawing_sheet_shown_text_items(&self) -> Result<Vec<WorksheetTextItem>, Error> {
        let Some(loaded_path) = self.current_sheet_path() else {
            return Ok(Vec::new());
        };

        let raw_items = self.current_drawing_sheet_text_items()?;

        Ok(raw_items
            .into_iter()
            .map(|mut item| {
                item.text = resolve_text_variables(
                    &item.text,
                    &|token| {
                        resolve_drawing_sheet_text_var(
                            &self.schematics,
                            &self.sheet_paths,
                            loaded_path,
                            self.project.as_ref(),
                            self.current_variant.as_deref(),
                            token,
                        )
                    },
                    0,
                );
                item.text = replace_worksheet_backslash_sequences(&item.text);
                item
            })
            .collect())
    }

    // Upstream parity: current-sheet selection is the local entrypoint that exercises KiCad's
    // reused-screen occurrence switching side effects after load. This helper is not a 1:1
    // upstream routine because the Rust loader exposes selection directly on `LoadResult`, but it
    // owns the live screen-state transition timing. Current symbol and sheet occurrence refresh now
    // follow current-sheet switching through the selected path; remaining divergence is blocked on
    // richer occurrence state beyond the current model.
    pub fn set_current_sheet_path(&mut self, instance_path: &str) -> bool {
        if self.sheet_path(instance_path).is_some() {
            let previous = self.current_sheet_path().cloned();
            let next = self.sheet_path(instance_path).cloned();
            reset_reused_screen_symbol_state(
                &mut self.schematics,
                &self.sheet_paths,
                previous.as_ref(),
                next.as_ref(),
                self.current_variant.as_deref(),
            );
            refresh_current_screen_page_state(
                &mut self.schematics,
                &self.sheet_paths,
                &self.current_sheet_instance_path,
                instance_path,
            );
            self.current_sheet_instance_path = instance_path.to_string();
            refresh_live_sheet_variant_state(
                &mut self.schematics,
                &self.sheet_paths,
                &self.current_sheet_instance_path,
                self.current_variant.as_deref(),
            );
            let schematic_settings = self.schematic_settings();
            refresh_current_sheet_intersheet_refs(
                &mut self.schematics,
                &self.sheet_paths,
                &self.current_sheet_instance_path,
                &self.intersheet_ref_values,
                &self.intersheet_ref_pages_by_label,
                &self.sheet_pages_by_virtual_page,
                &schematic_settings,
                self.project.as_ref(),
                self.current_variant.as_deref(),
            );
            if let Some(schematic) = self
                .current_sheet_path()
                .map(|sheet_path| sheet_path.schematic_path.clone())
                .and_then(|schematic_path| {
                    self.schematics
                        .iter_mut()
                        .find(|schematic| schematic.path == schematic_path)
                })
            {
                apply_symbol_instance_state(
                    schematic,
                    instance_path,
                    self.current_variant.as_deref(),
                );
            }
            true
        } else {
            false
        }
    }

    // Upstream parity: local selection analogue for KiCad's `SCHEMATIC::SetCurrentVariant()`.
    // This is not a 1:1 upstream routine because the current tree does not yet have a real
    // schematic-owned controller object; the selected variant lives on `LoadResult` instead. The
    // current implementation now refreshes both symbol and sheet occurrence state and recomputes
    // intersheet-ref maps for variant-sensitive shown text. Remaining divergence is limited to
    // richer occurrence semantics beyond the current model and the broader unported text-variable
    // resolver surface.
    pub fn set_current_variant(&mut self, variant: Option<&str>) {
        self.current_variant = variant
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .map(str::to_string);
        refresh_live_sheet_variant_state(
            &mut self.schematics,
            &self.sheet_paths,
            &self.current_sheet_instance_path,
            self.current_variant.as_deref(),
        );
        refresh_live_symbol_occurrence_state(
            &mut self.schematics,
            &self.sheet_paths,
            &self.current_sheet_instance_path,
            self.current_variant.as_deref(),
        );
        let (values, pages_by_label, pages_by_virtual_page) = build_intersheet_ref_maps(
            &self.schematics,
            &self.sheet_paths,
            self.project.as_ref(),
            self.current_variant.as_deref(),
        );
        self.intersheet_ref_values = values;
        self.intersheet_ref_pages_by_label = pages_by_label;
        self.sheet_pages_by_virtual_page = pages_by_virtual_page;
        let schematic_settings = self.schematic_settings();
        refresh_current_sheet_intersheet_refs(
            &mut self.schematics,
            &self.sheet_paths,
            &self.current_sheet_instance_path,
            &self.intersheet_ref_values,
            &self.intersheet_ref_pages_by_label,
            &self.sheet_pages_by_virtual_page,
            &schematic_settings,
            self.project.as_ref(),
            self.current_variant.as_deref(),
        );
    }

    pub fn children_of<'a>(
        &'a self,
        path: &'a Path,
    ) -> impl Iterator<Item = &'a HierarchyLink> + 'a {
        let canonical = path.canonicalize().unwrap_or_else(|_| path.to_path_buf());
        self.links
            .iter()
            .filter(move |link| link.parent_path == canonical)
    }

    pub fn sheet_paths_of<'a>(
        &'a self,
        path: &'a Path,
    ) -> impl Iterator<Item = &'a LoadedSheetPath> + 'a {
        let canonical = path.canonicalize().unwrap_or_else(|_| path.to_path_buf());
        self.sheet_paths
            .iter()
            .filter(move |sheet_path| sheet_path.schematic_path == canonical)
    }

    pub fn parents_of<'a>(
        &'a self,
        path: &'a Path,
    ) -> impl Iterator<Item = &'a HierarchyLink> + 'a {
        let canonical = path.canonicalize().unwrap_or_else(|_| path.to_path_buf());
        self.links
            .iter()
            .filter(move |link| link.child_path == canonical)
    }

    pub fn sheet_path(&self, instance_path: &str) -> Option<&LoadedSheetPath> {
        self.sheet_paths_by_instance
            .get(instance_path)
            .and_then(|index| self.sheet_paths.get(*index))
    }

    pub fn sheet_path_for_symbol_path(&self, symbol_path: &str) -> Option<&LoadedSheetPath> {
        // Longest equal-or-ancestor symbol_path wins (segment-boundary
        // prefixes of the query, longest first); within one symbol_path
        // the last sheet in load order wins, as max_by_key did.
        let mut probe = symbol_path;
        loop {
            if let Some(indexes) = self.sheet_paths_by_symbol_path.get(probe) {
                return indexes.last().and_then(|index| self.sheet_paths.get(*index));
            }
            match probe.rsplit_once('/') {
                Some((parent, _)) => probe = parent,
                None => return None,
            }
        }
    }

    pub fn parent_sheet_path(&self, instance_path: &str) -> Option<&LoadedSheetPath> {
        if instance_path.is_empty() {
            return None;
        }

        let _current = self.sheet_path(instance_path)?;
        self.sheet_parent_by_instance
            .get(instance_path)
            .and_then(|parent_instance| self.sheet_path(parent_instance))
    }

    pub fn ancestor_sheet_paths<'a>(&'a self, instance_path: &str) -> Vec<&'a LoadedSheetPath> {
        let mut ancestors = Vec::new();
        let mut current = self.parent_sheet_path(instance_path);

        while let Some(sheet_path) = current {
            ancestors.push(sheet_path);
            current = self.parent_sheet_path(&sheet_path.instance_path);
        }

        ancestors
    }

    pub fn child_sheet_paths<'a>(&'a self, instance_path: &str) -> Vec<&'a LoadedSheetPath> {
        self.sheet_children_by_parent
            .get(instance_path)
            .map(|indexes| {
                indexes
                    .iter()
                    .filter_map(|index| self.sheet_paths.get(*index))
                    .collect()
            })
            .unwrap_or_default()
    }
}

fn expand_project_path_vars(path: &str, project: Option<&LoadedProjectSettings>) -> String {
    let mut expanded = path.to_string();

    if let Some(project) = project {
        let project_dir = project
            .path
            .parent()
            .unwrap_or_else(|| Path::new("."))
            .to_string_lossy()
            .replace('\\', "/");
        expanded = expanded.replace("${KIPRJMOD}", &project_dir);
        expanded = expanded.replace("$KIPRJMOD", &project_dir);
    }

    let bytes = expanded.as_bytes();
    let mut index = 0;
    let mut resolved = String::new();

    while index < bytes.len() {
        if bytes[index] == b'$' && bytes.get(index + 1) == Some(&b'{') {
            let start = index + 2;
            if let Some(end) = expanded[start..].find('}') {
                let end = start + end;
                let name = &expanded[start..end];
                if let Ok(value) = env::var(name) {
                    resolved.push_str(&value);
                } else {
                    resolved.push_str(&expanded[index..=end]);
                }
                index = end + 1;
                continue;
            }
        }

        resolved.push(bytes[index] as char);
        index += 1;
    }

    resolved
}

fn resolve_drawing_sheet_path(
    schematic_path: &Path,
    project: Option<&LoadedProjectSettings>,
    worksheet: &str,
) -> PathBuf {
    let expanded = expand_project_path_vars(worksheet, project);
    let path = PathBuf::from(expanded);

    if path.is_absolute() {
        return path;
    }

    project
        .and_then(|project| project.path.parent())
        .unwrap_or_else(|| schematic_path.parent().unwrap_or_else(|| Path::new(".")))
        .join(path)
}

// Upstream parity: reduced local analogue for KiCad's `FILENAME_RESOLVER::ResolvePath(...)`
// drawing-sheet source selection ahead of worksheet parsing. This is not 1:1 because the local
// tree has no worksheet parser/model yet and no schematic-global embedded-file owner, so the
// embedded-file fallback currently searches the active schematic screen's embedded files only.
pub(crate) fn resolve_drawing_sheet_source_from_embedded_files(
    schematic_path: &Path,
    project: Option<&LoadedProjectSettings>,
    embedded_files: &[EmbeddedFile],
) -> DrawingSheetSource {
    let Some(worksheet) = project
        .and_then(|project| project.schematic.page_layout_descr_file.as_deref())
        .filter(|worksheet| !worksheet.is_empty())
    else {
        return DrawingSheetSource::Default;
    };

    if let Some(file) = embedded_files.iter().find(|file| {
        file.file_type == Some(EmbeddedFileType::Worksheet)
            && file.name.as_deref() == Some(worksheet)
            && file.data.is_some()
    }) {
        return DrawingSheetSource::SchematicEmbedded {
            name: worksheet.to_string(),
            text: file.data.clone().unwrap_or_default(),
        };
    }

    DrawingSheetSource::Filesystem(resolve_drawing_sheet_path(
        schematic_path,
        project,
        worksheet,
    ))
}

pub fn load_schematic_tree(root: &Path) -> Result<LoadResult, Error> {
    // Upstream parity: local loader entrypoint for KiCad's cross-file schematic/project load
    // boundary. This is not a 1:1 upstream routine because the Rust tree still lacks KiCad's full
    // schematic/project controller classes; for now it also preserves companion `.kicad_pro` and
    // `.kicad_prl` JSON documents so later ERC/project work can consult real settings sources.
    // Remaining divergence is limited to controller-level behavior and project settings not yet
    // modeled.
    load_schematic_trees(std::slice::from_ref(&root))
}

// upstream: EESCHEMA_HELPERS::LoadSchematic + SCHEMATIC::SetTopLevelSheets over
//   multiple roots (eeschema/eeschema_helpers.cpp:67-135,
//   eeschema/schematic.cpp:342-405)
// parity_status: partial
// local_kind: upstream-native
// divergence: upstream's batch jobs path always loads exactly one root from
//   the CLI-named file (`SetTopLevelSheets({rootSheet})`); multi-root
//   assembly is the editor-facing owning model the batch path shares
//   (BuildSheetList over `m_topLevelSheets`, `RootScreen()` = first
//   top-level sheet's screen, `IsTopLevelSheet()` in
//   `CONNECTION_GRAPH::ercCheckHierSheets`). ki2 mirrors the combination
//   semantics (virtual root contributes no path segment: the first root
//   keeps the empty instance path, additional roots take `/{root_uuid}`),
//   while the CLI entrypoints keep calling the single-root
//   `load_schematic_tree`, matching upstream's single-root batch load.
// local_only_reason: none
// replaced_by: none
// remove_when: none
pub fn load_schematic_trees(roots: &[&Path]) -> Result<LoadResult, Error> {
    let Some(primary_root) = roots.first() else {
        // upstream: SetTopLevelSheets wxCHECK_RET(!aSheets.empty()); the
        // editor additionally refuses to remove the last top-level sheet.
        return Err(Error::Validation {
            path: PathBuf::new(),
            diagnostic: Diagnostic::validation(
                "load_input_invalid",
                "at least one top-level schematic is required".to_string(),
            ),
        });
    };
    let project = load_companion_project_settings(primary_root)?;
    let project_local_settings = load_companion_project_local_settings(primary_root)?;
    let schematic_settings = ActiveSchematicSettings::from_project_settings(project.as_ref());
    let mut loader = SchematicLoader::new(project.clone());
    let mut root_paths: Vec<PathBuf> = Vec::new();
    for root in roots {
        let canonical = loader.load_schematic_file(root)?;
        // upstream: SetTopLevelSheets registers each requested sheet once
        // under the virtual root; repeated registrations of the same file
        // collapse onto the first occurrence.
        if !root_paths.contains(&canonical) {
            root_paths.push(canonical);
        }
    }
    let root_path = root_paths
        .first()
        .cloned()
        .expect("root paths checked non-empty above");
    let mut sheet_paths = loader.build_sheet_list_sorted_by_page_numbers(&root_paths);
    loader.update_symbol_instance_data(&root_path, &sheet_paths);
    loader.update_sheet_instance_data(&root_path, &mut sheet_paths);
    loader.fix_legacy_power_symbol_mismatches(&root_path);
    loader.annotate_power_symbols();
    loader.migrate_sim_models();
    loader.set_sheet_number_and_count(&mut sheet_paths);
    loader.recompute_intersheet_refs(&sheet_paths);
    loader.update_all_screen_references(&sheet_paths, &schematic_settings);
    snapshot_sheet_occurrence_bases(&mut loader.schematics);
    snapshot_symbol_occurrence_bases(&mut loader.schematics);
    // upstream: the parsed SCHEMATIC carries SCHEMATIC_SETTINGS into every
    // screen during KiCad's load, so SCH_TEXT::GetTextOffset() sees the
    // project ratio at R-tree insert time; stamp the loaded value likewise.
    let text_offset_ratio = project
        .as_ref()
        .map(|project| project.schematic.text_offset_ratio)
        .unwrap_or(0.15);
    // upstream: NETCLASS::GetWireWidth()/GetBusWidth() of the default
    // netclass feed SCH_LINE/SCH_BUS_ENTRY pen resolution at R-tree insert
    // time; stamp them (unset in project JSON -> -1, upstream value_or(-1)).
    let (default_wire_width_iu, default_bus_width_iu) = match &project {
        Some(project) => {
            let net_settings =
                crate::net_settings::NetSettings::from_project_json(&project.json);
            (
                net_settings.default_netclass.wire_width_iu.unwrap_or(-1),
                net_settings.default_netclass.bus_width_iu.unwrap_or(-1),
            )
        }
        None => (1524, 3048),
    };
    // upstream: helpers' `UpdateAllScreenReferences()` runs once per
    // sheet-path occurrence, churning each occurrence's screen symbols
    // in the R-tree; stamp the occurrence count each screen carries.
    let mut occurrence_counts = vec![0usize; loader.schematics.len()];
    for sheet_path in &sheet_paths {
        let canonical = sheet_path
            .schematic_path
            .canonicalize()
            .unwrap_or_else(|_| sheet_path.schematic_path.clone());
        if let Some(index) = loader.loaded_by_canonical.get(&canonical) {
            occurrence_counts[*index] += 1;
        }
    }
    for (index, schematic) in loader.schematics.iter_mut().enumerate() {
        schematic.screen.text_offset_ratio = text_offset_ratio;
        schematic.screen.default_wire_width_iu = default_wire_width_iu;
        schematic.screen.default_bus_width_iu = default_bus_width_iu;
        // upstream: every top-level sheet's screen is a root screen under
        //   the virtual root (SCHEMATIC::RootScreen() returns the first).
        schematic.screen.is_root_screen = root_paths.contains(&schematic.path);
        schematic.screen.sheet_path_occurrences =
            occurrence_counts.get(index).copied().unwrap_or(0).max(1);
    }
    // upstream: SCHEMATIC::GetTopLevelSheets() — one entry per registered
    //   root, in registration order.
    let top_level_sheets = root_paths
        .iter()
        .map(|root_path| LoadedTopLevelSheet {
            uuid: loader
                .loaded_by_canonical
                .get(root_path)
                .and_then(|index| loader.schematics.get(*index))
                .and_then(|schematic| {
                    schematic
                        .root_sheet
                        .uuid
                        .as_ref()
                        .or(schematic.screen.uuid.as_ref())
                })
                .cloned(),
            name: root_path
                .file_stem()
                .and_then(|stem| stem.to_str())
                .unwrap_or_default()
                .to_string(),
            schematic_path: root_path.clone(),
        })
        .collect();
    let mut sheet_paths_by_instance: HashMap<String, usize> = HashMap::new();
    let mut sheet_paths_by_symbol_path: HashMap<String, Vec<usize>> = HashMap::new();
    let mut sheet_parent_by_instance: HashMap<String, String> = HashMap::new();
    let mut sheet_children_by_parent: HashMap<String, Vec<usize>> = HashMap::new();
    for (index, sheet_path) in sheet_paths.iter().enumerate() {
        sheet_paths_by_instance.insert(sheet_path.instance_path.clone(), index);
        if !sheet_paths_by_symbol_path.contains_key(sheet_path.symbol_path.as_str()) {
            sheet_paths_by_symbol_path.insert(sheet_path.symbol_path.clone(), Vec::new());
        }
        sheet_paths_by_symbol_path
            .get_mut(sheet_path.symbol_path.as_str())
            .expect("symbol-path bucket just ensured")
            .push(index);
    }
    for (index, sheet_path) in sheet_paths.iter().enumerate() {
        if sheet_path.instance_path.is_empty() {
            continue;
        }
        if let Some(parent) = parent_loaded_sheet_path(&sheet_paths, sheet_path) {
            sheet_parent_by_instance.insert(
                sheet_path.instance_path.clone(),
                parent.instance_path.clone(),
            );
            if !sheet_children_by_parent.contains_key(parent.instance_path.as_str()) {
                sheet_children_by_parent.insert(parent.instance_path.clone(), Vec::new());
            }
            sheet_children_by_parent
                .get_mut(parent.instance_path.as_str())
                .expect("child-sheet bucket just ensured")
                .push(index);
        }
    }
    Ok(LoadResult {
        root_path,
        project,
        project_local_settings,
        schematics: loader.schematics,
        links: loader.links,
        sheet_paths,
        top_level_sheets,
        current_sheet_instance_path: String::new(),
        current_variant: None,
        intersheet_ref_values: loader.intersheet_ref_values,
        intersheet_ref_pages_by_label: loader.intersheet_ref_pages_by_label,
        sheet_pages_by_virtual_page: loader.sheet_pages_by_virtual_page,
        sheet_paths_by_instance,
        sheet_paths_by_symbol_path,
        sheet_parent_by_instance,
        sheet_children_by_parent,
    })
}

// Upstream parity: local helper for the shared companion-project JSON load path. This is not a 1:1
// upstream routine because the current tree still does not model KiCad's project/local-settings
// classes; it exists to keep `.kicad_pro` and `.kicad_prl` discovery on one JSON/diagnostic path
// instead of duplicating parser behavior. Remaining divergence is limited to the still-unconfirmed
// setting keys we need to read from the loaded documents.
fn load_companion_project_json(
    root: &Path,
    extension: &str,
) -> Result<Option<LoadedProjectSettings>, Error> {
    let dir = root.parent().unwrap_or(Path::new("."));
    let Some(stem) = root.file_stem().and_then(|stem| stem.to_str()) else {
        return Ok(None);
    };
    let project_path = dir.join(format!("{stem}.{extension}"));
    if !project_path.exists() {
        return Ok(None);
    }

    let raw = fs::read_to_string(&project_path).map_err(|source| Error::Io {
        path: project_path.clone(),
        source,
    })?;
    let json = serde_json::from_str::<Value>(&raw).map_err(|source| Error::Validation {
        path: project_path.clone(),
        diagnostic: Diagnostic::validation(
            "project_json_invalid",
            format!("invalid .kicad_pro json: {source}"),
        ),
    })?;

    Ok(Some(LoadedProjectSettings::from_json(project_path, json)))
}

// Upstream parity: local helper for the project-file side of KiCad's load boundary. This is not a
// 1:1 upstream routine because the current tree still stores only raw JSON, not a real PROJECT_FILE
// object; it exists so loader work can consult companion `.kicad_pro` state without inventing a
// second parser.
fn load_companion_project_settings(root: &Path) -> Result<Option<LoadedProjectSettings>, Error> {
    let settings = load_companion_project_json(root, "kicad_pro")?;
    if let Some(mut settings) = settings {
        apply_top_level_sheets_load_migration(&mut settings);
        Ok(Some(settings))
    } else {
        Ok(None)
    }
}

// upstream: PROJECT_FILE::LoadFromFile top_level_sheets migration + stale-reference fix
//   (common/project/project_file.cpp:688-752)
// parity_status: partial
// local_kind: upstream-native
// divergence: upstream runs inside PROJECT_FILE::LoadFromFile on the live
//   PROJECT and persists `m_wasMigrated` on the next save; ki2 applies the
//   same two passes to the loaded companion settings only (ki2 does not write
//   .kicad_pro files), keyed by the .kicad_pro stem as the project name.
fn apply_top_level_sheets_load_migration(settings: &mut LoadedProjectSettings) {
    let project_name = settings
        .path
        .file_stem()
        .and_then(|stem| stem.to_str())
        .unwrap_or_default()
        .to_string();
    let project_dir = settings.path.parent().map(Path::to_path_buf);

    // Migrate from old single-root format to top_level_sheets format: an
    // empty list gets one default entry with the niluuid.
    if settings.schematic.top_level_sheets.is_empty() {
        settings.schematic.top_level_sheets.push(TopLevelSheetInfo {
            uuid: None,
            name: project_name.clone(),
            filename: format!("{project_name}.kicad_sch"),
        });
        return;
    }

    // Template-copy case: entries may still reference the template's
    // schematic filenames; rewrite them when the project-named file exists.
    let Some(project_dir) = project_dir else {
        return;
    };
    for sheet in &mut settings.schematic.top_level_sheets {
        if project_dir.join(&sheet.filename).exists() {
            continue;
        }
        let expected = format!("{project_name}.kicad_sch");
        if project_dir.join(&expected).exists() {
            sheet.filename = expected;
            sheet.name = project_name.clone();
        }
    }
}

// Upstream parity: local helper for project-local settings discovery. This is not a 1:1 upstream
// routine because the current tree still lacks KiCad's PROJECT_LOCAL_SETTINGS object; it exists so
// current-project UI state such as a possible active-variant source can be audited from the real
// companion `.kicad_prl` file instead of guessed from parser state.
fn load_companion_project_local_settings(
    root: &Path,
) -> Result<Option<LoadedProjectSettings>, Error> {
    load_companion_project_json(root, "kicad_prl")
}

struct SchematicLoader {
    schematics: Vec<Schematic>,
    links: Vec<HierarchyLink>,
    loaded_by_canonical: HashMap<PathBuf, usize>,
    current_sheet_path: Vec<PathBuf>,
    current_path: Vec<PathBuf>,
    project: Option<LoadedProjectSettings>,
    intersheet_ref_values: HashMap<String, String>,
    intersheet_ref_pages_by_label: HashMap<String, BTreeSet<usize>>,
    sheet_pages_by_virtual_page: HashMap<usize, String>,
}

#[derive(Clone)]
struct PowerLibSymbolInfo {
    power: bool,
}

impl SchematicLoader {
    fn new(project: Option<LoadedProjectSettings>) -> Self {
        Self {
            schematics: Vec::new(),
            links: Vec::new(),
            loaded_by_canonical: HashMap::new(),
            current_sheet_path: Vec::new(),
            current_path: Vec::new(),
            project,
            intersheet_ref_values: HashMap::new(),
            intersheet_ref_pages_by_label: HashMap::new(),
            sheet_pages_by_virtual_page: HashMap::new(),
        }
    }

    // upstream: SCH_IO_MGR schematic hierarchy load entry or none
    // parity_status: partial
    // local_kind: local-only-transitional
    // divergence: KiCad drives hierarchy load through project/screen owners instead of this
    // loader-owned entrypoint, but the canonical-root timing and child-load walk now stay aligned
    // with the exercised hierarchy ownership
    // local_only_reason: Rust still materializes a reduced `LoadResult` directly from the loader
    // instead of a fuller upstream-owned schematic controller stack
    // replaced_by: none
    // remove_when: a fuller upstream-shaped schematic/project owner absorbs load orchestration
    fn load_schematic_file(&mut self, file_name: &Path) -> Result<PathBuf, Error> {
        let canonical_root = file_name
            .canonicalize()
            .unwrap_or_else(|_| file_name.to_path_buf());
        let root_dir = canonical_root
            .parent()
            .unwrap_or_else(|| Path::new("."))
            .to_path_buf();

        self.current_path.push(root_dir);
        self.load_hierarchy(&canonical_root)?;
        self.current_path.pop();

        Ok(canonical_root)
    }

    // upstream: KIWAY / project-owned hierarchical schematic load walk or none
    // parity_status: partial
    // local_kind: local-only-transitional
    // divergence: KiCad owns hierarchical screen loading across richer project/sheet objects;
    // this local loader still fills reduced `schematics` and `links` vectors directly, but it now
    // uses an explicit DFS stack so exercised load order, reuse detection, and canonical child
    // ownership stop depending on Rust recursion depth
    // local_only_reason: the current Rust loader has no 1:1 KiCad hierarchy owner yet
    // replaced_by: none
    // remove_when: hierarchy load moves onto a fuller upstream-shaped schematic/project owner
    fn load_hierarchy(&mut self, sheet_path: &Path) -> Result<usize, Error> {
        enum PendingHierarchyLoad {
            Enter(PathBuf),
            Exit,
        }

        let canonical_root = sheet_path
            .canonicalize()
            .unwrap_or_else(|_| sheet_path.to_path_buf());

        if let Some(existing_index) = self.loaded_by_canonical.get(&canonical_root) {
            return Ok(*existing_index);
        }

        let mut pending = vec![PendingHierarchyLoad::Enter(canonical_root.clone())];
        let mut discovered = self
            .loaded_by_canonical
            .keys()
            .cloned()
            .collect::<HashSet<_>>();
        discovered.insert(canonical_root.clone());

        while let Some(task) = pending.pop() {
            match task {
                PendingHierarchyLoad::Enter(canonical) => {
                    self.reject_direct_ancestor_cycle(&canonical)?;

                    if self.loaded_by_canonical.contains_key(&canonical) {
                        continue;
                    }

                    self.current_sheet_path.push(canonical.clone());
                    self.current_path.push(
                        canonical
                            .parent()
                            .unwrap_or_else(|| Path::new("."))
                            .to_path_buf(),
                    );

                    // upstream: SCH_IO_KICAD_SEXPR::loadHierarchy catches
                    //   IO_ERROR per subsheet (root sheet rethrows),
                    //   queues it in m_error, and continues with the
                    //   fresh empty SCH_SCREEN created before the try
                    let schematic = match self.load_file(&canonical) {
                        Ok(schematic) => schematic,
                        Err(error) if canonical != canonical_root => {
                            // upstream retains items parsed before the
                            // exception on the child screen
                            let _ = error;
                            match crate::parser::parse_schematic_file_partial(&canonical) {
                                Ok((schematic, _partial_error)) => schematic,
                                Err(_) => Self::empty_missing_child_schematic(&canonical),
                            }
                        }
                        Err(error) => return Err(error),
                    };
                    let references = schematic.sheet_references();
                    let index = self.schematics.len();
                    self.loaded_by_canonical.insert(canonical.clone(), index);
                    self.schematics.push(schematic);

                    pending.push(PendingHierarchyLoad::Exit);

                    let mut child_loads = Vec::new();

                    for reference in references {
                        let resolved = if reference.resolved_path.is_absolute() {
                            reference.resolved_path.clone()
                        } else {
                            self.current_path
                                .last()
                                .cloned()
                                .unwrap_or_else(|| PathBuf::from("."))
                                .join(&reference.filename)
                        };
                        let child_canonical =
                            resolved.canonicalize().unwrap_or_else(|_| resolved.clone());

                        self.reject_direct_ancestor_cycle(&child_canonical)?;

                        let reused_existing_child = discovered.contains(&child_canonical);
                        self.links.push(HierarchyLink {
                            parent_path: canonical.clone(),
                            child_path: child_canonical.clone(),
                            sheet_uuid: reference.sheet_uuid,
                            sheet_name: reference.sheet_name,
                            filename: reference.filename,
                            reused_existing_child,
                        });

                        if !reused_existing_child {
                            discovered.insert(child_canonical.clone());
                            child_loads.push(child_canonical);
                        }
                    }

                    for child_canonical in child_loads.into_iter().rev() {
                        pending.push(PendingHierarchyLoad::Enter(child_canonical));
                    }
                }
                PendingHierarchyLoad::Exit => {
                    self.current_path.pop();
                    self.current_sheet_path.pop();
                }
            }
        }

        self.loaded_by_canonical
            .get(&canonical_root)
            .copied()
            .ok_or_else(|| Error::Io {
                path: canonical_root,
                source: std::io::Error::other("hierarchy root was not loaded"),
            })
    }

    fn load_file(&self, file_name: &Path) -> Result<Schematic, Error> {
        parse_schematic_file(file_name)
    }

    // upstream: SCH_IO_KICAD_SEXPR::loadHierarchy creates a fresh
    //   SCH_SCREEN (SetFileExists(false) for missing files) before the
    //   try block; a failed child load keeps that empty screen
    // parity_status: partial
    // local_kind: upstream-native
    // divergence: mid-file parse and lex errors retain earlier
    //   items via parse_schematic_file_partial; only read failures
    //   reach this empty fallback. The queued m_error text has no
    //   ki2 carrier (CLI load succeeds).
    fn empty_missing_child_schematic(path: &Path) -> Schematic {
        Schematic {
            path: path.to_path_buf(),
            version: 0,
            generator: String::new(),
            generator_version: None,
            root_sheet: RootSheet { uuid: None },
            screen: Screen {
                file_format_version_at_load: None,
                uuid: None,
                paper: None,
                page: None,
                root_sheet_page: None,
                page_number: None,
                page_count: None,
                virtual_page_number: None,
                content_modified: false,
                title_block: None,
                embedded_fonts: None,
                embedded_files: Vec::new(),
                parse_warnings: Vec::new(),
                bus_aliases: Vec::new(),
                lib_symbols: Vec::new(),
                items: Vec::new(),
                sheet_instances: Vec::new(),
                symbol_instances: Vec::new(),
                text_offset_ratio: 0.15,
                is_root_screen: false,
                sheet_path_occurrences: 1,
                default_wire_width_iu: 1524,
                default_bus_width_iu: 3048,
            },
        }
    }

    fn reject_direct_ancestor_cycle(&self, canonical: &Path) -> Result<(), Error> {
        if let Some(cycle_start) = self
            .current_sheet_path
            .iter()
            .position(|ancestor| ancestor == canonical)
        {
            let mut chain = self.current_sheet_path[cycle_start..]
                .iter()
                .map(|p| p.display().to_string())
                .collect::<Vec<_>>();
            chain.push(canonical.display().to_string());
            return Err(Error::Validation {
                path: canonical.to_path_buf(),
                diagnostic: Diagnostic::error(
                    "sheet-cycle",
                    format!(
                        "sheet recursion detected through direct ancestors: {}",
                        chain.join(" -> ")
                    ),
                )
                .with_path(canonical.to_path_buf()),
            });
        }
        Ok(())
    }

    // Upstream parity: loader-side `BuildSheetListSortedByPageNumbers` analogue. This is not a
    // 1:1 KiCad function boundary because the Rust loader keeps child expansion and sort helpers
    // split out locally, but this routine owns root sheet-path seeding, root-page capture, and the
    // final sorted loaded-sheet list. Direct re-audit plus current tests leave no active mismatch
    // here in the present `LoadedSheetPath` model.
    fn build_sheet_list_sorted_by_page_numbers(&self, root_paths: &[PathBuf]) -> Vec<LoadedSheetPath> {
        // upstream: SCHEMATIC::BuildSheetListSortedByPageNumbers builds one
        //   SCH_SHEET_LIST per top-level sheet (registration order) and sorts
        //   the concatenation once by page number
        //   (eeschema/schematic.cpp:2127-2162, sch_sheet_path.cpp:1112-1144).
        let mut sheet_paths = Vec::new();
        for (position, root_path) in root_paths.iter().enumerate() {
            let Some(root_index) = self.loaded_by_canonical.get(root_path) else {
                continue;
            };
            let root = &self.schematics[*root_index];
            let Some(root_uuid) = root
                .root_sheet
                .uuid
                .as_ref()
                .or(root.screen.uuid.as_ref())
                .cloned()
            else {
                continue;
            };

            // upstream: SCH_SHEET_PATH::Path() strips the virtual root
            //   (niluuid) from instance paths; ki2 folds the first root's
            //   uuid into its children's paths and keeps the root occurrence
            //   itself on the empty instance path. Additional top-level
            //   sheets keep their own uuid as the first path segment, exactly
            //   like a non-root sheet under the stripped virtual root.
            let instance_path = if position == 0 {
                String::new()
            } else {
                format!("/{root_uuid}")
            };
            sheet_paths.push(LoadedSheetPath {
                schematic_path: root_path.clone(),
                instance_path,
                symbol_path: format!("/{root_uuid}"),
                sheet_uuid: Some(root_uuid.clone()),
                sheet_name: None,
                page: root.screen.root_sheet_page.clone().or_else(|| {
                    root.screen
                        .sheet_instances
                        .iter()
                        .find(|instance| {
                            // upstream: parser maps the root instance path "/"
                            //   to the empty KIID path (parseSheetInstanceData)
                            instance.path.is_empty()
                                || instance.path == "/"
                                || instance.path == format!("/{root_uuid}")
                        })
                        .and_then(|instance| instance.page.clone())
                }),
                sheet_number: 0,
                sheet_count: 0,
            });

            self.build_child_sheet_paths(root_path, &format!("/{root_uuid}"), &mut sheet_paths);
        }
        sort_loaded_sheet_paths(&mut sheet_paths);
        sheet_paths
    }

    // upstream: SCH_SHEET_LIST::BuildSheetListSortedByPageNumbers child expansion or none
    // parity_status: partial
    // local_kind: local-only-transitional
    // divergence: KiCad keeps child expansion inside the owning sheet-list objects; this helper
    // still expands reduced `LoadedSheetPath` entries, but now uses an explicit stack so deep
    // hierarchies keep the same source-order traversal without recursive load-phase stack growth
    // local_only_reason: Rust still represents the hierarchy as reduced loaded-path records
    // replaced_by: none
    // remove_when: sheet-list ownership moves onto a fuller upstream-shaped hierarchy model
    fn build_child_sheet_paths(
        &self,
        parent_path: &Path,
        parent_symbol_path: &str,
        out: &mut Vec<LoadedSheetPath>,
    ) {
        let mut pending = vec![(
            parent_path.to_path_buf(),
            parent_symbol_path.to_string(),
            None,
        )];

        // Upstream parity: `SCH_SHEET_LIST::BuildSheetList()` recursion order driven by
        // `SCH_SCREEN::GetSheets()`. Emit each child in the same pre-order walk so the cached
        // page-number seeding below sees the same hierarchy order as KiCad.
        while let Some((parent_path, parent_symbol_path, loaded_path)) = pending.pop() {
            if let Some(loaded_path) = loaded_path {
                out.push(loaded_path);
            }

            let sheet_positions = self
                .loaded_by_canonical
                .get(&parent_path)
                .and_then(|index| self.schematics.get(*index))
                .map(|schematic| {
                    schematic
                        .screen
                        .items
                        .iter()
                        .filter_map(|item| match item {
                            SchItem::Sheet(sheet) => {
                                sheet.uuid.clone().map(|uuid| (uuid, sheet.at))
                            }
                            _ => None,
                        })
                        .collect::<HashMap<_, _>>()
                })
                .unwrap_or_default();

            let mut children = Vec::new();

            for link in self
                .links
                .iter()
                .filter(|link| link.parent_path == parent_path)
            {
                let Some(sheet_uuid) = link.sheet_uuid.as_ref() else {
                    continue;
                };

                let child_symbol_path = format!("{parent_symbol_path}/{sheet_uuid}");
                let child_path = link.child_path.clone();
                let loaded_path = LoadedSheetPath {
                    schematic_path: child_path.clone(),
                    instance_path: child_symbol_path.clone(),
                    symbol_path: child_symbol_path.clone(),
                    sheet_uuid: link.sheet_uuid.clone(),
                    sheet_name: link.sheet_name.clone(),
                    page: None,
                    sheet_number: 0,
                    sheet_count: 0,
                };
                let position = sheet_positions
                    .get(sheet_uuid)
                    .copied()
                    .unwrap_or([0.0, 0.0]);

                children.push((child_path, child_symbol_path, loaded_path, position));
            }

            // upstream: SCH_SCREEN::GetSheets() deterministic sort by position then UUID
            children.sort_by(|a, b| {
                a.3[0]
                    .total_cmp(&b.3[0])
                    .then_with(|| a.3[1].total_cmp(&b.3[1]))
                    .then_with(|| a.2.sheet_uuid.cmp(&b.2.sheet_uuid))
            });

            for (child_path, child_symbol_path, loaded_path, _) in children.into_iter().rev() {
                pending.push((child_path, child_symbol_path, Some(loaded_path)));
            }
        }
    }

    // Upstream parity: loader-side `UpdateSymbolInstanceData` analogue for legacy
    // root `symbol_instances` (< 20221002). This is not a 1:1 upstream function boundary because
    // the local loader keeps the surrounding sheet-path traversal in Rust-owned helpers, but this
    // routine owns the legacy root-instance application timing. Remaining divergence is limited to
    // richer hierarchical-reference state beyond the current symbol/local-instance model.
    fn update_symbol_instance_data(&mut self, root_path: &Path, sheet_paths: &[LoadedSheetPath]) {
        let Some(root_index) = self.loaded_by_canonical.get(root_path).copied() else {
            return;
        };
        let root_version = self.schematics[root_index].version;
        if root_version >= 20221002 {
            return;
        }

        let symbol_instances = self.schematics[root_index].screen.symbol_instances.clone();
        let occurrence_counts: HashMap<PathBuf, usize> =
            sheet_paths
                .iter()
                .fold(HashMap::new(), |mut counts, sheet_path| {
                    match counts.get_mut(sheet_path.schematic_path.as_path()) {
                        Some(count) => *count += 1,
                        None => {
                            counts.insert(sheet_path.schematic_path.clone(), 1);
                        }
                    }
                    counts
                });
        let mut seeded_reused_schematics = BTreeSet::new();

        for sheet_path in sheet_paths {
            let Some(schematic_index) = self
                .loaded_by_canonical
                .get(&sheet_path.schematic_path)
                .copied()
            else {
                continue;
            };

            for item in &mut self.schematics[schematic_index].screen.items {
                let SchItem::Symbol(symbol) = item else {
                    continue;
                };
                let Some(symbol_uuid) = symbol.uuid.as_ref() else {
                    continue;
                };

                let full_path = format!("{}/{}", sheet_path.symbol_path, symbol_uuid);
                let Some(instance) = symbol_instances
                    .iter()
                    .find(|instance| instance.path == full_path)
                else {
                    continue;
                };

                if let Some(reference) = instance.reference.as_ref() {
                    set_symbol_instance_field_text(
                        symbol,
                        PropertyKind::SymbolReference,
                        reference.clone(),
                    );
                }

                if let Some(unit) = instance.unit {
                    symbol.unit = Some(unit);
                }

                if let Some(value) = instance.value.as_ref() {
                    set_symbol_instance_field_text(
                        symbol,
                        PropertyKind::SymbolValue,
                        value.clone(),
                    );
                }

                if let Some(footprint) = instance.footprint.as_ref() {
                    set_symbol_instance_field_text(
                        symbol,
                        PropertyKind::SymbolFootprint,
                        footprint.clone(),
                    );
                }

                let mut local_instance = crate::model::SymbolLocalInstance {
                    project: String::new(),
                    path: sheet_path.instance_path.clone(),
                    reference: None,
                    unit: Some(1),
                    value: instance.value.clone(),
                    footprint: instance.footprint.clone(),
                    variants: std::collections::BTreeMap::new(),
                };
                local_instance.reference = instance.reference.clone();
                local_instance.unit = instance.unit;
                if local_instance.unit.is_none() {
                    local_instance.unit = Some(1);
                }
                symbol
                    .instances
                    .retain(|existing| existing.path != local_instance.path);
                symbol.instances.push(local_instance);
            }

            if occurrence_counts
                .get(&sheet_path.schematic_path)
                .copied()
                .unwrap_or(0)
                > 1
                && seeded_reused_schematics.insert(sheet_path.schematic_path.clone())
            {
                seed_first_symbol_instance_state(&mut self.schematics[schematic_index], None);
            }
        }
    }

    // Upstream parity: loader-side `UpdateSheetInstanceData` analogue. This local boundary keeps
    // page propagation on the shared loaded-sheet-path list before later screen page-state refresh,
    // rather than matching KiCad's owning C++ object graph 1:1. It now reads both root
    // `sheet_instances` and per-sheet-item local `instances` page state before page sorting, so
    // reused screens keep the same page-ordered occurrence metadata that KiCad's hierarchy list
    // exposes to the connection graph. Remaining drift is limited to richer reused-screen/current
    // sheet state beyond `page_number`/`page_count`.
    fn update_sheet_instance_data(&self, root_path: &Path, sheet_paths: &mut [LoadedSheetPath]) {
        let Some(root_index) = self.loaded_by_canonical.get(root_path).copied() else {
            return;
        };
        let root_symbol_path = sheet_paths
            .iter()
            .find(|sheet_path| sheet_path.instance_path.is_empty())
            .map(|sheet_path| sheet_path.symbol_path.clone())
            .unwrap_or_default();
        let mut page_by_instance_path = HashMap::new();

        for instance in &self.schematics[root_index].screen.sheet_instances {
            let path = if instance.path == "/" {
                String::new()
            } else {
                instance.path.clone()
            };
            page_by_instance_path.insert(path.clone(), instance.page.clone());

            if !path.is_empty()
                && !root_symbol_path.is_empty()
                && !path.starts_with(&format!("{root_symbol_path}/"))
            {
                page_by_instance_path
                    .insert(format!("{root_symbol_path}{path}"), instance.page.clone());
            }
        }

        for parent_sheet_path in sheet_paths.iter() {
            let Some(parent_index) = self
                .loaded_by_canonical
                .get(&parent_sheet_path.schematic_path)
                .copied()
            else {
                continue;
            };

            let legacy_parent_instance_path = if !root_symbol_path.is_empty() {
                parent_sheet_path
                    .instance_path
                    .strip_prefix(&root_symbol_path)
                    .filter(|suffix| !suffix.is_empty())
                    .map(str::to_string)
            } else {
                None
            };

            for item in &self.schematics[parent_index].screen.items {
                let SchItem::Sheet(sheet) = item else {
                    continue;
                };
                let Some(sheet_uuid) = sheet.uuid.as_deref() else {
                    continue;
                };

                let child_instance_path =
                    format!("{}/{}", parent_sheet_path.symbol_path, sheet_uuid);
                let Some(instance) = sheet.instances.iter().find(|instance| {
                    instance.path == parent_sheet_path.symbol_path
                        || instance.path == parent_sheet_path.instance_path
                        || legacy_parent_instance_path
                            .as_deref()
                            .is_some_and(|legacy| instance.path == legacy)
                }) else {
                    continue;
                };

                page_by_instance_path.insert(child_instance_path, instance.page.clone());
            }
        }

        for sheet_path in sheet_paths.iter_mut() {
            if let Some(page) = page_by_instance_path
                .get(&sheet_path.instance_path)
                .or_else(|| page_by_instance_path.get(&sheet_path.symbol_path))
            {
                sheet_path.page = page.clone();
            }
        }

        // upstream: CLI load (EESCHEMA_HELPERS::LoadSchematic) never calls
        //   SCH_SHEET_LIST::SetInitialPageNumbers(); that assignment is
        //   GUI-only (SCH_EDIT_FRAME::OpenProjectFiles). Page numbers stay
        //   empty unless the file's sheet-instance data carries them.
        sort_loaded_sheet_paths(sheet_paths);
    }

    fn fix_legacy_power_symbol_mismatches(&mut self, root_path: &Path) {
        let Some(root_index) = self.loaded_by_canonical.get(root_path).copied() else {
            return;
        };
        if self.schematics[root_index].version >= 20230221 {
            return;
        }

        for schematic in &mut self.schematics {
            let mut migrated = false;

            for item in &mut schematic.screen.items {
                let SchItem::Symbol(symbol) = item else {
                    continue;
                };

                let Some(lib_symbol) = symbol.lib_symbol.as_ref() else {
                    continue;
                };

                if !lib_symbol.power || lib_symbol.local_power {
                    continue;
                }

                let unit_number = symbol.unit.unwrap_or(1);
                let body_style = symbol.body_style.unwrap_or(1);
                let first_pin = lib_symbol
                    .units
                    .iter()
                    .filter(|unit| unit.unit_number == unit_number && unit.body_style == body_style)
                    .flat_map(|unit| unit.draw_items.iter())
                    .find(|draw_item| draw_item.kind == "pin");

                if first_pin.and_then(|pin| pin.electrical_type.as_deref()) != Some("power_in")
                    || first_pin.is_some_and(|pin| pin.visible)
                {
                    continue;
                }

                let Some(pin_name) = first_pin.and_then(|pin| pin.name.clone()) else {
                    continue;
                };

                let value_changed = symbol
                    .properties
                    .iter()
                    .find(|property| property.kind == PropertyKind::SymbolValue)
                    .is_none_or(|property| property.value != pin_name);
                symbol.set_field_text(PropertyKind::SymbolValue, pin_name.clone());
                // Upstream runs this fixup after instance application, so
                // the mutated field text is what shown-text reads return;
                // the local resolver overlays instance values at read time,
                // so sync the same mutation into instance records.
                for instance in &mut symbol.instances {
                    if instance.value.is_some() {
                        instance.value = Some(pin_name.clone());
                    }
                }
                migrated |= value_changed;
            }

            if migrated {
                schematic.screen.content_modified = true;
            }
        }
    }

    fn annotate_power_symbols(&mut self) {
        let mut seen_refs: HashMap<String, usize> = HashMap::new();
        let mut normalized_refs: Vec<(usize, usize, String)> = Vec::new();

        for (schematic_index, schematic) in self.schematics.iter().enumerate() {
            let power_infos = Self::collect_power_lib_symbol_info(schematic);

            for (item_index, item) in schematic.screen.items.iter().enumerate() {
                let SchItem::Symbol(symbol) = item else {
                    continue;
                };

                let lib_symbol_name = symbol.lib_name.as_deref().unwrap_or(symbol.lib_id.as_str());

                let Some(lib_symbol) = power_infos.get(lib_symbol_name) else {
                    continue;
                };

                if !lib_symbol.power {
                    continue;
                }

                let Some(reference) = symbol
                    .properties
                    .iter()
                    .find(|property| property.kind == PropertyKind::SymbolReference)
                    .map(|property| property.value.clone())
                else {
                    continue;
                };

                if reference.is_empty() {
                    continue;
                }

                let duplicate_index = match seen_refs.get_mut(reference.as_str()) {
                    Some(count) => count,
                    None => {
                        seen_refs.insert(reference.clone(), 0);
                        seen_refs
                            .get_mut(reference.as_str())
                            .expect("seen-ref bucket just ensured")
                    }
                };
                let mut normalized = reference;

                if *duplicate_index > 0 {
                    while normalized
                        .chars()
                        .last()
                        .is_some_and(|ch| ch.is_ascii_digit())
                    {
                        normalized.pop();
                    }
                }

                *duplicate_index += 1;

                if !normalized.starts_with('#') {
                    normalized.insert(0, '#');
                }

                normalized_refs.push((schematic_index, item_index, normalized));
            }
        }

        for (schematic_index, item_index, normalized) in normalized_refs {
            let Some(SchItem::Symbol(symbol)) = self.schematics[schematic_index]
                .screen
                .items
                .get_mut(item_index)
            else {
                continue;
            };

            symbol.set_field_text(PropertyKind::SymbolReference, normalized);
        }
    }

    fn migrate_sim_models(&mut self) {
        for schematic in &mut self.schematics {
            let mut migrated = false;
            let schematic_path = schematic.path.clone();
            let embedded_files = schematic.screen.embedded_files.clone();

            for item in &mut schematic.screen.items {
                let SchItem::Symbol(symbol) = item else {
                    continue;
                };

                let has_legacy_spice_fields = symbol.properties.iter().any(|property| {
                    matches!(
                        property.key.as_str(),
                        "Spice_Primitive"
                            | "Spice_Node_Sequence"
                            | "Spice_Model"
                            | "Spice_Netlist_Enabled"
                            | "Spice_Lib_File"
                    )
                });

                if has_legacy_spice_fields {
                    let current_value = symbol
                        .properties
                        .iter()
                        .find(|property| property.kind == PropertyKind::SymbolValue)
                        .map(|property| property.value.trim().to_string())
                        .unwrap_or_default();
                    let value_field_template = symbol
                        .properties
                        .iter()
                        .find(|property| property.kind == PropertyKind::SymbolValue)
                        .cloned();
                    let inferred_device = symbol
                        .properties
                        .iter()
                        .find(|property| {
                            property.kind.is_user_field() && property.key == "Spice_Primitive"
                        })
                        .map(|property| property.value.trim().to_string())
                        .unwrap_or_default();
                    let can_infer_from_value = !inferred_device.is_empty()
                        && !symbol.properties.iter().any(|property| {
                            matches!(property.key.as_str(), "Spice_Model" | "Spice_Lib_File")
                        })
                        && matches!(inferred_device.as_str(), "R" | "L" | "C" | "V" | "I")
                        && symbol.prefix.starts_with(&inferred_device);

                    if can_infer_from_value {
                        let _primitive_field = take_symbol_user_field(symbol, "Spice_Primitive");
                        let node_sequence_field =
                            take_symbol_user_field(symbol, "Spice_Node_Sequence");
                        let _legacy_enable =
                            take_symbol_user_field(symbol, "Spice_Netlist_Enabled");
                        let _lib_field = take_symbol_user_field(symbol, "Spice_Lib_File");

                        if let Some(mut pin_map_field) =
                            node_sequence_field.map(legacy_spice_pin_map_field)
                        {
                            pin_map_field.key = "Sim.Pins".to_string();
                            symbol.properties.push(pin_map_field);
                        }

                        symbol.sync_sim_model_from_properties();
                        hydrate_resolved_sim_library(
                            &schematic_path,
                            &embedded_files,
                            symbol,
                            &mut schematic.screen.parse_warnings,
                        );
                        migrated = true;
                        continue;
                    }

                    let legacy_device = symbol
                        .properties
                        .iter()
                        .find(|property| {
                            property.kind.is_user_field() && property.key == "Spice_Primitive"
                        })
                        .map(|property| property.value.trim().to_string())
                        .unwrap_or_default();
                    let legacy_model = symbol
                        .properties
                        .iter()
                        .find(|property| {
                            property.kind.is_user_field() && property.key == "Spice_Model"
                        })
                        .map(|property| property.value.trim().to_string())
                        .filter(|value| !value.is_empty())
                        .or_else(|| (!current_value.is_empty()).then(|| current_value.clone()))
                        .unwrap_or_default();
                    let has_legacy_lib = symbol.properties.iter().any(|property| {
                        property.kind.is_user_field() && property.key == "Spice_Lib_File"
                    });

                    if !has_legacy_lib
                        && matches!(legacy_device.as_str(), "V" | "I")
                        && parse_legacy_dc_model_value(&legacy_model).is_some()
                    {
                        let _primitive_field = take_symbol_user_field(symbol, "Spice_Primitive");
                        let node_sequence_field =
                            take_symbol_user_field(symbol, "Spice_Node_Sequence");
                        let model_field = take_symbol_user_field(symbol, "Spice_Model");
                        let _legacy_enable =
                            take_symbol_user_field(symbol, "Spice_Netlist_Enabled");
                        let _lib_field = take_symbol_user_field(symbol, "Spice_Lib_File");
                        let model_from_value_field =
                            model_field.is_none() && !current_value.is_empty();
                        let source_pins = symbol_source_pin_numbers(symbol);
                        let dc_value = parse_legacy_dc_model_value(
                            model_field
                                .as_ref()
                                .map(|property| property.value.as_str())
                                .unwrap_or(current_value.as_str()),
                        )
                        .expect("checked above");

                        symbol.set_field_text(PropertyKind::SymbolValue, dc_value);

                        let device_template = model_field
                            .clone()
                            .or_else(|| {
                                model_from_value_field.then(|| {
                                    Property::new_named(
                                        PropertyKind::User,
                                        "",
                                        String::new(),
                                        false,
                                    )
                                })
                            })
                            .unwrap_or_else(|| {
                                Property::new_named(PropertyKind::User, "", String::new(), false)
                            });
                        let mut sim_device_field = device_template.clone();
                        sim_device_field.key = "Sim.Device".to_string();
                        sim_device_field.value = legacy_device;
                        let mut sim_type_field = device_template;
                        sim_type_field.key = "Sim.Type".to_string();
                        sim_type_field.value = "DC".to_string();
                        symbol.properties.push(sim_device_field);
                        symbol.properties.push(sim_type_field);

                        if let Some(mut pin_map_field) =
                            node_sequence_field.map(legacy_spice_pin_map_field)
                        {
                            pin_map_field.key = "Sim.Pins".to_string();
                            symbol.properties.push(pin_map_field);
                        } else if !source_pins.is_empty() {
                            let template = model_field.unwrap_or_else(|| {
                                Property::new_named(PropertyKind::User, "", String::new(), false)
                            });
                            let mut pin_map_field = default_sim_pins_field(template, &source_pins);
                            if source_pins.len() == 2 {
                                pin_map_field.value =
                                    format!("{}=+ {}=-", source_pins[0], source_pins[1]);
                            }
                            pin_map_field.key = "Sim.Pins".to_string();
                            symbol.properties.push(pin_map_field);
                        }

                        symbol.sync_sim_model_from_properties();
                        hydrate_resolved_sim_library(
                            &schematic_path,
                            &embedded_files,
                            symbol,
                            &mut schematic.screen.parse_warnings,
                        );
                        migrated = true;
                        continue;
                    }

                    if !has_legacy_lib
                        && matches!(legacy_device.as_str(), "V" | "I")
                        && parse_legacy_source_model(&legacy_model)
                            .is_some_and(|model| model.kind != "PWL")
                    {
                        let primitive_field = take_symbol_user_field(symbol, "Spice_Primitive");
                        let node_sequence_field =
                            take_symbol_user_field(symbol, "Spice_Node_Sequence");
                        let model_field = take_symbol_user_field(symbol, "Spice_Model");
                        let _legacy_enable =
                            take_symbol_user_field(symbol, "Spice_Netlist_Enabled");
                        let _lib_field = take_symbol_user_field(symbol, "Spice_Lib_File");
                        let model_from_value_field =
                            model_field.is_none() && !current_value.is_empty();
                        let source_pins = symbol_source_pin_numbers(symbol);
                        let source_model = parse_legacy_source_model(
                            model_field
                                .as_ref()
                                .map(|property| property.value.as_str())
                                .unwrap_or(current_value.as_str()),
                        )
                        .expect("checked above");

                        let device_template = primitive_field
                            .clone()
                            .or_else(|| model_field.clone())
                            .unwrap_or_else(|| {
                                Property::new_named(PropertyKind::User, "", String::new(), false)
                            });
                        let mut sim_device_field = device_template.clone();
                        sim_device_field.key = "Sim.Device".to_string();
                        sim_device_field.value = legacy_device;
                        let mut sim_type_field = device_template;
                        sim_type_field.key = "Sim.Type".to_string();
                        sim_type_field.value = source_model.kind.to_string();

                        let params_template = model_field
                            .clone()
                            .or_else(|| primitive_field.clone())
                            .unwrap_or_else(|| {
                                Property::new_named(PropertyKind::User, "", String::new(), false)
                            });
                        let mut sim_params_field = params_template;
                        sim_params_field.key = "Sim.Params".to_string();
                        sim_params_field.value = source_model
                            .params
                            .iter()
                            .map(|(name, value)| format_sim_param_pair(name, value))
                            .collect::<Vec<_>>()
                            .join(" ");

                        symbol.properties.push(sim_device_field);
                        symbol.properties.push(sim_type_field);
                        symbol.properties.push(sim_params_field);

                        if let Some(mut pin_map_field) =
                            node_sequence_field.map(legacy_spice_pin_map_field)
                        {
                            pin_map_field.key = "Sim.Pins".to_string();
                            symbol.properties.push(pin_map_field);
                        } else if !source_pins.is_empty() {
                            let template = model_field.unwrap_or_else(|| {
                                Property::new_named(PropertyKind::User, "", String::new(), false)
                            });
                            let mut pin_map_field = default_sim_pins_field(template, &source_pins);
                            // upstream: SIM_MODEL_SOURCE GeneratePins names
                            //   the two source-model pins "+" and "-"
                            if source_pins.len() == 2 {
                                pin_map_field.value =
                                    format!("{}=+ {}=-", source_pins[0], source_pins[1]);
                            }
                            pin_map_field.key = "Sim.Pins".to_string();
                            symbol.properties.push(pin_map_field);
                        }

                        if model_from_value_field {
                            symbol.set_field_text(
                                PropertyKind::SymbolValue,
                                "${SIM.PARAMS}".to_string(),
                            );
                        }

                        symbol.sync_sim_model_from_properties();
                        hydrate_resolved_sim_library(
                            &schematic_path,
                            &embedded_files,
                            symbol,
                            &mut schematic.screen.parse_warnings,
                        );
                        migrated = true;
                        continue;
                    }

                    let can_raw_migrate = symbol.properties.iter().any(|property| {
                        matches!(property.key.as_str(), "Spice_Model" | "Spice_Lib_File")
                    }) || !legacy_model.is_empty();

                    if !can_raw_migrate {
                        symbol.sync_sim_model_from_properties();
                        migrated |= hydrate_resolved_sim_library(
                            &schematic_path,
                            &embedded_files,
                            symbol,
                            &mut schematic.screen.parse_warnings,
                        );
                        continue;
                    }

                    let primitive_field = take_symbol_user_field(symbol, "Spice_Primitive");
                    let node_sequence_field = take_symbol_user_field(symbol, "Spice_Node_Sequence");
                    let model_field = take_symbol_user_field(symbol, "Spice_Model");
                    let _legacy_enable = take_symbol_user_field(symbol, "Spice_Netlist_Enabled");
                    let lib_field = take_symbol_user_field(symbol, "Spice_Lib_File");
                    let model_from_value_field = model_field.is_none() && !current_value.is_empty();

                    let mut pin_map_field = node_sequence_field.map(legacy_spice_pin_map_field);
                    let source_pins = symbol_source_pin_numbers(symbol);
                    let device = primitive_field
                        .as_ref()
                        .map(|property| property.value.trim().to_string())
                        .unwrap_or_default();
                    let raw_model = model_field
                        .as_ref()
                        .map(|property| property.value.trim().to_string())
                        .filter(|value| !value.is_empty())
                        .unwrap_or_else(|| current_value.clone());
                    let model = if lib_field.is_some() {
                        raw_model
                            .split_once(' ')
                            .map(|(model_name, _)| model_name.to_string())
                            .unwrap_or_else(|| raw_model.clone())
                    } else {
                        raw_model.clone()
                    };
                    let lib = lib_field
                        .as_ref()
                        .map(|property| property.value.trim().to_string())
                        .unwrap_or_default();
                    let model_line_params = if lib_field.is_some() {
                        raw_model
                            .split_once(' ')
                            .map(|(_, params)| params.trim().to_string())
                            .filter(|params| !params.is_empty())
                    } else {
                        None
                    };

                    if !lib.is_empty() && !model.is_empty() {
                        let base_template = primitive_field
                            .clone()
                            .or_else(|| model_field.clone())
                            .or_else(|| lib_field.clone())
                            .or_else(|| value_field_template.clone())
                            .unwrap_or_else(|| {
                                Property::new_named(PropertyKind::User, "", String::new(), false)
                            });
                        let name_template = model_field
                            .clone()
                            .or_else(|| value_field_template.clone())
                            .or_else(|| lib_field.clone())
                            .unwrap_or_else(|| base_template.clone());
                        let lib_template =
                            lib_field.clone().unwrap_or_else(|| base_template.clone());
                        let params_template = model_field
                            .clone()
                            .or_else(|| value_field_template.clone())
                            .or_else(|| primitive_field.clone())
                            .unwrap_or_else(|| base_template.clone());

                        let mut sim_library_field = lib_template;
                        sim_library_field.key = "Sim.Library".to_string();
                        sim_library_field.value = lib.clone();

                        let mut sim_name_field = name_template;
                        sim_name_field.key = "Sim.Name".to_string();
                        sim_name_field.value = model.clone();

                        let sim_params_field = model_line_params.clone().map(|params| {
                            let mut field = params_template;
                            field.key = "Sim.Params".to_string();
                            field.value = params;
                            field
                        });

                        let mut candidate = symbol.clone();
                        candidate.properties.push(sim_library_field.clone());
                        candidate.properties.push(sim_name_field.clone());

                        if let Some(field) = sim_params_field.clone() {
                            candidate.properties.push(field);
                        }

                        candidate.sync_sim_model_from_properties();

                        if resolve_symbol_sim_model_from_embedded_files(
                            &schematic_path,
                            &embedded_files,
                            &candidate,
                        )
                        .is_some()
                        {
                            symbol.properties.push(sim_library_field);
                            symbol.properties.push(sim_name_field);

                            if let Some(field) = sim_params_field {
                                symbol.properties.push(field);
                            }

                            if let Some(mut pin_map_field) = pin_map_field {
                                pin_map_field.key = "Sim.Pins".to_string();
                                symbol.properties.push(pin_map_field);
                            }

                            if model_from_value_field {
                                symbol.set_field_text(
                                    PropertyKind::SymbolValue,
                                    "${SIM.NAME}".to_string(),
                                );
                            }

                            symbol.sync_sim_model_from_properties();
                            hydrate_resolved_sim_library(
                                &schematic_path,
                                &embedded_files,
                                symbol,
                                &mut schematic.screen.parse_warnings,
                            );
                            migrated = true;
                            continue;
                        }
                    }

                    if pin_map_field.is_none() && !source_pins.is_empty() && lib_field.is_none() {
                        let template = primitive_field
                            .clone()
                            .or_else(|| model_field.clone())
                            .or_else(|| lib_field.clone())
                            .unwrap_or_else(|| {
                                Property::new_named(PropertyKind::User, "", String::new(), false)
                            });
                        pin_map_field = Some(default_sim_pins_field(template, &source_pins));
                    }

                    let device_template = primitive_field
                        .clone()
                        .or_else(|| model_field.clone())
                        .or_else(|| lib_field.clone())
                        .unwrap_or_else(|| {
                            Property::new_named(PropertyKind::User, "", String::new(), false)
                        });
                    let mut sim_device_field = device_template;
                    sim_device_field.key = "Sim.Device".to_string();
                    sim_device_field.value = "SPICE".to_string();

                    let params_template = model_field
                        .clone()
                        .or_else(|| primitive_field.clone())
                        .or_else(|| lib_field.clone())
                        .unwrap_or_else(|| {
                            Property::new_named(PropertyKind::User, "", String::new(), false)
                        });
                    let mut sim_params_field = params_template;
                    sim_params_field.key = "Sim.Params".to_string();
                    sim_params_field.value = if device.is_empty() && lib.is_empty() {
                        model
                    } else {
                        format!(
                            "type=\"{device}\" model=\"{}\" lib=\"{lib}\"",
                            sim_params_field_value_escape(&model)
                        )
                    };

                    symbol.properties.push(sim_device_field);
                    symbol.properties.push(sim_params_field);

                    if let Some(mut pin_map_field) = pin_map_field {
                        pin_map_field.key = "Sim.Pins".to_string();
                        symbol.properties.push(pin_map_field);
                    }

                    if model_from_value_field {
                        symbol
                            .set_field_text(PropertyKind::SymbolValue, "${SIM.PARAMS}".to_string());
                    }

                    symbol.sync_sim_model_from_properties();
                    hydrate_resolved_sim_library(
                        &schematic_path,
                        &embedded_files,
                        symbol,
                        &mut schematic.screen.parse_warnings,
                    );
                    migrated = true;
                    continue;
                }

                let source_pins = symbol_source_pin_numbers(symbol);

                for property in &mut symbol.properties {
                    match property.key.as_str() {
                        "Sim_Type" => {
                            property.key = "Sim.Type".to_string();
                            migrated = true;
                        }
                        "Sim_Device" => {
                            property.key = "Sim.Device".to_string();
                            migrated = true;
                        }
                        "Sim_Pins" => {
                            property.key = "Sim.Pins".to_string();

                            if !source_pins.is_empty() {
                                let pin_indexes =
                                    property.value.split_whitespace().collect::<Vec<_>>();
                                property.value = migrated_sim_pins_value(
                                    &symbol.prefix,
                                    &source_pins,
                                    &pin_indexes,
                                );
                            }

                            migrated = true;
                        }
                        "Sim_Params" => {
                            property.key = "Sim.Params".to_string();
                            migrated = true;
                        }
                        _ => {}
                    }
                }

                let sim_type_index = symbol
                    .properties
                    .iter()
                    .position(|property| property.key == "Sim.Type");
                let existing_device_subtype = sim_type_index
                    .and_then(|index| symbol.properties.get(index))
                    .map(|property| property.value.to_uppercase());

                if existing_device_subtype.as_deref() == Some("POT") {
                    if let Some(pin_field) = symbol
                        .properties
                        .iter_mut()
                        .find(|property| property.key == "Sim.Pins")
                    {
                        let updated = pin_field.value.replace("=+", "=r1").replace("=-", "=r0");

                        if updated != pin_field.value {
                            pin_field.value = updated;
                            migrated = true;
                        }
                    }
                }

                if existing_device_subtype
                    .as_deref()
                    .is_some_and(|subtype| subtype.starts_with("RAND"))
                {
                    if let Some(index) = sim_type_index {
                        let current = symbol.properties[index].value.to_uppercase();
                        let updated = current.replace("NORMAL", "GAUSSIAN");

                        if updated != symbol.properties[index].value {
                            symbol.properties[index].value = updated;
                            migrated = true;
                        }
                    }

                    if let Some(params_field) = symbol
                        .properties
                        .iter_mut()
                        .find(|property| property.key == "Sim.Params")
                    {
                        let params = params_field.value.to_lowercase();
                        let count = params.replace("min=0 ", "").replace("max=0 ", "");
                        let updated = count.replace("dt=", "ts=");

                        if updated != params_field.value {
                            params_field.value = updated;
                            migrated = true;
                        }
                    }
                }

                if existing_device_subtype.as_deref() == Some("MUTUAL") {
                    if let Some(index) = sim_type_index {
                        symbol.properties.remove(index);
                        migrated = true;
                    }

                    if let Some(device_field) = symbol
                        .properties
                        .iter_mut()
                        .find(|property| property.key == "Sim.Device")
                    {
                        if device_field.value != "K" {
                            device_field.value = "K".to_string();
                            migrated = true;
                        }
                    } else {
                        let template = Property::new_named(
                            PropertyKind::User,
                            "Sim.Device",
                            "K".to_string(),
                            false,
                        );
                        symbol.properties.push(template);
                        migrated = true;
                    }
                }

                symbol.sync_sim_model_from_properties();
                migrated |= hydrate_resolved_sim_library(
                    &schematic_path,
                    &embedded_files,
                    symbol,
                    &mut schematic.screen.parse_warnings,
                );
            }

            if migrated {
                schematic.screen.content_modified = true;
            }
        }
    }

    fn collect_power_lib_symbol_info(schematic: &Schematic) -> HashMap<String, PowerLibSymbolInfo> {
        schematic
            .screen
            .lib_symbols
            .iter()
            .map(|lib_symbol| {
                (
                    lib_symbol.lib_id.clone(),
                    PowerLibSymbolInfo {
                        power: lib_symbol.power,
                    },
                )
            })
            .collect()
    }

    fn set_sheet_number_and_count(&mut self, sheet_paths: &mut [LoadedSheetPath]) {
        let sheet_count = sheet_paths.len();
        let occurrence_counts: HashMap<PathBuf, usize> =
            sheet_paths
                .iter()
                .fold(HashMap::new(), |mut counts, sheet_path| {
                    match counts.get_mut(sheet_path.schematic_path.as_path()) {
                        Some(count) => *count += 1,
                        None => {
                            counts.insert(sheet_path.schematic_path.clone(), 1);
                        }
                    }
                    counts
                });

        for (index, sheet_path) in sheet_paths.iter_mut().enumerate() {
            sheet_path.sheet_number = index + 1;
            sheet_path.sheet_count = sheet_count;

            let Some(schematic_index) = self
                .loaded_by_canonical
                .get(&sheet_path.schematic_path)
                .copied()
            else {
                continue;
            };

            let screen = &mut self.schematics[schematic_index].screen;

            if occurrence_counts
                .get(&sheet_path.schematic_path)
                .copied()
                .unwrap_or(0)
                > 1
            {
                screen.page_number = None;
                screen.page_count = None;
                screen.virtual_page_number = None;
                continue;
            }

            if screen.virtual_page_number.is_some() {
                continue;
            }

            screen.page_number = sheet_path
                .page
                .clone()
                .or_else(|| Some(sheet_path.sheet_number.to_string()));
            screen.page_count = Some(sheet_count);
            screen.virtual_page_number = Some(sheet_path.sheet_number);
        }
    }

    // Upstream parity: local analogue of `SCHEMATIC::RecomputeIntersheetRefs()`. It now matches
    // KiCad's whole-hierarchy page-ref collection without eagerly rewriting every loaded global
    // label. Current-sheet field refresh stays in `update_all_screen_references()`. Remaining
    // divergence is limited to the still-missing settings gate and richer current-sheet-only field
    // display semantics beyond the current model.
    // Upstream parity: local loader-side analogue for the page-ref-map half of
    // `SCHEMATIC::RecomputeIntersheetRefs()`. This is not 1:1 yet because the current Rust label
    // current tree still lacks KiCad's full text-variable resolver stack, but the ERC-visible
    // sheet-path shown-text slice used for global-label page-ref grouping now runs through the
    // local reduced resolver instead of raw label text. Remaining divergence is outside this
    // routine's direct branch flow.
    fn recompute_intersheet_refs(&mut self, sheet_paths: &[LoadedSheetPath]) {
        let (values, pages_by_label, pages_by_virtual_page) =
            build_intersheet_ref_maps(&self.schematics, sheet_paths, self.project.as_ref(), None);
        self.intersheet_ref_values = values;
        self.intersheet_ref_pages_by_label = pages_by_label;
        self.sheet_pages_by_virtual_page = pages_by_virtual_page;
    }

    // Upstream parity: loader-side `SCH_SHEET_PATH::UpdateAllScreenReferences()` analogue. This
    // local routine keeps reused-screen refresh on the loaded-sheet-path list plus symbol-instance
    // helpers instead of KiCad's exact screen/instance object boundaries. It now also keeps
    // current-sheet-only intersheet-ref text refresh separate from the hierarchy-wide page-ref map,
    // which is materially closer to native flow. Remaining divergence is limited to richer typed
    // schematic-settings coverage beyond the current raw companion-project JSON fields and richer
    // schematic-shape hatch state.
    fn update_all_screen_references(
        &mut self,
        sheet_paths: &[LoadedSheetPath],
        schematic_settings: &ActiveSchematicSettings,
    ) {
        let occurrence_counts: HashMap<PathBuf, usize> =
            sheet_paths
                .iter()
                .fold(HashMap::new(), |mut counts, sheet_path| {
                    match counts.get_mut(sheet_path.schematic_path.as_path()) {
                        Some(count) => *count += 1,
                        None => {
                            counts.insert(sheet_path.schematic_path.clone(), 1);
                        }
                    }
                    counts
                });
        let mut seeded_reused_schematics = BTreeSet::new();

        for sheet_path in sheet_paths {
            let Some(schematic_index) = self
                .loaded_by_canonical
                .get(&sheet_path.schematic_path)
                .copied()
            else {
                continue;
            };

            let occurrence_count = occurrence_counts
                .get(&sheet_path.schematic_path)
                .copied()
                .unwrap_or(0);

            if occurrence_count == 1 {
                for item in &mut self.schematics[schematic_index].screen.items {
                    let SchItem::Symbol(symbol) = item else {
                        continue;
                    };

                    // Symbol instance paths in newer files include the root UUID.
                    // The loaded root occurrence uses an empty path.
                    if sheet_path.instance_path.is_empty() {
                        for instance in &mut symbol.instances {
                            if instance.path == sheet_path.symbol_path {
                                instance.path.clear();
                            }
                        }
                    }

                    let Some(instance) = symbol
                        .instances
                        .iter()
                        .find(|instance| instance.path == sheet_path.instance_path)
                        .cloned()
                    else {
                        continue;
                    };

                    apply_selected_symbol_instance(symbol, instance, None);
                }
            } else if seeded_reused_schematics.insert(sheet_path.schematic_path.clone()) {
                for item in &mut self.schematics[schematic_index].screen.items {
                    let SchItem::Symbol(symbol) = item else {
                        continue;
                    };

                    let Some(instance) = symbol.instances.first().cloned() else {
                        continue;
                    };

                    apply_selected_symbol_instance(symbol, instance, None);
                }
            }
        }

        refresh_current_sheet_intersheet_refs(
            &mut self.schematics,
            sheet_paths,
            "",
            &self.intersheet_ref_values,
            &self.intersheet_ref_pages_by_label,
            &self.sheet_pages_by_virtual_page,
            schematic_settings,
            self.project.as_ref(),
            None,
        );
    }
}

// Upstream parity: local helper for the global-label portion of
// `SCHEMATIC::RecomputeIntersheetRefs()` plus `SCH_SHEET_PATH::UpdateAllScreenReferences()`. This
// is not a 1:1 upstream routine because the Rust tree still lacks KiCad's current-sheet object and
// fuller typed schematic-settings object, so the page-ref map and current-sheet field refresh are
// split across loader state plus this helper. It exists to keep non-current screens on their
// parsed intersheet-ref field text while applying resolved text/legacy position fixup only on the
// selected sheet. Remaining divergence is limited to richer typed settings coverage beyond the
// current intersheet-ref subset and fuller shape-hatching geometry/cache exactness.
pub(crate) fn refresh_current_sheet_intersheet_refs(
    schematics: &mut [Schematic],
    sheet_paths: &[LoadedSheetPath],
    current_sheet_instance_path: &str,
    intersheet_ref_values: &HashMap<String, String>,
    intersheet_ref_pages_by_label: &HashMap<String, BTreeSet<usize>>,
    sheet_pages_by_virtual_page: &HashMap<usize, String>,
    schematic_settings: &ActiveSchematicSettings,
    project: Option<&LoadedProjectSettings>,
    current_variant: Option<&str>,
) {
    for schematic in schematics.iter_mut() {
        for item in &mut schematic.screen.items {
            let SchItem::Label(label) = item else {
                continue;
            };
            if label.kind != crate::model::LabelKind::Global {
                continue;
            }

            let Some(intersheet_refs) = label
                .properties
                .iter_mut()
                .find(|property| property.kind == PropertyKind::GlobalLabelIntersheetRefs)
            else {
                continue;
            };

            if intersheet_refs.base_value.is_none() {
                intersheet_refs.base_value = Some(intersheet_refs.value.clone());
            }

            if let Some(base_value) = intersheet_refs.base_value.clone() {
                intersheet_refs.value = base_value;
            }
        }
    }

    let Some(current_sheet_path) = sheet_paths
        .iter()
        .find(|sheet_path| sheet_path.instance_path == current_sheet_instance_path)
    else {
        return;
    };

    let Some(schematic) = schematics
        .iter()
        .find(|schematic| schematic.path == current_sheet_path.schematic_path)
    else {
        return;
    };

    // upstream: SCH_GLOBALLABEL::GetShownText resolves ${NET_CLASS} through
    //   the connection graph (post-Recalculate assignments); the map keys
    //   from build_intersheet_ref_maps use the same graph resolution, so
    //   this lookup must too or combined effective names miss their keys.
    let reduced_graph = std::cell::OnceCell::new();
    let current_label_texts: HashMap<usize, String> = schematic
        .screen
        .items
        .iter()
        .enumerate()
        .filter_map(|(index, item)| match item {
            SchItem::Label(label) if label.kind == crate::model::LabelKind::Global => {
                let shown_text = if label.text.contains("${") {
                    let graph = reduced_graph.get_or_init(|| {
                        collect_reduced_project_net_graph(
                            schematics,
                            sheet_paths,
                            project,
                            current_variant,
                            false,
                        )
                    });
                    shown_global_label_text_with_graph(
                        schematics,
                        sheet_paths,
                        current_sheet_path,
                        project,
                        current_variant,
                        Some(graph),
                        label,
                    )
                } else {
                    shown_global_label_text(
                        schematics,
                        sheet_paths,
                        current_sheet_path,
                        project,
                        current_variant,
                        label,
                    )
                };
                Some((index, shown_text))
            }
            _ => None,
        })
        .collect();

    let Some(schematic) = schematics
        .iter_mut()
        .find(|schematic| schematic.path == current_sheet_path.schematic_path)
    else {
        return;
    };

    for (index, item) in schematic.screen.items.iter_mut().enumerate() {
        match item {
            SchItem::Label(label) => {
                if label.kind != crate::model::LabelKind::Global {
                    continue;
                }

                let property_count = label.properties.len();
                let should_autoplace;
                {
                    let Some(intersheet_refs) = label
                        .properties
                        .iter_mut()
                        .find(|property| property.kind == PropertyKind::GlobalLabelIntersheetRefs)
                    else {
                        continue;
                    };

                    if (intersheet_refs.at.is_none() || intersheet_refs.at == Some([0.0, 0.0]))
                        && !intersheet_refs.visible
                    {
                        intersheet_refs.at = Some(label.at);
                    }

                    intersheet_refs.visible = schematic_settings.intersheet_refs.show;

                    if !schematic_settings.intersheet_refs.show {
                        continue;
                    }

                    should_autoplace = property_count == 1 && intersheet_refs.at == Some(label.at);
                }

                if should_autoplace {
                    label.autoplace_intersheet_refs_field();
                }

                let shown_text = current_label_texts
                    .get(&index)
                    .cloned()
                    .unwrap_or_else(|| label.text.clone());
                let prefix = schematic_settings.intersheet_refs.prefix.as_str();
                let suffix = schematic_settings.intersheet_refs.suffix.as_str();
                let intersheet_refs = label
                    .properties
                    .iter_mut()
                    .find(|property| property.kind == PropertyKind::GlobalLabelIntersheetRefs)
                    .expect("global label intersheet refs");
                intersheet_refs.value = match intersheet_ref_pages_by_label.get(&shown_text) {
                    Some(raw_pages) => {
                        let mut pages = raw_pages.iter().copied().collect::<Vec<_>>();
                        if !schematic_settings.intersheet_refs.own_page {
                            pages.retain(|page_number| {
                                *page_number != current_sheet_path.sheet_number
                            });
                        }

                        let refs = if schematic_settings.intersheet_refs.short && pages.len() > 2 {
                            let first = pages
                                .first()
                                .and_then(|page_number| {
                                    sheet_pages_by_virtual_page.get(page_number)
                                })
                                .cloned()
                                .unwrap_or_default();
                            let last = pages
                                .last()
                                .and_then(|page_number| {
                                    sheet_pages_by_virtual_page.get(page_number)
                                })
                                .cloned()
                                .unwrap_or_default();
                            format!("{first}..{last}")
                        } else {
                            pages
                                .into_iter()
                                .filter_map(|page_number| {
                                    sheet_pages_by_virtual_page.get(&page_number)
                                })
                                .cloned()
                                .collect::<Vec<_>>()
                                .join(",")
                        };

                        if refs.is_empty() {
                            format!("{prefix}{suffix}")
                        } else if prefix.is_empty() && suffix.is_empty() {
                            format!("[{refs}]")
                        } else {
                            format!("{prefix}{refs}{suffix}")
                        }
                    }
                    None => {
                        let refs = intersheet_ref_values
                            .get(&label.text)
                            .cloned()
                            .unwrap_or_else(|| "?".to_string());
                        if prefix.is_empty() && suffix.is_empty() {
                            refs
                        } else {
                            format!("{prefix}{refs}{suffix}")
                        }
                    }
                };
                intersheet_refs.id = PropertyKind::GlobalLabelIntersheetRefs.default_field_id();
                intersheet_refs.key = PropertyKind::GlobalLabelIntersheetRefs
                    .canonical_key()
                    .to_string();
            }
            SchItem::Shape(shape) => {
                shape.update_hatching();
            }
            _ => {}
        }
    }
}

// Upstream parity: local helper for the symbol-refresh portion of `UpdateAllScreenReferences`.
// This helper exists because the Rust loader reuses the same symbol-instance application logic for
// both initial load-time refresh and later current-sheet selection. Remaining divergence is blocked
// on richer occurrence state, especially active-variant selection and variant field application.
fn apply_symbol_instance_state(
    schematic: &mut Schematic,
    instance_path: &str,
    current_variant: Option<&str>,
) {
    for item in &mut schematic.screen.items {
        let SchItem::Symbol(symbol) = item else {
            continue;
        };

        symbol.restore_occurrence_base();

        let Some(instance) = symbol
            .instances
            .iter()
            .find(|instance| instance.path == instance_path)
            .cloned()
        else {
            continue;
        };

        apply_selected_symbol_instance(symbol, instance, current_variant);
    }
}

// Upstream parity: local helper for reused-screen first-occurrence baseline refresh. This helper
// exists because the Rust loader keeps reused-screen reset/apply transitions outside the owning C++
// screen classes. Remaining divergence is blocked on richer occurrence state, especially variants.
fn seed_first_symbol_instance_state(schematic: &mut Schematic, current_variant: Option<&str>) {
    for item in &mut schematic.screen.items {
        let SchItem::Symbol(symbol) = item else {
            continue;
        };

        symbol.restore_occurrence_base();

        let Some(instance) = symbol.instances.first().cloned() else {
            continue;
        };

        apply_selected_symbol_instance(symbol, instance, current_variant);
    }
}

// Upstream parity: local helper for the reused-screen reset half of `UpdateAllScreenReferences`.
// This helper exists because the Rust loader performs current-sheet switching directly on
// `LoadResult`. Remaining divergence is blocked on richer per-occurrence state beyond the current
// reference/unit/value/footprint baseline, especially active variant selection.
pub(crate) fn reset_reused_screen_symbol_state(
    schematics: &mut [Schematic],
    sheet_paths: &[LoadedSheetPath],
    previous: Option<&LoadedSheetPath>,
    next: Option<&LoadedSheetPath>,
    current_variant: Option<&str>,
) {
    let Some(previous) = previous else {
        return;
    };

    let previous_occurrence_count_exceeds_one = sheet_paths
        .iter()
        .filter(|sheet_path| sheet_path.schematic_path == previous.schematic_path)
        .nth(1)
        .is_some();
    let switching_schematic = next
        .map(|next| next.schematic_path != previous.schematic_path)
        .unwrap_or(true);

    if !previous_occurrence_count_exceeds_one || !switching_schematic {
        return;
    }

    if let Some(schematic) = schematics
        .iter_mut()
        .find(|schematic| schematic.path == previous.schematic_path)
    {
        seed_first_symbol_instance_state(schematic, current_variant);
    }
}

// Upstream parity: local helper that applies the currently selected symbol occurrence and variant
// after the loader has restored the symbol's non-occurrence baseline. This helper exists because
// the Rust loader reuses the same occurrence refresh on initial load, reused-screen switching, and
// current-variant switching. Remaining divergence is limited to sheet occurrence variants and any
// richer per-occurrence state beyond the current symbol model.
// upstream: SCH_SHEET_PATH::UpdateAllScreenReferences (sch_sheet_path.cpp)
//   — REFERENCE field text = GetRef(path), unit = GetUnitSelection(path);
//   value/footprint fields are NOT re-applied per occurrence (shared
//   parser texts; instance m_Value/m_Footprint are legacy do-not-use)
// parity_status: partial
// local_kind: upstream-native
// divergence: variant application goes through the reduced variant state
//   instead of live SCH_SYMBOL_VARIANT field maps
// local_only_reason: none
// replaced_by: none
// remove_when: none
fn apply_selected_symbol_instance(
    symbol: &mut Symbol,
    instance: crate::model::SymbolLocalInstance,
    current_variant: Option<&str>,
) {
    if let Some(reference) = instance.reference {
        symbol.set_field_text(PropertyKind::SymbolReference, reference);
    }

    if let Some(unit) = instance.unit {
        symbol.unit = Some(unit);
    }

    // upstream: UpdateAllScreenReferences applies only reference and
    //   unit selection per occurrence; value/footprint field texts are
    //   the shared parser-applied texts (instance m_Value/m_Footprint
    //   are legacy do-not-use carriers, handled by variants below).
    let _ = &instance.value;
    let _ = &instance.footprint;

    if let Some(variant_name) = current_variant {
        if let Some(variant) = instance.variants.get(variant_name) {
            apply_symbol_variant_state(symbol, variant);
        }
    }
}

fn set_symbol_instance_field_text(symbol: &mut Symbol, kind: PropertyKind, value: String) {
    let property = symbol
        .properties
        .iter_mut()
        .find(|property| property.kind == kind)
        .expect("placed symbols start with mandatory fields");
    if property.base_value.is_none() {
        // Keep the text stored on the placed symbol. KiCad builds the screen
        // R-tree before resolving a sheet-path instance's displayed value.
        property.base_value = Some(property.value.clone());
    }
    symbol.set_field_text(kind, value);
}

// Upstream parity: local helper for the symbol subset of occurrence-variant application. This is
// not a 1:1 upstream routine because the current tree still lacks KiCad's fuller current-variant
// and sheet-occurrence model, so the variant is resolved directly against parsed symbol instances.
// Remaining divergence is limited to sheet variants and any broader occurrence metadata not present
// in `ItemVariant`.
fn apply_symbol_variant_state(symbol: &mut Symbol, variant: &ItemVariant) {
    symbol.dnp = variant.dnp;
    symbol.excluded_from_sim = variant.excluded_from_sim;
    symbol.in_bom = variant.in_bom;
    symbol.on_board = variant.on_board;
    symbol.in_pos_files = variant.in_pos_files;

    for (name, value) in &variant.fields {
        if let Some(property) = symbol
            .properties
            .iter_mut()
            .find(|property| property.key == *name)
        {
            property.value = value.clone();
        } else {
            let mut property = Property::new_named(PropertyKind::User, name, value.clone(), false);
            property.ordinal = symbol.next_field_ordinal();
            symbol.properties.push(property);
        }
    }

    if let Some(sim_model) = symbol.sim_model.as_mut() {
        sim_model.enabled = !symbol.excluded_from_sim;
    }
}

// Upstream parity: local helper for the currently representable sheet subset of occurrence-variant
// application. This is not a 1:1 upstream routine because the current tree still lacks KiCad's
// fuller active-occurrence sheet model; for now it applies the selected variant only through the
// live sheet object's first parsed local instance. Remaining divergence is limited to multi-
// occurrence sheet selection and any broader sheet-occurrence semantics beyond this model.
fn apply_sheet_variant_state(sheet: &mut crate::model::Sheet, variant: &ItemVariant) {
    sheet.dnp = variant.dnp;
    sheet.excluded_from_sim = variant.excluded_from_sim;
    sheet.in_bom = variant.in_bom;
    sheet.on_board = variant.on_board;

    for (name, value) in &variant.fields {
        if let Some(property) = sheet
            .properties
            .iter_mut()
            .find(|property| property.key == *name)
        {
            property.value = value.clone();
        } else {
            let mut property =
                Property::new_named(PropertyKind::SheetUser, name, value.clone(), false);
            property.ordinal = sheet.next_field_ordinal();
            sheet.properties.push(property);
        }
    }
}

// Upstream parity: local helper for capturing the non-variant baseline that current-variant
// selection restores before reapplying sheet occurrence state. This helper exists because the Rust
// loader mutates live sheet objects directly after parse. Remaining divergence is limited to live
// selection across multiple local sheet occurrences.
fn snapshot_sheet_occurrence_bases(schematics: &mut [Schematic]) {
    for schematic in schematics {
        for item in &mut schematic.screen.items {
            let SchItem::Sheet(sheet) = item else {
                continue;
            };
            sheet.capture_occurrence_base();
        }
    }
}

// Upstream parity: local helper for capturing the non-variant baseline that current-sheet and
// current-variant selection restore before reapplying occurrence data. This helper exists because
// the Rust loader mutates live symbol objects directly during load and later selection changes.
// Remaining divergence is blocked on expanding the same baseline/variant model to sheets.
fn snapshot_symbol_occurrence_bases(schematics: &mut [Schematic]) {
    for schematic in schematics {
        for item in &mut schematic.screen.items {
            let SchItem::Symbol(symbol) = item else {
                continue;
            };
            symbol.capture_occurrence_base();
        }
    }
}

// Upstream parity: local helper for project-wide live symbol refresh under current-sheet and
// current-variant selection. This helper exists because the Rust loader exposes both selections on
// `LoadResult` rather than the upstream project/schematic classes. Remaining divergence is blocked
// on sheet occurrence variants and richer per-occurrence state.
pub(crate) fn refresh_live_symbol_occurrence_state(
    schematics: &mut [Schematic],
    sheet_paths: &[LoadedSheetPath],
    current_sheet_instance_path: &str,
    current_variant: Option<&str>,
) {
    let occurrence_counts: HashMap<PathBuf, usize> =
        sheet_paths
            .iter()
            .fold(HashMap::new(), |mut counts, sheet_path| {
                match counts.get_mut(sheet_path.schematic_path.as_path()) {
                    Some(count) => *count += 1,
                    None => {
                        counts.insert(sheet_path.schematic_path.clone(), 1);
                    }
                }
                counts
            });
    let selected_sheet_path = sheet_paths
        .iter()
        .find(|sheet_path| sheet_path.instance_path == current_sheet_instance_path);
    let mut refreshed = BTreeSet::new();

    for sheet_path in sheet_paths {
        if !refreshed.insert(sheet_path.schematic_path.clone()) {
            continue;
        }

        let Some(schematic) = schematics
            .iter_mut()
            .find(|schematic| schematic.path == sheet_path.schematic_path)
        else {
            continue;
        };

        let occurrence_count = occurrence_counts
            .get(&sheet_path.schematic_path)
            .copied()
            .unwrap_or(0);

        let active_instance_path = if occurrence_count > 1 {
            selected_sheet_path
                .filter(|selected| selected.schematic_path == sheet_path.schematic_path)
                .map(|selected| selected.instance_path.as_str())
                .unwrap_or(sheet_path.instance_path.as_str())
        } else {
            sheet_path.instance_path.as_str()
        };

        apply_symbol_instance_state(schematic, active_instance_path, current_variant);
    }
}

// Upstream parity: local helper for project-wide live sheet refresh under current-variant
// selection. This is not a 1:1 upstream routine because the current tree still lacks KiCad's
// fuller project/settings layer and screen-owned sheet occurrence objects; it resolves the active
// local sheet instance from the selected sheet path and falls back to the first parsed instance
// when no active occurrence matches. Remaining divergence is limited to broader sheet-occurrence
// semantics beyond the current model.
pub(crate) fn refresh_live_sheet_variant_state(
    schematics: &mut [Schematic],
    sheet_paths: &[LoadedSheetPath],
    current_sheet_instance_path: &str,
    current_variant: Option<&str>,
) {
    let selected_sheet_path = sheet_paths
        .iter()
        .find(|sheet_path| sheet_path.instance_path == current_sheet_instance_path);

    for schematic in schematics {
        for item in &mut schematic.screen.items {
            let SchItem::Sheet(sheet) = item else {
                continue;
            };

            sheet.restore_occurrence_base();

            let Some(variant_name) = current_variant else {
                continue;
            };
            let active_instance = if let Some(selected) =
                selected_sheet_path.filter(|selected| !selected.instance_path.is_empty())
            {
                sheet
                    .instances
                    .iter()
                    .filter(|instance| {
                        path_is_self_or_descendant(&instance.path, &selected.instance_path)
                    })
                    .max_by_key(|instance| instance.path.len())
                    .or_else(|| sheet.instances.first())
            } else {
                sheet.instances.first()
            };
            let Some(instance) = active_instance else {
                continue;
            };
            let Some(variant) = instance.variants.get(variant_name).cloned() else {
                continue;
            };
            apply_sheet_variant_state(sheet, &variant);
        }
    }
}

fn infer_symbol_sim_model(symbol: &mut Symbol) -> bool {
    let source_pins = symbol_source_pin_numbers(symbol);

    if source_pins.len() != 2 {
        return false;
    }

    let value = symbol
        .properties
        .iter()
        .find(|property| property.kind == PropertyKind::SymbolValue)
        .map(|property| property.value.trim().to_string())
        .unwrap_or_default();

    if value.is_empty() {
        return false;
    }

    let explicit_device = symbol
        .properties
        .iter()
        .find(|property| property.key == "Sim.Device")
        .map(|property| property.value.trim().to_string())
        .unwrap_or_default();
    let explicit_type = symbol
        .properties
        .iter()
        .find(|property| property.key == "Sim.Type")
        .map(|property| property.value.trim().to_string())
        .unwrap_or_default();
    let explicit_library = symbol
        .properties
        .iter()
        .find(|property| property.key == "Sim.Library")
        .map(|property| property.value.trim().to_string())
        .unwrap_or_default();
    let explicit_name = symbol
        .properties
        .iter()
        .find(|property| property.key == "Sim.Name")
        .map(|property| property.value.trim().to_string())
        .unwrap_or_default();
    let explicit_params = symbol
        .properties
        .iter()
        .find(|property| property.key == "Sim.Params")
        .map(|property| property.value.trim().to_string())
        .unwrap_or_default();

    if !explicit_library.is_empty() || !explicit_name.is_empty() {
        return false;
    }

    let prefix = symbol.prefix.trim();
    let mut device = explicit_device.clone();
    let mut model_type = explicit_type.clone();
    let mut params = explicit_params.clone();

    let mut primary_value: Option<String> = None;
    if matches!(device.as_str(), "R" | "L" | "C") && model_type.is_empty() {
        if params.is_empty() {
            let key = device.to_ascii_lowercase();
            let normalized = normalize_inferred_si_value(&value);

            if looks_behavioral_value(&value) {
                model_type = "=".to_string();
            }

            primary_value = Some(normalized.as_deref().unwrap_or(&value).to_string());
            params = format!("{key}=\"{}\"", primary_value.as_deref().unwrap_or(&value));
        }
    } else if device.is_empty()
        && model_type.is_empty()
        && matches!(prefix.chars().next(), Some('R' | 'L' | 'C'))
    {
        device = prefix.chars().next().unwrap().to_string();
        let key = device.to_ascii_lowercase();
        let normalized = normalize_inferred_si_value(&value);

        if looks_behavioral_value(&value) {
            model_type = "=".to_string();
        }

        primary_value = Some(normalized.as_deref().unwrap_or(&value).to_string());
        params = format!("{key}=\"{}\"", primary_value.as_deref().unwrap_or(&value));
    } else if matches!(device.as_str(), "V" | "I") && (model_type.is_empty() || model_type == "DC")
    {
        if params.is_empty() {
            let (param_name, param_value) = split_inferred_source_value(&value);
            model_type = "DC".to_string();
            primary_value = Some(param_value.clone());
            // upstream: InferSimModel V/I branch printf appends the
            //   prior Sim.Params text after a space, leaving a
            //   trailing space when it was empty
            params = format!("{param_name}=\"{param_value}\" ");
        }
    } else if device.is_empty()
        && model_type.is_empty()
        && matches!(prefix.chars().next(), Some('V' | 'I'))
    {
        device = prefix.chars().next().unwrap().to_string();
        let (param_name, param_value) = split_inferred_source_value(&value);
        model_type = "DC".to_string();
        primary_value = Some(param_value.clone());
        // upstream: InferSimModel V/I branch printf appends the
        //   prior Sim.Params text after a space, leaving a trailing
        //   space when it was empty
        params = format!("{param_name}=\"{param_value}\" ");
    } else {
        return false;
    }

    // upstream: SIM_MODEL::Create(fields) catches the IO_ERROR from
    //   ParseParams when the InferSimModel-generated Sim.Params text
    //   is malformed (a primary value containing '"' terminates the
    //   generated quoted string early) and falls back to a
    //   SIM_MODEL_RAW_SPICE whose model text is that generated text
    if primary_value.as_deref().is_some_and(|text| text.contains('"')) {
        let pin_pairs =
            parse_loader_sim_pin_pairs(&format!("{}=+ {}=-", source_pins[0], source_pins[1]));
        let param_pairs = vec![
            ("type".to_string(), String::new()),
            ("model".to_string(), params.clone()),
            ("lib".to_string(), String::new()),
        ];
        let param_values = param_pairs.iter().cloned().collect::<BTreeMap<_, _>>();
        let pins = pin_pairs.iter().cloned().collect::<BTreeMap<_, _>>();
        symbol.sim_model = Some(crate::model::SimModel {
            device: Some("SPICE".to_string()),
            model_type: None,
            library: None,
            name: None,
            ibis_pin: None,
            ibis_model: None,
            ibis_diff: false,
            params: Some(params),
            param_pairs,
            param_values,
            pin_pairs,
            pins,
            value_binding: Some(crate::model::SimValueBinding::Value),
            stored_value: Some(value),
            enabled: !symbol.excluded_from_sim,
            origin: Some(crate::model::SimModelOrigin::RawSpice),
            resolved_library: None,
            resolved_name: None,
            resolved_kind: None,
            resolved_model_type: None,
            resolved_ibis_model_type: None,
            resolved_ibis_diff_pin: None,
            generated_pin_names: Vec::new(),
            generated_param_pairs: Vec::new(),
        });
        return true;
    }

    let pin_pairs = if let Some(pin_field) = symbol
        .properties
        .iter()
        .find(|property| property.key == "Sim.Pins")
    {
        parse_loader_sim_pin_pairs(&pin_field.value)
    } else {
        vec![
            (source_pins[0].clone(), "+".to_string()),
            (source_pins[1].clone(), "-".to_string()),
        ]
    };

    let pins = pin_pairs.iter().cloned().collect::<BTreeMap<_, _>>();
    let param_pairs = crate::model::parse_sim_param_pairs(&params);
    let param_values = param_pairs.iter().cloned().collect::<BTreeMap<_, _>>();

    symbol.sim_model = Some(crate::model::SimModel {
        device: (!device.is_empty()).then_some(device),
        model_type: (!model_type.is_empty()).then_some(model_type),
        library: None,
        name: None,
        ibis_pin: None,
        ibis_model: None,
        ibis_diff: false,
        params: (!params.is_empty()).then_some(params),
        param_pairs,
        param_values,
        pin_pairs,
        pins,
        value_binding: Some(crate::model::SimValueBinding::Value),
        stored_value: Some(value),
        enabled: !symbol.excluded_from_sim,
        origin: Some(crate::model::SimModelOrigin::InferredValue),
        resolved_library: None,
        resolved_name: None,
        resolved_kind: None,
        resolved_model_type: None,
        resolved_ibis_model_type: None,
        resolved_ibis_diff_pin: None,
        generated_pin_names: Vec::new(),
        generated_param_pairs: Vec::new(),
    });

    true
}

fn hydrate_current_value_backed_sim_model(symbol: &mut Symbol) -> bool {
    let source_pins = symbol_source_pin_numbers(symbol);

    let Some(sim_model) = symbol.sim_model.as_mut() else {
        return false;
    };

    let defaulted_pins = maybe_default_current_sim_pins(sim_model, &source_pins);

    let value = symbol
        .properties
        .iter()
        .find(|property| property.kind == PropertyKind::SymbolValue)
        .map(|property| property.value.trim())
        .filter(|value| !value.is_empty() && !matches!(*value, "${SIM.PARAMS}" | "${SIM.NAME}"));

    let Some(value) = value else {
        return defaulted_pins;
    };

    // upstream: SIM_MODEL::ReadDataFields only falls back to the Value
    //   field (ParseValue) when ParseParams(Sim.Params) does not
    //   succeed; an explicit non-empty Sim.Params therefore wins over
    //   the Value text and must not be overwritten from it
    if sim_model
        .params
        .as_deref()
        .is_some_and(|params| !params.trim().is_empty())
    {
        return defaulted_pins;
    }

    let prefix_param = symbol
        .prefix
        .chars()
        .next()
        .map(|ch| ch.to_ascii_lowercase().to_string())
        .unwrap_or_default();

    let upsert_primary_param =
        |sim_model: &mut crate::model::SimModel, name: String, param_value: String| {
            if let Some(existing) = sim_model
                .param_pairs
                .iter_mut()
                .find(|(param_name, _)| param_name.eq_ignore_ascii_case(&name))
            {
                existing.1 = param_value.clone();
            } else {
                sim_model
                    .param_pairs
                    .insert(0, (name.clone(), param_value.clone()));
            }

            sim_model.param_values = sim_model.param_pairs.iter().cloned().collect();
            sim_model.params = (!sim_model.param_pairs.is_empty()).then(|| {
                sim_model
                    .param_pairs
                    .iter()
                    .map(|(param_name, param_value)| format_sim_param_pair(param_name, param_value))
                    .collect::<Vec<_>>()
                    .join(" ")
            });
            sim_model.value_binding = Some(crate::model::SimValueBinding::Value);
            sim_model.stored_value = Some(value.to_string());
        };

    match (
        sim_model.device.as_deref().map(str::trim),
        sim_model.model_type.as_deref().map(str::trim),
    ) {
        (Some("R") | Some("C") | Some("L"), None | Some("")) => {
            if source_pins.len() != 2 {
                return defaulted_pins;
            }

            if sim_model.value_binding.is_some() {
                return defaulted_pins;
            }

            if looks_behavioral_value(value) {
                sim_model.model_type = Some("=".to_string());
            }

            upsert_primary_param(
                sim_model,
                prefix_param,
                normalize_inferred_si_value(value).unwrap_or_else(|| value.to_string()),
            );
        }
        (Some("V") | Some("I"), None | Some("") | Some("DC")) => {
            if source_pins.len() != 2 {
                return defaulted_pins;
            }

            if sim_model.value_binding.is_some() {
                return defaulted_pins;
            }

            let (param_name, param_value) = split_inferred_source_value(value);
            sim_model.model_type.get_or_insert_with(|| "DC".to_string());
            upsert_primary_param(sim_model, param_name.to_string(), param_value);
        }
        (Some("E") | Some("F") | Some("G") | Some("H"), None | Some("")) => {
            if sim_model.value_binding.is_some() {
                return defaulted_pins;
            }

            let Some(primary_value) = normalize_inferred_si_value(value) else {
                return defaulted_pins;
            };

            upsert_primary_param(sim_model, "gain".to_string(), primary_value);
        }
        (
            Some("V") | Some("I"),
            Some(
                "SIN" | "PULSE" | "EXP" | "AM" | "SFFM" | "WHITENOISE" | "PINKNOISE" | "BURSTNOISE"
                | "RANDUNIFORM" | "RANDGAUSSIAN" | "RANDEXP" | "RANDPOISSON" | "TRNOISE"
                | "TRRANDOM",
            ),
        ) => {
            if source_pins.len() != 2 {
                return defaulted_pins;
            }

            if sim_model.value_binding.is_some() {
                return defaulted_pins;
            }

            let Some(primary_name) = current_internal_source_primary_param_name(
                sim_model.model_type.as_deref().unwrap_or_default(),
            ) else {
                return defaulted_pins;
            };

            let Some(primary_value) = normalize_inferred_si_value(value) else {
                return defaulted_pins;
            };

            upsert_primary_param(sim_model, primary_name.to_string(), primary_value);
        }
        _ => return defaulted_pins,
    }

    maybe_default_current_sim_pins(sim_model, &source_pins);
    true
}

fn current_internal_source_primary_param_name(model_type: &str) -> Option<&'static str> {
    match model_type.trim() {
        "SIN" => Some("dc"),
        "PULSE" => Some("y1"),
        "EXP" => Some("y1"),
        "AM" => Some("vo"),
        "SFFM" => Some("vo"),
        "WHITENOISE" | "PINKNOISE" | "TRNOISE" => Some("rms"),
        "BURSTNOISE" => Some("ampl"),
        "RANDUNIFORM" | "RANDGAUSSIAN" | "RANDEXP" | "RANDPOISSON" | "TRRANDOM" => Some("ts"),
        _ => None,
    }
}

fn hydrate_current_raw_spice_value(symbol: &mut Symbol) -> bool {
    let Some(sim_model) = symbol.sim_model.as_mut() else {
        return false;
    };

    if sim_model.origin != Some(crate::model::SimModelOrigin::RawSpice)
        || sim_model.params.is_some()
        || sim_model.value_binding.is_some()
        || sim_model.stored_value.is_some()
    {
        return false;
    }

    let value = symbol
        .properties
        .iter()
        .find(|property| property.kind == PropertyKind::SymbolValue)
        .map(|property| property.value.trim())
        .filter(|value| !value.is_empty() && !matches!(*value, "${SIM.PARAMS}" | "${SIM.NAME}"));

    let Some(value) = value else {
        return false;
    };

    sim_model.value_binding = Some(crate::model::SimValueBinding::Value);
    sim_model.stored_value = Some(value.to_string());
    true
}

fn maybe_default_current_sim_pins(
    sim_model: &mut crate::model::SimModel,
    source_pins: &[String],
) -> bool {
    if !sim_model.pin_pairs.is_empty() {
        return false;
    }

    let should_default_inferred = matches!(
        (
            sim_model.device.as_deref().map(str::trim),
            sim_model.model_type.as_deref().map(str::trim),
        ),
        (
            Some("R") | Some("C") | Some("L"),
            None | Some("") | Some("=")
        ) | (Some("V") | Some("I"), None | Some("") | Some("DC"))
    );

    if should_default_inferred && source_pins.len() == 2 {
        sim_model.pin_pairs = vec![
            (source_pins[0].clone(), "+".to_string()),
            (source_pins[1].clone(), "-".to_string()),
        ];
        sim_model.pins = sim_model.pin_pairs.iter().cloned().collect();
        return true;
    }

    let should_default_control_source = matches!(
        (
            sim_model.device.as_deref().map(str::trim),
            sim_model.model_type.as_deref().map(str::trim),
        ),
        (Some("E") | Some("G"), None | Some(""))
    );

    if should_default_control_source && source_pins.len() == 4 {
        sim_model.pin_pairs = vec![
            (source_pins[0].clone(), "+".to_string()),
            (source_pins[1].clone(), "-".to_string()),
            (source_pins[2].clone(), "C+".to_string()),
            (source_pins[3].clone(), "C-".to_string()),
        ];
        sim_model.pins = sim_model.pin_pairs.iter().cloned().collect();
        return true;
    }

    let should_default_current_control_source = matches!(
        (
            sim_model.device.as_deref().map(str::trim),
            sim_model.model_type.as_deref().map(str::trim),
        ),
        (Some("F") | Some("H"), None | Some(""))
    );

    if should_default_current_control_source && source_pins.len() == 2 {
        sim_model.pin_pairs = vec![
            (source_pins[0].clone(), "+".to_string()),
            (source_pins[1].clone(), "-".to_string()),
        ];
        sim_model.pins = sim_model.pin_pairs.iter().cloned().collect();
        return true;
    }

    let should_default_internal_source = matches!(
        (
            sim_model.device.as_deref().map(str::trim),
            sim_model.model_type.as_deref().map(str::trim),
        ),
        (
            Some("V") | Some("I"),
            Some("SIN")
                | Some("PULSE")
                | Some("EXP")
                | Some("AM")
                | Some("SFFM")
                | Some("PWL")
                | Some("WHITENOISE")
                | Some("PINKNOISE")
                | Some("BURSTNOISE")
                | Some("RANDUNIFORM")
                | Some("RANDGAUSSIAN")
                | Some("RANDEXP")
                | Some("RANDPOISSON")
                | Some("TRNOISE")
                | Some("TRRANDOM")
        )
    );

    if !should_default_internal_source || source_pins.len() != 2 {
        return false;
    }

    sim_model.pin_pairs = vec![
        (source_pins[0].clone(), "1".to_string()),
        (source_pins[1].clone(), "2".to_string()),
    ];
    sim_model.pins = sim_model.pin_pairs.iter().cloned().collect();
    true
}

fn looks_behavioral_value(value: &str) -> bool {
    value.chars().any(|ch| {
        matches!(
            ch,
            '(' | ')' | '{' | '}' | '[' | ']' | '+' | '-' | '*' | '/' | '='
        ) || (ch.is_ascii_alphabetic()
            && !matches!(
                ch,
                'f' | 'F'
                    | 'p'
                    | 'P'
                    | 'n'
                    | 'N'
                    | 'u'
                    | 'U'
                    | 'm'
                    | 'M'
                    | 'k'
                    | 'K'
                    | 'g'
                    | 'G'
                    | 't'
                    | 'T'
                    | 'r'
                    | 'R'
                    | 'h'
                    | 'H'
                    | 'o'
                    | 'O'
            ))
    })
}

fn split_inferred_source_value(value: &str) -> (&'static str, String) {
    let trimmed = value.trim();

    if let Some(rest) = trimmed.strip_prefix("AC ") {
        return (
            "ac",
            normalize_inferred_si_value(rest.trim()).unwrap_or_else(|| rest.trim().to_string()),
        );
    }

    if let Some(rest) = trimmed.strip_prefix("DC ") {
        return (
            "dc",
            normalize_inferred_si_value(rest.trim()).unwrap_or_else(|| rest.trim().to_string()),
        );
    }

    (
        "dc",
        normalize_inferred_si_value(trimmed).unwrap_or_else(|| trimmed.to_string()),
    )
}

fn normalize_inferred_si_value(value: &str) -> Option<String> {
    let trimmed = value.trim();

    if trimmed.is_empty() {
        return None;
    }

    let split_at = trimmed
        .find(|ch: char| !(ch.is_ascii_digit() || matches!(ch, '.' | ',' | ' ')))
        .unwrap_or(trimmed.len());
    let (mantissa, suffix) = trimmed.split_at(split_at);

    if mantissa.is_empty() {
        return None;
    }

    let normalized_mantissa = normalize_inferred_si_mantissa(mantissa)?;
    let normalized_suffix = normalize_inferred_si_suffix(suffix.trim())?;

    Some(format!("{normalized_mantissa}{normalized_suffix}"))
}

fn normalize_inferred_si_suffix(suffix: &str) -> Option<String> {
    if suffix.is_empty() {
        return Some(String::new());
    }

    if suffix == "µ" || suffix == "μ" {
        return Some("u".to_string());
    }

    if suffix.eq_ignore_ascii_case("Meg") {
        return Some("M".to_string());
    }

    // upstream: InferSimModel ideal/source regexes capture the
    //   exponent prefix and the unit separately and only the prefix
    //   reaches the generated Sim.Params ("4.7nF" -> "4.7n",
    //   "5V" -> "5", "1kohm" -> "1k")
    {
        let chars: Vec<char> = suffix.chars().collect();
        let is_prefix = |ch: char| {
            matches!(
                ch,
                'f' | 'F'
                    | 'p'
                    | 'P'
                    | 'n'
                    | 'N'
                    | 'u'
                    | 'U'
                    | 'm'
                    | 'M'
                    | 'k'
                    | 'K'
                    | 'g'
                    | 'G'
                    | 't'
                    | 'T'
                    | 'µ'
                    | 'μ'
            )
        };
        let is_unit = |ch: char| {
            matches!(ch, 'f' | 'F' | 'h' | 'H' | 'r' | 'R' | 'Ω' | 'Ω')
        };
        if chars.len() == 1 {
            let ch = chars[0];
            if is_prefix(ch) {
                return Some(if ch == 'µ' || ch == 'μ' {
                    "u".to_string()
                } else {
                    ch.to_string()
                });
            }
            if is_unit(ch) || matches!(ch, 'v' | 'V' | 'a' | 'A') {
                return Some(String::new());
            }
            return Some(ch.to_string());
        }
        if suffix.eq_ignore_ascii_case("ohm") {
            return Some(String::new());
        }
        if chars.len() >= 2 && is_prefix(chars[0]) {
            let rest: String = chars[1..].iter().collect();
            let rest_is_unit = (rest.chars().count() == 1 && rest.chars().next().is_some_and(is_unit))
                || rest.eq_ignore_ascii_case("ohm");
            if rest_is_unit {
                let ch = chars[0];
                return Some(if ch == 'µ' || ch == 'μ' {
                    "u".to_string()
                } else {
                    ch.to_string()
                });
            }
        }
    }

    if !suffix.chars().all(|ch| {
        matches!(
            ch,
            'f' | 'F'
                | 'p'
                | 'P'
                | 'n'
                | 'N'
                | 'u'
                | 'U'
                | 'm'
                | 'M'
                | 'k'
                | 'K'
                | 'g'
                | 'G'
                | 't'
                | 'T'
                | 'r'
                | 'R'
                | 'h'
                | 'H'
                | 'o'
                | 'O'
                | 'v'
                | 'V'
                | 'a'
                | 'A'
                | 'Ω'
                | 'Ω'
                | 'µ'
                | 'μ'
        )
    }) {
        return None;
    }

    Some(
        suffix
            .chars()
            .map(|ch| match ch {
                'µ' | 'μ' => 'u',
                _ => ch,
            })
            .collect(),
    )
}

fn normalize_inferred_si_mantissa(mantissa: &str) -> Option<String> {
    let mut compact = mantissa.replace(' ', "");

    if compact.is_empty() {
        return None;
    }

    let mut ambiguous_separator: Option<char> = None;
    let mut thousands_separator: Option<char> = None;
    let mut thousands_found = false;
    let mut decimal_separator: Option<char> = None;
    let mut decimal_found = false;
    let mut digits = 0usize;
    let chars = compact.chars().collect::<Vec<_>>();

    for index in (0..chars.len()).rev() {
        let ch = chars[index];

        if ch.is_ascii_digit() {
            digits += 1;
            continue;
        }

        if !matches!(ch, '.' | ',') {
            return None;
        }

        match (decimal_separator, thousands_separator, ambiguous_separator) {
            (Some(decimal), Some(thousands), _) => {
                if ch == decimal {
                    if thousands_found || decimal_found {
                        return None;
                    }

                    decimal_found = true;
                } else if ch == thousands {
                    if digits != 3 {
                        return None;
                    }

                    thousands_found = true;
                } else {
                    return None;
                }
            }
            (None, None, Some(ambiguous)) => {
                if ch == ambiguous {
                    thousands_separator = Some(ambiguous);
                    thousands_found = true;
                    decimal_separator = Some(if ch == '.' { ',' } else { '.' });
                } else {
                    decimal_separator = Some(ambiguous);
                    decimal_found = true;
                    thousands_separator = Some(ch);
                    thousands_found = true;
                }
            }
            _ => {
                if (index == 1 && chars[0] == '0') || digits != 3 {
                    decimal_separator = Some(ch);
                    decimal_found = true;
                    thousands_separator = Some(if ch == '.' { ',' } else { '.' });
                } else {
                    ambiguous_separator = Some(ch);
                }
            }
        }

        digits = 0;
    }

    if decimal_separator.is_none() && thousands_separator.is_none() {
        decimal_separator = Some('.');
        thousands_separator = Some(',');
    }

    if let Some(thousands) = thousands_separator {
        compact = compact.replace(thousands, "");
    }

    if let Some(decimal) = decimal_separator {
        compact = compact
            .chars()
            .map(|ch| if ch == decimal { '.' } else { ch })
            .collect();
    }

    Some(compact)
}

fn parse_loader_sim_pin_pairs(pins: &str) -> Vec<(String, String)> {
    pins.split_whitespace()
        .filter_map(|token| {
            token.split_once('=').map(|(symbol_pin, model_pin)| {
                (
                    symbol_pin.to_string(),
                    model_pin.trim_matches('"').to_string(),
                )
            })
        })
        .collect()
}

fn symbol_source_pin_numbers(symbol: &crate::model::Symbol) -> Vec<String> {
    let Some(lib_symbol) = symbol.lib_symbol.as_ref() else {
        return Vec::new();
    };

    let unit_number = symbol.unit.unwrap_or(1);
    let body_style = symbol.body_style.unwrap_or(1);
    let mut pin_numbers = lib_symbol
        .units
        .iter()
        .filter(|unit| unit.unit_number == unit_number && unit.body_style == body_style)
        .flat_map(|unit| unit.draw_items.iter())
        .filter(|item| item.kind == "pin")
        .filter_map(|item| item.number.clone())
        .collect::<Vec<_>>();

    pin_numbers.sort_by(compare_pin_numbers);
    pin_numbers
}

fn compare_pin_numbers(a: &String, b: &String) -> std::cmp::Ordering {
    match (a.parse::<i32>(), b.parse::<i32>()) {
        (Ok(a_number), Ok(b_number)) => a_number.cmp(&b_number),
        _ => a.cmp(b),
    }
}

fn hydrate_resolved_sim_library(
    schematic_path: &Path,
    embedded_files: &[EmbeddedFile],
    symbol: &mut Symbol,
    warnings: &mut Vec<String>,
) -> bool {
    let mut modified = false;
    hydrate_current_value_backed_sim_model(symbol);
    let mut resolved_library =
        resolve_symbol_sim_library_from_embedded_files(schematic_path, embedded_files, symbol);
    let mut resolved_model =
        resolve_symbol_sim_model_from_embedded_files(schematic_path, embedded_files, symbol);

    // upstream: MigrateSimModel reuses an existing Sim.Pins field as-is
    //   (even bare-index values) and only generates a pin map when the
    //   pin-map info is empty; never append a second Sim.Pins field
    let existing_pins_index = symbol
        .properties
        .iter()
        .position(|property| property.key == "Sim.Pins");
    let existing_pins_value = existing_pins_index
        .and_then(|index| symbol.properties.get(index))
        .map(|property| property.value.trim().to_string())
        .unwrap_or_default();
    let should_default_resolved_pins = existing_pins_value.is_empty()
        && symbol.sim_model.as_ref().is_some_and(|sim_model| {
            matches!(
                sim_model.origin,
                Some(
                    crate::model::SimModelOrigin::LibraryReference
                        | crate::model::SimModelOrigin::Ibis
                )
            ) && sim_model.pin_pairs.is_empty()
        });

    if should_default_resolved_pins {
        let source_pins = symbol_source_pin_numbers(symbol);

        if !source_pins.is_empty() {
            let pin_map_value = resolved_model
                .as_ref()
                .filter(|model| source_pins.len() == model.pins.len())
                .map(|model| {
                    source_pins
                        .iter()
                        .zip(model.pins.iter())
                        .map(|(source_pin, model_pin)| format!("{source_pin}={model_pin}"))
                        .collect::<Vec<_>>()
                        .join(" ")
                })
                .unwrap_or_else(|| {
                    source_pins
                        .iter()
                        .enumerate()
                        .map(|(index, source_pin)| format!("{source_pin}={}", index + 1))
                        .collect::<Vec<_>>()
                        .join(" ")
                });

            if let Some(index) = existing_pins_index {
                symbol.properties[index].value = pin_map_value;
            } else {
                let mut pin_map_field = symbol
                    .properties
                    .iter()
                    .find(|property| {
                        matches!(
                            property.key.as_str(),
                            "Sim.Name" | "Sim.Library" | "Sim.Device"
                        )
                    })
                    .cloned()
                    .unwrap_or_else(|| {
                        Property::new_named(PropertyKind::User, "", String::new(), false)
                    });
                pin_map_field.key = "Sim.Pins".to_string();
                pin_map_field.value = pin_map_value;
                symbol.properties.push(pin_map_field);
            }
            symbol.sync_sim_model_from_properties();
            resolved_library = resolve_symbol_sim_library_from_embedded_files(
                schematic_path,
                embedded_files,
                symbol,
            );
            resolved_model = resolve_symbol_sim_model_from_embedded_files(
                schematic_path,
                embedded_files,
                symbol,
            );
            modified = true;
        }
    }

    if let Some(sim_model) = symbol.sim_model.as_mut() {
        sim_model.resolved_library = resolved_library.clone();
        sim_model.resolved_name = resolved_model
            .as_ref()
            .map(|model| model.name.clone())
            .or_else(|| {
                sim_model.library.as_ref().map(|_| {
                    let name = sim_model.name.as_deref().map(str::trim).unwrap_or_default();

                    if name.is_empty() {
                        "unknown".to_string()
                    } else {
                        name.to_string()
                    }
                })
            });
        sim_model.resolved_kind = resolved_model.as_ref().map(|model| model.kind);
        sim_model.resolved_model_type = resolved_model
            .as_ref()
            .and_then(|model| model.model_type.clone());
        sim_model.resolved_ibis_model_type = resolved_model
            .as_ref()
            .and_then(|model| model.ibis_model_type.clone());
        sim_model.resolved_ibis_diff_pin = resolved_model
            .as_ref()
            .and_then(|model| model.diff_pin.clone());
        sim_model.generated_param_pairs = resolved_model
            .as_ref()
            .map(|model| model.params.clone())
            .unwrap_or_default();
        sim_model.generated_pin_names = resolved_model.map(|model| model.pins).unwrap_or_default();

        if sim_model
            .resolved_library
            .as_ref()
            .is_some_and(|library| library.kind == crate::model::SimLibraryKind::Ibis)
        {
            sim_model.origin = Some(crate::model::SimModelOrigin::Ibis);
        }
    }

    if let Some(warning) = unresolved_sim_model_warning(
        schematic_path,
        embedded_files,
        symbol,
        resolved_library.as_ref(),
    ) {
        if !warnings.iter().any(|existing| existing == &warning) {
            warnings.push(warning);
        }
    }

    if let Some(warning) = unresolved_builtin_sim_model_warning(symbol) {
        if !warnings.iter().any(|existing| existing == &warning) {
            warnings.push(warning);
        }
    }

    if symbol.sim_model.is_none()
        || symbol.sim_model.as_ref().is_some_and(|sim_model| {
            sim_model.origin == Some(crate::model::SimModelOrigin::Fields)
                && sim_model.device.is_none()
                && sim_model.model_type.is_none()
                && sim_model.library.is_none()
                && sim_model.name.is_none()
                && sim_model.params.is_none()
        })
    {
        infer_symbol_sim_model(symbol);
    }

    hydrate_current_raw_spice_value(symbol);

    modified
}

fn unresolved_sim_model_warning(
    schematic_path: &Path,
    embedded_files: &[EmbeddedFile],
    symbol: &Symbol,
    resolved_library: Option<&crate::model::ResolvedSimLibrary>,
) -> Option<String> {
    let sim_model = symbol.sim_model.as_ref()?;
    let library_name = sim_model.library.as_deref()?.trim();

    if library_name.is_empty() {
        return None;
    }

    let name = sim_model.name.as_deref().map(str::trim).unwrap_or_default();

    if name.is_empty() {
        return Some("Error loading simulation model: no 'Sim.Name' field".to_string());
    }

    if load_symbol_sim_library_content_from_embedded_files(schematic_path, embedded_files, symbol)
        .is_none()
    {
        let fallback_location = || {
            let locations = expected_missing_sim_library_locations(schematic_path, library_name);

            match locations.as_slice() {
                [only] => only.display().to_string(),
                [first, second] => format!("{}' or '{}'", first.display(), second.display()),
                _ => library_name.to_string(),
            }
        };
        let location = match resolved_library {
            Some(crate::model::ResolvedSimLibrary {
                source: SimLibrarySource::Filesystem(path),
                ..
            }) if !path.exists() => fallback_location(),
            Some(library) => display_sim_library_source(&library.source),
            None => fallback_location(),
        };
        return Some(format!(
            "Simulation model library not found at '{location}'"
        ));
    }

    if resolve_symbol_sim_model_from_embedded_files(schematic_path, embedded_files, symbol)
        .is_none()
    {
        let location = resolved_library
            .map(|library| display_sim_library_source(&library.source))
            .unwrap_or_else(|| library_name.to_string());
        return Some(format!(
            "Error loading simulation model: could not find base model '{name}' in library '{location}'"
        ));
    }

    None
}

fn display_sim_library_source(source: &SimLibrarySource) -> String {
    match source {
        SimLibrarySource::Filesystem(path) => path.display().to_string(),
        SimLibrarySource::SchematicEmbedded { name }
        | SimLibrarySource::SymbolEmbedded { name } => name.clone(),
    }
}

fn unresolved_builtin_sim_model_warning(symbol: &Symbol) -> Option<String> {
    let sim_model = symbol.sim_model.as_ref()?;

    if sim_model.library.is_some() {
        return None;
    }

    let device = sim_model.device.as_deref()?.trim();
    let model_type = sim_model.model_type.as_deref()?.trim();

    if device.is_empty()
        || model_type.is_empty()
        || is_supported_builtin_sim_type(device, model_type)
    {
        return None;
    }

    let reference = symbol
        .properties
        .iter()
        .find(|property| property.kind == PropertyKind::SymbolReference)
        .map(|property| property.value.as_str())
        .unwrap_or_default();

    if reference.is_empty() {
        Some("No simulation model definition found.".to_string())
    } else {
        Some(format!(
            "No simulation model definition found for symbol '{}'.",
            reference
        ))
    }
}

fn is_supported_builtin_sim_type(device: &str, model_type: &str) -> bool {
    let device = device.trim();
    let model_type = model_type.trim();

    match (device, model_type) {
        ("R", "" | "POT" | "=") => true,
        ("C" | "L", "" | "=") => true,
        ("K", "") => true,
        ("TLINE", "" | "RLGC") => true,
        ("SW", "V" | "I") => true,
        ("D", "") => true,
        ("NPN" | "PNP", "VBIC" | "GUMMELPOON" | "HICUM2" | "HICUML2") => true,
        ("NJFET" | "PJFET", "SHICHMANHODGES" | "PARKERSKELLERN") => true,
        ("NMES" | "PMES", "STATZ" | "YTTERDAL" | "HFET1" | "HFET2") => true,
        (
            "NMOS" | "PMOS",
            "VDMOS" | "MOS1" | "MOS2" | "MOS3" | "BSIM1" | "BSIM2" | "MOS6" | "BSIM3" | "MOS9"
            | "B4SOI" | "BSIM4" | "B3SOIFD" | "B3SOIDD" | "B3SOIPD" | "HISIM2" | "HISIMHV1"
            | "HISIMHV2",
        ) => true,
        (
            "V" | "I",
            "DC" | "SIN" | "PULSE" | "EXP" | "AM" | "SFFM" | "PWL" | "WHITENOISE" | "PINKNOISE"
            | "BURSTNOISE" | "RANDUNIFORM" | "RANDGAUSSIAN" | "RANDEXP" | "RANDPOISSON" | "TRNOISE"
            | "TRRANDOM" | "=",
        ) => true,
        ("E" | "F" | "G" | "H" | "SUBCKT" | "XSPICE", "") => true,
        _ => false,
    }
}

fn take_symbol_user_field(symbol: &mut crate::model::Symbol, key: &str) -> Option<Property> {
    let index = symbol
        .properties
        .iter()
        .position(|property| property.kind.is_user_field() && property.key == key)?;
    Some(symbol.properties.remove(index))
}

fn legacy_spice_pin_map_field(mut property: Property) -> Property {
    let pin_map = property
        .value
        .split(|ch: char| matches!(ch, '{' | '}' | ':' | ',' | ';') || ch.is_whitespace())
        .filter(|token| !token.is_empty())
        .enumerate()
        .map(|(index, token)| {
            let symbol_pin = token.parse::<i32>().unwrap_or(1);
            format!("{symbol_pin}={}", index + 1)
        })
        .collect::<Vec<_>>()
        .join(" ");
    property.value = pin_map;
    property
}

fn default_sim_pins_field(mut property: Property, source_pins: &[String]) -> Property {
    property.value = source_pins
        .iter()
        .enumerate()
        .map(|(index, symbol_pin)| format!("{symbol_pin}={}", index + 1))
        .collect::<Vec<_>>()
        .join(" ");
    property
}

fn sim_params_field_value_escape(model: &str) -> String {
    model.replace('"', "\\\"")
}

struct LegacySourceModel {
    kind: &'static str,
    params: Vec<(&'static str, String)>,
}

fn format_sim_param_pair(name: &str, value: &str) -> String {
    if value
        .chars()
        .any(|ch| ch.is_whitespace() || matches!(ch, '"' | '\\'))
    {
        let escaped = value.replace('\\', "\\\\").replace('"', "\\\"");
        format!(r#"{name}="{escaped}""#)
    } else {
        format!("{name}={}", convert_spice_value_to_si(value))
    }
}

// upstream: SIM_VALUE::ConvertNotation(SPICE -> SI) as applied by
//   SIM_MODEL::SetParamValue for non-plain values: parse the SPICE
//   significand/exponent/unit-prefix, then format with the SI prefix
//   reduction and {:g} significand
// parity_status: partial
// local_kind: upstream-native
// divergence: f64 arithmetic instead of fast_float/from_chars; {:g}
//   formatting approximated (6 significant digits)
// local_only_reason: none
// replaced_by: none
// remove_when: none
fn convert_spice_value_to_si(value: &str) -> String {
    // upstream plainNumber fast path: digits and '.' only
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
    let mut exponent: i32 = 0;
    let mantissa_end = index;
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
    let significand_text = &value[..mantissa_end];
    let suffix = value[index..].to_ascii_lowercase();
    let prefix_exponent = if suffix.is_empty() {
        0
    } else if suffix.starts_with("meg") {
        6
    } else {
        match suffix.as_bytes()[0] {
            b'f' => -15,
            b'p' => -12,
            b'n' => -9,
            b'u' => -6,
            b'm' => -3,
            b'k' => 3,
            b'g' => 9,
            b't' => 12,
            _ => 0,
        }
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
        ("M", 6)
    } else if (9..12).contains(&total_exponent) {
        ("G", 9)
    } else if (12..15).contains(&total_exponent) {
        ("T", 12)
    } else if (15..18).contains(&total_exponent) {
        ("P", 15)
    } else if (18..=21).contains(&total_exponent) {
        ("E", 18)
    } else {
        ("", 0)
    };
    let Ok(significand) = significand_text.parse::<f64>() else {
        return value.to_string();
    };
    let scaled = significand * 10f64.powi(total_exponent - reduction);
    format!("{}{}", format_sim_g(scaled), prefix)
}

// upstream: fmt "{:g}" (default precision 6) approximation
pub(crate) fn format_sim_g(value: f64) -> String {
    if value == 0.0 {
        return "0".to_string();
    }
    let exponent = value.abs().log10().floor() as i32;
    if (-4..6).contains(&exponent) {
        let decimals = (5 - exponent).max(0) as usize;
        let text = format!("{value:.decimals$}");
        let text = text.trim_end_matches('0').trim_end_matches('.');
        return if text.is_empty() || text == "-" {
            "0".to_string()
        } else {
            text.to_string()
        };
    }
    let mantissa = value / 10f64.powi(exponent);
    let text = format!("{mantissa:.5}");
    let text = text.trim_end_matches('0').trim_end_matches('.');
    format!("{text}e{exponent:+03}")
}

fn parse_legacy_dc_model_value(model: &str) -> Option<String> {
    let tokens = model
        .split(|ch: char| matches!(ch, '(' | ')') || ch.is_whitespace())
        .filter(|token| !token.is_empty())
        .collect::<Vec<_>>();

    if tokens.len() == 2 && tokens[0].eq_ignore_ascii_case("dc") {
        return Some(tokens[1].to_string());
    }

    None
}

fn parse_legacy_source_model(model: &str) -> Option<LegacySourceModel> {
    let open = model.find('(')?;
    let close = model.rfind(')')?;

    if close <= open {
        return None;
    }

    let kind = model[..open].trim();

    if kind.eq_ignore_ascii_case("pwl") {
        return Some(LegacySourceModel {
            kind: "PWL",
            params: vec![("pwl", model[open + 1..close].trim().to_string())],
        });
    }

    let args = model[open + 1..close]
        .split(|ch: char| matches!(ch, ' ' | '\t' | '\n' | '\r' | ','))
        .filter(|token| !token.is_empty())
        .map(|token| token.to_string())
        .collect::<Vec<_>>();

    let param_names = match kind.to_ascii_uppercase().as_str() {
        "SIN" => Some(("SIN", &["dc", "ampl", "f", "td", "theta", "phase"][..])),
        "PULSE" => Some((
            "PULSE",
            &["y1", "y2", "td", "tr", "tf", "tw", "per", "np"][..],
        )),
        "EXP" => Some(("EXP", &["y1", "y2", "td1", "tau1", "td2", "tau2"][..])),
        "AM" => Some((
            "AM",
            &["vo", "vmo", "vma", "fm", "fc", "td", "phasem", "phasec"][..],
        )),
        "SFFM" => Some((
            "SFFM",
            &["vo", "va", "fm", "mdi", "fc", "phasem", "phasec"][..],
        )),
        "WHITENOISE" => Some(("WHITENOISE", &["rms", "dt", "ac", "ph"][..])),
        // upstream: TRNOISE is the SPICE function name shared by the
        //   noise model types; iteration picks WHITENOISE first
        "TRNOISE" => Some(("WHITENOISE", &["rms", "dt", "ac", "ph"][..])),
        "PINKNOISE" => Some(("PINKNOISE", &["rms", "slope", "dt"][..])),
        "BURSTNOISE" => Some(("BURSTNOISE", &["ampl", "tcapt", "temit"][..])),
        "RANDUNIFORM" => Some(("RANDUNIFORM", &["ts", "td", "range", "offset"][..])),
        // upstream: TRRANDOM is the shared SPICE function name for the
        //   RAND* types; iteration picks RANDUNIFORM first
        "TRRANDOM" => Some(("RANDUNIFORM", &["ts", "td", "range", "offset"][..])),
        "RANDGAUSSIAN" => Some(("RANDGAUSSIAN", &["ts", "td", "stddev", "mean"][..])),
        "RANDEXP" => Some(("RANDEXP", &["ts", "td", "mean", "offset"][..])),
        "RANDPOISSON" => Some(("RANDPOISSON", &["ts", "td", "lambda", "offset"][..])),
        _ => None,
    }?;

    let (kind, names) = param_names;
    let params = names
        .iter()
        .zip(args)
        .map(|(name, value)| (*name, value))
        .collect::<Vec<_>>();

    Some(LegacySourceModel { kind, params })
}

fn migrated_sim_pins_value(prefix: &str, source_pins: &[String], pin_indexes: &[&str]) -> String {
    let is_passive = prefix.starts_with('R') || prefix.starts_with('L') || prefix.starts_with('C');

    if is_passive && pin_indexes.len() == 2 && source_pins.len() == 2 {
        if pin_indexes[0] == "2" {
            return format!("{}=- {}=+", source_pins[0], source_pins[1]);
        }

        return format!("{}=+ {}=-", source_pins[0], source_pins[1]);
    }

    source_pins
        .iter()
        .zip(pin_indexes.iter())
        .map(|(symbol_pin, model_pin)| format!("{symbol_pin}={model_pin}"))
        .collect::<Vec<_>>()
        .join(" ")
}

// Upstream parity: local helper for the current-sheet page-state half of reused-screen switching.
// This helper exists because the Rust loader stores selected occurrence page metadata on `Screen`
// and `LoadedSheetPath` instead of KiCad's owning screen/project objects. Remaining divergence is
// blocked on richer reused-screen/current-sheet state beyond the current page fields and variants.
pub(crate) fn refresh_current_screen_page_state(
    schematics: &mut [Schematic],
    sheet_paths: &[LoadedSheetPath],
    previous_instance_path: &str,
    next_instance_path: &str,
) {
    let previous = sheet_paths
        .iter()
        .find(|sheet_path| sheet_path.instance_path == previous_instance_path);
    let next = sheet_paths
        .iter()
        .find(|sheet_path| sheet_path.instance_path == next_instance_path);

    if let Some(previous) = previous {
        let previous_occurrence_count_exceeds_one = sheet_paths
            .iter()
            .filter(|sheet_path| sheet_path.schematic_path == previous.schematic_path)
            .nth(1)
            .is_some();
        let switching_schematic = next
            .map(|next| next.schematic_path != previous.schematic_path)
            .unwrap_or(true);

        if previous_occurrence_count_exceeds_one && switching_schematic {
            if let Some(schematic) = schematics
                .iter_mut()
                .find(|schematic| schematic.path == previous.schematic_path)
            {
                schematic.screen.page_number = None;
                schematic.screen.page_count = None;
                schematic.screen.virtual_page_number = None;
            }
        }
    }

    if let Some(next) = next {
        let next_occurrence_count_exceeds_one = sheet_paths
            .iter()
            .filter(|sheet_path| sheet_path.schematic_path == next.schematic_path)
            .nth(1)
            .is_some();

        if next_occurrence_count_exceeds_one {
            if let Some(schematic) = schematics
                .iter_mut()
                .find(|schematic| schematic.path == next.schematic_path)
            {
                schematic.screen.page_number = next
                    .page
                    .clone()
                    .or_else(|| Some(next.sheet_number.to_string()));
                schematic.screen.page_count = Some(next.sheet_count);
                schematic.screen.virtual_page_number = Some(next.sheet_number);
            }
        }
    }
}

fn sort_loaded_sheet_paths(sheet_paths: &mut [LoadedSheetPath]) {
    let original_order: HashMap<String, usize> = sheet_paths
        .iter()
        .enumerate()
        .map(|(index, path)| (path.instance_path.clone(), index))
        .collect();

    // Decorate-sort key mirroring compare_loaded_sheet_paths:
    // Some(page) before None, numeric pages (i64 parse) before
    // text pages, then original index, instance path, schematic path.
    sheet_paths.sort_by_cached_key(|path| {
        let (page_rank, page_key) = match &path.page {
            Some(page) => (0u8, page_sort_key(page)),
            None => (1u8, page_sort_key("")),
        };
        (
            page_rank,
            page_key,
            original_order.get(&path.instance_path).copied(),
            path.instance_path.clone(),
            path.schematic_path.clone(),
        )
    });
}

#[derive(Clone, PartialEq, Eq, PartialOrd, Ord)]
enum PageSortKey {
    Numeric(i64),
    Text(Vec<PageSortChunk>),
}

#[derive(Clone)]
enum PageSortChunk {
    Char(char),
    Num(char, String),
}

impl PartialEq for PageSortChunk {
    fn eq(&self, other: &Self) -> bool {
        match (self, other) {
            (PageSortChunk::Char(a), PageSortChunk::Char(b)) => a == b,
            (PageSortChunk::Num(_, a), PageSortChunk::Num(_, b)) => a == b,
            _ => false,
        }
    }
}

impl Eq for PageSortChunk {}

impl PartialOrd for PageSortChunk {
    fn partial_cmp(&self, other: &Self) -> Option<std::cmp::Ordering> {
        Some(self.cmp(other))
    }
}

impl Ord for PageSortChunk {
    fn cmp(&self, other: &Self) -> std::cmp::Ordering {
        match (self, other) {
            (PageSortChunk::Char(a), PageSortChunk::Char(b)) => a.cmp(b),
            (PageSortChunk::Num(_, a), PageSortChunk::Num(_, b)) => {
                a.len().cmp(&b.len()).then_with(|| a.cmp(b))
            }
            (PageSortChunk::Num(first, _), PageSortChunk::Char(b)) => first.cmp(b),
            (PageSortChunk::Char(a), PageSortChunk::Num(first, _)) => a.cmp(first),
        }
    }
}

fn page_sort_key(page: &str) -> PageSortKey {
    if let Ok(number) = page.parse::<i64>() {
        return PageSortKey::Numeric(number);
    }
    let mut chunks = Vec::new();
    let mut chars = page.chars().peekable();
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
            chunks.push(PageSortChunk::Num(first, normalized.to_string()));
        } else {
            chunks.push(PageSortChunk::Char(ch));
        }
    }
    PageSortKey::Text(chunks)
}

pub(crate) fn property_matches_upper_name(property: &Property, upper: &str) -> bool {
    if property.kind.is_mandatory() {
        property.kind.canonical_key().eq_ignore_ascii_case(upper)
    } else {
        property.key.eq_ignore_ascii_case(upper)
    }
}

#[allow(dead_code)]
pub(crate) fn canonical_text_var_name(property: &Property) -> String {
    if property.kind.is_mandatory() {
        property.kind.canonical_key().to_ascii_uppercase()
    } else {
        property.key.to_ascii_uppercase()
    }
}

#[derive(Clone, Debug)]
pub(crate) struct ResolvedSheetTextState {
    pub properties: Vec<Property>,
    pub excluded_from_sim: bool,
    pub in_bom: bool,
    pub on_board: bool,
    pub dnp: bool,
}

#[derive(Clone, Debug)]
pub(crate) struct ResolvedSymbolTextState {
    pub properties: Vec<Property>,
}

/// True when `path` equals `ancestor` or starts with
/// `ancestor + "/"`, without allocating the suffixed string.
pub(crate) fn path_is_self_or_descendant(path: &str, ancestor: &str) -> bool {
    match path.strip_prefix(ancestor) {
        Some(rest) => rest.is_empty() || rest.starts_with('/'),
        None => false,
    }
}

// upstream: SCH_SHEET_PATH parent chain (m_sheets pop_back; the parent
//   path is the prefix without the last sheet)
// parity_status: partial
// local_kind: upstream-native
// divergence: exact prefix pop when symbol-path prefixes are
//   well-formed; the longest equal-or-ancestor fallback (last max
//   wins) preserves legacy loads whose parent symbol path has no
//   exact loaded entry. Single owner for hierarchy parent facts —
//   loader finalization, text-var resolution, core rebuild, and
//   connectivity must not re-derive this scan.
pub(crate) fn parent_loaded_sheet_path<'a>(
    sheet_paths: &'a [LoadedSheetPath],
    loaded_path: &LoadedSheetPath,
) -> Option<&'a LoadedSheetPath> {
    // A one-segment symbol path is a top-level occurrence under the virtual
    // root (upstream `SCH_SHEET_PATH::Path()` strips the niluuid virtual
    // root, so a top-level sheet's path is exactly its own uuid); it has no
    // parent occurrence.
    if !loaded_path
        .symbol_path
        .trim_start_matches('/')
        .contains('/')
    {
        return None;
    }
    let parent_symbol_path = loaded_path
        .symbol_path
        .rsplit_once('/')
        .map(|(parent, _)| parent)
        .unwrap_or_default();
    sheet_paths
        .iter()
        .filter(|candidate| {
            path_is_self_or_descendant(parent_symbol_path, &candidate.symbol_path)
        })
        .max_by_key(|candidate| candidate.symbol_path.len())
}

fn find_sheet_for_loaded_path<'a>(
    schematics: &'a [Schematic],
    sheet_paths: &'a [LoadedSheetPath],
    loaded_path: &'a LoadedSheetPath,
) -> Option<&'a crate::model::Sheet> {
    if loaded_path.instance_path.is_empty() {
        return None;
    }

    let parent_sheet_path = parent_loaded_sheet_path(sheet_paths, loaded_path)?;
    let parent = schematics
        .iter()
        .find(|schematic| schematic.path == parent_sheet_path.schematic_path)?;

    parent.screen.items.iter().find_map(|item| match item {
        SchItem::Sheet(sheet) if sheet.uuid == loaded_path.sheet_uuid => Some(sheet),
        _ => None,
    })
}

// upstream: SCH_IO_KICAD_SEXPR::LoadSchematicFile root `SCH_SHEET` construction
// parity_status: partial
// local_kind: local-only-transitional
// divergence: upstream owns a real root `SCH_SHEET` whose constructor creates empty Sheetname /
//   Sheetfile fields and whose file name is made relative to the project path
//   (relPath.MakeRelativeTo( Project().GetProjectPath() )); the local loader keeps no root
//   sheet object, so its fields are synthesized here. Relative computation is lexical
//   without wxFileName volume/symlink handling; project path comes from the loaded companion
//   project when present, otherwise the process cwd (KiCad's dummy-project path)
// local_only_reason: the loaded hierarchy has no root `Sheet` item to read fields from
// replaced_by: a loader-owned root sheet object
// remove_when: `LoadedSheetPath` resolves the root to a real sheet with fields
pub(crate) fn root_sheet_fields(
    loaded_path: &LoadedSheetPath,
    project_dir: Option<&std::path::Path>,
) -> Option<Vec<Property>> {
    if !loaded_path.instance_path.is_empty() {
        return None;
    }

    let file_name = root_sheet_file_name(&loaded_path.schematic_path, project_dir);

    Some(vec![
        Property::new(PropertyKind::SheetName, String::new()),
        Property::new(PropertyKind::SheetFile, file_name),
    ])
}

// upstream: wxFileName::MakeRelativeTo() lexical form
// parity_status: partial
// local_kind: upstream-native
// divergence: no volume/symlink resolution beyond absolutizing against cwd
// local_only_reason: none
// replaced_by: none
// remove_when: none
fn root_sheet_file_name(schematic_path: &std::path::Path, project_dir: Option<&std::path::Path>) -> String {
    fn absolutize(path: &std::path::Path) -> std::path::PathBuf {
        if let Ok(canonical) = std::fs::canonicalize(path) {
            return canonical;
        }
        let base = if path.is_absolute() {
            path.to_path_buf()
        } else {
            std::env::current_dir()
                .unwrap_or_else(|_| std::path::PathBuf::from("."))
                .join(path)
        };
        let mut normalized = std::path::PathBuf::new();
        for component in base.components() {
            match component {
                std::path::Component::CurDir => {}
                std::path::Component::ParentDir => {
                    normalized.pop();
                }
                other => normalized.push(other.as_os_str()),
            }
        }
        normalized
    }

    let target = absolutize(schematic_path);
    let Some(base) = project_dir
        .map(absolutize)
        .or_else(|| std::env::current_dir().ok().map(|cwd| absolutize(&cwd)))
    else {
        return target
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_default();
    };

    let target_parts: Vec<String> = target
        .components()
        .map(|c| c.as_os_str().to_string_lossy().into_owned())
        .collect();
    let base_parts: Vec<String> = base
        .components()
        .map(|c| c.as_os_str().to_string_lossy().into_owned())
        .collect();

    let mut common = 0;
    while common < target_parts.len().min(base_parts.len())
        && target_parts[common] == base_parts[common]
    {
        common += 1;
    }

    let mut parts: Vec<String> = Vec::new();
    for _ in common..base_parts.len() {
        parts.push("..".to_string());
    }
    parts.extend(target_parts[common..].iter().cloned());

    if parts.is_empty() {
        String::new()
    } else {
        parts.join("/")
    }
}

pub(crate) fn resolved_sheet_text_state(
    schematics: &[Schematic],
    sheet_paths: &[LoadedSheetPath],
    loaded_path: &LoadedSheetPath,
    current_variant: Option<&str>,
) -> Option<ResolvedSheetTextState> {
    let sheet = find_sheet_for_loaded_path(schematics, sheet_paths, loaded_path)?;
    let mut state = ResolvedSheetTextState {
        properties: sheet.properties.clone(),
        excluded_from_sim: sheet.excluded_from_sim,
        in_bom: sheet.in_bom,
        on_board: sheet.on_board,
        dnp: sheet.dnp,
    };

    let Some(variant_name) = current_variant else {
        return Some(state);
    };
    let Some(instance) = sheet
        .instances
        .iter()
        .find(|instance| instance.path == loaded_path.instance_path)
    else {
        return Some(state);
    };
    let Some(variant) = instance.variants.get(variant_name) else {
        return Some(state);
    };

    state.excluded_from_sim = variant.excluded_from_sim;
    state.in_bom = variant.in_bom;
    state.on_board = variant.on_board;
    state.dnp = variant.dnp;

    for (name, value) in &variant.fields {
        if let Some(existing) = state.properties.iter_mut().find(|property| {
            property.kind.is_user_field() && property.key.eq_ignore_ascii_case(name)
        }) {
            existing.value = value.clone();
            continue;
        }

        if let Some(existing) = state.properties.iter_mut().find(|property| {
            property.kind.is_mandatory() && property.kind.canonical_key().eq_ignore_ascii_case(name)
        }) {
            existing.value = value.clone();
            continue;
        }

        state.properties.push(Property::new_named(
            PropertyKind::SheetUser,
            name,
            value.clone(),
            false,
        ));
    }

    Some(state)
}

fn resolved_sheet_flags(
    schematics: &[Schematic],
    sheet_paths: &[LoadedSheetPath],
    loaded_path: &LoadedSheetPath,
    current_variant: Option<&str>,
) -> Option<(bool, bool, bool, bool)> {
    let sheet = find_sheet_for_loaded_path(schematics, sheet_paths, loaded_path)?;
    let mut flags = (
        sheet.excluded_from_sim,
        sheet.in_bom,
        sheet.on_board,
        sheet.dnp,
    );
    if let Some(variant) = current_variant.and_then(|variant_name| {
        sheet
            .instances
            .iter()
            .find(|instance| instance.path == loaded_path.instance_path)
            .and_then(|instance| instance.variants.get(variant_name))
    }) {
        flags = (
            variant.excluded_from_sim,
            variant.in_bom,
            variant.on_board,
            variant.dnp,
        );
    }
    Some(flags)
}

pub(crate) fn resolved_sheet_on_board(
    schematics: &[Schematic],
    sheet_paths: &[LoadedSheetPath],
    loaded_path: &LoadedSheetPath,
    current_variant: Option<&str>,
) -> Option<bool> {
    resolved_sheet_flags(schematics, sheet_paths, loaded_path, current_variant).map(|flags| flags.2)
}

fn ordered_sheet_paths<'a>(
    sheet_paths: &'a [LoadedSheetPath],
    current_path: &'a LoadedSheetPath,
) -> impl Iterator<Item = &'a LoadedSheetPath> {
    std::iter::once(current_path).chain(
        sheet_paths
            .iter()
            .filter(move |sheet_path| sheet_path.instance_path != current_path.instance_path),
    )
}

fn upsert_symbol_state_property(properties: &mut Vec<Property>, kind: PropertyKind, value: String) {
    let canonical = kind.canonical_key();

    if let Some(property) = properties.iter_mut().find(|property| property.kind == kind) {
        property.value = value;
        return;
    }

    if let Some(property) = properties
        .iter_mut()
        .find(|property| property_matches_upper_name(property, &canonical))
    {
        property.value = value;
        return;
    }

    properties.push(Property::new(kind, value));
}

// Upstream parity: reduced local helper for the symbol-field branch of `SCH_SYMBOL::ResolveTextVar`
// on the loader shown-text path. This is not a 1:1 upstream routine because the Rust loader
// resolves from loaded symbol instances instead of KiCad's live hierarchy objects, but it is
// needed so cross-referenced symbol fields can follow the same occurrence/variant state as the
// current loader. Remaining divergence is broader net/sim/cross-reference semantics outside this
// direct field lookup slice.
// upstream: SCH_FIELD::getUnescapedText (sch_field.cpp) — REFERENCE via
//   GetRef(path), variant fields per path, all other fields shared text
// parity_status: partial
// local_kind: upstream-native
// divergence: occurrence state is projected through occurrence_base +
//   instance lookup instead of live SCH_SYMBOL field objects
// local_only_reason: none
// replaced_by: none
// remove_when: none
pub(crate) fn resolved_symbol_text_state(
    symbol: &Symbol,
    instance_path: &str,
    current_variant: Option<&str>,
) -> ResolvedSymbolTextState {
    let mut state = ResolvedSymbolTextState {
        properties: symbol
            .occurrence_base
            .as_ref()
            .map(|base| base.properties.clone())
            .unwrap_or_else(|| symbol.properties.clone()),
    };

    let Some(instance) = symbol
        .instances
        .iter()
        .find(|instance| instance.path == instance_path)
    else {
        return state;
    };

    if let Some(reference) = instance.reference.as_ref() {
        upsert_symbol_state_property(
            &mut state.properties,
            PropertyKind::SymbolReference,
            reference.clone(),
        );
    }

    // upstream: SCH_SYMBOL_INSTANCE::m_Value/m_Footprint are legacy
    //   ("Do not use. This is now handled by variants", sch_symbol.h);
    //   shown value/footprint come from the shared field text (the
    //   parser applies per-symbol instance tokens to the field
    //   directly, last entry wins) or from variant fields below.
    //   Per-occurrence instance values must therefore NOT overlay here:
    //   on reused screens every occurrence shows the shared field text.
    let _ = &instance.value;
    let _ = &instance.footprint;

    let Some(variant_name) = current_variant else {
        return state;
    };
    let Some(variant) = instance.variants.get(variant_name) else {
        return state;
    };

    for (name, value) in &variant.fields {
        let name_upper = name.to_ascii_uppercase();
        if let Some(existing) = state
            .properties
            .iter_mut()
            .find(|property| property_matches_upper_name(property, &name_upper))
        {
            existing.value = value.clone();
            continue;
        }

        let mut property = Property::new_named(PropertyKind::User, name, value.clone(), false);
        property.ordinal = state.properties.iter().fold(42, |ordinal, property| {
            ordinal.max(property.sort_ordinal() + 1)
        });
        state.properties.push(property);
    }

    state
}

// upstream: SCH_SYMBOL::GetRef( aPath, false ) — instance reference from
//   the occurrence text state, falling back to UTIL::GetRefDesUnannotated
//   (prefix with trailing digits/question marks stripped, plus "?")
// parity_status: partial
// local_kind: upstream-native
// divergence: state properties already carry instance/variant resolution;
//   the live m_instances lookup of upstream is projected through them
// local_only_reason: none
// replaced_by: none
// remove_when: none
fn symbol_short_reference(symbol: &crate::model::Symbol, state: &ResolvedSymbolTextState) -> String {
    let reference =
        resolved_text_property_value(&state.properties, "Reference").unwrap_or_default();
    if !reference.is_empty() {
        return reference;
    }
    let mut prefix = symbol.prefix.as_str();
    while let Some(last) = prefix.chars().last() {
        if last.is_ascii_digit() || last == '?' {
            prefix = &prefix[..prefix.len() - last.len_utf8()];
        } else {
            break;
        }
    }
    format!("{prefix}?")
}

// upstream: SCH_SYMBOL::ResolveTextVar() branches after the field loop
//   (sch_symbol.cpp) — SIM.* tokens resolve empty, unset template field
//   names resolve empty, then FOOTPRINT_LIBRARY / FOOTPRINT_NAME split
//   the footprint field on ':', UNIT is SubReference(GetUnitSelection()),
//   SHORT_REFERENCE is GetRef(path, false) with the unannotated
//   prefix+"?" fallback, SYMBOL_LIBRARY/SYMBOL_NAME split the lib id,
//   SYMBOL_DESCRIPTION/SYMBOL_KEYWORDS read the library symbol, and
//   EXCLUDE_FROM_BOM/BOARD/SIM + DNP fire when the sheet path or the
//   symbol itself is excluded. Token matching is case-sensitive
//   (IsSameAs), unlike the case-insensitive field loop before it.
// parity_status: partial
// local_kind: upstream-native
// divergence: OP(...) tokens are handled by resolve_symbol_op_text_var
//   ahead of this resolver (no-operating-point-data placeholders only);
//   the rule-area contribution to
//   ResolveExcluded* locates the symbol by pointer identity in its
//   schematic (clone-projected symbols miss it); footprint/description/
//   keyword texts resolve nested tokens through the sheet/schematic chain
//   only, and field-loop values are returned raw (single-pass expansion)
// local_only_reason: none
// replaced_by: none
// remove_when: none
pub(crate) fn resolve_symbol_special_text_var(
    schematics: &[Schematic],
    sheet_paths: &[LoadedSheetPath],
    loaded_path: &LoadedSheetPath,
    project: Option<&LoadedProjectSettings>,
    current_variant: Option<&str>,
    symbol: &crate::model::Symbol,
    state: &ResolvedSymbolTextState,
    token: &str,
) -> Option<String> {
    if matches!(
        token,
        "SIM.DEVICE" | "SIM.TYPE" | "SIM.PINS" | "SIM.PARAMS" | "SIM.LIBRARY" | "SIM.NAME"
    ) {
        return Some(String::new());
    }

    if let Some(settings) = project {
        for name in &settings.schematic.template_field_names {
            if token == name || token == name.to_ascii_uppercase() {
                return Some(String::new());
            }
        }
    }

    let resolve_nested = |text: &str| {
        resolve_text_variables(
            text,
            &|nested| {
                resolve_sheet_text_var(
                    schematics,
                    sheet_paths,
                    loaded_path,
                    project,
                    current_variant,
                    nested,
                    0,
                )
                .or_else(|| {
                    resolve_schematic_text_var(
                        schematics,
                        loaded_path,
                        project,
                        current_variant,
                        nested,
                    )
                })
            },
            0,
        )
    };

    match token {
        "FOOTPRINT_LIBRARY" | "FOOTPRINT_NAME" => {
            let footprint =
                resolved_text_property_value(&state.properties, "Footprint").unwrap_or_default();
            let footprint = resolve_nested(&footprint);
            let mut parts = footprint.split(':');
            if token == "FOOTPRINT_LIBRARY" {
                Some(parts.next().unwrap_or_default().to_string())
            } else {
                Some(parts.nth(1).unwrap_or_default().to_string())
            }
        }
        "UNIT" => {
            let unit = symbol
                .instances
                .iter()
                .find(|instance| instance.path == loaded_path.instance_path)
                .and_then(|instance| instance.unit)
                .or(symbol.unit)
                .unwrap_or(0);
            Some(crate::connectivity::schematic_subreference(project, unit))
        }
        "SHORT_REFERENCE" => Some(symbol_short_reference(symbol, state)),
        "SYMBOL_LIBRARY" | "SYMBOL_NAME" => {
            let lib_id = if !symbol.lib_id.is_empty() {
                symbol.lib_id.as_str()
            } else {
                symbol
                    .lib_symbol
                    .as_ref()
                    .map(|lib_symbol| lib_symbol.lib_id.as_str())
                    .unwrap_or_default()
            };
            match lib_id.split_once(':') {
                Some((nickname, _)) if token == "SYMBOL_LIBRARY" => {
                    Some(nickname.to_string())
                }
                Some((_, item_name)) if token == "SYMBOL_NAME" => Some(item_name.to_string()),
                _ if token == "SYMBOL_NAME" => Some(lib_id.to_string()),
                _ => Some(String::new()),
            }
        }
        "SYMBOL_DESCRIPTION" => {
            let raw = symbol
                .lib_symbol
                .as_ref()
                .and_then(|lib_symbol| {
                    lib_symbol
                        .properties
                        .iter()
                        .find(|property| {
                            property.kind == crate::model::PropertyKind::SymbolDescription
                        })
                        .map(|property| property.value.clone())
                        .filter(|value| !value.is_empty())
                        .or_else(|| lib_symbol.description.clone())
                })
                .unwrap_or_default();
            Some(resolve_nested(&raw))
        }
        "SYMBOL_KEYWORDS" => {
            let raw = symbol
                .lib_symbol
                .as_ref()
                .and_then(|lib_symbol| lib_symbol.keywords.clone())
                .unwrap_or_default();
            Some(resolve_nested(&raw))
        }
        "EXCLUDE_FROM_BOM" | "EXCLUDE_FROM_BOARD" | "EXCLUDE_FROM_SIM" | "DNP" => {
            // upstream: aPath->GetExcluded*(variant) (sheet chain, via the
            //   sheet resolver) OR this->ResolveExcluded*(path, variant);
            //   the symbol side reads the variant override, then the
            //   occurrence base, then the placed symbol flags
            let own_excluded = {
                let variant_flags = current_variant.and_then(|variant_name| {
                    symbol
                        .instances
                        .iter()
                        .find(|instance| instance.path == loaded_path.instance_path)
                        .and_then(|instance| instance.variants.get(variant_name))
                });
                let base = symbol.occurrence_base.as_deref();
                match token {
                    "EXCLUDE_FROM_BOM" => !variant_flags.map_or(
                        base.map_or(symbol.in_bom, |base| base.in_bom),
                        |variant| variant.in_bom,
                    ),
                    "EXCLUDE_FROM_BOARD" => !variant_flags.map_or(
                        base.map_or(symbol.on_board, |base| base.on_board),
                        |variant| variant.on_board,
                    ),
                    "EXCLUDE_FROM_SIM" => variant_flags.map_or(
                        base.map_or(symbol.excluded_from_sim, |base| base.excluded_from_sim),
                        |variant| variant.excluded_from_sim,
                    ),
                    _ => variant_flags.map_or(
                        base.map_or(symbol.dnp, |base| base.dnp),
                        |variant| variant.dnp,
                    ),
                }
            };
            let excluded_text = match token {
                "EXCLUDE_FROM_BOM" => "Excluded from BOM",
                "EXCLUDE_FROM_BOARD" => "Excluded from board",
                "EXCLUDE_FROM_SIM" => "Excluded from simulation",
                _ => "DNP",
            };
            if own_excluded {
                return Some(excluded_text.to_string());
            }
            // upstream: ResolveExcluded* also fires when any rule area in
            //   the symbol's rule-area cache carries the flag (the cache is
            //   occurrence-scoped through cached_point_inputs)
            let rule_area_excluded = {
                let flag = match token {
                    "EXCLUDE_FROM_BOM" => crate::connectivity::ReducedRuleAreaExcludeFlag::Bom,
                    "EXCLUDE_FROM_BOARD" => {
                        crate::connectivity::ReducedRuleAreaExcludeFlag::Board
                    }
                    "EXCLUDE_FROM_SIM" => crate::connectivity::ReducedRuleAreaExcludeFlag::Sim,
                    _ => crate::connectivity::ReducedRuleAreaExcludeFlag::Dnp,
                };
                schematics
                    .iter()
                    .find(|schematic| schematic.path == loaded_path.schematic_path)
                    .and_then(|schematic| {
                        let item_index = schematic.screen.items.iter().position(|item| {
                            matches!(item, SchItem::Symbol(candidate) if std::ptr::eq(candidate, symbol))
                        })?;
                        Some(crate::connectivity::reduced_symbol_in_excluded_rule_area(
                            schematic,
                            loaded_path,
                            item_index,
                            flag,
                        ))
                    })
                    .unwrap_or(false)
            };
            if rule_area_excluded {
                return Some(excluded_text.to_string());
            }
            let sheet_excluded = resolve_sheet_text_var(
                schematics,
                sheet_paths,
                loaded_path,
                project,
                current_variant,
                token,
                0,
            );
            Some(
                sheet_excluded
                    .filter(|text| !text.is_empty())
                    .unwrap_or_default(),
            )
        }
        _ => None,
    }
}

// upstream: SCH_SYMBOL::ResolveTextVar() operating-point branch — token
//   grammar ^OP(:[^.]*)?(.([0-9])?([a-zA-Z]*))?$ (case-sensitive), pin
//   matched against model pins by lowercased name/number, unresolved pin
//   -> "?"; the signal then goes through
//   SCHEMATIC::GetOperatingPoint, which with an empty operating-points
//   map (no simulation run, always the case on these CLI paths) returns
//   "" for spice signals "gnd"/"0" and "--" otherwise
// parity_status: partial
// local_kind: upstream-native
// divergence: model pins are approximated by the selected unit's lib pins
//   (SIM_LIB_MGR model construction is out of scope); spiceRef is the
//   lowercased short reference with spice-markup character folding; the
//   label-side OP branch (SCH_LABEL_BASE) is not ported here
// local_only_reason: none
// replaced_by: none
// remove_when: none
pub(crate) fn resolve_symbol_op_text_var(
    symbol: &Symbol,
    state: &ResolvedSymbolTextState,
    loaded_path: &LoadedSheetPath,
    token: &str,
) -> Option<String> {
    let rest = token.strip_prefix("OP")?;
    let mut pin_part: Option<String> = None;
    let mut suffix = rest;
    if let Some(after_colon) = suffix.strip_prefix(':') {
        let end = after_colon.find('.').unwrap_or(after_colon.len());
        pin_part = Some(after_colon[..end].to_ascii_lowercase());
        suffix = &after_colon[end..];
    }
    if !suffix.is_empty() {
        let chars: Vec<char> = suffix.chars().collect();
        let mut index = 1usize;
        if index < chars.len() && chars[index].is_ascii_digit() {
            index += 1;
        }
        while index < chars.len() && chars[index].is_ascii_alphabetic() {
            index += 1;
        }
        if index != chars.len() {
            return None;
        }
    }

    let spice_ref: String = symbol_short_reference(symbol, state)
        .chars()
        .map(|ch| {
            let lower = ch.to_ascii_lowercase();
            if lower.is_ascii_alphanumeric() || lower == '_' {
                lower
            } else {
                '_'
            }
        })
        .collect();

    let signal = match &pin_part {
        None => spice_ref.clone(),
        Some(pin) if pin == "power" => format!("{spice_ref}:power"),
        Some(pin) => {
            let unit_selection =
                crate::rule_area::symbol_unit_selection(symbol, Some(&loaded_path.instance_path));
            let body_style = symbol.body_style.unwrap_or(1);
            let model_pins: Vec<&crate::model::LibDrawItem> = symbol
                .lib_symbol
                .as_ref()
                .map(|lib_symbol| {
                    lib_symbol
                        .units
                        .iter()
                        .filter(|unit| {
                            unit.unit_number == unit_selection && unit.body_style == body_style
                        })
                        .flat_map(|unit| unit.draw_items.iter())
                        .filter(|item| item.kind == "pin")
                        .collect()
                })
                .unwrap_or_default();
            let Some(matched) = model_pins.iter().find(|lib_pin| {
                lib_pin.number.as_deref().is_some_and(|number| {
                    number.to_ascii_lowercase() == *pin
                }) || lib_pin.name.as_deref().is_some_and(|name| {
                    name.to_ascii_lowercase() == *pin
                })
            }) else {
                return Some("?".to_string());
            };
            if model_pins.len() == 2 {
                spice_ref.clone()
            } else {
                format!(
                    "{spice_ref}:{}",
                    matched.number.as_deref().unwrap_or_default()
                )
            }
        }
    };

    Some(
        if signal == "gnd" || signal == "0" {
            String::new()
        } else {
            "--".to_string()
        },
    )
}

// upstream: SCH_SYMBOL::ResolveTextVar() pin-function branch
//   (NET_NAME(pin)/SHORT_NET_NAME(pin)/NET_CLASS(pin)/PIN_NAME(pin)/
//   PIN_BASE_NAME(pin)/PIN_ALT_LIST(pin)/REFERENCE(pin)/
//   SHORT_REFERENCE(pin)/UNIT(pin)) — REFERENCE-family searches all lib
//   pins and appends SubReference(unit, no separator); the rest search
//   current-unit placed pins first, then all lib pins with a hierarchy
//   search for the placed instance of the pin's unit; a pin number found
//   nowhere resolves to "<Unresolved: pin N>" (still a resolution).
//   Prefix matching is case-sensitive (StartsWith).
// parity_status: partial
// local_kind: upstream-native
// divergence: the delegated "<Unit N not placed>" form uses the raw unit
//   number (see resolve_symbol_pin_text_var); local-power pin drivers
//   return the local name from NET_NAME(pin) (see the connectivity helper)
// local_only_reason: none
// replaced_by: none
// remove_when: none
// upstream: SCH_LABEL_BASE::ResolveTextVar operating-point regex
//   ^OP(.([0-9])?([a-zA-Z]*))?$ (case-sensitive; the suffix is one any
//   char, an optional digit, then letters)
// parity_status: partial
// local_kind: upstream-native
// divergence: none for the grammar itself
// local_only_reason: none
// replaced_by: none
// remove_when: none
fn is_label_op_token(token: &str) -> bool {
    let Some(suffix) = token.strip_prefix("OP") else {
        return false;
    };
    if suffix.is_empty() {
        return true;
    }
    let chars: Vec<char> = suffix.chars().collect();
    let mut index = 1usize;
    if index < chars.len() && chars[index].is_ascii_digit() {
        index += 1;
    }
    while index < chars.len() && chars[index].is_ascii_alphabetic() {
        index += 1;
    }
    index == chars.len()
}

pub(crate) fn is_symbol_pin_function_token(token: &str) -> bool {
    [
        "SHORT_REFERENCE(",
        "REFERENCE(",
        "PIN_BASE_NAME(",
        "PIN_ALT_LIST(",
        "SHORT_NET_NAME(",
        "PIN_NAME(",
        "NET_NAME(",
        "NET_CLASS(",
        "UNIT(",
    ]
    .iter()
    .any(|prefix| token.starts_with(prefix))
}

pub(crate) fn resolve_symbol_pin_function_text_var(
    schematics: &[Schematic],
    sheet_paths: &[LoadedSheetPath],
    loaded_path: &LoadedSheetPath,
    project: Option<&LoadedProjectSettings>,
    current_variant: Option<&str>,
    reduced_graph: Option<&ReducedProjectNetGraph>,
    symbol: &Symbol,
    state: &ResolvedSymbolTextState,
    token: &str,
) -> Option<String> {
    #[derive(Clone, Copy, PartialEq, Eq)]
    enum PinFunction {
        Reference,
        ShortReference,
        Unit,
        PinName,
        PinBaseName,
        PinAltList,
        NetName,
        ShortNetName,
        NetClass,
    }

    let (kind, pin_number) = [
        ("SHORT_REFERENCE(", PinFunction::ShortReference),
        ("REFERENCE(", PinFunction::Reference),
        ("PIN_BASE_NAME(", PinFunction::PinBaseName),
        ("PIN_ALT_LIST(", PinFunction::PinAltList),
        ("SHORT_NET_NAME(", PinFunction::ShortNetName),
        ("PIN_NAME(", PinFunction::PinName),
        ("NET_NAME(", PinFunction::NetName),
        ("NET_CLASS(", PinFunction::NetClass),
        ("UNIT(", PinFunction::Unit),
    ]
    .iter()
    .find_map(|(prefix, kind)| {
        token
            .strip_prefix(prefix)
            .map(|rest| (*kind, rest.rsplit_once(')').map_or(rest, |(number, _)| number)))
    })?;

    let unresolved = || format!("<Unresolved: pin {pin_number}>");
    let lib_symbol = symbol.lib_symbol.as_ref();

    // upstream: GetAllLibPins()/GetPins() walk SCH_PIN::compare order;
    //   sort candidates the same way instead of trusting storage order
    //   (converter-built lib symbols are not pre-sorted)
    let find_lib_pin = |unit_filter: Option<i32>| -> Option<(i32, &crate::model::LibDrawItem)> {
        let lib_symbol = lib_symbol?;
        let mut candidates: Vec<(i32, &crate::model::LibDrawItem)> = lib_symbol
            .units
            .iter()
            .filter(|unit| unit_filter.is_none_or(|wanted| unit.unit_number == wanted))
            .flat_map(|unit| {
                unit.draw_items
                    .iter()
                    .map(move |pin| (unit.unit_number, pin))
            })
            .filter(|(_, pin)| pin.kind == "pin" && pin.number.as_deref() == Some(pin_number))
            .collect();
        candidates.sort_by(|left, right| left.1.cmp_kicad_draw_order(right.1));
        candidates.into_iter().next()
    };

    let unit_selection =
        crate::rule_area::symbol_unit_selection(symbol, Some(&loaded_path.instance_path));
    let current_unit_filter = (unit_selection != 0).then_some(unit_selection);

    match kind {
        PinFunction::Reference
        | PinFunction::ShortReference
        | PinFunction::Unit => {
            let Some((pin_unit, _)) = find_lib_pin(None) else {
                return Some(unresolved());
            };
            let short_reference = symbol_short_reference(symbol, state);
            let result = match kind {
                PinFunction::ShortReference => short_reference,
                PinFunction::Unit => {
                    if pin_unit > 0 {
                        crate::connectivity::schematic_subreference_with_separator(
                            project,
                            pin_unit,
                            false,
                        )
                    } else {
                        String::new()
                    }
                }
                _ => {
                    if pin_unit > 0 {
                        format!(
                            "{}{}",
                            short_reference,
                            crate::connectivity::schematic_subreference_with_separator(
                                project,
                                pin_unit,
                                false,
                            )
                        )
                    } else {
                        short_reference
                    }
                }
            };
            Some(result)
        }
        PinFunction::PinBaseName | PinFunction::PinAltList => {
            let found = find_lib_pin(current_unit_filter).or_else(|| find_lib_pin(None));
            let Some((_, lib_pin)) = found else {
                return Some(unresolved());
            };
            if kind == PinFunction::PinBaseName {
                Some(lib_pin.name.clone().unwrap_or_default())
            } else {
                Some(
                    lib_pin
                        .alternates
                        .keys()
                        .cloned()
                        .collect::<Vec<_>>()
                        .join(", "),
                )
            }
        }
        PinFunction::NetName | PinFunction::ShortNetName => {
            if let Some(graph) = reduced_graph {
                if let Some((_, lib_pin)) = find_lib_pin(current_unit_filter) {
                    let pin_at = project_symbol_pin_at(symbol, lib_pin.at.unwrap_or([0.0, 0.0]));
                    if let Some((conn_name, local_name, has_driver)) =
                        crate::connectivity::resolve_reduced_project_net_connection_name_for_symbol_pin(
                            graph,
                            loaded_path,
                            symbol,
                            pin_at,
                            lib_pin.name.as_deref(),
                            lib_pin.number.as_deref(),
                        )
                    {
                        return Some(if kind == PinFunction::NetName {
                            if has_driver {
                                conn_name
                            } else {
                                conn_name_prefix(
                                    schematics,
                                    sheet_paths,
                                    loaded_path,
                                    project,
                                    current_variant,
                                )
                            }
                        } else if !has_driver {
                            String::new()
                        } else if local_name.to_ascii_lowercase().starts_with("unconnected") {
                            "NC".to_string()
                        } else {
                            local_name
                        });
                    }
                }
            }
            resolve_symbol_pin_text_var(
                schematics,
                sheet_paths,
                loaded_path,
                project,
                current_variant,
                reduced_graph,
                &symbol_short_reference(symbol, state),
                token,
                symbol,
                loaded_path,
            )
        }
        PinFunction::PinName | PinFunction::NetClass => resolve_symbol_pin_text_var(
            schematics,
            sheet_paths,
            loaded_path,
            project,
            current_variant,
            reduced_graph,
            &symbol_short_reference(symbol, state),
            token,
            symbol,
            loaded_path,
        ),
    }
}

// upstream: SCH_CONNECTION::Name() for a driverless connection —
//   recacheName caches "<NO NET>" and prepends the sheet path
// parity_status: partial
// local_kind: upstream-native
// divergence: sheet prefix uses the reduced human-readable path prefix
// local_only_reason: none
// replaced_by: none
// remove_when: none
fn conn_name_prefix(
    schematics: &[Schematic],
    sheet_paths: &[LoadedSheetPath],
    loaded_path: &LoadedSheetPath,
    project: Option<&LoadedProjectSettings>,
    current_variant: Option<&str>,
) -> String {
    let prefix =
        reduced_net_name_sheet_path_prefix(schematics, sheet_paths, loaded_path, project, current_variant);
    format!("{prefix}<NO NET>")
}

// Upstream parity: reduced local analogue for the shown-text read taken from symbol fields by
// `SCH_FIELD::GetShownText()` on the exporter/loader path. This is not a 1:1 symbol resolver
// because the Rust tree still resolves from loaded occurrence snapshots instead of KiCad's live
// hierarchy objects, but it is needed so exporter-owned symbol fields such as `Component Class`
// follow the same occurrence/variant and sheet/project text-variable semantics as the loader.
// Remaining divergence is the still-missing fuller symbol self-reference/net-backed text stack.
pub(crate) fn resolved_symbol_text_property_value(
    schematics: &[Schematic],
    sheet_paths: &[LoadedSheetPath],
    loaded_path: &LoadedSheetPath,
    project: Option<&LoadedProjectSettings>,
    current_variant: Option<&str>,
    symbol: &Symbol,
    field_name: &str,
) -> Option<String> {
    let state = resolved_symbol_text_state(symbol, &loaded_path.instance_path, current_variant);
    resolved_symbol_text_property_value_with_state(
        schematics,
        sheet_paths,
        loaded_path,
        project,
        current_variant,
        symbol,
        &state,
        field_name,
        None,
    )
}

pub(crate) fn resolved_symbol_text_property_value_with_state(
    schematics: &[Schematic],
    sheet_paths: &[LoadedSheetPath],
    loaded_path: &LoadedSheetPath,
    project: Option<&LoadedProjectSettings>,
    current_variant: Option<&str>,
    symbol: &crate::model::Symbol,
    state: &ResolvedSymbolTextState,
    field_name: &str,
    reduced_graph: Option<&ReducedProjectNetGraph>,
) -> Option<String> {
    let value = resolved_text_property_value(&state.properties, field_name)?;

    // upstream: SCH_SYMBOL::ResolveTextVar order for nested tokens —
    //   cross-reference (colon tokens), field loop, special-token and
    //   pin-function branches, then the SCHEMATIC::ResolveTextVar
    //   sheet/schematic fallback
    Some(resolve_text_variables(
        &value,
        &|nested| {
            if let Some(value) =
                resolve_symbol_op_text_var(symbol, state, loaded_path, nested)
            {
                return Some(value);
            }
            if nested.contains(':') {
                if let Some(value) = resolve_cross_reference_text_var_with_graph(
                    schematics,
                    sheet_paths,
                    loaded_path,
                    project,
                    current_variant,
                    reduced_graph,
                    nested,
                ) {
                    return Some(value);
                }
            }
            resolved_text_property_value(&state.properties, nested).or_else(|| {
                resolve_symbol_special_text_var(
                    schematics,
                    sheet_paths,
                    loaded_path,
                    project,
                    current_variant,
                    symbol,
                    state,
                    nested,
                )
            })
            .or_else(|| {
                resolve_symbol_pin_function_text_var(
                    schematics,
                    sheet_paths,
                    loaded_path,
                    project,
                    current_variant,
                    reduced_graph,
                    symbol,
                    state,
                    nested,
                )
            })
            .or_else(|| {
                resolve_sheet_text_var(
                    schematics,
                    sheet_paths,
                    loaded_path,
                    project,
                    current_variant,
                    nested,
                    0,
                )
            })
            .or_else(|| {
                resolve_schematic_text_var(
                    schematics,
                    loaded_path,
                    project,
                    current_variant,
                    nested,
                )
            })
        },
        0,
    ))
}

// Upstream parity: reduced local analogue for the shown-text read taken from directive-label
// fields by `SCH_FIELD::GetShownText()` in `SCH_SYMBOL::GetComponentClassNames()` and
// `SCH_RULE_AREA::GetResolvedNetclasses()`. This is not a 1:1 label resolver because the current
// tree still lacks KiCad's full connected-item caches, but it is needed so exporter/loader code
// can resolve directive-owned fields through the same sheet/project text-variable path instead of
// raw field text. Remaining divergence is the still-missing fuller label self/net connectivity
// stack outside this direct field read.

// upstream: SCH_FIELD::GetShownText( aPath, false ) collected over ALL
//   RunOnChildren fields whose GetCanonicalName() equals `canonical_name`
//   (SCH_RULE_AREA::GetResolvedNetclasses / SCH_SYMBOL::GetComponentClassNames
//   / CONNECTION_SUBGRAPH::GetNetclassesForDriver child-field branch)
// parity_status: partial
// local_kind: upstream-native
// divergence: shown text resolves through the without-connectivity label
//   token path; NET_NAME/SHORT_NET_NAME tokens stay unresolved here
//   exactly as in the first-match helper below (NET_CLASS resolves via
//   the "<NO NET>" effective class on the root sheet there, mirroring
//   the reset-connection lookup upstream performs during driver naming
//   and the sweep; child sheets keep it unresolved)
// local_only_reason: none
// replaced_by: none
// remove_when: none
pub(crate) fn resolved_label_text_property_values_without_connectivity(
    schematics: &[Schematic],
    sheet_paths: &[LoadedSheetPath],
    loaded_path: &LoadedSheetPath,
    project: Option<&LoadedProjectSettings>,
    current_variant: Option<&str>,
    label: &crate::model::Label,
    canonical_name: &str,
) -> Vec<String> {
    resolved_label_text_property_values_inner(
        schematics,
        sheet_paths,
        loaded_path,
        project,
        current_variant,
        label,
        canonical_name,
        None,
    )
}

// upstream: SCH_FIELD::GetShownText during the checkNetclassDrivers sweep
//   — NET_CLASS tokens resolve through SCH_ITEM::GetEffectiveNetClass()
//   (direct: the label connection; cross-reference: the referenced pin's
//   connection), which reads NET_SETTINGS' per-name effective-class
//   cache built from the label assignments appended so far. The caller
//   (the sweep owner in connectivity.rs) supplies that read as
//   `net_class_resolver`, keyed by the full nested token text; `None`
//   falls through to the without-connectivity resolution.
// parity_status: partial
// local_kind: upstream-native
// divergence: other tokens keep the without-connectivity resolution
// local_only_reason: none
// replaced_by: none
// remove_when: none
pub(crate) fn resolved_label_text_property_values_with_net_class(
    schematics: &[Schematic],
    sheet_paths: &[LoadedSheetPath],
    loaded_path: &LoadedSheetPath,
    project: Option<&LoadedProjectSettings>,
    current_variant: Option<&str>,
    label: &crate::model::Label,
    canonical_name: &str,
    net_class_resolver: &dyn Fn(&str) -> Option<String>,
) -> Vec<String> {
    resolved_label_text_property_values_inner(
        schematics,
        sheet_paths,
        loaded_path,
        project,
        current_variant,
        label,
        canonical_name,
        Some(net_class_resolver),
    )
}

fn resolved_label_text_property_values_inner(
    schematics: &[Schematic],
    sheet_paths: &[LoadedSheetPath],
    loaded_path: &LoadedSheetPath,
    project: Option<&LoadedProjectSettings>,
    current_variant: Option<&str>,
    label: &crate::model::Label,
    canonical_name: &str,
    net_class_resolver: Option<&dyn Fn(&str) -> Option<String>>,
) -> Vec<String> {
    label
        .properties
        .iter()
        .filter(|property| property.canonical_name(true) == canonical_name)
        .map(|property| {
            resolve_text_variables(
                &property.value,
                &|nested| {
                    if let Some(resolver) = net_class_resolver {
                        if nested.eq_ignore_ascii_case("NET_CLASS")
                            && loaded_path.instance_path.is_empty()
                        {
                            // upstream: direct ${NET_CLASS} sweep reads use
                            //   the no-arg Connection() lookup (root only)
                            if let Some(resolution) = resolver(nested) {
                                return Some(resolution);
                            }
                        }
                        if nested
                            .rsplit_once(':')
                            .is_some_and(|(_, field)| {
                                matches!(
                                    parse_symbol_pin_text_var(field),
                                    Some((SymbolPinTextVarKind::NetClass, _))
                                )
                            })
                        {
                            // upstream: cross-reference ${REF:NET_CLASS(pin)}
                            //   sweep reads resolve through the pin's
                            //   connection (sheet-arg lookup, any sheet);
                            //   the resolver supplies the sweep-state
                            //   effective-class cache read for that net
                            if let Some(resolution) = resolver(nested) {
                                return Some(resolution);
                            }
                        }
                    }
                    resolve_label_text_token_without_connectivity(
                        schematics,
                        sheet_paths,
                        loaded_path,
                        project,
                        current_variant,
                        label,
                        nested,
                    )
                },
                0,
            )
        })
        .filter(|value| !value.is_empty())
        .collect()
}

// upstream: SCH_FIELD::GetShownText( aPath, false ) over ALL symbol child
//   fields with matching GetCanonicalName() (SCH_SYMBOL::GetComponentClassNames
//   first branch; GetNetclassesForDriver child-field branch for symbols)
// parity_status: partial
// local_kind: upstream-native
// divergence: resolves through the occurrence text state built by
//   resolved_symbol_text_state rather than live SCH_FIELD objects
// local_only_reason: none
// replaced_by: none
// remove_when: none
#[cfg_attr(not(test), allow(dead_code))]
pub(crate) fn resolved_symbol_text_property_values_with_state(
    schematics: &[Schematic],
    sheet_paths: &[LoadedSheetPath],
    loaded_path: &LoadedSheetPath,
    project: Option<&LoadedProjectSettings>,
    current_variant: Option<&str>,
    state: &ResolvedSymbolTextState,
    canonical_name: &str,
) -> Vec<String> {
    state
        .properties
        .iter()
        .filter(|property| property.canonical_name(false) == canonical_name)
        .map(|property| {
            resolve_text_variables(
                &property.value,
                &|nested| {
                    resolve_sheet_text_var(
                        schematics,
                        sheet_paths,
                        loaded_path,
                        project,
                        current_variant,
                        nested,
                        0,
                    )
                    .or_else(|| {
                        resolve_schematic_text_var(
                            schematics,
                            loaded_path,
                            project,
                            current_variant,
                            nested,
                        )
                    })
                },
                0,
            )
        })
        .filter(|value| !value.is_empty())
        .collect()
}

fn resolved_text_property_value(properties: &[Property], field_name: &str) -> Option<String> {
    properties
        .iter()
        .find(|property| property_matches_upper_name(property, field_name))
        .map(|property| property.value.clone())
}

fn is_parent_reference_match(reference: &str, resolved_reference: &str) -> bool {
    resolved_reference.len() == reference.len() + 1
        && resolved_reference
            .get(..reference.len())
            .is_some_and(|prefix| prefix.eq_ignore_ascii_case(reference))
        && resolved_reference
            .chars()
            .last()
            .is_some_and(|suffix| suffix.is_ascii_uppercase())
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum SymbolPinTextVarKind {
    NetName,
    ShortNetName,
    NetClass,
    PinName,
}

pub(crate) fn parse_symbol_pin_text_var(field_name: &str) -> Option<(SymbolPinTextVarKind, &str)> {
    let (kind, pin_number) = field_name.split_once('(')?;
    let pin_number = pin_number.strip_suffix(')')?;

    Some((
        match kind.to_ascii_uppercase().as_str() {
            "NET_NAME" => SymbolPinTextVarKind::NetName,
            "SHORT_NET_NAME" => SymbolPinTextVarKind::ShortNetName,
            "NET_CLASS" => SymbolPinTextVarKind::NetClass,
            "PIN_NAME" => SymbolPinTextVarKind::PinName,
            _ => return None,
        },
        pin_number,
    ))
}

fn resolved_symbol_pin_name(
    symbol: &Symbol,
    pin_number: &str,
    lib_pin: &crate::model::LibDrawItem,
) -> String {
    if let Some(alternate_name) = symbol
        .pins
        .iter()
        .find(|pin| pin.number == pin_number)
        .and_then(|pin| pin.alternate.as_deref())
    {
        return lib_pin
            .alternates
            .get(alternate_name)
            .map(|alternate| alternate.name.clone())
            .unwrap_or_else(|| alternate_name.to_string());
    }

    lib_pin.name.clone().unwrap_or_default()
}

// upstream: LIB_SYMBOL::GetPins() enumeration order — pins are stored
//   compare-sorted (SCH_PIN::compare via AddDrawItem), so first-match
//   searches must walk that order, not storage/file order (converter-built
//   lib symbols are not pre-sorted)
// parity_status: partial
// local_kind: upstream-native
// divergence: none beyond the parsed-field projection in cmp_kicad_draw_order
// local_only_reason: none
// replaced_by: none
// remove_when: none
fn resolved_symbol_pin_in_unit<'a>(
    symbol: &'a Symbol,
    unit_number: i32,
    pin_number: &str,
) -> Option<&'a crate::model::LibDrawItem> {
    let lib_symbol = symbol.lib_symbol.as_ref()?;
    let body_style = symbol.body_style.unwrap_or(1);

    let mut candidates: Vec<&crate::model::LibDrawItem> = lib_symbol
        .units
        .iter()
        .filter(|unit| unit.unit_number == unit_number && unit.body_style == body_style)
        .flat_map(|unit| unit.draw_items.iter())
        .filter(|item| item.kind == "pin" && item.number.as_deref() == Some(pin_number))
        .collect();
    candidates.sort_by(|left, right| left.cmp_kicad_draw_order(right));
    candidates.into_iter().next()
}

// Upstream parity: reduced local helper for the pin-connection half of
// `SCH_SYMBOL::ResolveTextVar()`. This is not a 1:1 `SCH_PIN::Connection()` /
// `GetEffectiveNetClass()` path because the Rust tree still lacks live `SCH_PIN` instances and the
// full connection graph. It now prefers the shared reduced project graph's net/driver owner for
// `NET_NAME` / `SHORT_NET_NAME` before falling back to the older current-sheet component scan, so
// point text-vars no longer recompute graph-owned naming facts locally when that shared owner is
// available. Remaining divergence is fuller connection-graph ownership beyond the current reduced
// component/directive/rule-area model.
pub(crate) fn resolve_point_connectivity_text_var(
    schematics: &[Schematic],
    sheet_paths: &[LoadedSheetPath],
    loaded_path: &LoadedSheetPath,
    project: Option<&LoadedProjectSettings>,
    current_variant: Option<&str>,
    reduced_graph: Option<&ReducedProjectNetGraph>,
    at: [f64; 2],
    token_kind: SymbolPinTextVarKind,
) -> Option<String> {
    let schematic = schematics
        .iter()
        .find(|schematic| schematic.path == loaded_path.schematic_path)?;
    let sheet_path_prefix = reduced_net_name_sheet_path_prefix(
        schematics,
        sheet_paths,
        loaded_path,
        project,
        current_variant,
    );
    let graph_net =
        reduced_graph.and_then(|graph| resolve_reduced_project_net_at(graph, loaded_path, at));

    match token_kind {
        SymbolPinTextVarKind::NetName | SymbolPinTextVarKind::ShortNetName => {
            let net_name = graph_net.as_ref().map(|net| net.name.clone()).or_else(|| {
                resolve_reduced_net_name_at(
                    schematic,
                    at,
                    Some(loaded_path),
                    Some(&sheet_path_prefix),
                    |other| {
                        shown_label_text_without_connectivity(
                            schematics,
                            sheet_paths,
                            loaded_path,
                            project,
                            current_variant,
                            other,
                        )
                    },
                    |sheet, pin| {
                        reduced_shown_sheet_pin_text(
                            schematics,
                            sheet_paths,
                            loaded_path,
                            sheet,
                            project,
                            current_variant,
                            reduced_graph,
                            pin,
                        )
                    },
                )
            })?;

            match token_kind {
                SymbolPinTextVarKind::NetName => Some(net_name),
                SymbolPinTextVarKind::ShortNetName => reduced_graph
                    .and_then(|graph| {
                        resolve_reduced_project_driver_name_at(graph, loaded_path, at)
                    })
                    .or_else(|| Some(short_net_name(&net_name))),
                _ => None,
            }
        }
        SymbolPinTextVarKind::NetClass => graph_net
            .as_ref()
            .map(|net| net.class.clone())
            .filter(|value| !value.is_empty())
            .or_else(|| {
                resolve_point_netclass_value(
                    schematics,
                    sheet_paths,
                    loaded_path,
                    project,
                    current_variant,
                    schematic,
                    at,
                )
            }),
        SymbolPinTextVarKind::PinName => None,
    }
}

// Upstream parity: reduced local helper for the sheet-pin connection-backed branch inside
// `SCH_SHEET_PIN::ResolveTextVar()` / `GetShownText()`. This is not a 1:1 sheet-pin item method
// because the Rust tree still lacks live `SCH_SHEET_PIN` / `SCH_CONNECTION` objects, but it now
// prefers the reduced project graph's sheet-pin identity owner for `NET_NAME` /
// `SHORT_NET_NAME` / `NET_CLASS` before falling back to the older generic point path. Remaining
// divergence is fuller live sheet-pin connection ownership beyond the current reduced graph.
fn resolve_sheet_pin_connectivity_text_var(
    schematics: &[Schematic],
    sheet_paths: &[LoadedSheetPath],
    parent_sheet_path: &LoadedSheetPath,
    project: Option<&LoadedProjectSettings>,
    current_variant: Option<&str>,
    reduced_graph: Option<&ReducedProjectNetGraph>,
    at: [f64; 2],
    child_sheet_uuid: Option<&str>,
    token_kind: SymbolPinTextVarKind,
) -> Option<String> {
    let graph_net = reduced_graph.and_then(|graph| {
        resolve_reduced_project_net_for_sheet_pin(graph, parent_sheet_path, at, child_sheet_uuid)
    });

    match token_kind {
        SymbolPinTextVarKind::NetName => {
            graph_net.as_ref().map(|net| net.name.clone()).or_else(|| {
                resolve_point_connectivity_text_var(
                    schematics,
                    sheet_paths,
                    parent_sheet_path,
                    project,
                    current_variant,
                    reduced_graph,
                    at,
                    token_kind,
                )
            })
        }
        SymbolPinTextVarKind::ShortNetName => graph_net
            .as_ref()
            .and_then(|_| {
                reduced_graph.and_then(|graph| {
                    resolve_reduced_project_driver_name_for_sheet_pin(
                        graph,
                        parent_sheet_path,
                        at,
                        child_sheet_uuid,
                    )
                })
            })
            .or_else(|| {
                resolve_point_connectivity_text_var(
                    schematics,
                    sheet_paths,
                    parent_sheet_path,
                    project,
                    current_variant,
                    reduced_graph,
                    at,
                    token_kind,
                )
            }),
        SymbolPinTextVarKind::NetClass => graph_net
            .as_ref()
            .map(|net| net.class.clone())
            .filter(|value| !value.is_empty())
            .or_else(|| {
                resolve_point_connectivity_text_var(
                    schematics,
                    sheet_paths,
                    parent_sheet_path,
                    project,
                    current_variant,
                    reduced_graph,
                    at,
                    token_kind,
                )
            }),
        SymbolPinTextVarKind::PinName => None,
    }
}

// Upstream parity: reduced local helper for the symbol pin-function branch inside
// `SCH_SYMBOL::ResolveTextVar()`. This is not a 1:1 KiCad pin/connection path because the Rust
// tree still lacks live `SCH_PIN` objects and the full connection graph. It exists so shown-text
// cross references can resolve the exercised `${REF:NET_NAME(pin)}` /
// `${REF:SHORT_NET_NAME(pin)}` / `${REF:NET_CLASS(pin)}` / `${REF:PIN_NAME(pin)}` slice against
// loaded symbol/lib-pin state instead of leaving those tokens unresolved. Remaining divergence is
// the fuller pin-function family and fuller connection-graph exactness beyond the current reduced
// model; `SHORT_NET_NAME` now prefers the shared reduced graph's local driver-name owner when it
// is available.
// upstream: SCH_PIN::IsGlobalPower() on the lib pin (power_in type,
//   global-power lib symbol, or invisible legacy pin on a non-local-power
//   symbol)
// parity_status: partial
// local_kind: upstream-native
// divergence: lib-pin visibility stands in for the placed pin's hidden
//   state; alternate pin bodies are not consulted
fn lib_pin_is_global_power(symbol: &Symbol, lib_pin: &crate::model::LibDrawItem) -> bool {
    lib_pin.electrical_type.as_deref() == Some("power_in")
        && symbol.lib_symbol.as_ref().is_some_and(|lib_symbol| {
            lib_symbol.power || (!lib_symbol.local_power && !lib_pin.visible)
        })
}

// upstream: SCH_SYMBOL Value field shown text for the global-power pin
//   name SetName during updateItemConnectivity (reduced to sheet/project
//   variables; connectivity tokens in the value itself are not modeled)
// parity_status: partial
// local_kind: upstream-native
// divergence: resolves without connectivity; a Value containing
//   connectivity tokens would diverge from the live shown text
fn symbol_value_shown_text_without_connectivity(
    schematics: &[Schematic],
    sheet_paths: &[LoadedSheetPath],
    loaded_path: &LoadedSheetPath,
    project: Option<&LoadedProjectSettings>,
    current_variant: Option<&str>,
    symbol: &Symbol,
) -> String {
    let raw = symbol
        .properties
        .iter()
        .find(|property| property.kind == PropertyKind::SymbolValue)
        .map(|property| property.value.clone())
        .unwrap_or_default();
    resolve_text_variables(
        &raw,
        &|nested| {
            resolve_sheet_text_var(
                schematics,
                sheet_paths,
                loaded_path,
                project,
                current_variant,
                nested,
                1,
            )
        },
        1,
    )
}

fn resolve_symbol_pin_text_var(
    schematics: &[Schematic],
    sheet_paths: &[LoadedSheetPath],
    loaded_path: &LoadedSheetPath,
    project: Option<&LoadedProjectSettings>,
    current_variant: Option<&str>,
    reduced_graph: Option<&ReducedProjectNetGraph>,
    resolved_reference: &str,
    field_name: &str,
    symbol: &Symbol,
    candidate_path: &LoadedSheetPath,
) -> Option<String> {
    let (token_kind, pin_number) = parse_symbol_pin_text_var(field_name)?;
    // upstream: SCH_SYMBOL::GetPins( aPath ) filters by GetUnitSelection(
    //   aPath ) — the instance unit for this sheet path, not the file unit
    let current_unit =
        crate::rule_area::symbol_unit_selection(symbol, Some(&candidate_path.instance_path));

    if let Some(lib_pin) = resolved_symbol_pin_in_unit(symbol, current_unit, pin_number) {
        if token_kind == SymbolPinTextVarKind::PinName {
            return Some(resolved_symbol_pin_name(symbol, pin_number, lib_pin));
        }

        let pin_at = project_symbol_pin_at(symbol, lib_pin.at.unwrap_or([0.0, 0.0]));
        let schematic = schematics
            .iter()
            .find(|schematic| schematic.path == candidate_path.schematic_path)?;
        let sheet_path_prefix = reduced_net_name_sheet_path_prefix(
            schematics,
            sheet_paths,
            candidate_path,
            project,
            current_variant,
        );
        let graph_net = reduced_graph.and_then(|graph| {
            resolve_reduced_project_net_for_symbol_pin(
                graph,
                candidate_path,
                symbol,
                pin_at,
                lib_pin.name.as_deref(),
                lib_pin.number.as_deref(),
            )
        });

        // upstream: at ResolveDrivers driver-naming time the pin
        //   connection was just Reset by InitializeConnection (or, for
        //   global-power pins, SetName during updateItemConnectivity),
        //   so its cached Name() (with sheet path) is
        //   "<sheetpath><NO NET>" for ordinary pins and
        //   "<sheetpath><power value>" for global-power pins.
        //   NET_NAME(pin) reads it verbatim and NET_CLASS(pin) runs
        //   GetEffectiveNetClass over it (patterns only; verified
        //   against kicad-cli on root/child and power-pin probes).
        let driver_time_pin_name = format!(
            "{sheet_path_prefix}{}",
            if lib_pin_is_global_power(symbol, lib_pin) {
                symbol_value_shown_text_without_connectivity(
                    schematics,
                    sheet_paths,
                    candidate_path,
                    project,
                    current_variant,
                    symbol,
                )
            } else {
                "<NO NET>".to_string()
            }
        );

        return match token_kind {
            // upstream: NET_NAME(pin) reads SCH_CONNECTION::Name() with the
            //   recacheName prepend rule (global/normal/global-power drivers
            //   return the bare local name; local-power and label drivers
            //   return the path-prefixed name)
            SymbolPinTextVarKind::NetName => reduced_graph
                .and_then(|graph| {
                    crate::connectivity::resolve_reduced_project_net_connection_name_for_symbol_pin(
                        graph,
                        candidate_path,
                        symbol,
                        pin_at,
                        lib_pin.name.as_deref(),
                        lib_pin.number.as_deref(),
                    )
                })
                .and_then(|(conn_name, _local, has_driver)| has_driver.then_some(conn_name))
                .or_else(|| graph_net.as_ref().map(|net| net.name.clone()))
                .or_else(|| {
                    reduced_graph
                        .is_none()
                        .then(|| driver_time_pin_name.clone())
                })
                .or_else(|| {
                    resolve_reduced_net_name_for_symbol_pin(
                        schematic,
                        symbol,
                        pin_at,
                        lib_pin.number.as_deref(),
                        Some(candidate_path),
                        Some(&sheet_path_prefix),
                        |other| {
                            shown_label_text_without_connectivity(
                                schematics,
                                sheet_paths,
                                candidate_path,
                                project,
                                current_variant,
                                other,
                            )
                        },
                        |sheet, pin| {
                            reduced_shown_sheet_pin_text(
                                schematics,
                                sheet_paths,
                                candidate_path,
                                sheet,
                                project,
                                current_variant,
                                reduced_graph,
                                pin,
                            )
                        },
                    )
                })
                .or_else(|| Some(String::new())),
            SymbolPinTextVarKind::ShortNetName => graph_net
                .as_ref()
                .and_then(|_| {
                    reduced_graph.and_then(|graph| {
                        resolve_reduced_project_driver_name_for_symbol_pin(
                            graph,
                            candidate_path,
                            symbol,
                            pin_at,
                            lib_pin.name.as_deref(),
                            lib_pin.number.as_deref(),
                        )
                    })
                })
                .or_else(|| {
                    // upstream: without a graph, SHORT_NET_NAME(pin)
                    //   reads the pin connection LocalName(), "" on the
                    //   just-Reset connection
                    reduced_graph.is_none().then(String::new)
                })
                .or_else(|| {
                    resolve_reduced_net_name_for_symbol_pin(
                        schematic,
                        symbol,
                        pin_at,
                        lib_pin.number.as_deref(),
                        Some(candidate_path),
                        Some(&sheet_path_prefix),
                        |other| {
                            shown_label_text_without_connectivity(
                                schematics,
                                sheet_paths,
                                candidate_path,
                                project,
                                current_variant,
                                other,
                            )
                        },
                        |sheet, pin| {
                            reduced_shown_sheet_pin_text(
                                schematics,
                                sheet_paths,
                                candidate_path,
                                sheet,
                                project,
                                current_variant,
                                reduced_graph,
                                pin,
                            )
                        },
                    )
                    .map(|net_name| short_net_name(&net_name))
                })
                .or_else(|| Some(String::new())),
            SymbolPinTextVarKind::NetClass => graph_net
                .as_ref()
                .map(|net| net.class.clone())
                .filter(|value| !value.is_empty())
                .or_else(|| {
                    // upstream: without a graph (driver naming in
                    //   ResolveDrivers) NET_CLASS(pin) runs
                    //   GetEffectiveNetClass over the pin connection's
                    //   cached Name() at that moment (driver_time_pin_name:
                    //   "<path><NO NET>" or the global-power value), with
                    //   pattern assignments only — label assignments are
                    //   cleared for the unconditional CLI-load sweep and
                    //   the effective-class cache then keeps this result
                    reduced_graph.is_none().then(|| match project {
                        Some(project) => crate::net_settings::NetSettings::from_project_json(
                            &project.json,
                        )
                        .get_effective_net_class(&driver_time_pin_name, &BTreeMap::new())
                        .name()
                        .to_string(),
                        None => "Default".to_string(),
                    })
                })
                .or_else(|| Some(String::new())),
            _ => resolve_point_connectivity_text_var(
                schematics,
                sheet_paths,
                candidate_path,
                project,
                current_variant,
                reduced_graph,
                pin_at,
                token_kind,
            )
            .or_else(|| Some(String::new())),
        };
    }

    let Some(lib_symbol) = symbol.lib_symbol.as_ref() else {
        return Some(format!("<Unresolved: pin {pin_number}>"));
    };
    // upstream: altPinsToSearch is GetAllLibPins() in SCH_PIN::compare
    //   order; the first number match determines the pin's unit
    let mut all_lib_pins: Vec<(i32, &crate::model::LibDrawItem)> = lib_symbol
        .units
        .iter()
        .flat_map(|unit| {
            unit.draw_items
                .iter()
                .map(move |pin| (unit.unit_number, pin))
        })
        .collect();
    all_lib_pins.sort_by(|left, right| left.1.cmp_kicad_draw_order(right.1));
    let Some(pin_unit) = all_lib_pins
        .iter()
        .find(|(_, pin)| pin.kind == "pin" && pin.number.as_deref() == Some(pin_number))
        .map(|(unit_number, _)| *unit_number)
    else {
        return Some(format!("<Unresolved: pin {pin_number}>"));
    };

    let mut schematic_index_by_path: HashMap<&Path, usize> = HashMap::new();
    for (index, schematic) in schematics.iter().enumerate() {
        schematic_index_by_path
            .entry(schematic.path.as_path())
            .or_insert(index);
    }
    for alternate_path in ordered_sheet_paths(sheet_paths, loaded_path) {
        let Some(schematic) = schematic_index_by_path
            .get(alternate_path.schematic_path.as_path())
            .and_then(|index| schematics.get(*index))
        else {
            continue;
        };
        let sheet_path_prefix = reduced_net_name_sheet_path_prefix(
            schematics,
            sheet_paths,
            alternate_path,
            project,
            current_variant,
        );

        for item in &schematic.screen.items {
            let SchItem::Symbol(candidate_symbol) = item else {
                continue;
            };
            let state = resolved_symbol_text_state(
                candidate_symbol,
                &alternate_path.instance_path,
                current_variant,
            );
            let reference_text = resolved_text_property_value(
                &state.properties,
                PropertyKind::SymbolReference.canonical_key(),
            );

            if reference_text
                .as_deref()
                .is_none_or(|reference| !reference.eq_ignore_ascii_case(resolved_reference))
            {
                continue;
            }

            if crate::rule_area::symbol_unit_selection(
                candidate_symbol,
                Some(&alternate_path.instance_path),
            ) != pin_unit
            {
                continue;
            }

            if let Some(lib_pin) =
                resolved_symbol_pin_in_unit(candidate_symbol, pin_unit, pin_number)
            {
                if token_kind == SymbolPinTextVarKind::PinName {
                    return Some(resolved_symbol_pin_name(
                        candidate_symbol,
                        pin_number,
                        lib_pin,
                    ));
                }

                let pin_at =
                    project_symbol_pin_at(candidate_symbol, lib_pin.at.unwrap_or([0.0, 0.0]));
                return match token_kind {
                    SymbolPinTextVarKind::NetName => reduced_graph
                        .and_then(|graph| {
                            crate::connectivity::resolve_reduced_project_net_connection_name_for_symbol_pin(
                                graph,
                                alternate_path,
                                candidate_symbol,
                                pin_at,
                                lib_pin.name.as_deref(),
                                lib_pin.number.as_deref(),
                            )
                        })
                        .and_then(|(conn_name, _local, has_driver)| {
                            has_driver.then_some(conn_name)
                        })
                        .or_else(|| {
                            reduced_graph
                                .and_then(|graph| {
                                    resolve_reduced_project_net_for_symbol_pin(
                                        graph,
                                        alternate_path,
                                        candidate_symbol,
                                        pin_at,
                                        lib_pin.name.as_deref(),
                                        lib_pin.number.as_deref(),
                                    )
                                })
                                .map(|net| net.name)
                        })
                        .or_else(|| {
                            resolve_reduced_net_name_for_symbol_pin(
                                schematic,
                                candidate_symbol,
                                pin_at,
                                lib_pin.number.as_deref(),
                                Some(alternate_path),
                                Some(&sheet_path_prefix),
                                |other| {
                                    shown_label_text_without_connectivity(
                                        schematics,
                                        sheet_paths,
                                        alternate_path,
                                        project,
                                        current_variant,
                                        other,
                                    )
                                },
                                |sheet, pin| {
                                    reduced_shown_sheet_pin_text(
                                        schematics,
                                        sheet_paths,
                                        alternate_path,
                                        sheet,
                                        project,
                                        current_variant,
                                        reduced_graph,
                                        pin,
                                    )
                                },
                            )
                        })
                        .or_else(|| Some(String::new())),
                    SymbolPinTextVarKind::ShortNetName => reduced_graph
                        .and_then(|graph| {
                            resolve_reduced_project_driver_name_for_symbol_pin(
                                graph,
                                alternate_path,
                                candidate_symbol,
                                pin_at,
                                lib_pin.name.as_deref(),
                                lib_pin.number.as_deref(),
                            )
                        })
                        .or_else(|| {
                            resolve_reduced_net_name_for_symbol_pin(
                                schematic,
                                candidate_symbol,
                                pin_at,
                                lib_pin.number.as_deref(),
                                Some(alternate_path),
                                Some(&sheet_path_prefix),
                                |other| {
                                    shown_label_text_without_connectivity(
                                        schematics,
                                        sheet_paths,
                                        alternate_path,
                                        project,
                                        current_variant,
                                        other,
                                    )
                                },
                                |sheet, pin| {
                                    reduced_shown_sheet_pin_text(
                                        schematics,
                                        sheet_paths,
                                        alternate_path,
                                        sheet,
                                        project,
                                        current_variant,
                                        reduced_graph,
                                        pin,
                                    )
                                },
                            )
                            .map(|net_name| short_net_name(&net_name))
                        })
                        .or_else(|| Some(String::new())),
                    SymbolPinTextVarKind::NetClass => reduced_graph
                        .and_then(|graph| {
                            resolve_reduced_project_net_for_symbol_pin(
                                graph,
                                alternate_path,
                                candidate_symbol,
                                pin_at,
                                lib_pin.name.as_deref(),
                                lib_pin.number.as_deref(),
                            )
                        })
                        .map(|net| net.class)
                        .filter(|value| !value.is_empty())
                        .or_else(|| Some(String::new())),
                    _ => resolve_point_connectivity_text_var(
                        schematics,
                        sheet_paths,
                        alternate_path,
                        project,
                        current_variant,
                        reduced_graph,
                        pin_at,
                        token_kind,
                    )
                    .or_else(|| Some(String::new())),
                };
            }
        }
    }

    Some(format!("<Unit {pin_unit} not placed>"))
}

// Upstream parity: reduced local helper for the direct field-lookup and exercised symbol
// pin-function subset of `SCHEMATIC::ResolveCrossReference()` on the loader shown-text path. This
// is not a 1:1 KiCad cross-reference resolver because the Rust tree still lacks the fuller
// hierarchy resolver stack and full connection graph. It is needed so `${ref:FIELD[:VARIANT]}` and
// the exercised `${ref:NET_NAME(pin)}` / `${ref:SHORT_NET_NAME(pin)}` / `${ref:PIN_NAME(pin)}`
// slice can follow loaded symbol/sheet occurrence state instead of staying stuck on raw tokens.
// Remaining divergence is the broader resolver surface beyond the exercised direct field and pin
// connectivity tokens, not the shared graph-owned `${ref:NET_CLASS(pin)}` path itself.
pub(crate) fn resolve_cross_reference_text_var(
    schematics: &[Schematic],
    sheet_paths: &[LoadedSheetPath],
    loaded_path: &LoadedSheetPath,
    project: Option<&LoadedProjectSettings>,
    current_variant: Option<&str>,
    token: &str,
) -> Option<String> {
    resolve_cross_reference_text_var_with_graph(
        schematics,
        sheet_paths,
        loaded_path,
        project,
        current_variant,
        None,
        token,
    )
}

fn resolve_cross_reference_text_var_with_graph(
    schematics: &[Schematic],
    sheet_paths: &[LoadedSheetPath],
    loaded_path: &LoadedSheetPath,
    project: Option<&LoadedProjectSettings>,
    current_variant: Option<&str>,
    reduced_graph: Option<&ReducedProjectNetGraph>,
    token: &str,
) -> Option<String> {
    let (reference, remainder) = token.split_once(':')?;
    let (field_name, explicit_variant) = remainder
        .split_once(':')
        .map_or((remainder, None), |(field_name, variant)| {
            (field_name, Some(variant))
        });
    let effective_variant = explicit_variant.or(current_variant);
    let mut parent_symbol_fallback: Option<(String, Vec<Property>)> = None;
    let mut matched_sheet_reference = false;
    let mut matched_other_uuid_item = false;

    let mut schematic_index_by_path: HashMap<&Path, usize> = HashMap::new();
    for (index, schematic) in schematics.iter().enumerate() {
        schematic_index_by_path
            .entry(schematic.path.as_path())
            .or_insert(index);
    }
    for candidate_path in ordered_sheet_paths(sheet_paths, loaded_path) {
        let Some(schematic) = schematic_index_by_path
            .get(candidate_path.schematic_path.as_path())
            .and_then(|index| schematics.get(*index))
        else {
            continue;
        };

        for item in &schematic.screen.items {
            match item {
                SchItem::Symbol(symbol) => {
                    let full_path = symbol.uuid.as_deref().map(|symbol_uuid| {
                        format!("{}/{}", candidate_path.symbol_path, symbol_uuid)
                    });
                    let state = resolved_symbol_text_state(
                        symbol,
                        &candidate_path.instance_path,
                        effective_variant,
                    );
                    let reference_text = resolved_text_property_value(
                        &state.properties,
                        PropertyKind::SymbolReference.canonical_key(),
                    );
                    let resolved_reference = reference_text
                        .clone()
                        .unwrap_or_else(|| reference.to_string());

                    let matches = full_path
                        .as_deref()
                        .is_some_and(|full_path| reference == full_path)
                        || symbol
                            .uuid
                            .as_deref()
                            .is_some_and(|symbol_uuid| reference == symbol_uuid)
                        || reference_text
                            .as_deref()
                            .is_some_and(|text| text.eq_ignore_ascii_case(reference));

                    if !matches {
                        if reference_text
                            .as_deref()
                            .is_some_and(|text| is_parent_reference_match(reference, text))
                            && parent_symbol_fallback.is_none()
                        {
                            parent_symbol_fallback =
                                Some((resolved_reference, state.properties.clone()));
                        }
                        continue;
                    }

                    if let Some(value) = resolve_symbol_pin_text_var(
                        schematics,
                        sheet_paths,
                        loaded_path,
                        project,
                        effective_variant,
                        reduced_graph,
                        &resolved_reference,
                        field_name,
                        symbol,
                        candidate_path,
                    ) {
                        return Some(value);
                    }

                    if let Some(value) = resolved_text_property_value(&state.properties, field_name)
                    {
                        return Some(value);
                    }

                    return Some(format!("<Unresolved: {resolved_reference}:{field_name}>"));
                }
                other => {
                    // upstream: SCHEMATIC::ResolveCrossReference resolves the
                    //   reference as a KIID path first; an item that is neither
                    //   symbol nor sheet yields "<Unknown reference: REF>"
                    let other_uuid = match other {
                        SchItem::Junction(item) => item.uuid.as_deref(),
                        SchItem::NoConnect(item) => item.uuid.as_deref(),
                        SchItem::BusEntry(item) => item.uuid.as_deref(),
                        SchItem::Wire(item) | SchItem::Bus(item) | SchItem::Polyline(item) => {
                            item.uuid.as_deref()
                        }
                        SchItem::Label(item) => item.uuid.as_deref(),
                        SchItem::Text(item) => item.uuid.as_deref(),
                        SchItem::Image(item) => item.uuid.as_deref(),
                        SchItem::Group(item) => item.uuid.as_deref(),
                        _ => None,
                    };
                    if let Some(uuid) = other_uuid {
                        let full_path =
                            format!("{}/{}", candidate_path.symbol_path, uuid);
                        if reference == uuid || reference == full_path {
                            matched_other_uuid_item = true;
                        }
                    }
                }
            }
        }

        let Some(sheet) = find_sheet_for_loaded_path(schematics, sheet_paths, candidate_path)
        else {
            continue;
        };
        let matches =
            reference == candidate_path.instance_path || sheet.uuid.as_deref() == Some(reference);

        if !matches {
            continue;
        }
        matched_sheet_reference = true;

        let Some(state) =
            resolved_sheet_text_state(schematics, sheet_paths, candidate_path, effective_variant)
        else {
            continue;
        };

        if let Some(value) = resolved_text_property_value(&state.properties, field_name) {
            return Some(value);
        }
    }

    if let Some((resolved_reference, properties)) = parent_symbol_fallback {
        if let Some(value) = resolved_text_property_value(&properties, field_name) {
            return Some(value);
        }

        return Some(format!("<Unresolved: {resolved_reference}:{field_name}>"));
    }

    if matched_sheet_reference {
        return None;
    }

    // upstream: SCHEMATIC::ResolveCrossReference miss forms — a KIID-path
    //   reference resolving to a non-symbol/non-sheet item shows
    //   "<Unknown reference: REF>"; a reference-designator search that
    //   finds no symbol shows "<Unresolved: REF>"
    if matched_other_uuid_item {
        return Some(format!("<Unknown reference: {reference}>"));
    }

    Some(format!("<Unresolved: {reference}>"))
}

pub(crate) fn points_equal(a: [f64; 2], b: [f64; 2]) -> bool {
    (a[0] - b[0]).abs() < 1e-9 && (a[1] - b[1]).abs() < 1e-9
}

fn short_net_name(net_name: &str) -> String {
    net_name
        .rsplit(['.', '/'])
        .next()
        .unwrap_or(net_name)
        .to_string()
}

pub(crate) fn collect_wire_segments(schematic: &Schematic) -> Vec<[[f64; 2]; 2]> {
    let mut segments = Vec::new();

    for item in &schematic.screen.items {
        let SchItem::Wire(line) = item else {
            continue;
        };

        for pair in line.points.windows(2) {
            if points_equal(pair[0], pair[1]) {
                continue;
            }

            segments.push([pair[0], pair[1]]);
        }
    }

    segments
}

// Upstream parity: reduced local helper for the non-connectivity token subset of
// `SCH_LABEL_BASE::ResolveTextVar()` / `GetShownText()`. This is not a 1:1 port because the
// current tree still lacks KiCad's fuller connectivity-backed resolver stack, but it is needed so
// reduced net snapshots can still resolve sheet/project/cross-reference text instead of seeing
// only raw `${...}` tokens. Remaining divergence is limited to the still-blocked
// connectivity-backed variables.
pub(crate) fn resolve_label_text_token_without_connectivity(
    schematics: &[Schematic],
    sheet_paths: &[LoadedSheetPath],
    loaded_path: &LoadedSheetPath,
    project: Option<&LoadedProjectSettings>,
    current_variant: Option<&str>,
    label: &crate::model::Label,
    token: &str,
) -> Option<String> {
    let token_upper = token.to_ascii_uppercase();

    if token_upper == "NET_CLASS" && !loaded_path.instance_path.is_empty() {
        // upstream: SCH_LABEL_BASE::ResolveTextVar NET_CLASS looks the
        //   label's connection up via Connection() with no sheet argument
        //   (SCH_ITEM::Connection falls back to SCHEMATIC::CurrentSheet,
        //   the root sheet during CLI load), so on child sheets the lookup
        //   misses and the token resolves empty; driver naming then sees
        //   an empty driver name (cached Name() "<NO NET>") instead of an
        //   unresolved token
        return Some(String::new());
    }

    if token_upper == "NET_CLASS" && loaded_path.instance_path.is_empty() {
        // upstream: SCH_LABEL_BASE::ResolveTextVar resolves NET_CLASS via
        //   GetEffectiveNetClass() on Connection() — SCH_ITEM::Connection
        //   with no sheet argument looks up the CURRENT sheet (the root
        //   sheet path during CLI load), so only root-sheet labels find
        //   their connection here. That connection was just Reset by
        //   InitializeConnection during driver naming
        //   (CONNECTION_SUBGRAPH::driverName in ResolveDrivers), so its
        //   cached Name() is "<NO NET>" and the NET_SETTINGS lookup runs
        //   against that literal: pattern assignments matching it, plus
        //   the default class. Field-assigned classes arrive only with
        //   the checkNetclassDrivers sweep at the end of
        //   buildConnectionGraph. On child sheets the lookup misses
        //   upstream (token resolves empty and the label does not drive
        //   naming); ki2 keeps the token unresolved there instead,
        //   which reproduces the same naming outcome through the
        //   driver-candidate skip. Sweep-time field shown-text reads on
        //   the root sheet likewise see the "<NO NET>" effective class
        //   (label assignments are cleared and rebuilding at that point;
        //   pattern matching against the final net name is not modeled
        //   here). Post-graph display contexts use the with-graph
        //   resolver instead, which reads the final connection name's
        //   effective class.
        return Some(
            project
                .map(|project| project.schematic.no_net_effective_netclass.clone())
                .unwrap_or_else(|| "Default".to_string()),
        );
    }

    if is_label_op_token(token) {
        // upstream: SCH_LABEL_BASE::ResolveTextVar operating-point branch
        //   (^OP(.([0-9])?([a-zA-Z]*))?$) — Connection() with no sheet
        //   argument misses on child sheets during CLI load (token "?");
        //   on the root sheet the just-Reset connection resolves through
        //   GetOperatingPoint("") whose empty-map result is "--"
        //   (post-graph display contexts take the with-graph resolver,
        //   which reads the final connection local name for the
        //   "gnd"/"0" empty-signal case)
        return Some(
            if loaded_path.instance_path.is_empty() {
                "--".to_string()
            } else {
                "?".to_string()
            },
        );
    }

    if token_upper == "NET_NAME" {
        // upstream: SCH_LABEL_BASE::ResolveTextVar NET_NAME reads
        //   Connection()->Name() with the current-sheet lookup: on the
        //   root sheet the just-Reset connection caches "<NO NET>"
        //   (recacheName with no driver yet, so no path prepend); on
        //   child sheets the lookup misses and the token resolves "".
        return Some(if loaded_path.instance_path.is_empty() {
            "<NO NET>".to_string()
        } else {
            String::new()
        });
    }

    if token_upper == "SHORT_NET_NAME" {
        // upstream: SHORT_NET_NAME reads Connection()->LocalName(),
        //   which is "" on the just-Reset connection and "" on a
        //   current-sheet lookup miss alike
        return Some(String::new());
    }

    if token_upper == "NET_CLASS" {
        return None;
    }

    if token.contains(':') {
        if let Some(value) = resolve_cross_reference_text_var(
            schematics,
            sheet_paths,
            loaded_path,
            project,
            current_variant,
            token,
        ) {
            return Some(value);
        }
    }

    if token_upper == "CONNECTION_TYPE" {
        return global_label_connection_type(label).map(str::to_string);
    }

    if let Some(property) = label
        .properties
        .iter()
        .find(|property| property_matches_upper_name(property, &token_upper))
    {
        return Some(resolve_text_variables(
            &property.value,
            &|nested| {
                resolve_sheet_text_var(
                    schematics,
                    sheet_paths,
                    loaded_path,
                    project,
                    current_variant,
                    nested,
                    1,
                )
            },
            1,
        ));
    }

    resolve_sheet_text_var(
        schematics,
        sheet_paths,
        loaded_path,
        project,
        current_variant,
        token,
        1,
    )
}

// Upstream parity: reduced local analogue for the directive-field read in
// `SCH_RULE_AREA::GetResolvedNetclasses()`. This is not a 1:1 port because the current tree still
// lacks KiCad's real directive child graph and rule-area caches, but it is needed so the loader's
// reduced `${NET_CLASS}` path resolves directive `Netclass` fields through shown-text semantics
// instead of raw field text. Remaining divergence is the still-missing cached rule-area ownership.

#[cfg_attr(not(test), allow(dead_code))]
pub(crate) fn resolve_directive_netclass_values(
    schematics: &[Schematic],
    sheet_paths: &[LoadedSheetPath],
    loaded_path: &LoadedSheetPath,
    project: Option<&LoadedProjectSettings>,
    current_variant: Option<&str>,
    directive: &crate::model::Label,
) -> Vec<String> {
    resolved_label_text_property_values_without_connectivity(
        schematics,
        sheet_paths,
        loaded_path,
        project,
        current_variant,
        directive,
        "Netclass",
    )
}

// Upstream parity: reduced local wrapper over the shared connectivity-side netclass owner used by
// `CONNECTION_SUBGRAPH::GetNetclassesForDriver()`. This is not a 1:1 KiCad graph query because the
// Rust tree still lacks cached rule-area membership and full child-item traversal, but the loader
// no longer owns directive/rule-area or driver-label netclass scans itself. The only local
// responsibility left here is rendering representable `Netclass` fields through shown-text
// semantics before handing them to the shared reduced connectivity owner.
fn resolve_point_netclass_value(
    schematics: &[Schematic],
    sheet_paths: &[LoadedSheetPath],
    loaded_path: &LoadedSheetPath,
    project: Option<&LoadedProjectSettings>,
    current_variant: Option<&str>,
    schematic: &Schematic,
    at: [f64; 2],
) -> Option<String> {
    resolve_reduced_netclass_at(
        schematic,
        at,
        Some(loaded_path),
        |directive: &crate::model::Label| {
            if directive.kind != crate::model::LabelKind::Directive {
                return Vec::new();
            }

            resolve_directive_netclass_values(
                schematics,
                sheet_paths,
                loaded_path,
                project,
                current_variant,
                directive,
            )
        },
        |label: &crate::model::Label| {
            shown_label_text_without_connectivity(
                schematics,
                sheet_paths,
                loaded_path,
                project,
                current_variant,
                label,
            )
        },
        |label: &crate::model::Label| {
            if label.kind == crate::model::LabelKind::Directive {
                return Vec::new();
            }

            resolved_label_text_property_values_without_connectivity(
                schematics,
                sheet_paths,
                loaded_path,
                project,
                current_variant,
                label,
                "Netclass",
            )
        },
    )
}

// Upstream parity: reduced local helper for the non-connectivity subset of
// `SCH_LABEL_BASE::GetShownText()`. This is not a 1:1 port because the current tree still lacks
// KiCad's fuller connectivity-backed resolver stack, but it is needed so the reduced net snapshot
// can still see sheet/project/cross-reference text on connected labels instead of only raw tokens.
// Remaining divergence is limited to the still-blocked connectivity-backed variables.
pub(crate) fn shown_label_text_without_connectivity(
    schematics: &[Schematic],
    sheet_paths: &[LoadedSheetPath],
    loaded_path: &LoadedSheetPath,
    project: Option<&LoadedProjectSettings>,
    current_variant: Option<&str>,
    label: &crate::model::Label,
) -> String {
    resolve_text_variables(
        &label.text,
        &|token| {
            resolve_label_text_token_without_connectivity(
                schematics,
                sheet_paths,
                loaded_path,
                project,
                current_variant,
                label,
                token,
            )
        },
        0,
    )
}

// Upstream parity: reduced local analogue for the `SCH_LABEL_BASE::ResolveTextVar()` connectivity
// branch. This is not a 1:1 `SCH_ITEM::Connection()` / `CONNECTION_GRAPH` port because the Rust
// loader still lacks KiCad's full connectivity graph. It exists so current-sheet shown text can
// resolve reduced `NET_NAME` / `SHORT_NET_NAME` / `NET_CLASS` through the shared connectivity
// owner instead of each loader caller choosing connected label drivers independently. Remaining
// divergence is fuller connection-graph driver, subgraph, and cached netclass ownership beyond the
// current reduced component/directive/rule-area snapshot; `SHORT_NET_NAME` now prefers the shared
// reduced graph's local driver-name owner when it is available.
pub(crate) fn resolve_label_connectivity_text_var(
    schematics: &[Schematic],
    sheet_paths: &[LoadedSheetPath],
    loaded_path: &LoadedSheetPath,
    project: Option<&LoadedProjectSettings>,
    current_variant: Option<&str>,
    label: &crate::model::Label,
    token: &str,
) -> Option<String> {
    resolve_label_connectivity_text_var_with_graph(
        schematics,
        sheet_paths,
        loaded_path,
        project,
        current_variant,
        None,
        label,
        token,
    )
}

// Upstream parity: reduced local analogue for the `SCH_LABEL_BASE::ResolveTextVar()` connectivity
// branch on callers that already own a hierarchy-wide reduced graph snapshot. This helper exists so
// intersheet-ref recompute can resolve `NET_*` tokens through one shared project graph pass instead
// of rebuilding per-label current-sheet connectivity during the whole-hierarchy walk. Remaining
// divergence is the same fuller graph/subgraph object model as the non-graph wrapper above.
fn resolve_label_connectivity_text_var_with_graph(
    schematics: &[Schematic],
    sheet_paths: &[LoadedSheetPath],
    loaded_path: &LoadedSheetPath,
    project: Option<&LoadedProjectSettings>,
    current_variant: Option<&str>,
    reduced_graph: Option<&ReducedProjectNetGraph>,
    label: &crate::model::Label,
    token: &str,
) -> Option<String> {
    let token_upper = token.to_ascii_uppercase();
    if !matches!(
        token_upper.as_str(),
        "NET_NAME" | "SHORT_NET_NAME" | "NET_CLASS"
    ) && !is_label_op_token(token)
    {
        return None;
    }

    let schematic = schematics
        .iter()
        .find(|schematic| schematic.path == loaded_path.schematic_path)?;
    let sheet_path_prefix = reduced_net_name_sheet_path_prefix(
        schematics,
        sheet_paths,
        loaded_path,
        project,
        current_variant,
    );

    let own_text = shown_label_text_without_connectivity(
        schematics,
        sheet_paths,
        loaded_path,
        project,
        current_variant,
        label,
    );

    let graph_net = reduced_graph
        .and_then(|graph| resolve_reduced_project_net_for_label(graph, loaded_path, label));
    let net_name = graph_net
        .as_ref()
        .map(|net| net.name.clone())
        .or_else(|| {
            resolve_reduced_net_name_at(
                schematic,
                label.at,
                Some(loaded_path),
                Some(&sheet_path_prefix),
                |other| {
                    shown_label_text_without_connectivity(
                        schematics,
                        sheet_paths,
                        loaded_path,
                        project,
                        current_variant,
                        other,
                    )
                },
                |sheet, pin| {
                    reduced_shown_sheet_pin_text(
                        schematics,
                        sheet_paths,
                        loaded_path,
                        sheet,
                        project,
                        current_variant,
                        reduced_graph,
                        pin,
                    )
                },
            )
        })
        .or_else(|| {
            (!own_text.contains("${") && !own_text.starts_with('<') && !own_text.is_empty())
                .then_some(own_text)
        })?;

    match token_upper.as_str() {
        "NET_NAME" => Some(net_name),
        "SHORT_NET_NAME" => reduced_graph
            .and_then(|graph| {
                resolve_reduced_project_driver_name_for_label(graph, loaded_path, label)
            })
            .or_else(|| Some(short_net_name(&net_name))),
        "NET_CLASS" => graph_net
            .as_ref()
            .map(|net| net.class.clone())
            .filter(|value| !value.is_empty())
            .or_else(|| {
                resolve_point_netclass_value(
                    schematics,
                    sheet_paths,
                    loaded_path,
                    project,
                    current_variant,
                    schematic,
                    label.at,
                )
            }),
        _ if is_label_op_token(token) => {
            // upstream: SCH_LABEL_BASE::ResolveTextVar operating-point
            //   branch — Connection() with no sheet argument misses on
            //   child sheets ("?"); on the root sheet the signal is the
            //   connection local name through GetOperatingPoint ("gnd"/"0"
            //   -> "", empty operating-points map -> "--")
            if !loaded_path.instance_path.is_empty() {
                Some("?".to_string())
            } else {
                let local_name = reduced_graph
                    .and_then(|graph| {
                        resolve_reduced_project_driver_name_for_label(
                            graph,
                            loaded_path,
                            label,
                        )
                    })
                    .unwrap_or_else(|| short_net_name(&net_name));
                let signal: String = local_name
                    .chars()
                    .map(|ch| {
                        let lower = ch.to_ascii_lowercase();
                        if lower.is_ascii_alphanumeric() || lower == '_' {
                            lower
                        } else {
                            '_'
                        }
                    })
                    .collect();
                Some(
                    if signal == "gnd" || signal == "0" {
                        String::new()
                    } else {
                        "--".to_string()
                    },
                )
            }
        }
        _ => None,
    }
}

fn current_iso_date() -> Option<String> {
    let now = OffsetDateTime::now_local().unwrap_or_else(|_| OffsetDateTime::now_utc());
    now.date()
        .format(format_description!("[year]-[month]-[day]"))
        .ok()
}

fn resolve_project_git_hash(project: &LoadedProjectSettings, short: bool) -> Option<String> {
    let project_dir = project.path.parent()?;
    let mut command = Command::new("git");
    command.arg("-C").arg(project_dir).arg("rev-parse");

    if short {
        command.arg("--short");
    }

    let output = command.arg("HEAD").output().ok()?;

    if !output.status.success() {
        return None;
    }

    let hash = String::from_utf8(output.stdout).ok()?;
    let hash = hash.trim();

    (!hash.is_empty()).then(|| hash.to_string())
}

// Upstream parity: reduced local helper for the global-label `CONNECTION_TYPE` branch in
// `SCH_LABEL_BASE::ResolveTextVar()`. This is not a full 1:1 label resolver because the current
// intersheet path only exercises global labels, but it is still needed so shape-owned text vars do
// not wait on the blocked connectivity/net-name model.
fn global_label_connection_type(label: &crate::model::Label) -> Option<&'static str> {
    use crate::model::LabelShape;

    match label.shape {
        LabelShape::Input => Some("Input"),
        LabelShape::Output => Some("Output"),
        LabelShape::Bidirectional => Some("Bidirectional"),
        LabelShape::TriState => Some("Tri-State"),
        LabelShape::Unspecified => Some("Passive"),
        LabelShape::Dot | LabelShape::Round | LabelShape::Diamond | LabelShape::Rectangle => {
            Some("???")
        }
    }
}

// Upstream parity: reduced local helper for the `SCH_LABEL_BASE::GetShownText()` /
// `ResolveTextVar()` path when the owning item is a `SCH_SHEET_PIN`. This is not a 1:1 KiCad
// sheet-pin text owner because the Rust tree still lacks live `SCH_SHEET_PIN` / `SCH_CONNECTION`
// objects and sheet-pin fields, but it preserves the exercised owner split:
// connection-backed tokens resolve from the parent-sheet pin connection point, while remaining
// tokens recurse through the child sheet path via `SCH_SHEET::ResolveTextVar()`. The helper exists
// because ERC hierarchical-sheet checks need a real sheet-pin shown-text owner instead of raw pin
// names. Remaining divergence is fuller sheet-pin field and connection-object coverage.
pub(crate) fn shown_sheet_pin_text(
    schematics: &[Schematic],
    sheet_paths: &[LoadedSheetPath],
    parent_sheet_path: &LoadedSheetPath,
    child_sheet_path: &LoadedSheetPath,
    project: Option<&LoadedProjectSettings>,
    current_variant: Option<&str>,
    reduced_graph: Option<&ReducedProjectNetGraph>,
    pin: &crate::model::SheetPin,
) -> String {
    resolve_text_variables(
        &pin.name,
        &|token| {
            let token_upper = token.to_ascii_uppercase();

            match token_upper.as_str() {
                "NET_NAME" => {
                    return resolve_sheet_pin_connectivity_text_var(
                        schematics,
                        sheet_paths,
                        parent_sheet_path,
                        project,
                        current_variant,
                        reduced_graph,
                        pin.at,
                        child_sheet_path.sheet_uuid.as_deref(),
                        SymbolPinTextVarKind::NetName,
                    )
                    .or_else(|| Some(String::new()));
                }
                "SHORT_NET_NAME" => {
                    return resolve_sheet_pin_connectivity_text_var(
                        schematics,
                        sheet_paths,
                        parent_sheet_path,
                        project,
                        current_variant,
                        reduced_graph,
                        pin.at,
                        child_sheet_path.sheet_uuid.as_deref(),
                        SymbolPinTextVarKind::ShortNetName,
                    )
                    .or_else(|| Some(String::new()));
                }
                "NET_CLASS" => {
                    return resolve_sheet_pin_connectivity_text_var(
                        schematics,
                        sheet_paths,
                        parent_sheet_path,
                        project,
                        current_variant,
                        reduced_graph,
                        pin.at,
                        child_sheet_path.sheet_uuid.as_deref(),
                        SymbolPinTextVarKind::NetClass,
                    )
                    .or_else(|| Some(String::new()));
                }
                "CONNECTION_TYPE" => {
                    use crate::model::SheetPinShape;

                    return Some(
                        match pin.shape {
                            SheetPinShape::Input => "Input",
                            SheetPinShape::Output => "Output",
                            SheetPinShape::Bidirectional => "Bidirectional",
                            SheetPinShape::TriState => "Tri-State",
                            SheetPinShape::Unspecified => "Passive",
                        }
                        .to_string(),
                    );
                }
                _ => {}
            }

            if token.contains(':') {
                if let Some(value) = resolve_cross_reference_text_var_with_graph(
                    schematics,
                    sheet_paths,
                    child_sheet_path,
                    project,
                    current_variant,
                    reduced_graph,
                    token,
                ) {
                    return Some(value);
                }
            }

            resolve_sheet_text_var(
                schematics,
                sheet_paths,
                child_sheet_path,
                project,
                current_variant,
                token,
                1,
            )
        },
        0,
    )
}

// Upstream parity: reduced local helper for the child-sheet dispatch that KiCad reaches before
// `SCH_SHEET_PIN::GetShownText()`. This is not a 1:1 `SCH_SHEET_PATH` walk because the Rust tree
// still matches reduced loaded sheet paths by stored UUID/path snapshots, but it keeps current-
// sheet net-name and graph-driver callers on the same shown-text owner instead of falling back to
// raw sheet-pin names when the child sheet is available. Remaining divergence is fuller live sheet
// object ownership.
pub(crate) fn reduced_shown_sheet_pin_text(
    schematics: &[Schematic],
    sheet_paths: &[LoadedSheetPath],
    parent_sheet_path: &LoadedSheetPath,
    sheet: &crate::model::Sheet,
    project: Option<&LoadedProjectSettings>,
    current_variant: Option<&str>,
    reduced_graph: Option<&ReducedProjectNetGraph>,
    pin: &crate::model::SheetPin,
) -> String {
    let Some(child_sheet_path) = sheet_paths
        .iter()
        .filter(|candidate| {
            candidate
                .instance_path
                .starts_with(&parent_sheet_path.instance_path)
                && candidate.instance_path != parent_sheet_path.instance_path
        })
        .find(|candidate| candidate.sheet_uuid == sheet.uuid)
    else {
        return pin.name.clone();
    };

    shown_sheet_pin_text(
        schematics,
        sheet_paths,
        parent_sheet_path,
        child_sheet_path,
        project,
        current_variant,
        reduced_graph,
        pin,
    )
}

// Upstream parity: reduced local helper for the currently exercised `PROJECT::TextVarResolver()`
// slice. This is not a 1:1 KiCad boundary because the Rust tree still lacks KiCad's fuller
// project resolver stack, but it keeps project-owned token handling in one place for the
// intersheet shown-text path. The VCS hash branch is not 1:1 KiCad because this tree uses system
// `git` instead of KiCad's in-process git utility, but it is still needed to cover the exercised
// `${VCSHASH}` / `${VCSSHORTHASH}` intersheet path. Remaining divergence is deeper repository
// utility behavior beyond these tokens.
fn resolve_project_text_var(
    project: Option<&LoadedProjectSettings>,
    token: &str,
) -> Option<String> {
    let project = project?;

    if token.eq("PROJECTNAME") {
        return Some(project.project_name());
    }

    if token.eq("CURRENT_DATE") {
        return current_iso_date();
    }

    if token.eq("VCSHASH") {
        return resolve_project_git_hash(project, false);
    }

    if token.eq("VCSSHORTHASH") {
        return resolve_project_git_hash(project, true);
    }

    project.text_variable(token).map(str::to_string)
}

// Upstream parity: reduced local analogue for the schematic/project fallback half of
// `SCHEMATIC::ResolveTextVar()`. This is not 1:1 because the current tree still lacks the full
// project/controller resolver stack, but it now covers the exercised schematic/title-block/project
// token slice used by intersheet shown text and reduced drawing-sheet text. `KICAD_VERSION` is
// still not 1:1 KiCad because the local tree falls back to schematic generator metadata instead of
// the real application version string.
// Upstream parity: reduced local analogue for the schematic/project fallback half of
// `SCHEMATIC::ResolveTextVar()`. This is not 1:1 because the current tree still lacks the full
// project/controller resolver stack, but it now covers the exercised schematic/title-block/project
// token slice used by intersheet shown text, reduced drawing-sheet text, and reduced netlist
// design-header export. `KICAD_VERSION` is still not 1:1 KiCad because the local tree falls back
// to schematic generator metadata instead of KiCad build metadata.
pub(crate) fn resolve_schematic_text_var(
    schematics: &[Schematic],
    loaded_path: &LoadedSheetPath,
    project: Option<&LoadedProjectSettings>,
    current_variant: Option<&str>,
    token: &str,
) -> Option<String> {
    let schematic = schematics
        .iter()
        .find(|schematic| schematic.path == loaded_path.schematic_path)?;
    let token_upper = token.to_ascii_uppercase();

    if matches!(token_upper.as_str(), "VARIANT" | "VARIANTNAME") {
        return Some(current_variant.unwrap_or_default().to_string());
    }

    if token_upper == "VARIANT_DESC" {
        return Some(
            current_variant
                .and_then(|variant| {
                    project.and_then(|project| project.variant_description(variant))
                })
                .unwrap_or_default()
                .to_string(),
        );
    }

    match token_upper.as_str() {
        "KICAD_VERSION" => {
            return Some(
                schematic
                    .generator_version
                    .clone()
                    .unwrap_or_else(|| schematic.generator.clone()),
            );
        }
        "FILENAME" => {
            return loaded_path
                .schematic_path
                .file_name()
                .and_then(|name| name.to_str())
                .map(str::to_string);
        }
        "FILEPATH" => {
            return Some(loaded_path.schematic_path.to_string_lossy().into_owned());
        }
        _ => {}
    }

    if let Some(value) = resolve_project_text_var(project, token) {
        return Some(value);
    }

    let title_block = schematic.screen.title_block.as_ref();
    match token_upper.as_str() {
        "ISSUE_DATE" => Some(
            title_block
                .and_then(|title_block| title_block.date.clone())
                .unwrap_or_default(),
        ),
        "REVISION" => Some(
            title_block
                .and_then(|title_block| title_block.revision.clone())
                .unwrap_or_default(),
        ),
        "TITLE" => Some(
            title_block
                .and_then(|title_block| title_block.title.clone())
                .unwrap_or_default(),
        ),
        "COMPANY" => Some(
            title_block
                .and_then(|title_block| title_block.company.clone())
                .unwrap_or_default(),
        ),
        _ if token_upper.starts_with("COMMENT") => token_upper["COMMENT".len()..]
            .parse::<usize>()
            .ok()
            .filter(|number| (1..=9).contains(number))
            .map(|number| {
                title_block
                    .and_then(|title_block| title_block.comment(number))
                    .unwrap_or_default()
                    .to_string()
            }),
        _ => None,
    }
}

// Upstream parity: reduced local analogue for the drawing-sheet text-variable path used by
// `DS_DRAW_ITEM_TEXT::GetShownText()` in ERC `TestTextVars()`. This is not 1:1 because the local
// tree still lacks KiCad's fuller worksheet/title-block painter stack, but it now resolves the
// exercised worksheet tokens through the same loaded sheet/schematic/project state used elsewhere.
pub(crate) fn resolve_drawing_sheet_text_var(
    schematics: &[Schematic],
    sheet_paths: &[LoadedSheetPath],
    loaded_path: &LoadedSheetPath,
    project: Option<&LoadedProjectSettings>,
    current_variant: Option<&str>,
    token: &str,
) -> Option<String> {
    let token_upper = token.to_ascii_uppercase();

    match token {
        "#" => {
            // upstream: SCH_SHEET_PATH::GetPageNumber() — the file's
            //   sheet-instance page token, empty when unset (the
            //   sequential sheet number is never substituted)
            return Some(loaded_path.page.clone().unwrap_or_default());
        }
        "##" => {
            return Some(loaded_path.sheet_count.to_string());
        }
        "SHEETPATH" => {
            return Some(loaded_path.instance_path.clone());
        }
        _ => {}
    }

    if token_upper == "PAPER" {
        return schematics
            .iter()
            .find(|schematic| schematic.path == loaded_path.schematic_path)
            .and_then(|schematic| schematic.screen.paper.as_ref())
            .map(|paper| paper.kind.clone());
    }

    resolve_sheet_text_var(
        schematics,
        sheet_paths,
        loaded_path,
        project,
        current_variant,
        token,
        0,
    )
    .or_else(|| {
        resolve_schematic_text_var(schematics, loaded_path, project, current_variant, token)
    })
}

// upstream: DS_DRAW_ITEM_LIST::BuildFullText() wsResolver under the
//   ERC_TESTER::TestTextVars() dummy context (page "1", sheet count 1,
//   dummyFilename/dummySheet/dummyLayer; sheet path unset -> "")
// parity_status: partial
// local_kind: upstream-native
// divergence: title-block/project fallthrough reuses ki2's case-insensitive
//   sheet chain (upstream TITLE_BLOCK::TextVarResolver is case-sensitive
//   IsSameAs, so e.g. lowercase ${title} stays unresolved upstream);
//   KICAD_VERSION falls through to ki2's generator-metadata value instead
//   of the Pgm product/base-version string (unobservable for ERC)
// local_only_reason: none
// replaced_by: none
// remove_when: none
pub(crate) fn resolve_drawing_sheet_text_var_for_erc(
    schematics: &[Schematic],
    sheet_paths: &[LoadedSheetPath],
    loaded_path: &LoadedSheetPath,
    project: Option<&LoadedProjectSettings>,
    current_variant: Option<&str>,
    token: &str,
) -> Option<String> {
    match token {
        "#" => return Some("1".to_string()),
        "##" => return Some("1".to_string()),
        "SHEETNAME" => return Some("dummySheet".to_string()),
        "SHEETPATH" => return Some(String::new()),
        "FILENAME" | "FILEPATH" => return Some("dummyFilename".to_string()),
        "LAYER" => return Some("dummyLayer".to_string()),
        "VARIANT" | "VARIANT_DESC" => return Some(String::new()),
        _ => {}
    }

    resolve_drawing_sheet_text_var(
        schematics,
        sheet_paths,
        loaded_path,
        project,
        current_variant,
        token,
    )
}

// Upstream parity: local helper for the page-ref-map portion of
// `SCHEMATIC::RecomputeIntersheetRefs()`. This is not a 1:1 KiCad routine because the Rust loader
// still builds from loaded-sheet-path snapshots instead of schematic-owned hierarchy objects, but
// it now shares the same reduced shown-text resolution path used by current-sheet refresh,
// including current-variant sheet-state tokens and exercised project text variables.
pub(crate) fn build_intersheet_ref_maps(
    schematics: &[Schematic],
    sheet_paths: &[LoadedSheetPath],
    project: Option<&LoadedProjectSettings>,
    current_variant: Option<&str>,
) -> (
    HashMap<String, String>,
    HashMap<String, BTreeSet<usize>>,
    HashMap<usize, String>,
) {
    let mut page_refs_map: HashMap<String, BTreeSet<usize>> = HashMap::new();
    let mut virtual_page_to_sheet_page = HashMap::new();
    // Literal labels can be grouped without running the connectivity graph.
    // Reuse a single graph for labels whose variables may query connectivity.
    let reduced_graph = OnceCell::new();

    for sheet_path in sheet_paths {
        virtual_page_to_sheet_page.insert(
            sheet_path.sheet_number,
            sheet_path
                .page
                .clone()
                .unwrap_or_else(|| sheet_path.sheet_number.to_string()),
        );

        let Some(schematic) = schematics
            .iter()
            .find(|schematic| schematic.path == sheet_path.schematic_path)
        else {
            continue;
        };

        for item in &schematic.screen.items {
            if let SchItem::Label(label) = item {
                if label.kind == crate::model::LabelKind::Global {
                    let shown_text = if label.text.contains("${") {
                        let graph = reduced_graph.get_or_init(|| {
                            collect_reduced_project_net_graph(
                                schematics,
                                sheet_paths,
                                project,
                                current_variant,
                                false,
                            )
                        });
                        shown_global_label_text_with_graph(
                            schematics,
                            sheet_paths,
                            sheet_path,
                            project,
                            current_variant,
                            Some(graph),
                            label,
                        )
                    } else {
                        label.text.clone()
                    };
                    page_refs_map
                        .entry(shown_text)
                        .or_default()
                        .insert(sheet_path.sheet_number);
                }
            }
        }
    }

    let values = page_refs_map
        .iter()
        .map(|(label, page_numbers)| {
            let refs = page_numbers
                .iter()
                .filter_map(|page_number| virtual_page_to_sheet_page.get(page_number))
                .cloned()
                .collect::<Vec<_>>()
                .join(",");
            (label.clone(), format!("[{refs}]"))
        })
        .collect();

    (values, page_refs_map, virtual_page_to_sheet_page)
}

// Upstream parity: reduced loader-side analogue for the sheet-path recursion inside
// `SCHEMATIC::ResolveTextVar()`. This is not 1:1 because the current Rust tree still resolves
// from loaded path snapshots instead of KiCad's live sheet objects, but it now carries the
// exercised sheet/schematic/project variable chain used by intersheet shown text. Remaining
// divergence is outside this recursive branch.
pub(crate) fn resolve_sheet_text_var(
    schematics: &[Schematic],
    sheet_paths: &[LoadedSheetPath],
    loaded_path: &LoadedSheetPath,
    project: Option<&LoadedProjectSettings>,
    current_variant: Option<&str>,
    token: &str,
    depth: usize,
) -> Option<String> {
    resolve_sheet_text_var_with_context(
        schematics,
        sheet_paths,
        loaded_path,
        Some(loaded_path),
        project,
        current_variant,
        token,
        depth,
    )
}

// upstream: SCH_SHEET::ResolveTextVar( aPath, token ) during SCH_FIELD::GetShownText()
// parity_status: partial
// local_kind: local-only-transitional
// divergence: projects live sheet and schematic ownership through loaded snapshots; caller context
//   is supplied explicitly to reproduce the exporter phase that requests shown text
// local_only_reason: keeps sheet-field ownership separate from the current hierarchy path used by
//   KiCad's shown-text resolver
// replaced_by: live SCH_SHEET/SCH_SHEET_PATH text-variable resolution
// remove_when: exporter and loader resolve sheet fields through the live hierarchy owner
fn resolve_sheet_text_var_with_context(
    schematics: &[Schematic],
    sheet_paths: &[LoadedSheetPath],
    loaded_path: &LoadedSheetPath,
    current_sheet_context: Option<&LoadedSheetPath>,
    project: Option<&LoadedProjectSettings>,
    current_variant: Option<&str>,
    token: &str,
    depth: usize,
) -> Option<String> {
    if depth > 8 {
        return None;
    }

    let token_upper = token.to_ascii_uppercase();

    match token_upper.as_str() {
        "#" => {
            return Some(
                current_sheet_context
                    .and_then(|context| sheet_path_instance_page(schematics, sheet_paths, context))
                    .unwrap_or_default(),
            );
        }
        "##" => {
            return Some(current_sheet_context.map_or_else(
                || sheet_paths.len().to_string(),
                |context| context.sheet_count.to_string(),
            ));
        }
        "SHEETPATH" => {
            return Some(current_sheet_context.map_or_else(
                || "/".to_string(),
                |context| {
                    sheet_path_human_readable_at_depth(
                        schematics,
                        sheet_paths,
                        context,
                        Some(context),
                        project,
                        current_variant,
                        true,
                        false,
                        false,
                        depth + 1,
                    )
                },
            ));
        }
        _ => {}
    }

    let state = resolved_sheet_text_state(schematics, sheet_paths, loaded_path, current_variant)?;

    if let Some(property) = state
        .properties
        .iter()
        .find(|property| property_matches_upper_name(property, &token_upper))
    {
        return Some(resolve_text_variables(
            &property.value,
            &|nested| {
                resolve_sheet_text_var_with_context(
                    schematics,
                    sheet_paths,
                    loaded_path,
                    current_sheet_context,
                    project,
                    current_variant,
                    nested,
                    depth + 1,
                )
            },
            depth + 1,
        ));
    }

    match token_upper.as_str() {
        "EXCLUDE_FROM_BOM" => {
            return Some(if state.in_bom {
                String::new()
            } else {
                "Excluded from BOM".to_string()
            });
        }
        "EXCLUDE_FROM_BOARD" => {
            return Some(if state.on_board {
                String::new()
            } else {
                "Excluded from board".to_string()
            });
        }
        "EXCLUDE_FROM_SIM" => {
            return Some(if state.excluded_from_sim {
                "Excluded from simulation".to_string()
            } else {
                String::new()
            });
        }
        "DNP" => {
            return Some(if state.dnp {
                "DNP".to_string()
            } else {
                String::new()
            });
        }
        _ => {}
    }

    let parent_sheet_path = current_sheet_context
        .and_then(|context| parent_loaded_sheet_path(sheet_paths, context));

    parent_sheet_path
        .and_then(|parent| {
            resolve_sheet_text_var_with_context(
                schematics,
                sheet_paths,
                parent,
                Some(parent),
                project,
                current_variant,
                token,
                depth + 1,
            )
        })
        .or_else(|| {
            resolve_schematic_text_var(schematics, loaded_path, project, current_variant, token)
        })
}

// upstream: SCH_FIELD::GetShownText() variable resolution for SCH_SHEET::SHEET_NAME
// parity_status: partial
// local_kind: local-only-transitional
// divergence: uses reduced properties and the caller-provided hierarchy context instead of live
//   SCH_FIELD and SCH_SHEET_PATH objects
// local_only_reason: resolves path labels before a live sheet-field owner exists in the loader
// replaced_by: live sheet-field GetShownText() during hierarchy/export traversal
// remove_when: the loader retains SCH_SHEET objects and resolver context
pub(crate) fn resolve_sheet_field_text(
    schematics: &[Schematic],
    sheet_paths: &[LoadedSheetPath],
    owner_path: &LoadedSheetPath,
    current_sheet_context: Option<&LoadedSheetPath>,
    project: Option<&LoadedProjectSettings>,
    current_variant: Option<&str>,
    raw_text: &str,
    depth: usize,
) -> String {
    resolve_text_variables(
        raw_text,
        &|token| {
            resolve_sheet_text_var_with_context(
                schematics,
                sheet_paths,
                owner_path,
                current_sheet_context,
                project,
                current_variant,
                token,
                depth + 1,
            )
        },
        depth,
    )
}

// upstream: SCH_SHEET_PATH::GetPageNumber() and SCH_SHEET::getPageNumber(parentPath)
// parity_status: partial
// local_kind: local-only-transitional
// divergence: reads the parsed sheet-instance snapshot and cannot represent live hierarchy edits
// local_only_reason: distinguishes a serialized page number from a UI-assigned initial page
// replaced_by: live SCH_SHEET_PATH::GetPageNumber()
// remove_when: loaded hierarchy owns the live SCH_SHEET_INSTANCE list
fn sheet_path_instance_page(
    schematics: &[Schematic],
    sheet_paths: &[LoadedSheetPath],
    loaded_path: &LoadedSheetPath,
) -> Option<String> {
    // upstream: SCH_SHEET_PATH::GetPageNumber() reads the SCH_SHEET
    //   instance page for the parent path, which load-time
    //   UpdateSheetInstanceData populated from the file's sheet-instance
    //   page tokens; LoadedSheetPath.page carries exactly that token
    //   (no sequential fallback when the file has none).
    if let Some(page) = &loaded_path.page {
        return Some(page.clone());
    }
    let sheet = find_sheet_for_loaded_path(schematics, sheet_paths, loaded_path)?;
    let parent_path = loaded_path
        .instance_path
        .rsplit_once('/')
        .map(|(parent, _)| parent)
        .unwrap_or_default();

    sheet
        .instances
        .iter()
        .find(|instance| instance.path == parent_path)
        .and_then(|instance| instance.page.clone())
}

pub(crate) fn resolve_text_variables(
    text: &str,
    resolver: &dyn Fn(&str) -> Option<String>,
    depth: usize,
) -> String {
    if depth > 8 || !text.contains("${") {
        return text.to_string();
    }

    let mut out = String::with_capacity(text.len());
    let mut rest = text;

    while let Some(start) = rest.find("${") {
        out.push_str(&rest[..start]);
        let after_start = &rest[start + 2..];

        let Some(end) = after_start.find('}') else {
            out.push_str(&rest[start..]);
            return out;
        };

        let token = &after_start[..end];
        if let Some(value) = resolver(token) {
            out.push_str(&value);
        } else {
            out.push_str("${");
            out.push_str(token);
            out.push('}');
        }

        rest = &after_start[end + 1..];
    }

    out.push_str(rest);
    out
}

// Upstream parity: reduced local analogue for `SCH_LABEL_BASE::GetShownText( sheet )` on the
// loader's intersheet-ref path. This is not 1:1 KiCad because the current tree still lacks the
// broader text-variable resolver stack (`ResolveTextVar`, net connection variables, cross
// references). It exists to restore the ERC-visible sheet-path text resolution slice needed for
// global-label page-ref grouping on reused sheets, including current-variant tokens, title-block
// tokens, project text variables, and the sheet-field / `DNP` / exclusion-token slice; remaining
// divergence is the unported broader resolver surface, not this exercised loader path.
pub(crate) fn shown_global_label_text(
    schematics: &[Schematic],
    sheet_paths: &[LoadedSheetPath],
    loaded_path: &LoadedSheetPath,
    project: Option<&LoadedProjectSettings>,
    current_variant: Option<&str>,
    label: &crate::model::Label,
) -> String {
    shown_global_label_text_with_graph(
        schematics,
        sheet_paths,
        loaded_path,
        project,
        current_variant,
        None,
        label,
    )
}

fn shown_global_label_text_with_graph(
    schematics: &[Schematic],
    sheet_paths: &[LoadedSheetPath],
    loaded_path: &LoadedSheetPath,
    project: Option<&LoadedProjectSettings>,
    current_variant: Option<&str>,
    reduced_graph: Option<&ReducedProjectNetGraph>,
    label: &crate::model::Label,
) -> String {
    resolve_text_variables(
        &label.text,
        &|token| {
            let token_upper = token.to_ascii_uppercase();

            if let Some(value) = resolve_label_connectivity_text_var_with_graph(
                schematics,
                sheet_paths,
                loaded_path,
                project,
                current_variant,
                reduced_graph,
                label,
                token,
            ) {
                return Some(value);
            }

            if token.contains(':') {
                if let Some(value) = resolve_cross_reference_text_var_with_graph(
                    schematics,
                    sheet_paths,
                    loaded_path,
                    project,
                    current_variant,
                    reduced_graph,
                    token,
                ) {
                    return Some(value);
                }
            }

            if token_upper == "CONNECTION_TYPE" {
                return global_label_connection_type(label).map(str::to_string);
            }

            if let Some(property) = label
                .properties
                .iter()
                .find(|property| property_matches_upper_name(property, &token_upper))
            {
                return Some(resolve_text_variables(
                    &property.value,
                    &|nested| {
                        resolve_sheet_text_var(
                            schematics,
                            sheet_paths,
                            loaded_path,
                            project,
                            current_variant,
                            nested,
                            1,
                        )
                    },
                    1,
                ));
            }

            resolve_sheet_text_var(
                schematics,
                sheet_paths,
                loaded_path,
                project,
                current_variant,
                token,
                1,
            )
        },
        0,
    )
}

#[cfg(test)]
mod sheet_path_human_readable_tests {
    use super::{
        LoadedSheetPath, parent_loaded_sheet_path, sheet_path_human_readable,
    };
    use crate::model::{PropertyKind, SchItem, SheetLocalInstance};
    use std::path::PathBuf;

    fn sheet_path(symbol_path: &str, instance_path: &str) -> LoadedSheetPath {
        LoadedSheetPath {
            schematic_path: PathBuf::from("root.kicad_sch"),
            instance_path: instance_path.to_string(),
            symbol_path: symbol_path.to_string(),
            sheet_uuid: None,
            sheet_name: None,
            page: None,
            sheet_number: 1,
            sheet_count: 1,
        }
    }

    // upstream: SCH_SHEET_PATH parent (pop_back). Exact parent wins;
    // legacy loads with no exact parent entry fall back to the
    // longest equal-or-ancestor symbol path (last max on ties);
    // a root path has no parent.
    #[test]
    fn parent_loaded_sheet_path_exact_fallback_and_root() {
        let root = sheet_path("", "/root");
        let mid = sheet_path("/root", "/root/mid");
        let leaf = sheet_path("/root/mid", "/root/mid/leaf");
        let orphan = sheet_path("/root/missing/deep", "/root/missing/deep");
        let dup_a = sheet_path("/root", "/root/dup-a");
        let dup_b = sheet_path("/root", "/root/dup-b");
        let paths = vec![
            root.clone(),
            mid.clone(),
            leaf.clone(),
            orphan.clone(),
            dup_a,
            dup_b.clone(),
        ];
        let exact = vec![root.clone(), mid.clone(), leaf.clone()];
        assert_eq!(
            parent_loaded_sheet_path(&exact, &leaf).map(|p| p.instance_path.as_str()),
            Some("/root/mid")
        );
        // parent symbol path "/root/missing" has no exact entry; the
        // longest ancestor-or-equal is "/root" (last tie: dup_b)
        assert_eq!(
            parent_loaded_sheet_path(&paths, &orphan).map(|p| p.instance_path.as_str()),
            Some("/root/dup-b")
        );
        // no loaded entry at or above the dropped prefix -> no parent
        let no_root = vec![mid.clone(), leaf.clone()];
        assert_eq!(parent_loaded_sheet_path(&no_root, &mid), None);
    }

    #[test]
    fn netname_sheet_path_uses_kicad_context_escape_rules() {
        let child_path = LoadedSheetPath {
            schematic_path: PathBuf::from("child.kicad_sch"),
            instance_path: "/root-uuid/child-uuid".to_string(),
            symbol_path: String::new(),
            sheet_uuid: Some("child-uuid".to_string()),
            sheet_name: Some("Child/Line\nPage\r".to_string()),
            page: Some("2".to_string()),
            sheet_number: 2,
            sheet_count: 2,
        };

        assert_eq!(
            sheet_path_human_readable(
                &[],
                std::slice::from_ref(&child_path),
                &child_path,
                Some(&child_path),
                None,
                None,
                true,
                false,
                true,
            ),
            "/Child{slash}LinePage/"
        );
        assert_eq!(
            sheet_path_human_readable(
                &[],
                std::slice::from_ref(&child_path),
                &child_path,
                Some(&child_path),
                None,
                None,
                true,
                false,
                false,
            ),
            "/Child/Line\nPage\r/"
        );
        assert_eq!(
            sheet_path_human_readable(
                &[],
                std::slice::from_ref(&child_path),
                &child_path,
                Some(&child_path),
                None,
                None,
                true,
                true,
                true,
            ),
            "/Child{slash}LinePage"
        );
    }

    #[test]
    fn sheet_name_shown_text_uses_exporters_current_sheet_context() {
        let root_file =
            PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/hierarchical.kicad_sch");
        let mut root = crate::parser::parse_schematic_file(&root_file).expect("parse root sheet");
        let child_uuid = "73000000-0000-0000-0000-000000000002";
        let root_uuid = "73000000-0000-0000-0000-000000000001";
        let sheet = root
            .screen
            .items
            .iter_mut()
            .find_map(|item| match item {
                SchItem::Sheet(sheet) if sheet.uuid.as_deref() == Some(child_uuid) => Some(sheet),
                _ => None,
            })
            .expect("hierarchical sheet");
        sheet
            .properties
            .iter_mut()
            .find(|property| property.kind == PropertyKind::SheetName)
            .expect("sheet name field")
            .value = "Page-${#}".to_string();

        let root_path = LoadedSheetPath {
            schematic_path: root_file.clone(),
            instance_path: format!("/{root_uuid}"),
            symbol_path: format!("/{root_uuid}"),
            sheet_uuid: None,
            sheet_name: None,
            page: Some("1".to_string()),
            sheet_number: 1,
            sheet_count: 2,
        };
        let child_path = LoadedSheetPath {
            schematic_path: root_file.with_file_name("sub_sheet.kicad_sch"),
            instance_path: format!("/{root_uuid}/{child_uuid}"),
            symbol_path: format!("/{root_uuid}/{child_uuid}"),
            sheet_uuid: Some(child_uuid.to_string()),
            sheet_name: Some("Page-${#}".to_string()),
            page: Some("2".to_string()),
            sheet_number: 2,
            sheet_count: 2,
        };
        let mut schematics = [root];
        let paths = [root_path.clone(), child_path.clone()];

        assert_eq!(
            sheet_path_human_readable(
                &schematics,
                &paths,
                &child_path,
                None,
                None,
                None,
                true,
                false,
                false,
            ),
            "/Page-/"
        );

        let sheet = schematics[0]
            .screen
            .items
            .iter_mut()
            .find_map(|item| match item {
                SchItem::Sheet(sheet) if sheet.uuid.as_deref() == Some(child_uuid) => Some(sheet),
                _ => None,
            })
            .expect("hierarchical sheet");
        sheet.instances = vec![SheetLocalInstance {
            project: String::new(),
            path: root_path.instance_path.clone(),
            page: Some("2".to_string()),
            variants: std::collections::BTreeMap::new(),
        }];
        assert_eq!(
            sheet_path_human_readable(
                &schematics,
                &paths,
                &child_path,
                Some(&child_path),
                None,
                None,
                true,
                false,
                false,
            ),
            "/Page-2/"
        );
        // Long root-name form: root screen file stem replaces the "/" prefix
        // (upstream SCH_SHEET_PATH::PathHumanReadable(false, ...)).
        assert_eq!(
            sheet_path_human_readable(
                &schematics,
                &paths,
                &child_path,
                Some(&child_path),
                None,
                None,
                false,
                false,
                false,
            ),
            "hierarchical/Page-2/"
        );
        assert_eq!(
            sheet_path_human_readable(
                &schematics,
                &paths,
                &child_path,
                Some(&child_path),
                None,
                None,
                false,
                true,
                false,
            ),
            "hierarchical/Page-2"
        );
        assert_eq!(
            super::resolve_sheet_field_text(
                &schematics,
                &paths,
                &child_path,
                Some(&child_path),
                None,
                None,
                "${sheetpath}",
                0,
            ),
            "/Page-2/"
        );
    }
}

#[cfg(test)]
mod pin_function_compare_order_tests {
    use super::{LoadedSheetPath, ResolvedSymbolTextState, resolve_symbol_pin_function_text_var};
    use crate::model::{
        LibDrawItem, LibSymbol, LibSymbolUnit, PropertyKind, Symbol, SymbolLocalInstance,
    };
    use std::path::PathBuf;

    fn pin(unit_number: i32, name: &str, at: [f64; 2]) -> LibDrawItem {
        let mut item = LibDrawItem::new("pin", unit_number, 1);
        item.at = Some(at);
        item.angle = Some(180.0);
        item.length = Some(2.54);
        item.name = Some(name.to_string());
        item.number = Some("1".to_string());
        item.electrical_type = Some("passive".to_string());
        item.graphic_shape = Some("line".to_string());
        item
    }

    // upstream: LIB_SYMBOL pins are stored SCH_PIN::compare-sorted
    //   (AddDrawItem), and GetAllLibPins()/GetPins() walk that order.
    //   Storage here is deliberately scrambled (unit 2 bucket first,
    //   unit-1 pins in descending position order) to prove the search
    //   sorts by compare instead of trusting storage order.
    #[test]
    fn pin_function_search_uses_kicad_compare_order() {
        let mut lib_symbol = LibSymbol::new("Device:DUAL".to_string());
        lib_symbol.units = vec![
            LibSymbolUnit {
                name: "DUAL_2_1".to_string(),
                unit_number: 2,
                body_style: 1,
                unit_name: None,
                draw_item_kinds: vec!["pin".to_string()],
                draw_items: vec![pin(2, "A2", [0.0, 0.0])],
            },
            LibSymbolUnit {
                name: "DUAL_1_1".to_string(),
                unit_number: 1,
                body_style: 1,
                unit_name: None,
                draw_item_kinds: vec!["pin".to_string()],
                draw_items: vec![pin(1, "B1", [10.0, 0.0]), pin(1, "A1", [0.0, 0.0])],
            },
        ];

        let mut symbol = Symbol::new();
        symbol.lib_id = "Device:DUAL".to_string();
        symbol.unit = Some(1);
        symbol.lib_symbol = Some(lib_symbol);
        for property in &mut symbol.properties {
            if property.kind == PropertyKind::SymbolReference {
                property.value = "U1".to_string();
            }
        }
        symbol.instances = vec![SymbolLocalInstance {
            project: String::new(),
            path: "/sym-uuid".to_string(),
            reference: Some("U1".to_string()),
            unit: Some(1),
            value: None,
            footprint: None,
            variants: Default::default(),
        }];
        let state = ResolvedSymbolTextState {
            properties: symbol.properties.clone(),
        };
        let loaded_path = LoadedSheetPath {
            schematic_path: PathBuf::from("root.kicad_sch"),
            instance_path: "/sym-uuid".to_string(),
            symbol_path: String::new(),
            sheet_uuid: None,
            sheet_name: None,
            page: Some("1".to_string()),
            sheet_number: 1,
            sheet_count: 1,
        };

        for (token, expected) in [
            ("REFERENCE(1)", "U1A"),
            ("UNIT(1)", "A"),
            ("PIN_BASE_NAME(1)", "A1"),
            ("PIN_NAME(1)", "A1"),
            ("PIN_ALT_LIST(1)", ""),
        ] {
            assert_eq!(
                resolve_symbol_pin_function_text_var(
                    &[],
                    &[],
                    &loaded_path,
                    None,
                    None,
                    None,
                    &symbol,
                    &state,
                    token,
                )
                .as_deref(),
                Some(expected),
                "{token}"
            );
        }
    }
}
