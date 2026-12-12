use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use crate::loader::resolve_text_variables;
use crate::token::{TokKind, Token, lex};

pub(crate) enum SymbolLibraryLocation {
    Unconfigured,
    Missing(PathBuf),
    Available(PathBuf),
}

struct TableRow {
    uri: String,
    disabled: bool,
}

pub(crate) struct ProjectSymbolLibraries<'a> {
    directory: &'a Path,
    rows: BTreeMap<String, TableRow>,
}

impl<'a> ProjectSymbolLibraries<'a> {
    // upstream: PROJECT_SCH::SymbolLibAdapter and LIBRARY_MANAGER::GetRow
    // parity_status: partial
    // local_kind: local-only-transitional
    // divergence: handles project rows and local file lookup; global tables, plugins
    // and KiCad's library cache are still unported.
    // local_only_reason: ERC needs to distinguish an absent row from a missing file.
    // replaced_by: the full symbol library table and adapter stack.
    // remove_when: the project can resolve library rows and URIs through that stack.
    pub(crate) fn load(schematic_path: &'a Path) -> Self {
        let directory = schematic_path.parent().unwrap_or_else(|| Path::new("."));
        let rows = std::fs::read_to_string(directory.join("sym-lib-table"))
            .ok()
            .and_then(|text| parse_table(&text))
            .unwrap_or_default();
        Self { directory, rows }
    }

    pub(crate) fn resolve(&self, nickname: &str) -> SymbolLibraryLocation {
        if let Some(row) = self.rows.get(nickname) {
            if row.disabled {
                return SymbolLibraryLocation::Unconfigured;
            }
            let uri = resolve_text_variables(
                &row.uri,
                &|variable| match variable {
                    "KIPRJMOD" => Some(self.directory.to_string_lossy().into_owned()),
                    _ => std::env::var(variable).ok(),
                },
                0,
            );
            let candidate = PathBuf::from(uri);
            let candidate = if candidate.is_absolute() {
                candidate
            } else {
                self.directory.join(candidate)
            };
            return if candidate.is_file() {
                SymbolLibraryLocation::Available(candidate)
            } else {
                SymbolLibraryLocation::Missing(candidate)
            };
        }

        let file_name = format!("{nickname}.kicad_sym");
        let candidates = [
            Some(self.directory.join(&file_name)),
            Some(self.directory.join("symbols").join(&file_name)),
            std::env::var_os("KICAD_SYMBOL_DIR").map(|dir| PathBuf::from(dir).join(&file_name)),
            Some(
                Path::new("/Applications/KiCad/KiCad.app/Contents/SharedSupport/symbols")
                    .join(&file_name),
            ),
        ];
        candidates
            .into_iter()
            .flatten()
            .find(|candidate| candidate.is_file())
            .map_or(
                SymbolLibraryLocation::Unconfigured,
                SymbolLibraryLocation::Available,
            )
    }
}

fn atom(token: Option<&Token>) -> Option<&str> {
    match &token?.kind {
        TokKind::Atom(value) => Some(value),
        _ => None,
    }
}

fn take_list<'a>(tokens: &mut &'a [Token]) -> Option<&'a [Token]> {
    if tokens.first()?.kind != TokKind::Left {
        return None;
    }
    let mut depth = 1;
    for (index, token) in tokens.iter().enumerate().skip(1) {
        match token.kind {
            TokKind::Left => depth += 1,
            TokKind::Right => {
                depth -= 1;
                if depth == 0 {
                    let body = &tokens[1..index];
                    *tokens = &tokens[index + 1..];
                    return Some(body);
                }
            }
            _ => {}
        }
    }
    None
}

fn parse_table(text: &str) -> Option<BTreeMap<String, TableRow>> {
    let tokens = lex(text).ok()?;
    let mut remaining = tokens.as_slice();
    let (head, mut rows) = take_list(&mut remaining)?.split_first()?;
    if atom(Some(head))? != "sym_lib_table" {
        return None;
    }

    let mut result = BTreeMap::new();
    while let Some(row) = take_list(&mut rows) {
        let (head, mut fields) = row.split_first()?;
        if atom(Some(head))? != "lib" {
            continue;
        }
        let (mut nickname, mut uri, mut disabled) = (None, None, false);
        while let Some(field) = take_list(&mut fields) {
            match atom(field.first()) {
                Some("name") => nickname = atom(field.get(1)),
                Some("uri") => uri = atom(field.get(1)),
                Some("disabled") => disabled = true,
                _ => {}
            }
        }
        if let (Some(nickname), Some(uri)) = (nickname, uri) {
            result
                .entry(nickname.to_owned())
                .or_insert_with(|| TableRow {
                    uri: uri.to_owned(),
                    disabled,
                });
        }
    }
    Some(result)
}
