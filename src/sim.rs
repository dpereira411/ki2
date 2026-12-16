use std::env;
use std::fs;
use std::path::Component;
use std::path::{Path, PathBuf};

use crate::model::{EmbeddedFile, EmbeddedFileType, ResolvedSimModelKind, Screen, Symbol};

pub use crate::model::{ResolvedSimLibrary, SimLibraryKind, SimLibrarySource};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SimLibraryContent {
    pub source: SimLibrarySource,
    pub text: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResolvedSimModel {
    pub library: ResolvedSimLibrary,
    pub name: String,
    pub kind: ResolvedSimModelKind,
    pub model_type: Option<String>,
    pub ibis_model_type: Option<String>,
    pub diff_pin: Option<String>,
    pub pins: Vec<String>,
    pub params: Vec<(String, Option<String>)>,
}

fn ibis_kind_override(model_type: Option<&str>) -> Option<ResolvedSimModelKind> {
    match model_type?.trim() {
        "DEVICE" => Some(ResolvedSimModelKind::IbisComponent),
        "DCDRIVER" => Some(ResolvedSimModelKind::IbisDriverDc),
        "RECTDRIVER" => Some(ResolvedSimModelKind::IbisDriverRect),
        "PRBSDRIVER" => Some(ResolvedSimModelKind::IbisDriverPrbs),
        _ => None,
    }
}

fn sim_library_source_key(source: &SimLibrarySource) -> String {
    match source {
        SimLibrarySource::Filesystem(path) => format!("fs:{}", path.display()),
        SimLibrarySource::SchematicEmbedded { name } => format!("sch:{name}"),
        SimLibrarySource::SymbolEmbedded { name } => format!("sym:{name}"),
    }
}

fn normalize_embedded_library_name(name: &str) -> String {
    let mut normalized = PathBuf::new();

    for component in Path::new(name).components() {
        match component {
            Component::Normal(part) => normalized.push(part),
            Component::ParentDir => {
                normalized.pop();
            }
            Component::CurDir => {}
            Component::RootDir | Component::Prefix(_) => {}
        }
    }

    normalized.to_string_lossy().replace('\\', "/")
}

fn resolve_relative_embedded_library_name(base_name: &str, relative: &str) -> String {
    let base_path = Path::new(base_name);
    let joined = base_path
        .parent()
        .unwrap_or_else(|| Path::new(""))
        .join(relative);
    normalize_embedded_library_name(&joined.to_string_lossy())
}

pub fn collect_symbol_sim_library_sources(
    schematic_path: &Path,
    screen: &Screen,
    symbol: &Symbol,
) -> Vec<SimLibrarySource> {
    collect_symbol_sim_library_sources_from_embedded_files(
        schematic_path,
        &screen.embedded_files,
        symbol,
    )
}

pub fn collect_symbol_sim_library_sources_from_embedded_files(
    schematic_path: &Path,
    embedded_files: &[EmbeddedFile],
    symbol: &Symbol,
) -> Vec<SimLibrarySource> {
    let mut sources = Vec::new();

    for file in embedded_files {
        if file.file_type == Some(EmbeddedFileType::Model) {
            if let Some(name) = file.name.as_ref() {
                sources.push(SimLibrarySource::SchematicEmbedded { name: name.clone() });
            }
        }
    }

    if let Some(lib_symbol) = symbol.lib_symbol.as_ref() {
        for file in &lib_symbol.embedded_files {
            if file.file_type == Some(EmbeddedFileType::Model) {
                if let Some(name) = file.name.as_ref() {
                    sources.push(SimLibrarySource::SymbolEmbedded { name: name.clone() });
                }
            }
        }
    }

    sources.push(SimLibrarySource::Filesystem(resolve_sim_library_path(
        schematic_path,
        symbol
            .sim_model
            .as_ref()
            .and_then(|sim_model| sim_model.library.as_deref())
            .unwrap_or_default(),
    )));

    sources
}

pub fn resolve_symbol_sim_library_source(
    schematic_path: &Path,
    screen: &Screen,
    symbol: &Symbol,
) -> Option<SimLibrarySource> {
    resolve_symbol_sim_library_source_from_embedded_files(
        schematic_path,
        &screen.embedded_files,
        symbol,
    )
}

pub fn resolve_symbol_sim_library_source_from_embedded_files(
    schematic_path: &Path,
    embedded_files: &[EmbeddedFile],
    symbol: &Symbol,
) -> Option<SimLibrarySource> {
    let library = symbol
        .sim_model
        .as_ref()
        .and_then(|sim_model| sim_model.library.as_deref())?;

    for source in collect_symbol_sim_library_sources_from_embedded_files(
        schematic_path,
        embedded_files,
        symbol,
    ) {
        match &source {
            SimLibrarySource::SchematicEmbedded { name }
            | SimLibrarySource::SymbolEmbedded { name }
                if name == library =>
            {
                return Some(source);
            }
            SimLibrarySource::Filesystem(path)
                if path == &resolve_sim_library_path(schematic_path, library) =>
            {
                return Some(source);
            }
            _ => {}
        }
    }

    None
}

pub fn load_symbol_sim_library_content(
    schematic_path: &Path,
    screen: &Screen,
    symbol: &Symbol,
) -> Option<SimLibraryContent> {
    load_symbol_sim_library_content_from_embedded_files(
        schematic_path,
        &screen.embedded_files,
        symbol,
    )
}

pub fn load_symbol_sim_library_content_from_embedded_files(
    schematic_path: &Path,
    embedded_files: &[EmbeddedFile],
    symbol: &Symbol,
) -> Option<SimLibraryContent> {
    let library = symbol
        .sim_model
        .as_ref()
        .and_then(|sim_model| sim_model.library.as_deref())?;

    for file in embedded_files {
        if file.file_type == Some(EmbeddedFileType::Model)
            && file.name.as_deref() == Some(library)
            && file.data.is_some()
        {
            return Some(SimLibraryContent {
                source: SimLibrarySource::SchematicEmbedded {
                    name: library.to_string(),
                },
                text: file.data.clone().unwrap_or_default(),
            });
        }
    }

    if let Some(lib_symbol) = symbol.lib_symbol.as_ref() {
        for file in &lib_symbol.embedded_files {
            if file.file_type == Some(EmbeddedFileType::Model)
                && file.name.as_deref() == Some(library)
                && file.data.is_some()
            {
                return Some(SimLibraryContent {
                    source: SimLibrarySource::SymbolEmbedded {
                        name: library.to_string(),
                    },
                    text: file.data.clone().unwrap_or_default(),
                });
            }
        }
    }

    let path = resolve_sim_library_path(schematic_path, library);
    let text = fs::read_to_string(&path).ok()?;
    Some(SimLibraryContent {
        source: SimLibrarySource::Filesystem(path),
        text,
    })
}

pub fn expected_missing_sim_library_locations(
    schematic_path: &Path,
    library: &str,
) -> Vec<PathBuf> {
    let expanded_library = normalize_sim_library_path_string(&expand_sim_library_env_vars(library));
    let library_path = PathBuf::from(&expanded_library);

    if library_path.is_absolute() {
        return vec![library_path];
    }

    let project_path = schematic_path
        .parent()
        .unwrap_or_else(|| Path::new("."))
        .join(&library_path);
    let mut locations = vec![project_path.clone()];

    if let Some(spice_lib_dir) = env::var_os("SPICE_LIB_DIR") {
        let spice_path = PathBuf::from(spice_lib_dir).join(&library_path);

        if spice_path != project_path {
            locations.push(spice_path);
        }
    }

    locations
}

fn load_sim_library_content_by_source_from_embedded_files(
    embedded_files: &[EmbeddedFile],
    symbol: &Symbol,
    source: &SimLibrarySource,
) -> Option<SimLibraryContent> {
    match source {
        SimLibrarySource::SchematicEmbedded { name } => embedded_files
            .iter()
            .find(|file| {
                file.file_type == Some(EmbeddedFileType::Model)
                    && file.name.as_deref() == Some(name.as_str())
                    && file.data.is_some()
            })
            .map(|file| SimLibraryContent {
                source: source.clone(),
                text: file.data.clone().unwrap_or_default(),
            }),
        SimLibrarySource::SymbolEmbedded { name } => {
            symbol.lib_symbol.as_ref().and_then(|lib_symbol| {
                lib_symbol
                    .embedded_files
                    .iter()
                    .find(|file| {
                        file.file_type == Some(EmbeddedFileType::Model)
                            && file.name.as_deref() == Some(name.as_str())
                            && file.data.is_some()
                    })
                    .map(|file| SimLibraryContent {
                        source: source.clone(),
                        text: file.data.clone().unwrap_or_default(),
                    })
            })
        }
        SimLibrarySource::Filesystem(path) => {
            fs::read_to_string(path).ok().map(|text| SimLibraryContent {
                source: source.clone(),
                text,
            })
        }
    }
}

fn resolve_relative_sim_library_source_from_embedded_files(
    schematic_path: &Path,
    embedded_files: &[EmbeddedFile],
    symbol: &Symbol,
    base_source: &SimLibrarySource,
    relative_lib: &str,
) -> Option<SimLibrarySource> {
    let relative_lib = normalize_sim_library_path_string(relative_lib.trim_matches('"'));

    if relative_lib.is_empty() {
        return None;
    }

    match base_source {
        SimLibrarySource::Filesystem(path) => {
            let resolved = if Path::new(&relative_lib).is_absolute() {
                PathBuf::from(&relative_lib)
            } else {
                path.parent()
                    .unwrap_or_else(|| Path::new(""))
                    .join(&relative_lib)
            };

            if resolved.exists() {
                Some(SimLibrarySource::Filesystem(resolved))
            } else {
                let fallback_path = resolve_sim_library_path(schematic_path, &relative_lib);
                fallback_path
                    .exists()
                    .then_some(SimLibrarySource::Filesystem(fallback_path))
            }
        }
        SimLibrarySource::SchematicEmbedded { name } => {
            let resolved_name = resolve_relative_embedded_library_name(name, &relative_lib);

            if embedded_files.iter().any(|file| {
                file.file_type == Some(EmbeddedFileType::Model)
                    && file.name.as_deref() == Some(resolved_name.as_str())
            }) {
                Some(SimLibrarySource::SchematicEmbedded {
                    name: resolved_name,
                })
            } else {
                let fs_path = resolve_sim_library_path(schematic_path, &resolved_name);
                if fs_path.exists() {
                    Some(SimLibrarySource::Filesystem(fs_path))
                } else {
                    let fallback_path = resolve_sim_library_path(schematic_path, &relative_lib);
                    fallback_path
                        .exists()
                        .then_some(SimLibrarySource::Filesystem(fallback_path))
                }
            }
        }
        SimLibrarySource::SymbolEmbedded { name } => {
            let resolved_name = resolve_relative_embedded_library_name(name, &relative_lib);

            if symbol.lib_symbol.as_ref().is_some_and(|lib_symbol| {
                lib_symbol.embedded_files.iter().any(|file| {
                    file.file_type == Some(EmbeddedFileType::Model)
                        && file.name.as_deref() == Some(resolved_name.as_str())
                })
            }) {
                Some(SimLibrarySource::SymbolEmbedded {
                    name: resolved_name,
                })
            } else if embedded_files.iter().any(|file| {
                file.file_type == Some(EmbeddedFileType::Model)
                    && file.name.as_deref() == Some(resolved_name.as_str())
            }) {
                Some(SimLibrarySource::SchematicEmbedded {
                    name: resolved_name,
                })
            } else {
                let fs_path = resolve_sim_library_path(schematic_path, &resolved_name);
                if fs_path.exists() {
                    Some(SimLibrarySource::Filesystem(fs_path))
                } else {
                    let fallback_path = resolve_sim_library_path(schematic_path, &relative_lib);
                    fallback_path
                        .exists()
                        .then_some(SimLibrarySource::Filesystem(fallback_path))
                }
            }
        }
    }
}

pub fn classify_symbol_sim_library_kind(
    schematic_path: &Path,
    screen: &Screen,
    symbol: &Symbol,
) -> Option<SimLibraryKind> {
    classify_symbol_sim_library_kind_from_embedded_files(
        schematic_path,
        &screen.embedded_files,
        symbol,
    )
}

pub fn classify_symbol_sim_library_kind_from_embedded_files(
    schematic_path: &Path,
    embedded_files: &[EmbeddedFile],
    symbol: &Symbol,
) -> Option<SimLibraryKind> {
    let source = resolve_symbol_sim_library_source_from_embedded_files(
        schematic_path,
        embedded_files,
        symbol,
    )?;
    let name = match source {
        SimLibrarySource::Filesystem(path) => path
            .file_name()
            .and_then(|name| name.to_str())
            .unwrap_or_default()
            .to_string(),
        SimLibrarySource::SchematicEmbedded { name }
        | SimLibrarySource::SymbolEmbedded { name } => name,
    };

    Some(classify_sim_library_name(&name))
}

pub fn resolve_symbol_sim_library(
    schematic_path: &Path,
    screen: &Screen,
    symbol: &Symbol,
) -> Option<ResolvedSimLibrary> {
    resolve_symbol_sim_library_from_embedded_files(schematic_path, &screen.embedded_files, symbol)
}

pub fn resolve_symbol_sim_library_from_embedded_files(
    schematic_path: &Path,
    embedded_files: &[EmbeddedFile],
    symbol: &Symbol,
) -> Option<ResolvedSimLibrary> {
    let source = resolve_symbol_sim_library_source_from_embedded_files(
        schematic_path,
        embedded_files,
        symbol,
    )?;
    let name = match &source {
        SimLibrarySource::Filesystem(path) => path
            .file_name()
            .and_then(|name| name.to_str())
            .unwrap_or_default()
            .to_string(),
        SimLibrarySource::SchematicEmbedded { name }
        | SimLibrarySource::SymbolEmbedded { name } => name.clone(),
    };

    Some(ResolvedSimLibrary {
        source,
        kind: classify_sim_library_name(&name),
    })
}

pub fn resolve_symbol_sim_model(
    schematic_path: &Path,
    screen: &Screen,
    symbol: &Symbol,
) -> Option<ResolvedSimModel> {
    resolve_symbol_sim_model_from_embedded_files(schematic_path, &screen.embedded_files, symbol)
}

pub fn resolve_symbol_sim_model_from_embedded_files(
    schematic_path: &Path,
    embedded_files: &[EmbeddedFile],
    symbol: &Symbol,
) -> Option<ResolvedSimModel> {
    let library =
        resolve_symbol_sim_library_from_embedded_files(schematic_path, embedded_files, symbol)?;
    let raw_name = symbol
        .sim_model
        .as_ref()
        .and_then(|sim_model| sim_model.name.as_deref())?
        .trim()
        .to_string();

    if raw_name.is_empty() {
        return None;
    }

    let name = raw_name
        .split_once(' ')
        .map(|(name, _)| name)
        .unwrap_or(raw_name.as_str())
        .to_string();

    if name.is_empty() {
        return None;
    }

    match library.kind {
        SimLibraryKind::Ibis => {
            let selected_pin = symbol
                .sim_model
                .as_ref()
                .and_then(|sim_model| sim_model.ibis_pin.as_deref());
            let selected_model = symbol
                .sim_model
                .as_ref()
                .and_then(|sim_model| sim_model.ibis_model.as_deref());
            let type_override = symbol
                .sim_model
                .as_ref()
                .and_then(|sim_model| ibis_kind_override(sim_model.model_type.as_deref()));
            let content = load_symbol_sim_library_content_from_embedded_files(
                schematic_path,
                embedded_files,
                symbol,
            )?;
            let model = resolve_ibis_model(&content.text, &name, selected_pin, selected_model)?;
            Some(ResolvedSimModel {
                library,
                name: model.name,
                kind: type_override.unwrap_or(model.kind),
                model_type: model.model_type,
                ibis_model_type: model.ibis_model_type,
                diff_pin: model.diff_pin,
                pins: model.pins,
                params: model.params,
            })
        }
        SimLibraryKind::Spice => {
            let model = resolve_spice_model_from_source(
                schematic_path,
                embedded_files,
                symbol,
                &library.source,
                &name,
                &mut Vec::new(),
            )?;
            Some(ResolvedSimModel {
                library,
                name: model.name,
                kind: model.kind,
                model_type: model.model_type,
                ibis_model_type: None,
                diff_pin: None,
                pins: model.pins,
                params: model.params,
            })
        }
    }
}

fn classify_sim_library_name(name: &str) -> SimLibraryKind {
    if name.ends_with(".ibs") {
        SimLibraryKind::Ibis
    } else {
        SimLibraryKind::Spice
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct ResolvedSpiceModel {
    name: String,
    kind: ResolvedSimModelKind,
    model_type: Option<String>,
    pins: Vec<String>,
    params: Vec<(String, Option<String>)>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct ResolvedIbisModel {
    name: String,
    kind: ResolvedSimModelKind,
    model_type: Option<String>,
    ibis_model_type: Option<String>,
    diff_pin: Option<String>,
    pins: Vec<String>,
    params: Vec<(String, Option<String>)>,
}

fn resolve_spice_model(text: &str, wanted_name: &str) -> Option<ResolvedSpiceModel> {
    for statement in collect_spice_statements(text) {
        let tokens = statement.split_whitespace().collect::<Vec<_>>();

        if tokens.len() < 2 {
            continue;
        }

        if tokens[0].eq_ignore_ascii_case(".model") && tokens[1].eq_ignore_ascii_case(wanted_name) {
            // upstream: SPICE_MODEL_PARSER::ReadType parses the type
            //   token separate from the parenthesized parameter list
            //   (".model LASER D(Is=...)" has no space after the type)
            let raw_type = tokens.get(2).copied().unwrap_or_default();
            let (type_name, first_param) = match raw_type.split_once('(') {
                Some((name, rest)) => (
                    name.to_string(),
                    Some(rest.trim_end_matches(')').to_string()),
                ),
                None => (raw_type.to_string(), None),
            };
            // upstream: SIM_MODEL_NGSPICE device pin templates by model
            //   type (BJT: C B E <S>); optional substrate pin has no
            //   source counterpart in three-pin symbols, so the
            //   resolved pin list stops at the required pins
            let pins = match type_name.to_ascii_uppercase().as_str() {
                "NPN" | "PNP" => {
                    vec!["C".to_string(), "B".to_string(), "E".to_string()]
                }
                _ => Vec::new(),
            };
            let mut param_tokens: Vec<&str> = Vec::new();
            if let Some(first) = first_param.as_deref().filter(|token| !token.is_empty()) {
                param_tokens.push(first);
            }
            param_tokens.extend(tokens.iter().skip(3).map(|token| token.trim_end_matches(')')));
            return Some(ResolvedSpiceModel {
                name: tokens[1].to_string(),
                kind: ResolvedSimModelKind::SpiceModel,
                model_type: Some(type_name),
                pins,
                params: param_tokens
                    .iter()
                    .filter_map(|token| parse_spice_model_param_token(token))
                    .collect(),
            });
        }

        if tokens[0].eq_ignore_ascii_case(".subckt") && tokens[1].eq_ignore_ascii_case(wanted_name)
        {
            let mut pins = Vec::new();
            let mut params = Vec::new();

            for token in &tokens[2..] {
                if token.starts_with('.') {
                    break;
                }

                if is_spice_subckt_param_token(token) {
                    if let Some(param) = parse_spice_subckt_param_token(token) {
                        params.push(param);
                    }
                    continue;
                }

                if params.is_empty() {
                    pins.push((*token).to_string());
                } else if let Some(param) = parse_spice_subckt_param_token(token) {
                    params.push(param);
                }
            }

            return Some(ResolvedSpiceModel {
                name: tokens[1].to_string(),
                kind: ResolvedSimModelKind::SpiceSubckt,
                model_type: None,
                pins,
                params,
            });
        }
    }

    None
}

fn collect_spice_statements(text: &str) -> Vec<String> {
    let mut statements = Vec::new();
    let mut current = String::new();

    for raw_line in text.lines() {
        let line = raw_line.trim();

        if line.is_empty() || line.starts_with('*') {
            continue;
        }

        if let Some(continuation) = line.strip_prefix('+') {
            let continuation = continuation.trim();

            if !continuation.is_empty() {
                if !current.is_empty() {
                    current.push(' ');
                }

                current.push_str(continuation);
            }

            continue;
        }

        if !current.is_empty() {
            statements.push(current);
            current = String::new();
        }

        current.push_str(line);
    }

    if !current.is_empty() {
        statements.push(current);
    }

    statements
}

// upstream: SPICE_LIBRARY_PARSER::parseFile libraryGrammar
//   validation for `.model` statements (dotModel + paramValuePairs
//   with PEGTL backtracking to the trailing opt<sep> + newline
//   expectation); a grammar failure discards the whole file's
//   models upstream (parse_tree::parse throws before any node is
//   delivered)
// parity_status: partial
// local_kind: upstream-native
// divergence: only `.model` header statements are validated
//   (.subckt/.control/AKO/CPL bodies are not); error messages are
//   limited to the dotModel rule set (expected newline / model
//   name / model type / token separator)
// local_only_reason: none
// replaced_by: none
// remove_when: none
// upstream: SIM_MODEL::DeviceInfo / TypeInfo + ReadTypeFromFields —
//   every (Sim.Device, Sim.Type) field-value pair produced by
//   TYPE_ITERATOR; a non-empty Sim.Type that matches no pair with
//   the given Sim.Device reports "No simulation model definition
//   found." (device empty skips the pair search entirely)
pub(crate) const SIM_MODEL_TYPE_FIELD_PAIRS: &[(&str, &str)] = &[
    ("", ""),
    ("R", ""),
    ("R", "POT"),
    ("R", "="),
    ("C", ""),
    ("C", "="),
    ("L", ""),
    ("L", "="),
    ("K", ""),
    ("TLINE", ""),
    ("TLINE", "RLGC"),
    ("SW", "V"),
    ("SW", "I"),
    ("D", ""),
    ("NPN", "VBIC"),
    ("PNP", "VBIC"),
    ("NPN", "GUMMELPOON"),
    ("PNP", "GUMMELPOON"),
    ("NPN", "HICUML2"),
    ("PNP", "HICUML2"),
    ("NJFET", "SHICHMANHODGES"),
    ("PJFET", "SHICHMANHODGES"),
    ("NJFET", "PARKERSKELLERN"),
    ("PJFET", "PARKERSKELLERN"),
    ("NMES", "STATZ"),
    ("PMES", "STATZ"),
    ("NMES", "YTTERDAL"),
    ("PMES", "YTTERDAL"),
    ("NMES", "HFET1"),
    ("PMES", "HFET1"),
    ("NMES", "HFET2"),
    ("PMES", "HFET2"),
    ("NMOS", "VDMOS"),
    ("PMOS", "VDMOS"),
    ("NMOS", "MOS1"),
    ("PMOS", "MOS1"),
    ("NMOS", "MOS2"),
    ("PMOS", "MOS2"),
    ("NMOS", "MOS3"),
    ("PMOS", "MOS3"),
    ("NMOS", "BSIM1"),
    ("PMOS", "BSIM1"),
    ("NMOS", "BSIM2"),
    ("PMOS", "BSIM2"),
    ("NMOS", "MOS6"),
    ("PMOS", "MOS6"),
    ("NMOS", "BSIM3"),
    ("PMOS", "BSIM3"),
    ("NMOS", "MOS9"),
    ("PMOS", "MOS9"),
    ("NMOS", "B4SOI"),
    ("PMOS", "B4SOI"),
    ("NMOS", "BSIM4"),
    ("PMOS", "BSIM4"),
    ("NMOS", "B3SOIFD"),
    ("PMOS", "B3SOIFD"),
    ("NMOS", "B3SOIDD"),
    ("PMOS", "B3SOIDD"),
    ("NMOS", "B3SOIPD"),
    ("PMOS", "B3SOIPD"),
    ("NMOS", "HISIM2"),
    ("PMOS", "HISIM2"),
    ("NMOS", "HISIMHV1"),
    ("PMOS", "HISIMHV1"),
    ("NMOS", "HISIMHV2"),
    ("PMOS", "HISIMHV2"),
    ("V", "DC"),
    ("V", "SIN"),
    ("V", "PULSE"),
    ("V", "EXP"),
    ("V", "AM"),
    ("V", "SFFM"),
    ("E", ""),
    ("H", ""),
    ("V", "PWL"),
    ("V", "WHITENOISE"),
    ("V", "PINKNOISE"),
    ("V", "BURSTNOISE"),
    ("V", "RANDUNIFORM"),
    ("V", "RANDGAUSSIAN"),
    ("V", "RANDEXP"),
    ("V", "RANDPOISSON"),
    ("V", "="),
    ("I", "DC"),
    ("I", "SIN"),
    ("I", "PULSE"),
    ("I", "EXP"),
    ("I", "AM"),
    ("I", "SFFM"),
    ("G", ""),
    ("F", ""),
    ("I", "PWL"),
    ("I", "WHITENOISE"),
    ("I", "PINKNOISE"),
    ("I", "BURSTNOISE"),
    ("I", "RANDUNIFORM"),
    ("I", "RANDGAUSSIAN"),
    ("I", "RANDEXP"),
    ("I", "RANDPOISSON"),
    ("I", "="),
    ("SUBCKT", ""),
    ("XSPICE", ""),
    ("IBIS", "DEVICE"),
    ("IBIS", "DCDRIVER"),
    ("IBIS", "RECTDRIVER"),
    ("IBIS", "PRBSDRIVER"),
    ("SPICE", ""),
];

pub(crate) fn sim_type_resolves_from_fields(device: &str, model_type: &str) -> bool {
    !device.is_empty()
        && SIM_MODEL_TYPE_FIELD_PAIRS
            .iter()
            .any(|(candidate_device, candidate_type)| {
                *candidate_device == device && *candidate_type == model_type
            })
}

// upstream: SPICE_LIBRARY_PARSER::parseFile libraryGrammar
//   validation (SPICE_GRAMMAR via PEGTL parse_tree::parse); a
//   grammar failure discards the whole file's models upstream
//   (parse_tree::parse throws before any node is delivered)
// parity_status: same
// local_kind: upstream-native
// divergence: none
// local_only_reason: none
// replaced_by: none
// remove_when: none
pub(crate) fn spice_library_grammar_error(text: &str) -> Option<(usize, usize, String)> {
    crate::spice_grammar::library_grammar_error(text)
}

// upstream: SPICE_LIBRARY_PARSER::parseFile + SIM_LIBRARY::FindModel
//   (resolve-one-name slice of SPICE_LIBRARY_PARSER::ReadFile's queue
//   build); visited-cycle guard is local safety (upstream recurses
//   unguarded)
// parity_status: same
// local_kind: upstream-native
// divergence: none for exercised inputs; ki2 resolves one wanted name
//   instead of materializing the whole model queue, so Create-time
//   per-model reporting/ordering of unrelated queue entries is not
//   reproduced here (ERC sim-model checks report reading errors
//   separately)
// local_only_reason: none
// replaced_by: none
// remove_when: none
fn resolve_spice_model_from_source(
    schematic_path: &Path,
    embedded_files: &[EmbeddedFile],
    symbol: &Symbol,
    source: &SimLibrarySource,
    wanted_name: &str,
    visited: &mut Vec<String>,
) -> Option<ResolvedSpiceModel> {
    let source_key = sim_library_source_key(source);

    if visited.contains(&source_key) {
        return None;
    }

    visited.push(source_key);

    let content =
        load_sim_library_content_by_source_from_embedded_files(embedded_files, symbol, source)?;

    // upstream: SPICE_LIBRARY_PARSER::parseFile throws on the first
    //   grammar error and registers no models from this file
    if spice_library_grammar_error(&content.text).is_some() {
        return None;
    }

    // upstream: SPICE_LIBRARY_PARSER::parseFile root loop over
    //   librarySelector-selected parse-tree nodes in document order:
    //   modelUnit enqueues (children.at(0) modelName, node string) and
    //   dotInclude recurses in place before later siblings; nested
    //   selected nodes under a dotSubckt body are children of that
    //   unit and never visited
    let nodes = match crate::spice_grammar::library_nodes(&content.text) {
        Ok(nodes) => nodes,
        Err(_) => return None,
    };

    for node in nodes {
        match node {
            crate::spice_grammar::LibraryNode::Model { name, source } => {
                // upstream: SIM_LIBRARY::FindModel lower-cases both
                //   sides when matching queue names
                if !name.eq_ignore_ascii_case(wanted_name) {
                    continue;
                }

                if let Some(model) = resolve_spice_model(&source, wanted_name) {
                    return Some(model);
                }
            }
            crate::spice_grammar::LibraryNode::Include { path } => {
                let Some(include_source) = resolve_relative_sim_library_source_from_embedded_files(
                    schematic_path,
                    embedded_files,
                    symbol,
                    source,
                    &path,
                ) else {
                    // upstream: a failed pathResolver or nested parseFile
                    //   is reported and the outer loop continues
                    continue;
                };

                if let Some(model) = resolve_spice_model_from_source(
                    schematic_path,
                    embedded_files,
                    symbol,
                    &include_source,
                    wanted_name,
                    visited,
                ) {
                    return Some(model);
                }
            }
        }
    }

    None
}

fn resolve_ibis_model(
    text: &str,
    wanted_name: &str,
    selected_pin: Option<&str>,
    selected_model: Option<&str>,
) -> Option<ResolvedIbisModel> {
    fn matches_selected_ibis_model(
        explicit_model: Option<&str>,
        resolved_model: Option<&str>,
        candidate: &str,
    ) -> bool {
        explicit_model
            .or(resolved_model)
            .is_some_and(|selected| selected.eq_ignore_ascii_case(candidate))
    }

    let mut current_component: Option<String> = None;
    let mut pending_component_name = false;
    let mut pending_model_name = false;
    let mut collecting_pins = false;
    let mut collecting_diff_pins = false;
    let mut collecting_model = false;
    let mut pins = Vec::new();
    let mut resolved_model_type = None;
    let mut resolved_ibis_model_type = None;
    let mut resolved_diff_pin = None;

    for raw_line in text.lines() {
        let line = raw_line.trim();

        if line.is_empty() || line.starts_with('|') {
            continue;
        }

        if pending_component_name {
            current_component = Some(line.to_string());
            pending_component_name = false;
            collecting_pins = false;
            collecting_diff_pins = false;
            collecting_model = false;
            continue;
        }

        if pending_model_name {
            pending_model_name = false;
            collecting_model =
                matches_selected_ibis_model(selected_model, resolved_model_type.as_deref(), line);
            continue;
        }

        if let Some(rest) = line.strip_prefix("[Component]") {
            let rest = rest.trim();
            current_component = if rest.is_empty() {
                pending_component_name = true;
                None
            } else {
                Some(rest.to_string())
            };
            collecting_pins = false;
            collecting_diff_pins = false;
            collecting_model = false;
            continue;
        }

        if let Some(rest) = line.strip_prefix("[Model]") {
            let rest = rest.trim();
            pending_model_name = rest.is_empty();
            collecting_model = !pending_model_name
                && matches_selected_ibis_model(
                    selected_model,
                    resolved_model_type.as_deref(),
                    rest,
                );
            collecting_pins = false;
            collecting_diff_pins = false;
            continue;
        }

        if line.starts_with('[') {
            collecting_pins = line.eq_ignore_ascii_case("[Pin]")
                && current_component
                    .as_deref()
                    .is_some_and(|component| component.eq_ignore_ascii_case(wanted_name));
            collecting_diff_pins = line.eq_ignore_ascii_case("[Diff Pin]")
                && current_component
                    .as_deref()
                    .is_some_and(|component| component.eq_ignore_ascii_case(wanted_name));
            collecting_model = false;
            continue;
        }

        if collecting_pins {
            let tokens = line.split_whitespace().collect::<Vec<_>>();

            if tokens.is_empty() || tokens[0].eq_ignore_ascii_case("pin") {
                continue;
            }

            pins.push(tokens[0].to_string());

            if selected_pin.is_some_and(|pin| pin.eq_ignore_ascii_case(tokens[0])) {
                if let Some(model_name) = selected_model {
                    if tokens
                        .get(2)
                        .is_some_and(|token| token.eq_ignore_ascii_case(model_name))
                    {
                        resolved_model_type = Some(model_name.to_string());
                    }
                }

                if resolved_model_type.is_none() {
                    resolved_model_type = tokens.get(2).map(|token| token.to_string());
                }
            }
        }

        if collecting_diff_pins {
            let tokens = line.split_whitespace().collect::<Vec<_>>();

            if tokens.len() < 2 || tokens[0].eq_ignore_ascii_case("pin") {
                continue;
            }

            if selected_pin.is_some_and(|pin| pin.eq_ignore_ascii_case(tokens[0])) {
                resolved_diff_pin = Some(tokens[1].to_string());
            } else if selected_pin.is_some_and(|pin| pin.eq_ignore_ascii_case(tokens[1])) {
                resolved_diff_pin = Some(tokens[0].to_string());
            }
        }

        if collecting_model {
            let tokens = line.split_whitespace().collect::<Vec<_>>();

            if tokens.len() >= 2 && tokens[0].eq_ignore_ascii_case("Model_type") {
                resolved_ibis_model_type = Some(tokens[1].to_string());
            }
        }
    }

    if current_component
        .as_deref()
        .is_some_and(|component| component.eq_ignore_ascii_case(wanted_name))
        || !pins.is_empty()
    {
        return Some(ResolvedIbisModel {
            name: wanted_name.to_string(),
            kind: ResolvedSimModelKind::IbisComponent,
            model_type: resolved_model_type,
            ibis_model_type: resolved_ibis_model_type,
            diff_pin: resolved_diff_pin,
            pins,
            params: Vec::new(),
        });
    }

    None
}

fn is_spice_subckt_param_token(token: &str) -> bool {
    token.eq_ignore_ascii_case("params:")
        || token.contains('=')
        || token.starts_with("PARAMS:")
        || token.starts_with("params:")
}

fn parse_spice_subckt_param_token(token: &str) -> Option<(String, Option<String>)> {
    if token == "+" || token.eq_ignore_ascii_case("params:") {
        return None;
    }

    let trimmed = token
        .strip_prefix("PARAMS:")
        .or_else(|| token.strip_prefix("params:"))
        .or_else(|| token.strip_prefix('+'))
        .unwrap_or(token);

    if trimmed.is_empty() {
        return None;
    }

    if let Some((name, value)) = trimmed.split_once('=') {
        return Some((name.to_string(), Some(value.to_string())));
    }

    Some((trimmed.to_string(), None))
}

fn parse_spice_model_param_token(token: &str) -> Option<(String, Option<String>)> {
    let trimmed = token.trim_matches(|ch| matches!(ch, '(' | ')'));

    if trimmed.is_empty() {
        return None;
    }

    if let Some((name, value)) = trimmed.split_once('=') {
        return Some((name.to_string(), Some(value.to_string())));
    }

    Some((trimmed.to_string(), None))
}

fn resolve_sim_library_path(schematic_path: &Path, library: &str) -> PathBuf {
    let expanded_library = normalize_sim_library_path_string(&expand_sim_library_env_vars(library));
    let library_path = PathBuf::from(&expanded_library);

    if library_path.is_absolute() {
        return library_path;
    }

    let project_path = schematic_path
        .parent()
        .unwrap_or_else(|| Path::new("."))
        .join(&library_path);

    if project_path.exists() {
        return project_path;
    }

    if let Some(spice_lib_dir) = env::var_os("SPICE_LIB_DIR") {
        let spice_path = PathBuf::from(spice_lib_dir).join(&library_path);
        if spice_path.exists() {
            return spice_path;
        }
    }

    project_path
}

fn normalize_sim_library_path_string(path: &str) -> String {
    path.replace('\\', "/")
}

fn expand_sim_library_env_vars(path: &str) -> String {
    let mut expanded = String::new();
    let chars = path.chars().collect::<Vec<_>>();
    let mut index = 0;

    while index < chars.len() {
        if chars[index] != '$' {
            expanded.push(chars[index]);
            index += 1;
            continue;
        }

        if index + 1 >= chars.len() {
            expanded.push('$');
            break;
        }

        if chars[index + 1] == '{' {
            let mut end = index + 2;

            while end < chars.len() && chars[end] != '}' {
                end += 1;
            }

            if end >= chars.len() {
                expanded.push('$');
                index += 1;
                continue;
            }

            let name = chars[index + 2..end].iter().collect::<String>();

            if let Some(value) = env::var_os(&name) {
                expanded.push_str(&value.to_string_lossy());
            } else {
                expanded.push('$');
                expanded.push('{');
                expanded.push_str(&name);
                expanded.push('}');
            }

            index = end + 1;
            continue;
        }

        let mut end = index + 1;

        while end < chars.len() && (chars[end].is_ascii_alphanumeric() || chars[end] == '_') {
            end += 1;
        }

        if end == index + 1 {
            expanded.push('$');
            index += 1;
            continue;
        }

        let name = chars[index + 1..end].iter().collect::<String>();

        if let Some(value) = env::var_os(&name) {
            expanded.push_str(&value.to_string_lossy());
        } else {
            expanded.push('$');
            expanded.push_str(&name);
        }

        index = end;
    }

    expanded
}

#[cfg(test)]
mod tests {
    use super::spice_library_grammar_error;

    #[test]
    fn dot_model_bare_param_reports_expected_newline_at_token() {
        // ".model foo R(1)": type token "R" stops at '(' (garbage),
        //   the trailing opt<sep> consumes '(' and newline is
        //   expected at the '1' (col 14) — verified vs kicad-cli.
        assert_eq!(
            spice_library_grammar_error(".model foo R(1)\n"),
            Some((1, 14, "expected newline".to_string()))
        );
    }

    #[test]
    fn dot_model_valid_forms_pass() {
        for text in [
            ".model foo R(r=1)\n",
            ".model foo R ( r = 1 )\n",
            ".model LASER D(Is=1e-22 Rs=6 N=1.5)\n",
            ".model nmos NMOS(level=1 vto=0.5 kp=36e-6)\n",
            ".model NMOS_MOS1 NMOS(level=1)\n",
            ".model x VDMOS nchan r=1\n",
            "* comment\n.model ok R(r=1k)\n",
            ".model cont R(r=1)\n",
            ".model cont R(\n+ r=1)\n",
            ".subckt anything goes here\n.ends\n",
            ".model ako_target AKO: ref\n",
        ] {
            assert_eq!(
                spice_library_grammar_error(text),
                None,
                "expected valid: {text:?}"
            );
        }
    }

    #[test]
    fn dot_model_bare_numeric_param_after_vdmos_channel_reports() {
        // ".model x VDMOS nchan(0)": pairs backtrack, trailing
        //   opt<sep> consumes '(', newline expected at '0' (col 22)
        assert_eq!(
            spice_library_grammar_error(".model x VDMOS nchan(0)\n"),
            Some((1, 22, "expected newline".to_string()))
        );
        assert_eq!(
            spice_library_grammar_error(".model ok R(1k)\n"),
            Some((1, 13, "expected newline".to_string()))
        );
    }

    #[test]
    fn dot_subckt_header_grammar_matches_native_probes() {
        // no pins is valid (pin sequence is optional)
        assert_eq!(spice_library_grammar_error(".subckt foo\n.ends\n"), None);
        // "params:" consumed as a pin when params themselves fail
        //   (dotSubcktPinName not_at<dotSubcktParams> guard)
        assert_eq!(
            spice_library_grammar_error(".subckt foo a b params: x\n.ends\n"),
            None
        );
        // second param without '=': backtrack to after first pair,
        //   trailing separator eaten, newline expected at 'y' (col 29)
        assert_eq!(
            spice_library_grammar_error(".subckt foo a b params: x=1 y\n.ends\n"),
            Some((1, 29, "expected newline".to_string()))
        );
        // missing .ends: EOF position
        assert_eq!(
            spice_library_grammar_error(".subckt foo a b\n"),
            Some((
                2,
                1,
                "expected (possibly empty) sequence of Spice lines followed by an .ends line"
                    .to_string()
            ))
        );
        // committed if_must separator after .subckt
        for text in [".subckt\n.ends\n", ".subcktfoo a b\n.ends\n"] {
            assert_eq!(
                spice_library_grammar_error(text),
                Some((
                    1,
                    8,
                    "expected token separator (one or more whitespace, parenthesis, '=', ',', or line continuation)"
                        .to_string()
                )),
                "text: {text:?}"
            );
        }
        // body garbage lines are tolerated (unknownLine)
        assert_eq!(
            spice_library_grammar_error(".subckt foo a b\nqqq garbage line\n.ends\n"),
            None
        );
        // '=' is a valid pin name token (pins run to space only)
        assert_eq!(
            spice_library_grammar_error(".subckt foo a = b\n.ends\n"),
            None
        );
        // .param form on the following line
        assert_eq!(
            spice_library_grammar_error(".subckt foo a b\n.param x=1\n.ends\n"),
            None
        );
    }

    #[test]
    fn dot_model_missing_name_and_type_report() {
        assert_eq!(
            spice_library_grammar_error(".model\n"),
            Some((
                1,
                7,
                "expected token separator (one or more whitespace, parenthesis, '=', ',', or line continuation)"
                    .to_string()
            ))
        );
    }

    fn newline_error(line: usize, col: usize) -> Option<(usize, usize, String)> {
        Some((line, col, "expected newline".to_string()))
    }

    fn sep_error(line: usize, col: usize) -> Option<(usize, usize, String)> {
        Some((
            line,
            col,
            "expected token separator (one or more whitespace, parenthesis, '=', ',', or line continuation)"
                .to_string(),
        ))
    }

    fn until_ends_error(line: usize, col: usize) -> Option<(usize, usize, String)> {
        Some((
            line,
            col,
            "expected (possibly empty) sequence of Spice lines followed by an .ends line"
                .to_string(),
        ))
    }

    #[test]
    fn spice_library_grammar_probe227_and_227b_match_native_reports() {
        // Exact fixture contents and native kicad-cli 10.0.0 probe227/
        //   probe227b positions for SPICE_LIBRARY_PARSER::parseFile's
        //   PEGTL spiceSourceGrammar, reproduced by src/spice_grammar.rs.
        let cases: Vec<(&str, &str, Option<(usize, usize, &str)>)> = vec![
            (
                "c10_comment_bad.spice",
                ".subckt foo a b\n* .model bad R(1)\nR1 a b 1\n.ends\n",
                None,
            ),
            (
                "c11_garbage_model.spice",
                ".subckt foo a b\n= ( .model bad R(1)\n.ends\n",
                Some((2, 5, "expected newline")),
            ),
            (
                "c12_nested_bad_header.spice",
                ".subckt foo a b\n.subckt\n.ends\n",
                Some((
                    2,
                    8,
                    "expected token separator (one or more whitespace, parenthesis, '=', ',', or line continuation)",
                )),
            ),
            (
                "c13_ends_inside_quoted.spice",
                ".subckt foo a b\nR1 a b 1 ; .ends\n.ends\n",
                None,
            ),
            (
                "c14_ends_caps.spice",
                ".subckt foo a b\nR1 a b 1\n.ENDS\n",
                None,
            ),
            (
                "c15_bad_model_tail.spice",
                ".subckt foo a b\n.model bad R(r=1) garbage\n.ends\n",
                Some((2, 19, "expected newline")),
            ),
            (
                "c16_model_cont.spice",
                ".subckt foo a b\n.model bad R\n+ (1)\n.ends\n",
                Some((3, 4, "expected newline")),
            ),
            (
                "c17_ako.spice",
                ".subckt foo a b\n.model bad ako: base R\n.ends\n",
                None,
            ),
            (
                "c18_cpl.spice",
                ".subckt foo a b\n.model bad CPL\n.ends\n",
                None,
            ),
            (
                "c1_bad_model.spice",
                ".subckt foo a b\nR1 a b 1k\n.model bad R(1)\n.ends\n",
                Some((3, 14, "expected newline")),
            ),
            (
                "c2_inner_missing_ends.spice",
                ".subckt foo a b\nR1 a b 1k\n.subckt inner c d\nR2 c d 1k\n.ends\n",
                Some((
                    6,
                    1,
                    "expected (possibly empty) sequence of Spice lines followed by an .ends line",
                )),
            ),
            (
                "c3_nested_valid.spice",
                ".subckt foo a b\n.subckt inner c d\nR2 c d 1\n.ends\nR1 a b 1\n.ends\n",
                None,
            ),
            (
                "c4_ends_suffix.spice",
                ".subckt foo a b\nR1 a b 1\n.endsfoo\n",
                None,
            ),
            (
                "c5_ends_garbage.spice",
                ".subckt foo a b\nR1 a b 1\n= ( .ends\n",
                None,
            ),
            (
                "c6_ends_midline.spice",
                ".subckt foo a b\nR1 a b 1 .ends\n.ends\n",
                None,
            ),
            (
                "c7_ends_midline_only.spice",
                ".subckt foo a b\nR1 a b 1 .ends\n",
                Some((
                    3,
                    1,
                    "expected (possibly empty) sequence of Spice lines followed by an .ends line",
                )),
            ),
            (
                "c8_control_no_endc.spice",
                ".subckt foo a b\n.control\nrun\n.model bad R(1)\n.ends\n",
                Some((4, 14, "expected newline")),
            ),
            (
                "c9_control_with_endc.spice",
                ".subckt foo a b\n.control\nrun\n.model bad R(1)\n.endc\n.ends\n",
                None,
            ),
            (
                "a_lead_garbage_badparam.spice",
                ".subckt foo a b\n= ( .model bad R(1)\n.ends\n",
                Some((2, 5, "expected newline")),
            ),
            (
                "b_plain_badparam.spice",
                ".subckt foo a b\n.model bad R(1)\n.ends\n",
                Some((2, 14, "expected newline")),
            ),
            (
                "c_lead_eq_badparam.spice",
                ".subckt foo a b\n= .model bad R(1)\n.ends\n",
                Some((2, 10, "expected newline")),
            ),
            (
                "d_lead_garbage_ok.spice",
                ".subckt foo a b\n= ( .model bad R x=1\n.ends\n",
                Some((2, 5, "expected newline")),
            ),
            (
                "e_lead_garbage_nomodel.spice",
                ".subckt foo a b\n= ( .model\n.ends\n",
                Some((2, 5, "expected newline")),
            ),
            (
                "f_tok_garbage.spice",
                ".subckt foo a b\nx .model bad R(1)\n.ends\n",
                None,
            ),
            (
                "g_indent_badparam.spice",
                ".subckt foo a b\n   .model bad R(1)\n.ends\n",
                Some((2, 17, "expected newline")),
            ),
            (
                "h_paren_badparam.spice",
                ".subckt foo a b\n( .model bad R(1)\n.ends\n",
                Some((2, 16, "expected newline")),
            ),
            (
                "i_top_badparam.spice",
                ".model bad R(1)\n",
                Some((1, 14, "expected newline")),
            ),
            (
                "j_space_badparam.spice",
                ".subckt foo a b\n.model bad R (1)\n.ends\n",
                Some((2, 15, "expected newline")),
            ),
            (
                "k_tail_garbage.spice",
                ".subckt foo a b\n.model bad R(1) garbage\n.ends\n",
                Some((2, 14, "expected newline")),
            ),
            (
                "l_after_param.spice",
                ".subckt foo a b\n.model bad R a=1 (1)\n.ends\n",
                Some((2, 19, "expected newline")),
            ),
            (
                "m_lead_garbage_badtype.spice",
                ".subckt foo a b\n= ( .model bad\n.ends\n",
                Some((2, 5, "expected newline")),
            ),
            (
                "n_lead_garbage_nosep.spice",
                ".subckt foo a b\n= ( .modelbad R\n.ends\n",
                Some((2, 5, "expected newline")),
            ),
        ];
        for (name, text, expected) in cases {
            let expected = expected.map(|(line, col, message)| (line, col, message.to_string()));
            assert_eq!(
                spice_library_grammar_error(text),
                expected,
                "fixture {name}: {text:?}"
            );
        }
    }

    #[test]
    fn spice_library_grammar_parses_body_units_and_controls() {
        for text in [
            ".subckt foo a b\nR1 a b 1\n.ends\n",
            ".subckt foo a b\n.endsfoo\n",
            ".subckt foo a b\n.ends garbage ; comment\n",
            ".subckt foo a b\n.control\n.model bad R(1)\n.endc\n.ends\n",
            ".subckt foo a b\n.c include.inc\n.ends\n",
            ".subckt foo a b\n.include \"a b.inc\"\n.ends\n",
            ".subckt foo a b\n.include 'a b.inc'\n.ends\n",
            ".subckt foo a b\n.title hello world\n.ends\n",
            ".subckt foo a b\nK1 L1 L2 1\n.ends\n",
            ".subckt foo a b\n.model bad R x=1\n+ y=2\n.ends\n",
            ".subckt foo a b\n.model bad R x=1 ; comment\n+ y=2\n.ends\n",
            ".subckt foo a b\n.param x = 1\n.ends\n",
            ".subckt foo a b params: x=1 y=2\n.ends\n",
            ".subckt foo a b\n.param x=1\n.ends\n",
            ".subckt foo a b\n.model bad CPL a={1 2}\n.ends\n",
            ".subckt foo a b\n.model bad AKO: ref R\n.ends\n",
            ".subckt foo a b\n.model bad R x=1\r\n.ends\r\n",
            ".subckt foo a b\n.ends",
            ".model foo R\n\n.model bar C\n",
            ".model foo R a=1\n+ b=2\n",
            ".model foo R(r=1)\n",
            ".model x VDMOS nchan r=1\n",
            "* comment\n.model ok R(r=1k)\n",
        ] {
            assert_eq!(
                spice_library_grammar_error(text),
                None,
                "expected valid: {text:?}"
            );
        }
    }

    #[test]
    fn spice_library_grammar_reports_exact_native_error_shapes() {
        // `.model` header missing separators/name/type
        assert_eq!(spice_library_grammar_error(".model\n"), sep_error(1, 7));
        assert_eq!(
            spice_library_grammar_error(".model foo\n"),
            sep_error(1, 11)
        );
        assert_eq!(
            spice_library_grammar_error(".model foo \n"),
            Some((1, 12, "expected model type".to_string()))
        );
        assert_eq!(spice_library_grammar_error(".model foo R\n"), None);
        // `.subckt` missing .ends at EOF
        assert_eq!(
            spice_library_grammar_error(".subckt foo a b\n"),
            until_ends_error(2, 1)
        );
        assert_eq!(
            spice_library_grammar_error(".subckt foo a b"),
            until_ends_error(1, 16)
        );
        // `.ends` prefix accepts suffix but CRLF/columns are byte-based
        assert_eq!(
            spice_library_grammar_error(".subckt foo a b\r\n.model bad R(1)\r\n.ends\r\n"),
            newline_error(2, 14)
        );
        // `.control` without `.endc` falls back to dotLine/eol and then
        //   the following malformed .model raises at its tail
        assert_eq!(
            spice_library_grammar_error(".control\n.model bad R(1)\n"),
            newline_error(2, 14)
        );
        // nested .subckt without own .ends consumes outer .ends -> EOF
        assert_eq!(
            spice_library_grammar_error(".subckt foo a b\n.subckt in c\n.ends\n"),
            until_ends_error(4, 1)
        );
        // body line without a trailing newline consumes to EOF, then
        //   the until<dotSubcktEnd> failure reports at EOF
        assert_eq!(
            spice_library_grammar_error(".subckt foo a b\nR1 a b 1"),
            until_ends_error(2, 9)
        );
        // comments/continuation inside .subckt header and body validation
        assert_eq!(
            spice_library_grammar_error(".subckt foo a b\n.model bad R x=1\n+ y=2\n.ends\n"),
            None
        );
        assert_eq!(
            spice_library_grammar_error(".subckt foo a b\n.model bad R x=1\n+ garbage\n.ends\n"),
            newline_error(3, 3)
        );
    }

    // upstream: SPICE_LIBRARY_PARSER::parseFile root loop — modelUnit
    //   nodes enqueue (children.at(0) modelName, node->string()) and
    //   dotInclude nodes carry the inner unquoted path child, all in
    //   document order
    #[test]
    fn library_nodes_root_units_in_document_order() {
        use crate::spice_grammar::{library_nodes, LibraryNode};

        let text = concat!(
            "* leading comment\n",
            ".model d1 D(Is=1)\n",
            ".INCLUDE \"sub/child.lib\"\n",
            ".inc 'other.lib'\n",
            ".subckt sub a b params: g=1\n.ends sub\n",
        );

        assert_eq!(
            library_nodes(text).unwrap(),
            vec![
                LibraryNode::Model {
                    name: "d1".to_string(),
                    // node->string() spans the whole modelUnit match,
                    //   including its star<commentLine> prefix
                    source: "* leading comment\n.model d1 D(Is=1)\n".to_string(),
                },
                LibraryNode::Include {
                    path: "sub/child.lib".to_string(),
                },
                LibraryNode::Include {
                    path: "other.lib".to_string(),
                },
                LibraryNode::Model {
                    name: "sub".to_string(),
                    source: ".subckt sub a b params: g=1\n.ends sub\n".to_string(),
                },
            ]
        );
    }

    // upstream: nested selected nodes under a dotSubckt body are
    //   children of that unit in the parse tree and are not visited by
    //   parseFile's root loop; a modelUnit's node string includes its
    //   star<commentLine> prefix
    #[test]
    fn library_nodes_skip_subckt_interior_and_keep_comment_prefix() {
        use crate::spice_grammar::{library_nodes, LibraryNode};

        let text = concat!(
            ".subckt other a b\n",
            ".model nested R(r=1)\n",
            ".include nested.lib\n",
            ".ends other\n",
            "* model comment\n",
            ".model outer R(r=2)\n",
        );

        assert_eq!(
            library_nodes(text).unwrap(),
            vec![
                LibraryNode::Model {
                    name: "other".to_string(),
                    source: concat!(
                        ".subckt other a b\n",
                        ".model nested R(r=1)\n",
                        ".include nested.lib\n",
                        ".ends other\n",
                    )
                    .to_string(),
                },
                LibraryNode::Model {
                    name: "outer".to_string(),
                    source: "* model comment\n.model outer R(r=2)\n".to_string(),
                },
            ]
        );
    }

    // upstream: dotControl consumes everything up to .endc, and root
    //   comment/unknown lines are unknownLine nodes parseFile ignores —
    //   none of them contribute includes or models
    #[test]
    fn library_nodes_ignore_control_comment_and_unknown_lines() {
        use crate::spice_grammar::{library_nodes, LibraryNode};

        let text = concat!(
            "* .include comment.lib\n",
            ".control\n",
            ".include ctrl.lib\n",
            ".endc\n",
            "not directive .include unknown.lib\n",
            ".model only R(r=1)\n",
        );

        assert_eq!(
            library_nodes(text).unwrap(),
            vec![LibraryNode::Model {
                name: "only".to_string(),
                source: ".model only R(r=1)\n".to_string(),
            }]
        );
    }
}
