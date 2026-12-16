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

fn collect_spice_include_paths(text: &str) -> Vec<String> {
    collect_spice_statements(text)
        .into_iter()
        .filter_map(|statement| {
            let mut parts = statement.split_whitespace();
            let head = parts.next()?;

            if !head.eq_ignore_ascii_case(".include") {
                return None;
            }

            let rest = statement[head.len()..].trim();

            if rest.is_empty() {
                return None;
            }

            let include = if let Some(stripped) = rest.strip_prefix('"') {
                stripped
                    .split_once('"')
                    .map(|(path, _)| path)
                    .unwrap_or(stripped)
                    .to_string()
            } else {
                rest.split_whitespace()
                    .next()
                    .unwrap_or_default()
                    .to_string()
            };

            (!include.is_empty()).then_some(include)
        })
        .collect()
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
pub(crate) fn spice_library_grammar_error(text: &str) -> Option<(usize, usize, String)> {
    // Flatten logical statements: join continuation lines ('+'
    //   leaders and trailing '\\') with a single space separator
    //   while keeping original (line, col) per char.
    let mut statements: Vec<Vec<(char, usize, usize)>> = Vec::new();
    let mut current: Vec<(char, usize, usize)> = Vec::new();
    let mut continuing = false;
    for (line_no, raw_line) in text.lines().enumerate() {
        let line_no = line_no + 1;
        let trimmed_start = raw_line.trim_start_matches([' ', '\t']);
        let is_comment = trimmed_start.starts_with('*');
        let is_continuation = trimmed_start.starts_with('+');
        if !continuing {
            if trimmed_start.is_empty() || is_comment {
                continue;
            }
            current = Vec::new();
        } else if is_comment {
            continue;
        }
        let mut chars: Vec<(char, usize, usize)> = raw_line
            .char_indices()
            .map(|(byte_index, ch)| {
                (ch, line_no, raw_line[..byte_index].chars().count() + 1)
            })
            .collect();
        let ends_backslash = {
            let trimmed = raw_line.trim_end_matches([' ', '\t']);
            trimmed.ends_with('\\')
                && !trimmed.ends_with("\\\\")
        };
        if continuing {
            current.push((' ', line_no, 1));
        }
        if is_continuation && continuing {
            // drop the leading '+' and leaders before it
            if let Some(plus_pos) = chars.iter().position(|(ch, _, _)| *ch == '+') {
                chars.drain(..=plus_pos);
                current.push((' ', line_no, 1));
            }
        }
        if ends_backslash {
            if let Some(pos) = chars.iter().rposition(|(ch, _, _)| *ch == '\\') {
                chars.remove(pos);
            }
        }
        current.extend(chars);
        if ends_backslash || is_continuation {
            continuing = true;
        } else {
            continuing = false;
            statements.push(std::mem::take(&mut current));
        }
    }
    if !current.is_empty() {
        statements.push(current);
    }

    for statement in &statements {
        if let Some(error) = validate_dot_model_statement(statement) {
            return Some(error);
        }
    }
    None
}

fn spice_is_garbage(ch: char) -> bool {
    matches!(ch, ' ' | '\t' | '=' | '(' | ')' | ',')
}

fn validate_dot_model_statement(
    chars: &[(char, usize, usize)],
) -> Option<(usize, usize, String)> {
    let sep_error = || {
        "expected token separator (one or more whitespace, parenthesis, '=', ',', or line continuation)"
            .to_string()
    };
    let mut pos = 0usize;
    let skip_garbage = |pos: &mut usize| {
        while *pos < chars.len() && spice_is_garbage(chars[*pos].0) {
            *pos += 1;
        }
    };
    let at = |pos: usize| -> (usize, usize) {
        if pos < chars.len() {
            (chars[pos].1, chars[pos].2)
        } else if let Some(last) = chars.last() {
            (last.1, last.2 + 1)
        } else {
            (1, 1)
        }
    };
    let starts_with_ci = |pos: usize, word: &str| -> bool {
        let word_chars: Vec<char> = word.chars().collect();
        pos + word_chars.len() <= chars.len()
            && chars[pos..pos + word_chars.len()]
                .iter()
                .zip(word_chars.iter())
                .all(|((ch, _, _), w)| ch.eq_ignore_ascii_case(w))
    };

    skip_garbage(&mut pos);
    if !starts_with_ci(pos, ".model") {
        return None;
    }
    pos += 6;
    // dotModelAko / dotModelCPL have their own grammars; only the
    // plain dotModel form is validated here.
    let after_kw = pos;
    if after_kw < chars.len() && !spice_is_garbage(chars[after_kw].0) {
        // ".modelx" is a dotLine, not a model unit
        return None;
    }
    let sep_start = pos;
    skip_garbage(&mut pos);
    if pos == sep_start {
        let (line, col) = at(pos);
        return Some((line, col, sep_error()));
    }
    // modelName
    let name_start = pos;
    while pos < chars.len() && !spice_is_garbage(chars[pos].0) {
        pos += 1;
    }
    if pos == name_start {
        let (line, col) = at(pos);
        return Some((line, col, "expected model name".to_string()));
    }
    let _name: String = chars[name_start..pos].iter().map(|(ch, _, _)| *ch).collect();
    let sep_start = pos;
    skip_garbage(&mut pos);
    if pos == sep_start {
        let (line, col) = at(pos);
        return Some((line, col, sep_error()));
    }
    // dotModelType (with the VDMOS special form)
    let type_start = pos;
    if starts_with_ci(pos, "vdmos")
        && (pos + 5 >= chars.len() || spice_is_garbage(chars[pos + 5].0))
    {
        let mut probe = pos + 5;
        let probe_sep_start = probe;
        skip_garbage(&mut probe);
        if probe > probe_sep_start
            && (starts_with_ci(probe, "nchan") || starts_with_ci(probe, "pchan"))
        {
            let end = probe + 5;
            if end >= chars.len() || spice_is_garbage(chars[end].0) {
                pos = end;
            }
        }
    }
    if pos == type_start {
        while pos < chars.len() && !spice_is_garbage(chars[pos].0) {
            pos += 1;
        }
    } else if starts_with_ci(type_start, "vdmos") && pos == type_start {
        while pos < chars.len() && !spice_is_garbage(chars[pos].0) {
            pos += 1;
        }
    }
    if pos == type_start {
        let (line, col) = at(type_start);
        return Some((line, col, "expected model type".to_string()));
    }
    let model_type: String = chars[type_start..pos].iter().map(|(ch, _, _)| *ch).collect();
    if model_type.eq_ignore_ascii_case("cpl") || model_type.eq_ignore_ascii_case("ako") {
        return None;
    }

    // opt<sep, paramValuePairs> then opt<sep> then newline: a pair
    //   that fails to parse backtracks to before its separator run,
    //   so the error lands on the first token that cannot start a
    //   valid pair (or a valid identifier+separator+value).
    loop {
        let attempt_start = pos;
        skip_garbage(&mut pos);
        if pos >= chars.len() {
            return None;
        }
        let first = chars[pos].0;
        if first == ';' || first == '$' || starts_with_ci(pos, "//") {
            return None;
        }
        let (tok_line, tok_col) = (chars[pos].1, chars[pos].2);
        let _ = attempt_start;
        // identifier: alpha or '_' followed by alnum or '_'
        if !(first.is_ascii_alphabetic() || first == '_') {
            return Some((tok_line, tok_col, "expected newline".to_string()));
        }
        while pos < chars.len()
            && (chars[pos].0.is_ascii_alphanumeric() || chars[pos].0 == '_' || chars[pos].0 == '.')
        {
            pos += 1;
        }
        let sep_start = pos;
        skip_garbage(&mut pos);
        if pos == sep_start {
            return Some((tok_line, tok_col, "expected newline".to_string()));
        }
        if pos >= chars.len() {
            return None;
        }
        let value_first = chars[pos].0;
        if value_first == ';' || value_first == '$' || starts_with_ci(pos, "//") {
            return None;
        }
        match value_first {
            '{' => {
                match chars[pos..].iter().position(|(ch, _, _)| *ch == '}') {
                    Some(end) => pos += end + 1,
                    None => return Some((tok_line, tok_col, "expected newline".to_string())),
                }
            }
            '[' => {
                match chars[pos..].iter().position(|(ch, _, _)| *ch == ']') {
                    Some(end) => pos += end + 1,
                    None => return Some((tok_line, tok_col, "expected newline".to_string())),
                }
            }
            _ => {
                // token: opt sign, opt(number exponent), then chars
                //   outside the separator set
                if matches!(value_first, '+' | '-') {
                    pos += 1;
                }
                while pos < chars.len() && chars[pos].0.is_ascii_digit() || (pos < chars.len() && chars[pos].0 == '.') {
                    pos += 1;
                }
                if pos < chars.len() && matches!(chars[pos].0, 'e' | 'E') {
                    pos += 1;
                    if pos < chars.len() && matches!(chars[pos].0, '+' | '-') {
                        pos += 1;
                    }
                }
                while pos < chars.len()
                    && !matches!(chars[pos].0, ' ' | '\t' | '=' | '(' | ')' | ',' | ';')
                {
                    pos += 1;
                }
            }
        }
    }
}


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

    if let Some(model) = resolve_spice_model(&content.text, wanted_name) {
        return Some(model);
    }

    for include in collect_spice_include_paths(&content.text) {
        let Some(include_source) = resolve_relative_sim_library_source_from_embedded_files(
            schematic_path,
            embedded_files,
            symbol,
            source,
            &include,
        ) else {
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
            ".model ako_target AKO ref\n",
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
}
