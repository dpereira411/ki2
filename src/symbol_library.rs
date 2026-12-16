use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use crate::loader::resolve_text_variables;
use crate::token::{TokKind, Token, lex};

// Version used for `PATHS::CalculateUserSettingsPath()` and `ENV_VAR::GetVersionedEnvVarName()`.
const KICAD_MAJOR_VERSION: &str = "10";
const KICAD_MAJOR_MINOR_VERSION: &str = "10.0";

pub(crate) enum SymbolLibraryLocation {
    Unconfigured,
    // upstream: LIBRARY_MANAGER::GetFullURI(row, true) — the substituted
    //   row URI string (env vars expanded, never absolutized)
    Missing(String),
    Available(PathBuf),
}

// upstream: LIBRARY_MANAGER_ADAPTER LIB_DATA::status::load_status
//   (LOAD_STATUS) — LOADING is transient in this synchronous port: entries
//   are inserted as LOADING before the enumerate probe and immediately
//   settle to LOADED or LOAD_ERROR, mirroring LoadOne().
// parity_status: partial
// local_kind: upstream-native
// divergence: no async loading/futures; LOADING never observable externally
// local_only_reason: none
// replaced_by: none
// remove_when: none
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum LibLoadStatus {
    Loading,
    Loaded,
    LoadError,
}

// upstream: LIBRARY_TABLE_ROW_IR / LIBRARY_TABLE_ROW
// parity_status: partial
// local_kind: upstream-native
// divergence: keeps only the fields exercised by lookup (nickname, type, URI, disabled,
//   hidden); options and description are parsed but not stored
// local_only_reason: none
// replaced_by: none
// remove_when: none
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct LibraryTableRow {
    pub(crate) nickname: String,
    pub(crate) row_type: String,
    pub(crate) uri: String,
    pub(crate) options: String,
    pub(crate) description: String,
    pub(crate) disabled: bool,
    pub(crate) hidden: bool,
}

// upstream: LIBRARY_TABLE_ROW::TABLE_TYPE_NAME
const TABLE_TYPE_NAME: &str = "Table";

// upstream: LIBRARY_TABLE (symbol table type only)
// parity_status: partial
// local_kind: upstream-native
// divergence: only `sym_lib_table` files are accepted; footprint and design-block tables are
//   not ported
// local_only_reason: none
// replaced_by: none
// remove_when: none
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct LibraryTable {
    pub(crate) rows: Vec<LibraryTableRow>,
}

impl LibraryTable {
    // upstream: LIBRARY_TABLE_PARSER::Parse
    // parity_status: partial
    // local_kind: upstream-native
    // divergence: uses the shared S-expression lexer instead of the PEGTL grammar, so malformed
    //   rows are skipped rather than failing the whole table with a positioned parse error
    // local_only_reason: none
    // replaced_by: none
    // remove_when: none
    pub(crate) fn parse(text: &str) -> Option<Self> {
        Self::parse_with_root(text, "sym_lib_table")
    }

    fn parse_with_root(text: &str, expected_root: &str) -> Option<Self> {
        let tokens = lex(text).ok()?;
        let mut remaining = tokens.as_slice();
        let (head, mut rows) = take_list(&mut remaining)?.split_first()?;
        if atom(Some(head))? != expected_root {
            return None;
        }

        let mut table = LibraryTable::default();
        while let Some(row) = take_list(&mut rows) {
            let Some((head, mut fields)) = row.split_first() else {
                continue;
            };
            if atom(Some(head)) != Some("lib") {
                continue;
            }

            let mut parsed = LibraryTableRow {
                nickname: String::new(),
                row_type: String::new(),
                uri: String::new(),
                options: String::new(),
                description: String::new(),
                disabled: false,
                hidden: false,
            };
            while let Some(field) = take_list(&mut fields) {
                match atom(field.first()) {
                    Some("name") => parsed.nickname = atom(field.get(1)).unwrap_or("").to_owned(),
                    Some("type") => parsed.row_type = atom(field.get(1)).unwrap_or("").to_owned(),
                    Some("uri") => parsed.uri = atom(field.get(1)).unwrap_or("").to_owned(),
                    Some("options") => {
                        parsed.options = atom(field.get(1)).unwrap_or("").to_owned()
                    }
                    Some("descr") => {
                        parsed.description = atom(field.get(1)).unwrap_or("").to_owned()
                    }
                    Some("disabled") => parsed.disabled = true,
                    Some("hidden") => parsed.hidden = true,
                    _ => {}
                }
            }
            table.rows.push(parsed);
        }
        Some(table)
    }

    fn load(path: &Path) -> Option<Self> {
        Self::parse(&std::fs::read_to_string(path).ok()?)
    }

    fn load_with_root(path: &Path, root: &str) -> Option<Self> {
        Self::parse_with_root(&std::fs::read_to_string(path).ok()?, root)
    }
}

// upstream: PATHS::CalculateUserSettingsPath( aIncludeVer = true, aUseEnv = true )
// parity_status: partial
// local_kind: upstream-native
// divergence: the platform config directory is approximated from `HOME` / `XDG_CONFIG_HOME` /
//   `APPDATA` instead of wxStandardPaths
// local_only_reason: none
// replaced_by: none
// remove_when: none
pub(crate) fn user_settings_path() -> Option<PathBuf> {
    if let Some(home) = std::env::var_os("KICAD_CONFIG_HOME").filter(|value| !value.is_empty()) {
        return Some(PathBuf::from(home).join(KICAD_MAJOR_MINOR_VERSION));
    }
    // Keep unit tests hermetic: never read the host user's KiCad preferences
    // unless a test explicitly points `KICAD_CONFIG_HOME` at a fixture dir.
    if cfg!(test) {
        return None;
    }

    let config_dir = if cfg!(target_os = "macos") {
        std::env::var_os("HOME").map(|home| PathBuf::from(home).join("Library/Preferences"))
    } else if cfg!(target_os = "windows") {
        std::env::var_os("APPDATA").map(PathBuf::from)
    } else {
        std::env::var_os("XDG_CONFIG_HOME")
            .filter(|value| !value.is_empty())
            .map(PathBuf::from)
            .or_else(|| std::env::var_os("HOME").map(|home| PathBuf::from(home).join(".config")))
    }?;

    Some(config_dir.join("kicad").join(KICAD_MAJOR_MINOR_VERSION))
}

// upstream: PATHS::getUserDocumentPath + GetDefault3rdPartyPath
// parity_status: partial
// local_kind: upstream-native
// divergence: documents directory approximated from KICAD_DOCUMENTS_HOME /
//   HOME / XDG_DOCUMENTS_DIR instead of KIPLATFORM::ENV::GetDocumentsPath
// local_only_reason: none
// replaced_by: none
// remove_when: none
fn default_3rdparty_path() -> Option<PathBuf> {
    let documents = if let Some(home) =
        std::env::var_os("KICAD_DOCUMENTS_HOME").filter(|value| !value.is_empty())
    {
        PathBuf::from(home)
    } else if cfg!(test) {
        return None;
    } else if cfg!(target_os = "macos") {
        std::env::var_os("HOME").map(|home| PathBuf::from(home).join("Documents"))?
    } else if cfg!(target_os = "windows") {
        std::env::var_os("USERPROFILE").map(|profile| PathBuf::from(profile).join("Documents"))?
    } else {
        std::env::var_os("XDG_DOCUMENTS_DIR")
            .filter(|value| !value.is_empty())
            .map(PathBuf::from)
            .or_else(|| {
                std::env::var_os("HOME").map(|home| PathBuf::from(home).join("Documents"))
            })?
    };
    let app_dir = if cfg!(target_os = "windows") {
        "KiCad"
    } else {
        "kicad"
    };
    Some(
        documents
            .join(app_dir)
            .join(KICAD_MAJOR_MINOR_VERSION)
            .join("3rdparty"),
    )
}

// upstream: PATHS::GetStockSymbolsPath
// parity_status: partial
// local_kind: local-only-transitional
// divergence: upstream derives the stock data directory from the running KiCad install; ki2 is
//   not part of an install, so it uses the default macOS bundle location or `/usr/share/kicad`
// local_only_reason: there is no KiCad install root to derive from
// replaced_by: a configurable stock-data path
// remove_when: ki2 can be pointed at a KiCad install explicitly
fn stock_symbols_path() -> PathBuf {
    if cfg!(target_os = "macos") {
        PathBuf::from("/Applications/KiCad/KiCad.app/Contents/SharedSupport/symbols")
    } else {
        PathBuf::from("/usr/share/kicad/symbols")
    }
}

// upstream: PATHS::GetStock3dmodelsPath (stock data root + "3dmodels")
// parity_status: partial
// local_kind: local-only-transitional
// divergence: same fixed bundle//usr-share approximation as stock_symbols_path
// local_only_reason: there is no KiCad install root to derive from
// replaced_by: a configurable stock-data path
// remove_when: ki2 can be pointed at a KiCad install explicitly
fn stock_3dmodels_path() -> PathBuf {
    if cfg!(target_os = "macos") {
        PathBuf::from("/Applications/KiCad/KiCad.app/Contents/SharedSupport/3dmodels")
    } else {
        PathBuf::from("/usr/share/kicad/3dmodels")
    }
}

// upstream: COMMON_SETTINGS::InitializeEnvironment defaults
//   (PATHS::GetStockSymbolsPath/GetStockFootprintsPath/GetStock3dmodelsPath)
// parity_status: partial
// local_kind: upstream-native
// divergence: TEMPLATE_DIR/DESIGN_BLOCK_DIR/KICAD_USER_TEMPLATE_DIR defaults
//   are registered upstream but unreachable through KIwxExpandEnvVars (no
//   expansion pattern consumes them — verified in common.cpp), so only the
//   pattern-reachable defaults are modeled; stock roots are fixed bundle
//   paths (see stock_symbols_path)
// local_only_reason: none
// replaced_by: none
// remove_when: none
fn env_var_stock_default(base: &str) -> Option<String> {
    let path = match base {
        "SYMBOL_DIR" => stock_symbols_path(),
        "FOOTPRINT_DIR" => stock_footprints_path(),
        "3DMODEL_DIR" => stock_3dmodels_path(),
        "3RD_PARTY" => default_3rdparty_path()?,
        _ => return None,
    };
    Some(path.to_string_lossy().into_owned())
}

// upstream: ENV_VAR::GetVersionedEnvVarValue over the settings env map
//   (process env wins when non-empty; otherwise the registered default)
// parity_status: partial
// local_kind: upstream-native
// divergence: defaults exist only for the pattern-reachable bases
//   (SYMBOL_DIR/FOOTPRINT_DIR/3DMODEL_DIR/3RD_PARTY)
// local_only_reason: none
// replaced_by: none
// remove_when: none
fn versioned_env_value(base: &str) -> Option<String> {
    let name = format!("KICAD{KICAD_MAJOR_VERSION}_{base}");
    match std::env::var(&name) {
        Ok(value) if !value.is_empty() => Some(value),
        _ => env_var_stock_default(base),
    }
}

// upstream: KIwxExpandEnvVars resolution order in ExpandEnvVarSubstitutions:
//   project text vars (KIPRJMOD here), exact process env, then the
//   KICAD*_SYMBOL_DIR / KICAD*_FOOTPRINT_DIR / KICAD*_3DMODEL_DIR /
//   KICAD*_3RD_PARTY pattern fallbacks (and legacy KISYS3DMOD) resolved
//   through the versioned variable; unmatched variables stay unexpanded
// parity_status: partial
// local_kind: upstream-native
// divergence: project text vars beyond KIPRJMOD are not consulted
// local_only_reason: none
// replaced_by: none
// remove_when: none
fn expand_env_var_substitutions(text: &str, project_dir: &Path) -> String {
    const PATTERN_BASES: [&str; 4] = ["SYMBOL_DIR", "FOOTPRINT_DIR", "3DMODEL_DIR", "3RD_PARTY"];
    resolve_text_variables(
        text,
        &|variable| {
            if variable == "KIPRJMOD" {
                return Some(project_dir.to_string_lossy().into_owned());
            }
            if let Ok(value) = std::env::var(variable) {
                return Some(value);
            }
            if variable == "KISYS3DMOD" {
                return versioned_env_value("3DMODEL_DIR");
            }
            // wxString::Matches( "KICAD*_SYMBOL_DIR" ) etc.: literal prefix
            // "KICAD", any middle, literal "_<base>" suffix.
            if let Some(rest) = variable.strip_prefix("KICAD") {
                for base in PATTERN_BASES {
                    if rest.ends_with(&format!("_{base}")) {
                        return versioned_env_value(base);
                    }
                }
            }
            None
        },
        0,
    )
}

// upstream: KICAD_SETTINGS pcm.lib_auto_add/lib_auto_remove/lib_prefix
// parity_status: partial
// local_kind: upstream-native
// divergence: settings file is read directly each load instead of through
//   COMMON_SETTINGS; unknown/malformed values fall back to defaults
// local_only_reason: none
// replaced_by: none
// remove_when: none
struct PcmSettings {
    auto_add: bool,
    auto_remove: bool,
    prefix: String,
}

fn pcm_settings() -> PcmSettings {
    let mut settings = PcmSettings {
        auto_add: true,
        auto_remove: true,
        prefix: "PCM_".to_string(),
    };
    let Some(path) = user_settings_path().map(|path| path.join("kicad.json")) else {
        return settings;
    };
    let Ok(text) = std::fs::read_to_string(&path) else {
        return settings;
    };
    let Ok(value) = serde_json::from_str::<serde_json::Value>(&text) else {
        return settings;
    };
    if let Some(pcm) = value.get("pcm") {
        if let Some(v) = pcm.get("lib_auto_add").and_then(|v| v.as_bool()) {
            settings.auto_add = v;
        }
        if let Some(v) = pcm.get("lib_auto_remove").and_then(|v| v.as_bool()) {
            settings.auto_remove = v;
        }
        if let Some(v) = pcm.get("lib_prefix").and_then(|v| v.as_str()) {
            settings.prefix = v.to_string();
        }
    }
    settings
}

// upstream: ENV_VAR::GetVersionedEnvVarValue( vars, "3RD_PARTY" ) —
//   process env KICAD10_3RD_PARTY else PATHS::GetDefault3rdPartyPath()
//   (user documents dir + "3rdparty")
// parity_status: partial
// local_kind: upstream-native
// divergence: documents dir approximated as $HOME/Documents
// local_only_reason: none
// replaced_by: none
// remove_when: none
fn pcm_packages_path() -> Option<PathBuf> {
    if let Ok(value) = std::env::var("KICAD10_3RD_PARTY") {
        if !value.is_empty() {
            return Some(PathBuf::from(value));
        }
    }
    if cfg!(test) {
        return None;
    }
    std::env::var_os("HOME")
        .filter(|home| !home.is_empty())
        .map(|home| PathBuf::from(home).join("Documents").join("3rdparty"))
}

// upstream: LIBRARY_TABLE::Format() + Save() via
//   PRETTIFIED_FILE_OUTPUTFORMATTER (KICAD_FORMAT::LIBRARY_TABLE)
// parity_status: partial
// local_kind: upstream-native
// divergence: options/descr are stored verbatim strings (upstream stores a
//   typed options map and re-formats it); missing table file is created
//   with no generator header tokens (upstream XNODE carries version only)
// local_only_reason: none
// replaced_by: none
// remove_when: none
fn save_library_table(path: &Path, root_name: &str, rows: &[&LibraryTableRow]) {
    fn quoted(value: &str) -> String {
        let mut out = String::with_capacity(value.len() + 2);
        out.push('"');
        for ch in value.chars() {
            if ch == '"' || ch == '\\' {
                out.push('\\');
            }
            out.push(ch);
        }
        out.push('"');
        out
    }
    let mut text = format!("({root_name} (version 7)");
    for row in rows {
        text.push_str(&format!(
            "\n(lib (name {}) (type {}) (uri {}) (options {}) (descr {}){} {})",
            quoted(&row.nickname),
            quoted(&row.row_type),
            quoted(&row.uri.replace('\\', "/")),
            quoted(&row.options),
            quoted(&row.description),
            if row.disabled { "\n(disabled)" } else { "" },
            if row.hidden { "\n(hidden)" } else { "" },
        ));
    }
    text.push_str(")\n");
    let formatted = crate::kicad_format::prettify(&text, crate::kicad_format::FormatMode::LibraryTable);
    let _ = std::fs::write(path, formatted);
}

// upstream: PCM_LIB_TRAVERSER::addRowIfNecessary + ensureUnique (global
//   symbol/footprint tables only; design-block traversal unported)
// parity_status: partial
// local_kind: upstream-native
// divergence: traversal is sorted for determinism (wxDir order is
//   unspecified upstream); save failures are silent (upstream logs trace)
// local_only_reason: none
// replaced_by: none
// remove_when: none
fn pcm_apply_global(
    root_name: &str,
    global_table_path: Option<&Path>,
    global_rows: &mut BTreeMap<String, LibraryTableRow>,
    global_order: &mut Vec<String>,
    project_dir: &Path,
    kind: PcmKind,
) {
    let settings = pcm_settings();
    let Some(packages_path) = pcm_packages_path() else {
        return;
    };
    let mut modified = false;

    if settings.auto_add && packages_path.is_dir() {
        let versioned = format!("${{KICAD{KICAD_MAJOR_VERSION}_3RD_PARTY}}");
        let mut candidates: Vec<(String, String)> = Vec::new(); // (lib URI, base name)
        collect_pcm_candidates(&packages_path, &packages_path, &versioned, kind, &mut candidates);
        candidates.sort();
        for (lib_path, base_name) in candidates {
            if global_rows.values().any(|row| row.uri == lib_path) {
                continue;
            }
            let nickname = {
                let mut nickname = format!("{}{base_name}", settings.prefix);
                let mut increment = 1;
                while global_rows.contains_key(&nickname) {
                    nickname = format!("{}{base_name}_{increment}", settings.prefix);
                    increment += 1;
                }
                nickname
            };
            global_order.push(nickname.clone());
            global_rows.insert(
                nickname.clone(),
                LibraryTableRow {
                    nickname,
                    row_type: "KiCad".to_string(),
                    uri: lib_path,
                    options: String::new(),
                    description: "Added by Plugin and Content Manager".to_string(),
                    disabled: false,
                    hidden: false,
                },
            );
            modified = true;
        }
        if modified {
            if let Some(path) = global_table_path {
                let ordered: Vec<&LibraryTableRow> =
                    global_order.iter().map(|n| &global_rows[n]).collect();
                save_library_table(path, root_name, &ordered);
            }
        }
    }

    if settings.auto_remove {
        let prefix = packages_path.to_string_lossy().into_owned();
        let before = global_rows.len();
        global_rows.retain(|_, row| {
            let expanded = expand_env_var_substitutions(&row.uri, project_dir);
            let expanded_path = {
                let p = PathBuf::from(&expanded);
                if p.is_absolute() {
                    p
                } else {
                    project_dir.join(p)
                }
            };
            !(expanded.starts_with(&prefix) && !expanded_path.exists())
        });
        if global_rows.len() != before {
            global_order.retain(|nickname| global_rows.contains_key(nickname));
            if let Some(path) = global_table_path {
                let ordered: Vec<&LibraryTableRow> =
                    global_order.iter().map(|n| &global_rows[n]).collect();
                save_library_table(path, root_name, &ordered);
            }
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum PcmKind {
    Symbol,
    Footprint,
}

fn collect_pcm_candidates(
    root: &Path,
    dir: &Path,
    versioned_prefix: &str,
    kind: PcmKind,
    out: &mut Vec<(String, String)>,
) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    let mut entries = entries.flatten().collect::<Vec<_>>();
    entries.sort_by_key(|entry| entry.path());
    for entry in entries {
        let path = entry.path();
        let Ok(file_type) = entry.file_type() else {
            continue;
        };
        let relative = path.strip_prefix(root).unwrap_or(&path);
        let parts: Vec<String> = relative
            .components()
            .map(|c| c.as_os_str().to_string_lossy().into_owned())
            .collect();
        if file_type.is_dir() {
            let is_pretty = path
                .file_name()
                .is_some_and(|name| name.to_string_lossy().ends_with(".pretty"));
            if kind == PcmKind::Footprint
                && is_pretty
                && parts.len() >= 3
                && parts[0] == "footprints"
            {
                let base = parts.last().expect("nonempty relative path");
                let base_name = base.strip_suffix(".pretty").unwrap_or(base).to_string();
                let mut uri_parts = vec![versioned_prefix.to_string()];
                uri_parts.extend(parts.iter().cloned());
                out.push((uri_parts.join("/"), base_name));
                continue;
            }
            collect_pcm_candidates(root, &path, versioned_prefix, kind, out);
        } else if kind == PcmKind::Symbol
            && file_type.is_file()
            && path.extension().is_some_and(|ext| ext == "kicad_sym")
            && parts.len() >= 3
            && parts[0] == "symbols"
        {
            let base = parts.last().expect("nonempty relative path");
            let base_name = base
                .strip_suffix(".kicad_sym")
                .unwrap_or(base)
                .to_string();
            let mut uri_parts = vec![versioned_prefix.to_string()];
            uri_parts.extend(parts.iter().cloned());
            out.push((uri_parts.join("/"), base_name));
        }
    }
}

// upstream: LIBRARY_MANAGER_ADAPTER LIB_DATA caches + async load lifecycle
//   (m_libraries/globalLibs maps, m_futures, AsyncLoad/BlockUntilLoaded/
//   abortLoad, AsyncLoadProgress)
// parity_status: partial
// local_kind: upstream-native
// divergence: one thread per queued library instead of the KiCad thread
//   pool with a shared work queue; synchronous loaders re-probe a
//   LOADING entry (LoadOne retry) instead of exposing the transient to
//   fetchers beyond status reads
// local_only_reason: none
// replaced_by: none
// remove_when: none
struct AsyncLibData {
    project: Arc<Mutex<BTreeMap<String, LibLoadStatus>>>,
    global: Arc<Mutex<BTreeMap<String, LibLoadStatus>>>,
    handles: Arc<Mutex<Vec<std::thread::JoinHandle<()>>>>,
    abort: Arc<AtomicBool>,
    load_total: Arc<AtomicUsize>,
    load_count: Arc<AtomicUsize>,
}

impl AsyncLibData {
    fn new() -> Self {
        Self {
            project: Arc::new(Mutex::new(BTreeMap::new())),
            global: Arc::new(Mutex::new(BTreeMap::new())),
            handles: Arc::new(Mutex::new(Vec::new())),
            abort: Arc::new(AtomicBool::new(false)),
            load_total: Arc::new(AtomicUsize::new(0)),
            load_count: Arc::new(AtomicUsize::new(0)),
        }
    }

    fn cache(&self, project_scope: bool) -> &Arc<Mutex<BTreeMap<String, LibLoadStatus>>> {
        if project_scope {
            &self.project
        } else {
            &self.global
        }
    }

    fn status(&self, nickname: &str) -> Option<LibLoadStatus> {
        if let Some(status) = self.project.lock().unwrap().get(nickname) {
            return Some(*status);
        }
        self.global.lock().unwrap().get(nickname).copied()
    }

    #[cfg_attr(not(test), allow(dead_code))]
    fn clear(&self) {
        self.project.lock().unwrap().clear();
        self.global.lock().unwrap().clear();
    }

    // upstream: LIBRARY_MANAGER_ADAPTER::AsyncLoad() — prune finished
    //   futures; bail if a load is already running; queue rows not
    //   LOADED/LOADING in either scope map; workers pull from the queue.
    fn async_load(
        &self,
        work: Vec<(String, bool, PathBuf, String)>,
        probe: fn(&Path, &str) -> bool,
    ) {
        let mut handles = match self.handles.try_lock() {
            Ok(handles) => handles,
            Err(_) => return,
        };
        handles.retain(|handle| !handle.is_finished());
        if !handles.is_empty() {
            return;
        }
        self.load_total.store(work.len(), Ordering::SeqCst);
        self.load_count.store(0, Ordering::SeqCst);
        // Insert LOADING markers up front (upstream inserts at worker
        //   pickup; the difference is only observable through a status
        //   read in the startup window), then drain via a small worker
        //   pool like upstream's capped thread-pool submission.
        let queue: Vec<(String, bool, PathBuf, String)> = work;
        for (nickname, project_scope, _, _) in &queue {
            self.cache(*project_scope)
                .lock()
                .unwrap()
                .insert(nickname.clone(), LibLoadStatus::Loading);
        }
        let queue = Arc::new(Mutex::new(
            queue.into_iter().rev().collect::<Vec<_>>(),
        ));
        let workers = usize::min(4, queue.lock().unwrap().len()).max(1);
        for _ in 0..workers {
            let queue = queue.clone();
            let project_cache = self.project.clone();
            let global_cache = self.global.clone();
            let abort = self.abort.clone();
            let count = self.load_count.clone();
            handles.push(std::thread::spawn(move || loop {
                if abort.load(Ordering::SeqCst) {
                    return;
                }
                let Some((nickname, project_scope, candidate, row_type)) =
                    queue.lock().unwrap().pop()
                else {
                    return;
                };
                let cache = if project_scope {
                    &project_cache
                } else {
                    &global_cache
                };
                let status = if probe(&candidate, &row_type) {
                    LibLoadStatus::Loaded
                } else {
                    LibLoadStatus::LoadError
                };
                cache.lock().unwrap().insert(nickname, status);
                count.fetch_add(1, Ordering::SeqCst);
            }));
        }
    }

    // upstream: LIBRARY_MANAGER_ADAPTER::BlockUntilLoaded()
    fn block_until_loaded(&self) {
        let handles: Vec<_> = std::mem::take(&mut *self.handles.lock().unwrap());
        for handle in handles {
            let _ = handle.join();
        }
    }

    // upstream: LIBRARY_MANAGER_ADAPTER::abortLoad()
    #[cfg_attr(not(test), allow(dead_code))]
    fn abort_load(&self) {
        if self.handles.lock().unwrap().is_empty() {
            return;
        }
        self.abort.store(true, Ordering::SeqCst);
        self.block_until_loaded();
        self.abort.store(false, Ordering::SeqCst);
        self.load_total.store(0, Ordering::SeqCst);
        self.load_count.store(0, Ordering::SeqCst);
    }

    // upstream: LIBRARY_MANAGER_ADAPTER::AsyncLoadProgress()
    #[cfg_attr(not(test), allow(dead_code))]
    fn async_load_progress(&self) -> Option<f32> {
        let total = self.load_total.load(Ordering::SeqCst);
        if total == 0 {
            return None;
        }
        Some(self.load_count.load(Ordering::SeqCst) as f32 / total as f32)
    }
}

fn symbol_probe(path: &Path, row_type: &str) -> bool {
    // Upstream LIB_DATA persists for the adapter lifetime (per project
    // session); ki2 constructs managers per ERC check, so settled probe
    // results are memoized process-wide keyed by (path, type, len, mtime)
    // to keep repeated checks at native-enumerate cost.
    use std::sync::OnceLock;
    static PROBE_CACHE: OnceLock<
        Mutex<BTreeMap<(PathBuf, String, u64, u128), bool>>,
    > = OnceLock::new();
    let cache = PROBE_CACHE.get_or_init(|| Mutex::new(BTreeMap::new()));
    let metadata = std::fs::metadata(path).ok();
    let key = metadata.as_ref().map(|meta| {
        let mtime_nanos = meta
            .modified()
            .ok()
            .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
            .map(|d| (d.as_secs() as u128) * 1_000_000_000 + d.subsec_nanos() as u128)
            .unwrap_or(0);
        (
            path.to_path_buf(),
            row_type.to_string(),
            meta.len(),
            mtime_nanos,
        )
    });
    if let Some(key) = &key {
        if let Some(result) = cache.lock().unwrap().get(key) {
            return *result;
        }
    }
    let result = path.is_file() && symbol_library_file_opens(path, row_type);
    if let Some(key) = key {
        cache.lock().unwrap().insert(key, result);
    }
    result
}

fn footprint_probe(path: &Path, row_type: &str) -> bool {
    if row_type.eq_ignore_ascii_case("Legacy") {
        legacy_footprint_modules(path).is_some()
    } else if row_type.eq_ignore_ascii_case("gEDA / Lepton EDA") {
        geda_footprint_files(path).is_some()
    } else if row_type.eq_ignore_ascii_case("Eagle") {
        // upstream: PCB_IO_EAGLE::cacheLib() swallows every load error,
        //   so FootprintEnumerate never throws and LoadOne always
        //   settles LOADED (existence is decided per-footprint instead)
        true
    } else if row_type.eq_ignore_ascii_case("Altium Designer") {
        crate::parser::altium_footprint_library_opens(path)
    } else if row_type.eq_ignore_ascii_case("EasyEDA / JLCEDA Std") {
        crate::parser::easyeda_std_footprint_library_opens(path)
    } else if row_type.eq_ignore_ascii_case("EasyEDA / JLCEDA Pro") {
        crate::parser::easyeda_pro_footprint_library_opens(path)
    } else if row_type.eq_ignore_ascii_case("CADSTAR PCB Archive") {
        crate::parser::cadstar_footprint_library_opens(path)
    } else {
        footprint_library_opens(path)
    }
}

// upstream: PCB_IO_GEDA GPCB_FPL_CACHE::Load()/parseFOOTPRINT() —
//   directory of *.fp files; each file's first token list must be
//   `Element ...` with 10..14 parameters, body lines ElementLine (8),
//   ElementArc (10), Pad (10..13) and Pin (8..12) param counts are
//   enforced, unknown body tokens are skipped, EOF ends the parse.
//   Any file error aggregates and fails the whole enumeration
//   (LoadOne -> LOAD_ERROR).
// parity_status: partial
// local_kind: upstream-native
// divergence: numeric parameter conversion (parseInt throws) is not
//   probed; parameter lists segment at closing brackets rather than
//   upstream's per-line reads with multi-line continuation; file
//   extension matching is case-insensitive
// local_only_reason: none
// replaced_by: none
// remove_when: none
fn geda_footprint_files(path: &Path) -> Option<Vec<String>> {
    let entries = std::fs::read_dir(path).ok()?;
    let mut names = Vec::new();
    for entry in entries {
        let entry = entry.ok()?;
        let file_path = entry.path();
        if !file_path.is_file() {
            continue;
        }
        if !file_path
            .extension()
            .is_some_and(|ext| ext.eq_ignore_ascii_case("fp"))
        {
            continue;
        }
        let raw = std::fs::read_to_string(&file_path).ok()?;
        if !geda_footprint_parses(&raw) {
            return None;
        }
        names.push(
            file_path
                .file_stem()
                .map(|stem| stem.to_string_lossy().into_owned())
                .unwrap_or_default(),
        );
    }
    Some(names)
}

fn geda_footprint_parses(raw: &str) -> bool {
    let lists = geda_parameter_lists(raw);
    let Some(first) = lists.first() else {
        return false;
    };
    if !first
        .first()
        .is_some_and(|token| token.eq_ignore_ascii_case("Element"))
        || !(10..=14).contains(&first.len())
    {
        return false;
    }
    for list in &lists[1..] {
        let Some(head) = list.first() else {
            continue;
        };
        let valid = if head.eq_ignore_ascii_case("ElementLine") {
            list.len() == 8
        } else if head.eq_ignore_ascii_case("ElementArc") {
            list.len() == 10
        } else if head.eq_ignore_ascii_case("Pad") {
            (10..=13).contains(&list.len())
        } else if head.eq_ignore_ascii_case("Pin") {
            (8..=12).contains(&list.len())
        } else {
            true
        };
        if !valid {
            return false;
        }
        if head == ")" {
            break;
        }
    }
    true
}

// upstream: GPCB_FPL_CACHE::parseParameters() tokenization — quotes
//   group, brackets are standalone tokens, '#' comments to end of line,
//   a closing bracket ends the parameter list
fn geda_parameter_lists(raw: &str) -> Vec<Vec<String>> {
    let mut lists: Vec<Vec<String>> = Vec::new();
    let mut current: Vec<String> = Vec::new();
    let mut token = String::new();
    let mut in_quotes = false;
    let mut chars = raw.chars().peekable();
    let flush = |token: &mut String, current: &mut Vec<String>| {
        if !token.is_empty() {
            current.push(std::mem::take(token));
        }
    };
    while let Some(ch) = chars.next() {
        if in_quotes {
            if ch == '"' {
                in_quotes = false;
                current.push(std::mem::take(&mut token));
            } else {
                token.push(ch);
            }
            continue;
        }
        match ch {
            '"' => {
                if chars.peek() == Some(&'"') {
                    chars.next();
                    token.clear();
                    current.push(String::new());
                } else {
                    in_quotes = true;
                }
            }
            '#' => {
                for next in chars.by_ref() {
                    if next == '\n' {
                        break;
                    }
                }
            }
            '(' | '[' => {
                flush(&mut token, &mut current);
                current.push(ch.to_string());
            }
            ')' | ']' => {
                flush(&mut token, &mut current);
                current.push(ch.to_string());
                lists.push(std::mem::take(&mut current));
            }
            c if c.is_whitespace() => flush(&mut token, &mut current),
            c => token.push(c),
        }
    }
    flush(&mut token, &mut current);
    if !current.is_empty() {
        lists.push(current);
    }
    lists
}

// upstream: PCB_IO_KICAD_LEGACY LP_CACHE::Load() — ReadAndVerifyHeader
//   (first line TESTLINE "PCBNEW-LibModule-V1"), SkipIndex, LoadModules
//   ($MODULE <name> ... $EndMODULE blocks, EOF inside a module throws)
// parity_status: partial
// local_kind: upstream-native
// divergence: module bodies are not token-parsed (upstream loadFOOTPRINT
//   throws on malformed shape/text lines inside a module); names are the
//   raw $MODULE rest-of-line strings (upstream also applies
//   ReplaceIllegalFileNameChars to '/' and ':' before caching)
// local_only_reason: none
// replaced_by: none
// remove_when: none
fn legacy_footprint_modules(path: &Path) -> Option<Vec<String>> {
    let raw = std::fs::read_to_string(path).ok()?;
    let mut lines = raw.lines();
    let first = lines.next()?;
    let header = "PCBNEW-LibModule-V1";
    if first.len() < header.len() || !first[..header.len()].eq_ignore_ascii_case(header) {
        return None;
    }
    if first.len() > header.len()
        && !first[header.len()..].starts_with(|c: char| c.is_whitespace())
    {
        return None;
    }
    let mut modules = Vec::new();
    let mut in_module = false;
    for line in lines {
        let trimmed = line.trim_start();
        if !in_module {
            if trimmed.len() >= 7 && trimmed[..7].eq_ignore_ascii_case("$MODULE") {
                let rest = &trimmed[7..];
                if !rest.is_empty() && !rest.starts_with(|c: char| c.is_whitespace()) {
                    continue;
                }
                modules.push(rest.trim().to_string());
                in_module = true;
            }
        } else if trimmed.len() >= 10 && trimmed[..10].eq_ignore_ascii_case("$EndMODULE") {
            in_module = false;
        }
    }
    if in_module {
        return None;
    }
    Some(modules)
}

// upstream: LIBRARY_MANAGER (symbol table type) with PROJECT_SCH::SymbolLibAdapter
// parity_status: partial
// local_kind: upstream-native
// divergence: rows are flattened into the row cache at load (upstream caches
//   LIBRARY_TABLE_ROW pointers per scope in m_rowCache and re-flattens on
//   Rows()); load lifecycle is synchronous (no async futures); only
//   KiCad/Legacy plugins dispatch (see resolve())
// local_only_reason: none
// replaced_by: none
// remove_when: none
pub(crate) struct SymbolLibraryManager {
    project_dir: PathBuf,
    #[cfg_attr(not(test), allow(dead_code))]
    global_table_path: Option<PathBuf>,
    global_rows: BTreeMap<String, LibraryTableRow>,
    project_rows: BTreeMap<String, LibraryTableRow>,
    rows: BTreeMap<String, LibraryTableRow>,
    row_order: Vec<String>,
    lib_data: AsyncLibData,
}

impl SymbolLibraryManager {
    pub(crate) fn load(schematic_path: &Path) -> Self {
        let global_path = user_settings_path().map(|path| path.join("sym-lib-table"));
        Self::load_with_global_table(schematic_path, global_path.as_deref())
    }

    // upstream: LIBRARY_MANAGER::LoadGlobalTables / LoadProjectTables / loadNestedTables
    // parity_status: partial
    // local_kind: upstream-native
    // divergence: a missing global table is treated as empty instead of being created from the
    //   default template
    // local_only_reason: none
    // replaced_by: none
    // remove_when: none
    pub(crate) fn load_with_global_table(
        schematic_path: &Path,
        global_table_path: Option<&Path>,
    ) -> Self {
        let project_dir = schematic_path
            .parent()
            .unwrap_or_else(|| Path::new("."))
            .to_path_buf();
        let (global_rows, project_rows, rows, row_order) = Self::load_scope_rows(
            &project_dir,
            global_table_path,
        );
        Self {
            project_dir,
            global_table_path: global_table_path.map(Path::to_path_buf),
            global_rows,
            project_rows,
            rows,
            row_order,
            lib_data: AsyncLibData::new(),
        }
    }

    // upstream: LIBRARY_MANAGER::loadTables() — replaces scope tables,
    //   clears m_rowCache, and (via GlobalTablesChanged/project reload)
    //   drops cached LIB_DATA so later loads re-enumerate
    // parity_status: partial
    // local_kind: upstream-native
    // divergence: reload is explicit (&mut self) instead of triggered by
    //   settings/project change notifications
    // local_only_reason: none
    // replaced_by: none
    // remove_when: none
    #[cfg_attr(not(test), allow(dead_code))]
    pub(crate) fn reload(&mut self) {
        // upstream: ProjectChanged() aborts async loads before replacing
        //   tables (workers hold row pointers that would dangle).
        self.lib_data.abort_load();
        let (global_rows, project_rows, rows, row_order) = Self::load_scope_rows(
            &self.project_dir,
            self.global_table_path.as_deref(),
        );
        self.global_rows = global_rows;
        self.project_rows = project_rows;
        self.rows = rows;
        self.row_order = row_order;
        self.lib_data.clear();
    }

    // upstream: LIBRARY_MANAGER_ADAPTER::AsyncLoad() over Rows(SYMBOL)
    // parity_status: partial
    // local_kind: upstream-native
    // divergence: capped 4-worker pool instead of the KiCad thread pool;
    //   dispatch-failed rows never enter the queue (upstream workersit
    //   loadIfNeeded them and skip on error — same observable absence)
    // local_only_reason: none
    // replaced_by: none
    // remove_when: none
    #[cfg_attr(not(test), allow(dead_code))]
    pub(crate) fn async_load(&self) {
        let mut work: Vec<(String, bool, PathBuf, String)> = Vec::new();
        for nickname in &self.row_order {
            let project_scope = self.project_rows.contains_key(nickname);
            let row = if project_scope {
                &self.project_rows[nickname]
            } else {
                &self.global_rows[nickname]
            };
            if !matches!(
                row.row_type.as_str(),
                "KiCad" | "Legacy" | "EAGLE" | "EasyEDA (JLCEDA) Std" | "EasyEDA (JLCEDA) Pro" | "Altium"
            ) {
                continue;
            }
            // upstream check(): skip when LOADED/LOADING in either map.
            if matches!(
                self.lib_data.status(nickname),
                Some(LibLoadStatus::Loaded | LibLoadStatus::Loading)
            ) {
                continue;
            }
            work.push((
                nickname.clone(),
                project_scope,
                self.candidate_path(row),
                row.row_type.clone(),
            ));
        }
        self.lib_data.async_load(work, symbol_probe);
    }

    // upstream: LIBRARY_MANAGER_ADAPTER::BlockUntilLoaded()
    pub(crate) fn block_until_loaded(&self) {
        self.lib_data.block_until_loaded();
    }

    // upstream: LIBRARY_MANAGER_ADAPTER::abortLoad()
    #[cfg_attr(not(test), allow(dead_code))]
    pub(crate) fn abort_load(&self) {
        self.lib_data.abort_load();
    }

    // upstream: LIBRARY_MANAGER_ADAPTER::AsyncLoadProgress()
    #[cfg_attr(not(test), allow(dead_code))]
    pub(crate) fn async_load_progress(&self) -> Option<f32> {
        self.lib_data.async_load_progress()
    }

    // upstream: LIBRARY_MANAGER_ADAPTER::GetLibraryStatus()
    #[cfg_attr(not(test), allow(dead_code))]
    pub(crate) fn library_status(&self, nickname: &str) -> Option<LibLoadStatus> {
        self.lib_data.status(nickname)
    }

    fn load_scope_rows(
        project_dir: &Path,
        global_table_path: Option<&Path>,
    ) -> (
        BTreeMap<String, LibraryTableRow>,
        BTreeMap<String, LibraryTableRow>,
        BTreeMap<String, LibraryTableRow>,
        Vec<String>,
    ) {
        let global = global_table_path.and_then(LibraryTable::load);
        let project = LibraryTable::load(&project_dir.join("sym-lib-table"));

        let mut child_tables: BTreeMap<String, LibraryTable> = BTreeMap::new();
        let mut pending = global
            .iter()
            .chain(project.iter())
            .flat_map(|table| table.rows.iter())
            .filter(|row| row.row_type == TABLE_TYPE_NAME)
            .map(|row| row.uri.clone())
            .collect::<Vec<_>>();

        while let Some(uri) = pending.pop() {
            if child_tables.contains_key(&uri) {
                continue;
            }
            let path = PathBuf::from(expand_env_var_substitutions(&uri, project_dir));
            let Some(child) = LibraryTable::load(&path) else {
                continue;
            };
            pending.extend(
                child
                    .rows
                    .iter()
                    .filter(|row| row.row_type == TABLE_TYPE_NAME)
                    .map(|row| row.uri.clone()),
            );
            child_tables.insert(uri, child);
        }

        // upstream: LIBRARY_MANAGER::Rows() flattening per scope, cached
        //   at load the way m_rowCache caches GetRow results (nested
        //   disabled/hidden tables skipped).
        fn process_table(
            table: &LibraryTable,
            child_tables: &BTreeMap<String, LibraryTable>,
            rows: &mut BTreeMap<String, LibraryTableRow>,
            row_order: &mut Vec<String>,
            depth: usize,
        ) {
            for row in &table.rows {
                if row.row_type == TABLE_TYPE_NAME {
                    let Some(child) = child_tables.get(&row.uri) else {
                        continue;
                    };
                    if row.disabled || row.hidden || depth > 16 {
                        continue;
                    }
                    process_table(child, child_tables, rows, row_order, depth + 1);
                } else {
                    if !rows.contains_key(row.nickname.as_str()) {
                        row_order.push(row.nickname.clone());
                    }
                    rows.insert(row.nickname.clone(), row.clone());
                }
            }
        }

        let mut global_rows: BTreeMap<String, LibraryTableRow> = BTreeMap::new();
        let mut global_order: Vec<String> = Vec::new();
        if let Some(table) = &global {
            process_table(table, &child_tables, &mut global_rows, &mut global_order, 0);
        }
        // upstream: LoadGlobalTables PCM auto-add/auto-remove on the
        //   global symbol table before project tables load.
        pcm_apply_global(
            "sym_lib_table",
            global_table_path,
            &mut global_rows,
            &mut global_order,
            project_dir,
            PcmKind::Symbol,
        );
        let mut project_rows: BTreeMap<String, LibraryTableRow> = BTreeMap::new();
        let mut project_order: Vec<String> = Vec::new();
        if let Some(table) = &project {
            process_table(table, &child_tables, &mut project_rows, &mut project_order, 0);
        }

        // Merged Rows(BOTH): global first-seen order, project rows replace
        //   same-nickname values keeping position, project-only appended.
        let mut rows = global_rows.clone();
        let mut row_order = global_order;
        for nickname in &project_order {
            if !rows.contains_key(nickname) {
                row_order.push(nickname.clone());
            }
            rows.insert(
                nickname.clone(),
                project_rows[nickname].clone(),
            );
        }

        (global_rows, project_rows, rows, row_order)
    }

    // upstream: LIBRARY_MANAGER::Rows( SYMBOL, BOTH, aIncludeInvalid = true )
    // parity_status: same
    // local_kind: upstream-native
    // divergence: none; global rows come first, a project row replaces a global row with the
    //   same nickname while keeping its first-seen position, and rows of disabled or hidden
    //   nested tables are skipped
    // local_only_reason: none
    // replaced_by: none
    // remove_when: none
    #[cfg_attr(not(test), allow(dead_code))]
    pub(crate) fn rows(&self) -> Vec<&LibraryTableRow> {
        self.row_order
            .iter()
            .map(|nickname| &self.rows[nickname])
            .collect()
    }

    // upstream: LIBRARY_MANAGER::GetRow (m_rowCache)
    // parity_status: same
    // local_kind: upstream-native
    // divergence: none; rows are flattened into the cache at load instead
    //   of per-scope cache entries rebuilt on table reload (ki2 tables are
    //   immutable per manager lifetime)
    // local_only_reason: none
    // replaced_by: none
    // remove_when: none
    pub(crate) fn get_row(&self, nickname: &str) -> Option<&LibraryTableRow> {
        self.rows.get(nickname)
    }

    // upstream: LIBRARY_MANAGER_ADAPTER::loadFromScope() for one scope:
    //   present LIB_DATA (plugin created) short-circuits; missing scope row
    //   falls through; createPlugin failure propagates as an error and
    //   inserts nothing. LoadOne then settles LOADED/LOAD_ERROR.
    // parity_status: partial
    // local_kind: upstream-native
    // divergence: synchronous probe instead of plugin EnumerateSymbolLib;
    //   LOADING settles immediately (no async futures)
    // local_only_reason: none
    // replaced_by: none
    // remove_when: none
    fn load_from_scope(
        &self,
        nickname: &str,
        project_scope: bool,
    ) -> Result<Option<LibLoadStatus>, ()> {
        let (scope_rows, cache) = if project_scope {
            (&self.project_rows, self.lib_data.cache(true))
        } else {
            (&self.global_rows, self.lib_data.cache(false))
        };
        let existing = cache.lock().unwrap().get(nickname).copied();
        match existing {
            Some(status @ (LibLoadStatus::Loaded | LibLoadStatus::LoadError)) => {
                return Ok(Some(status));
            }
            // upstream: LoadOne(LIB_DATA*) re-enumerates regardless of the
            //   current LOADING marker left by an aborted async load.
            Some(LibLoadStatus::Loading) => {}
            None => {
                let Some(row) = scope_rows.get(nickname) else {
                    return Ok(None);
                };
                if !matches!(
                    row.row_type.as_str(),
                    "KiCad" | "Legacy" | "EAGLE" | "EasyEDA (JLCEDA) Std" | "EasyEDA (JLCEDA) Pro" | "Altium"
                ) {
                    return Err(());
                }
                cache
                    .lock()
                    .unwrap()
                    .insert(nickname.to_string(), LibLoadStatus::Loading);
            }
        }
        let row = &scope_rows[nickname];
        let candidate = self.candidate_path(row);
        let status = if symbol_probe(&candidate, &row.row_type) {
            LibLoadStatus::Loaded
        } else {
            LibLoadStatus::LoadError
        };
        cache.lock().unwrap().insert(nickname.to_string(), status);
        Ok(Some(status))
    }

    // upstream: LIBRARY_MANAGER_ADAPTER::loadIfNeeded() — PROJECT scope
    //   first; a present entry or an error short-circuits, only a missing
    //   project row falls through to GLOBAL.
    // parity_status: partial
    // local_kind: upstream-native
    // divergence: none beyond load_from_scope
    // local_only_reason: none
    // replaced_by: none
    // remove_when: none
    fn load_if_needed(&self, nickname: &str) -> Option<LibLoadStatus> {
        match self.load_from_scope(nickname, true) {
            Ok(Some(status)) => Some(status),
            Ok(None) => self.load_from_scope(nickname, false).ok().flatten(),
            Err(()) => None,
        }
    }

    // upstream: LIBRARY_MANAGER_ADAPTER::fetchIfLoaded() — project map
    //   consulted first; a present-but-not-LOADED project entry returns
    //   empty immediately without consulting the global map (a failed
    //   project library shadows a good global one).
    // parity_status: partial
    // local_kind: upstream-native
    // divergence: none
    // local_only_reason: none
    // replaced_by: none
    // remove_when: none
    fn fetch_if_loaded(&self, nickname: &str) -> bool {
        if let Some(status) = self.lib_data.project.lock().unwrap().get(nickname) {
            return *status == LibLoadStatus::Loaded;
        }
        self.lib_data
            .global
            .lock()
            .unwrap()
            .get(nickname)
            .is_some_and(|status| *status == LibLoadStatus::Loaded)
    }

    fn candidate_path(&self, row: &LibraryTableRow) -> PathBuf {
        let candidate =
            PathBuf::from(expand_env_var_substitutions(&row.uri, &self.project_dir));
        if candidate.is_absolute() {
            candidate
        } else {
            self.project_dir.join(candidate)
        }
    }

    // upstream: LIBRARY_MANAGER::GetFullURI
    // parity_status: same
    // local_kind: upstream-native
    // divergence: none beyond `expand_env_var_substitutions`
    // local_only_reason: none
    // replaced_by: none
    // remove_when: none
    pub(crate) fn get_full_uri(&self, nickname: &str, substituted: bool) -> Option<String> {
        let row = self.get_row(nickname)?;

        Some(if substituted {
            expand_env_var_substitutions(&row.uri, &self.project_dir)
        } else {
            row.uri.clone()
        })
    }

    // upstream: the GetRow / Disabled / IsLibraryLoaded branches of
    //   ERC_TESTER::TestLibSymbolIssues over SYMBOL_LIBRARY_ADAPTER:
    //   LoadOne (createPlugin by exact row-type spelling +
    //   EnumerateSymbolLib; IO_ERROR -> LOAD_ERROR -> fetchIfLoaded empty)
    // parity_status: partial
    // local_kind: upstream-native
    // divergence: only KiCad/Legacy plugins are implemented (other known
    //   SCH_IO_MGR type spellings report Missing instead of dispatching,
    //   carrying the substituted row URI like GetFullURI(SYMBOL, name, true));
    //   the enumerate probe checks file presence + format header only, so
    //   deeper corrupt content still counts as loaded here (the symbol
    //   load itself, downstream, keeps the not-found branch)
    // local_only_reason: none
    // replaced_by: none
    // remove_when: none
    pub(crate) fn resolve(&self, nickname: &str) -> SymbolLibraryLocation {
        // upstream branch 1: !GetRow || row->Disabled() — checked before
        //   any plugin dispatch or load attempt.
        let Some(row) = self.get_row(nickname).filter(|row| !row.disabled) else {
            return SymbolLibraryLocation::Unconfigured;
        };
        let candidate = self.candidate_path(row);

        // upstream: LoadOne-on-first-use (CLI lazy load) settles a cached
        //   LIB_DATA status; createPlugin dispatch failures insert nothing.
        //   IsLibraryLoaded then reads the cached status only — later
        //   resolves do not re-probe the filesystem.
        let _ = self.load_if_needed(nickname);
        if self.fetch_if_loaded(nickname) {
            SymbolLibraryLocation::Available(candidate)
        } else {
            // upstream: ERC_TESTER::TestLibSymbolIssues prints
            //   GetFullURI(SYMBOL, libName, true) — substituted but not
            //   absolutized, so a relative row URI stays relative
            SymbolLibraryLocation::Missing(expand_env_var_substitutions(
                &row.uri,
                &self.project_dir,
            ))
        }
    }
}

// upstream: SCH_IO plugin EnumerateSymbolLib() (LoadOne,
//   bestEfforts=false): the whole file is parsed and any malformed symbol
//   body throws IO_ERROR -> LOAD_ERROR.
// parity_status: partial
// local_kind: upstream-native
// divergence: KiCad probing is a byte-wise structural scan (root head +
//   paren balance outside quotes) instead of upstream's full per-symbol
//   parse — deep semantic corruption inside a symbol body still counts
//   as opened; Legacy probing is header + DEF/ENDDEF balance only
// local_only_reason: none
// replaced_by: none
// remove_when: none
fn symbol_library_file_opens(path: &Path, row_type: &str) -> bool {
    match row_type {
        // upstream: SCH_IO_EAGLE plugin dispatch (exact "EAGLE" spelling);
        //   enumerate = ensureLoadedLibrary XML conversion
        "EAGLE" => crate::parser::eagle_symbol_library_opens(path),
        // upstream: SCH_IO_EASYEDA plugin dispatch (exact
        //   "EasyEDA (JLCEDA) Std" spelling); enumerate =
        //   FindSchFileInStream JSON docType recognition
        "EasyEDA (JLCEDA) Std" => crate::parser::easyeda_symbol_library_opens(path),
        // upstream: SCH_IO_EASYEDAPRO plugin dispatch (exact
        //   "EasyEDA (JLCEDA) Pro" spelling); enumerate = .esym ATTR
        //   scan or project "symbols" map titles
        "EasyEDA (JLCEDA) Pro" => crate::parser::easyeda_pro_symbol_library_opens(path),
        // upstream: SCH_IO_ALTIUM plugin dispatch (exact "Altium"
        //   spelling); enumerate = ensureLoadedLibrary CFB conversion
        "Altium" => crate::parser::altium_symbol_library_opens(path),
        "Legacy" => {
            let Ok(raw) = std::fs::read_to_string(path) else {
                return false;
            };
            let trimmed = raw.trim_start();
            if !(trimmed.starts_with("EESchema-LIBRARY") || raw.contains("\nDEF ")) {
                return false;
            }
            let defs = raw
                .lines()
                .filter(|line| line.starts_with("DEF "))
                .count();
            let ends = raw
                .lines()
                .filter(|line| line.trim() == "ENDDEF")
                .count();
            defs == ends
        }
        _ => {
            // Fast structural scan instead of full lex/parse: stock
            //   libraries run to megabytes and AsyncLoad probes every row;
            //   a byte-wise balance check keeps the corrupt-body branch
            //   (unbalanced/garbage files fail) at native-enumerate cost.
            let Ok(bytes) = std::fs::read(path) else {
                return false;
            };
            let text = String::from_utf8_lossy(&bytes);
            let trimmed = text.trim_start();
            let Some(rest) = trimmed.strip_prefix('(') else {
                return false;
            };
            let head_end = rest
                .find(|c: char| c.is_whitespace() || c == '(' || c == ')')
                .unwrap_or(rest.len());
            if &rest[..head_end] != "kicad_symbol_lib" {
                return false;
            }
            let mut depth: i32 = 0;
            let mut in_quote = false;
            let mut escaped = false;
            for byte in bytes.iter() {
                if in_quote {
                    if escaped {
                        escaped = false;
                    } else if *byte == b'\\' {
                        escaped = true;
                    } else if *byte == b'"' {
                        in_quote = false;
                    }
                    continue;
                }
                match byte {
                    b'"' => in_quote = true,
                    b'(' => depth += 1,
                    b')' => {
                        depth -= 1;
                        if depth < 0 {
                            return false;
                        }
                    }
                    _ => {}
                }
            }
            depth == 0 && !in_quote
        }
    }
}

// upstream: PCB_IO_KICAD_SEXPR::FootprintEnumerate() validateCache —
//   every *.kicad_mod file in the library directory is parsed with the
//   token-level PCB_IO_KICAD_SEXPR_PARSER grammar; any malformed file
//   records an error and (bestEfforts=false) throws -> LOAD_ERROR.
// parity_status: partial
// local_kind: upstream-native
// divergence: validation is token-level (item heads, argument counts and
//   numeric shapes per upstream ParseFootprint/parsePCB_SHAPE/parsePAD/
//   parsePCB_TEXT) without building footprint objects; zone/group/table/
//   image/barcode/dimension subtrees are validated structurally only
//   (atom-headed lists) instead of their full dedicated parsers
// local_only_reason: none
// replaced_by: none
// remove_when: none
fn footprint_library_opens(library_path: &Path) -> bool {
    let Ok(entries) = std::fs::read_dir(library_path) else {
        return false;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if !path.extension().is_some_and(|ext| ext == "kicad_mod") {
            continue;
        }
        let Ok(raw) = std::fs::read_to_string(&path) else {
            return false;
        };
        if !footprint_file_valid(&raw) {
            return false;
        }
    }
    true
}

fn fp_atom(token: Option<&Token>) -> Option<&str> {
    atom(token)
}

fn fp_is_number(token: &Token) -> bool {
    fp_atom(Some(token)).is_some_and(|value| value.parse::<f64>().is_ok())
}

/// Collect child lists of `tokens`; returns None on bare non-list tokens.
fn fp_children<'a>(tokens: &'a [Token]) -> Option<Vec<&'a [Token]>> {
    let mut remaining = tokens;
    let mut children = Vec::new();
    while let Some(child) = take_list(&mut remaining) {
        children.push(child);
    }
    if remaining.is_empty() {
        Some(children)
    } else {
        None
    }
}

/// `(head <n numeric atoms>)` with exactly `counts` allowed arities.
fn fp_numeric_args(list: &[Token], counts: &[usize]) -> bool {
    counts.contains(&(list.len() - 1)) && list[1..].iter().all(fp_is_number)
}

/// `(head <one atom>)`.
fn fp_single_atom(list: &[Token]) -> bool {
    list.len() == 2 && fp_atom(list.get(1)).is_some()
}

/// `(head <one numeric atom>)`.
fn fp_single_number(list: &[Token]) -> bool {
    list.len() == 2 && list.get(1).is_some_and(fp_is_number)
}

fn fp_validate_effects(list: &[Token]) -> bool {
    let Some(children) = fp_children(&list[1..]) else {
        return false;
    };
    children.iter().all(|child| match fp_atom(child.first()) {
        Some("font") => fp_children(&child[1..]).is_some_and(|parts| {
            parts.iter().all(|part| match fp_atom(part.first()) {
                Some("size") => fp_numeric_args(part, &[2]),
                Some("thickness") => fp_single_number(part),
                Some("bold") | Some("italic") => {
                    part.len() == 1 || (part.len() == 2 && fp_atom(part.get(1)).is_some())
                }
                _ => false,
            })
        }),
        Some("justify") => child[1..].iter().all(|t| fp_atom(Some(t)).is_some()),
        _ => false,
    })
}

fn fp_validate_stroke(list: &[Token]) -> bool {
    let Some(children) = fp_children(&list[1..]) else {
        return false;
    };
    children.iter().all(|child| match fp_atom(child.first()) {
        Some("width") => fp_single_number(child),
        Some("type") => fp_single_atom(child),
        _ => false,
    })
}

// upstream: outline point lists — (xy <n> <n>) points and
//   (arc (start ..)(mid ..)(end ..)) segments
fn fp_validate_pts(list: &[Token]) -> bool {
    fp_children(&list[1..]).is_some_and(|points| {
        !points.is_empty()
            && points.iter().all(|pt| match fp_atom(pt.first()) {
                Some("xy") => fp_numeric_args(pt, &[2]),
                Some("arc") => fp_validate_shape(pt, "fp_arc"),
                _ => false,
            })
    })
}

fn fp_validate_shape(list: &[Token], kind: &str) -> bool {
    let Some(children) = fp_children(&list[1..]) else {
        return false;
    };
    let coordinate_heads: &[&str] = match kind {
        "fp_line" | "fp_rect" => &["start", "end"],
        "fp_circle" => &["center", "end"],
        "fp_arc" => &["start", "mid", "end"],
        "fp_curve" => &["start", "control1", "control2", "end"],
        _ => &[],
    };
    children.iter().all(|child| match fp_atom(child.first()) {
        Some(head) if coordinate_heads.contains(&head) => fp_numeric_args(child, &[2]),
        Some("pts") => fp_validate_pts(child),
        Some("stroke") => fp_validate_stroke(child),
        Some("width") => fp_single_number(child),
        Some("layer") => fp_single_atom(child),
        Some("fill") => fp_single_atom(child),
        Some("uuid") => fp_single_atom(child),
        _ => false,
    })
}

fn fp_validate_text(list: &[Token], text_box: bool) -> bool {
    // (fp_text <type> "<text>" (at x y [angle]) (layer ...) [(effects ...)] ...)
    if list.len() < 3 || fp_atom(list.get(1)).is_none() || fp_atom(list.get(2)).is_none() {
        return false;
    }
    let Some(children) = fp_children(&list[3..]) else {
        return false;
    };
    children.iter().all(|child| match fp_atom(child.first()) {
        Some("at") => fp_numeric_args(child, &[2, 3]),
        Some("size") if text_box => fp_numeric_args(child, &[2]),
        Some("layer") => fp_single_atom(child),
        Some("effects") => fp_validate_effects(child),
        Some("hide") | Some("show_name") | Some("unlocked") => fp_single_atom(child),
        Some("uuid") => fp_single_atom(child),
        Some("stroke") => fp_validate_stroke(child),
        Some("fill") => fp_single_atom(child),
        Some("justify") => child[1..].iter().all(|t| fp_atom(Some(t)).is_some()),
        Some("margins") => fp_numeric_args(child, &[4]),
        _ => false,
    })
}

// upstream: PCB_IO_KICAD_SEXPR_PARSER::parsePCB_TEXTBOX() — modern form
//   (fp_text_box "<text>" (start ..)(end ..)(margins ..)(layer ..)
//    (effects ..)(border ..)(stroke ..)(fill ..)...)
fn fp_validate_text_box(list: &[Token]) -> bool {
    if list.len() < 2 || fp_atom(list.get(1)).is_none() {
        return false;
    }
    let Some(children) = fp_children(&list[2..]) else {
        return false;
    };
    children.iter().all(|child| match fp_atom(child.first()) {
        Some("start") | Some("end") => fp_numeric_args(child, &[2]),
        Some("margins") => fp_numeric_args(child, &[1, 2, 4]),
        Some("layer") | Some("uuid") | Some("border") | Some("fill") => {
            fp_single_atom(child)
        }
        Some("effects") => fp_validate_effects(child),
        Some("stroke") => fp_validate_stroke(child),
        Some("hide") | Some("show_name") | Some("unlocked") | Some("knockout") => {
            fp_single_atom(child)
        }
        Some("justify") => child[1..].iter().all(|t| fp_atom(Some(t)).is_some()),
        _ => false,
    })
}

fn fp_validate_pad(list: &[Token]) -> bool {
    // (pad "<name>" <type> <shape> ...children)
    if list.len() < 4
        || fp_atom(list.get(1)).is_none()
        || fp_atom(list.get(2)).is_none()
        || fp_atom(list.get(3)).is_none()
    {
        return false;
    }
    let Some(children) = fp_children(&list[4..]) else {
        return false;
    };
    children.iter().all(|child| match fp_atom(child.first()) {
        Some("at") => fp_numeric_args(child, &[2, 3]),
        Some("size") => fp_numeric_args(child, &[2]),
        Some("drill") => {
            // (drill <d> [<d>] [(offset <x> <y>)]) or (drill oval <rx> <ry> [...])
            let mut rest = &child[1..];
            if fp_atom(rest.first()) == Some("oval") {
                if rest.len() < 3 {
                    return false;
                }
                rest = &rest[3..];
            } else {
                let numeric = rest.iter().take_while(|t| fp_is_number(t)).count();
                if numeric > 2 {
                    return false;
                }
                rest = &rest[numeric..];
            }
            rest.is_empty()
                || (matches!(take_list(&mut rest), Some(offset) if fp_atom(offset.first()) == Some("offset") && fp_numeric_args(offset, &[2]))
                    && rest.is_empty())
        }
        Some("layers") => {
            !child[1..].is_empty() && child[1..].iter().all(|t| fp_atom(Some(t)).is_some())
        }
        Some("remove_unused_layers") | Some("keep_end_layers") | Some("uuid")
        | Some("zone_connect") => fp_single_atom(child),
        Some("rect_delta") => fp_numeric_args(child, &[2]),
        Some("clearance") | Some("solder_mask_margin") | Some("solder_paste_margin") => {
            fp_single_atom(child) || fp_single_number(child)
        }
        Some("roundrect_rratio")
        | Some("chamfered_rect_ratio")
        | Some("chamfer_ratio")
        | Some("die_length")
        | Some("solder_paste_margin_ratio")
        | Some("thermal_gap")
        | Some("thermal_bridge_gap")
        | Some("thermal_bridge_width")
        | Some("thermal_bridge_angle") => fp_single_number(child),
        Some("chamfer") => child[1..].iter().all(|t| fp_atom(Some(t)).is_some()),
        Some("property") => fp_single_atom(child),
        Some("net") | Some("pinfunction") | Some("pinpaste") => {
            child[1..].iter().all(|t| fp_atom(Some(t)).is_some())
        }
        // upstream: custom-pad (options (clearance outline) (anchor rect))
        //   and (primitives (gr_poly ...)) subtrees.
        Some("options") => fp_children(&child[1..]).is_some_and(|parts| {
            parts.iter().all(|part| fp_single_atom(part))
        }),
        Some("primitives") => fp_validate_structural(child),
        _ => false,
    })
}

fn fp_validate_property(list: &[Token]) -> bool {
    if list.len() < 3
        || fp_atom(list.get(1)).is_none()
        || fp_atom(list.get(2)).is_none()
    {
        return false;
    }
    let Some(children) = fp_children(&list[3..]) else {
        return false;
    };
    children.iter().all(|child| match fp_atom(child.first()) {
        Some("at") => fp_numeric_args(child, &[2, 3]),
        Some("layer") => fp_single_atom(child),
        Some("effects") => fp_validate_effects(child),
        Some("hide") | Some("show_name") | Some("uuid") | Some("unlocked") => {
            fp_single_atom(child)
        }
        _ => false,
    })
}

fn fp_validate_model(list: &[Token]) -> bool {
    if list.len() < 2 || fp_atom(list.get(1)).is_none() {
        return false;
    }
    let Some(children) = fp_children(&list[2..]) else {
        return false;
    };
    children.iter().all(|child| match fp_atom(child.first()) {
        Some("hide") => fp_single_atom(child),
        Some("offset" | "scale" | "rotate") => {
            fp_children(&child[1..]).is_some_and(|xyz| {
                xyz.len() == 1
                    && fp_atom(xyz[0].first()) == Some("xyz")
                    && fp_numeric_args(xyz[0], &[3])
            })
        }
        _ => false,
    })
}

/// Structural validation for zone/group/table/image/barcode/dimension:
/// nested lists must have atom heads; bare atoms are tolerated.
fn fp_validate_structural(list: &[Token]) -> bool {
    fn walk(tokens: &[Token]) -> bool {
        let mut remaining = tokens;
        loop {
            if remaining.is_empty() {
                return true;
            }
            if let Some(child) = take_list(&mut remaining) {
                if child.first().and_then(|t| atom(Some(t))).is_none() {
                    // Nested bare list without head: still walk contents.
                    if !walk(child) {
                        return false;
                    }
                } else if !walk(&child[1..]) {
                    return false;
                }
            } else {
                // Bare atom token.
                remaining = &remaining[1..];
            }
        }
    }
    walk(&list[1..])
}

// upstream: parseZONE() T_filled_polygon —
//   (filled_polygon [(layer "...")] [(island [yes|no])] (pts ...))
// parity_status: partial
// local_kind: upstream-native
// divergence: none for the token shapes above (island's optional bool is
//   a single atom when present)
// local_only_reason: none
// replaced_by: none
// remove_when: none
fn fp_validate_filled_polygon(list: &[Token]) -> bool {
    let Some(children) = fp_children(&list[1..]) else {
        return false;
    };
    let mut index = 0;
    if children.first().is_some_and(|c| fp_atom(c.first()) == Some("layer")) {
        if !fp_single_atom(children[0]) {
            return false;
        }
        index += 1;
    }
    if children.get(index).is_some_and(|c| fp_atom(c.first()) == Some("island")) {
        let island = children[index];
        if island.len() > 2
            || (island.len() == 2 && fp_atom(island.get(1)).is_none())
        {
            return false;
        }
        index += 1;
    }
    children.len() == index + 1
        && fp_atom(children[index].first()) == Some("pts")
        && fp_validate_pts(children[index])
}

// upstream: parseZONE() T_fill_segments (legacy) —
//   (fill_segments (pts (xy..) (xy..))+)
// parity_status: partial
// local_kind: upstream-native
// divergence: none
// local_only_reason: none
// replaced_by: none
// remove_when: none
fn fp_validate_fill_segments(list: &[Token]) -> bool {
    let Some(children) = fp_children(&list[1..]) else {
        return false;
    };
    !children.is_empty()
        && children.iter().all(|child| {
            fp_atom(child.first()) == Some("pts")
                && fp_children(&child[1..]).is_some_and(|points| {
                    points.len() == 2
                        && points.iter().all(|pt| {
                            fp_atom(pt.first()) == Some("xy") && fp_numeric_args(pt, &[2])
                        })
                })
        })
}

// upstream: PCB_IO_KICAD_SEXPR_PARSER::parseZONE() token grammar
// parity_status: partial
// local_kind: upstream-native
// divergence: fill sublists beyond the parsed heads are validated
//   structurally; polygon/filled_polygon point lists use the shared
//   (pts (xy..)...) shape validator
// local_only_reason: none
// replaced_by: none
// remove_when: none
fn fp_validate_zone(list: &[Token]) -> bool {
    let Some(children) = fp_children(&list[1..]) else {
        return false;
    };
    children.iter().all(|child| match fp_atom(child.first()) {
        Some("net") => fp_single_number(child),
        Some("net_name" | "layer" | "tstamp" | "uuid" | "name") => fp_single_atom(child),
        Some("layers") => {
            !child[1..].is_empty() && child[1..].iter().all(|t| fp_atom(Some(t)).is_some())
        }
        Some("property") => fp_validate_property(child),
        Some("hatch") => {
            child.len() >= 2
                && matches!(fp_atom(child.get(1)), Some("none" | "edge" | "full"))
                && child[2..].iter().all(fp_is_number)
        }
        Some("priority" | "min_thickness") => fp_single_number(child),
        Some("filled_areas_thickness") => fp_single_atom(child) || fp_single_number(child),
        Some("connect_pads") => {
            // (connect_pads yes|no|thru_hole_only) or (connect_pads (clearance <n>))
            let has_list = child[1..].iter().any(|t| matches!(t.kind, TokKind::Left));
            if has_list {
                fp_children(&child[1..]).is_some_and(|subs| {
                    subs.len() == 1
                        && fp_atom(subs[0].first()) == Some("clearance")
                        && fp_single_number(subs[0])
                })
            } else {
                child[1..].iter().all(|t| {
                    fp_atom(Some(t))
                        .is_some_and(|a| matches!(a, "yes" | "no" | "thru_hole_only"))
                })
            }
        }
        Some("fill") => fp_children(&child[1..]).is_some_and(|parts| {
            parts.iter().all(|part| match fp_atom(part.first()) {
                Some("mode") => fp_single_atom(part),
                Some(
                    "arc_segments" | "thermal_gap" | "thermal_bridge_width"
                    | "hatch_thickness" | "hatch_gap" | "hatch_orientation"
                    | "hatch_smoothing_level" | "hatch_smoothing_value"
                    | "hatch_min_hole_area" | "island_area_min",
                ) => fp_single_number(part),
                Some("hatch_border_algorithm") => fp_single_atom(part),
                Some("smoothing") => part[1..].iter().all(|t| fp_atom(Some(t)).is_some()),
                Some("island_removal_mode") => fp_single_atom(part),
                Some("radius") => fp_single_number(part),
                Some("hatch" | "segment" | "polygon") => fp_validate_structural(part),
                _ => false,
            })
        }),
        Some("placement") => fp_children(&child[1..]).is_some_and(|parts| {
            parts.iter().all(|part| match fp_atom(part.first()) {
                Some("sheetname" | "component_class" | "group") => fp_single_atom(part),
                Some("enabled") => fp_single_atom(part),
                _ => false,
            })
        }),
        Some("keepout") => fp_children(&child[1..]).is_some_and(|parts| {
            !parts.is_empty()
                && parts.iter().all(|part| {
                    matches!(
                        fp_atom(part.first()),
                        Some("tracks" | "vias" | "copperpour" | "pads" | "footprints")
                    ) && fp_single_atom(part)
                })
        }),
        Some("polygon") => fp_children(&child[1..]).is_some_and(|parts| {
            parts.len() == 1
                && fp_atom(parts[0].first()) == Some("pts")
                && fp_validate_pts(parts[0])
        }),
        Some("filled_polygon") => fp_validate_filled_polygon(child),
        Some("fill_segments") => fp_validate_fill_segments(child),
        _ => false,
    })
}

// upstream: PCB_IO_KICAD_SEXPR_PARSER::parseGROUP() — (group ["name"]
//   (locked|uuid|lib_id|members (item...))...); members validate as
//   footprint children recursively
// parity_status: partial
// local_kind: upstream-native
// divergence: none beyond fp_validate_footprint_child coverage
// local_only_reason: none
// replaced_by: none
// remove_when: none
fn fp_validate_group(list: &[Token]) -> bool {
    let mut rest = &list[1..];
    // Optional quoted group name as first token.
    if let Some(first) = rest.first() {
        if fp_atom(Some(first)).is_some() && !matches!(first.kind, TokKind::Left) {
            rest = &rest[1..];
        }
    }
    let Some(children) = fp_children(rest) else {
        return false;
    };
    children.iter().all(|child| match fp_atom(child.first()) {
        Some("locked" | "uuid" | "id") => fp_single_atom(child),
        Some("lib_id") => {
            !child[1..].is_empty() && child[1..].iter().all(|t| fp_atom(Some(t)).is_some())
        }
        // upstream: parseGROUP_members() reads member KIID strings; board
        //   files may also nest item lists — accept atoms and/or items.
        Some("members") => {
            let mut remaining = &child[1..];
            let mut ok = true;
            while !remaining.is_empty() {
                if let Some(member) = take_list(&mut remaining) {
                    if !fp_validate_footprint_child(member) {
                        ok = false;
                        break;
                    }
                } else if fp_atom(remaining.first()).is_none() {
                    ok = false;
                    break;
                } else {
                    remaining = &remaining[1..];
                }
            }
            ok
        }
        _ => false,
    })
}

// upstream: PCB_IO_KICAD_SEXPR_PARSER::parsePCB_TABLE() +
//   parsePCB_TABLECELL()
// parity_status: partial
// local_kind: upstream-native
// divergence: cell border/separators subtrees are structural-only
// local_only_reason: none
// replaced_by: none
// remove_when: none
fn fp_validate_table(list: &[Token]) -> bool {
    let Some(children) = fp_children(&list[1..]) else {
        return false;
    };
    children.iter().all(|child| match fp_atom(child.first()) {
        Some("column_count") => fp_single_number(child),
        Some("uuid" | "locked" | "layer") => fp_single_atom(child),
        Some("angle") => fp_single_number(child),
        Some("column_widths" | "row_heights") => {
            child[1..].iter().all(fp_is_number)
        }
        Some("cells") => fp_children(&child[1..]).is_some_and(|cells| {
            cells.iter().all(|cell| {
                fp_atom(cell.first()) == Some("table_cell")
                    && cell.len() >= 2
                    && fp_atom(cell.get(1)).is_some()
                    && fp_children(&cell[2..]).is_some_and(|parts| {
                        parts.iter().all(|part| match fp_atom(part.first()) {
                            Some("locked" | "uuid") => fp_single_atom(part),
                            Some("start" | "end") => fp_numeric_args(part, &[2]),
                            Some("pts") => fp_validate_structural(part),
                            Some("angle") => fp_single_number(part),
                            Some("stroke" | "border" | "margins") => {
                                fp_validate_structural(part)
                            }
                            _ => false,
                        })
                    })
            })
        }),
        Some("border" | "separators") => fp_validate_structural(child),
        _ => false,
    })
}

// upstream: PCB_IO_KICAD_SEXPR_PARSER::parsePCB_REFERENCE_IMAGE()
// parity_status: partial
// local_kind: upstream-native
// divergence: (data ...) base64 payload is token-checked only (image
//   decode unported, as in the footprint enumerate probe)
// local_only_reason: none
// replaced_by: none
// remove_when: none
fn fp_validate_image(list: &[Token]) -> bool {
    let Some(children) = fp_children(&list[1..]) else {
        return false;
    };
    children.iter().all(|child| match fp_atom(child.first()) {
        Some("at") => fp_numeric_args(child, &[2, 3]),
        Some("layer" | "locked" | "uuid") => fp_single_atom(child),
        Some("scale") => fp_single_number(child),
        Some("data") => {
            // Bare symbol tokens until the closing paren (handled by
            // fp_children seeing only nested lists; raw check here):
            child[1..].iter().all(|t| fp_atom(Some(t)).is_some())
        }
        _ => false,
    })
}

// upstream: PCB_IO_KICAD_SEXPR_PARSER::parsePCB_BARCODE()
// parity_status: partial
// local_kind: upstream-native
// divergence: (type ...) and (ecc_level ...) token values are accepted
//   as single atoms without upstream's value-set checks
// local_only_reason: none
// replaced_by: none
// remove_when: none
fn fp_validate_barcode(list: &[Token]) -> bool {
    let Some(children) = fp_children(&list[1..]) else {
        return false;
    };
    children.iter().all(|child| match fp_atom(child.first()) {
        Some("at") => fp_numeric_args(child, &[2, 3]),
        Some("layer" | "text" | "type" | "ecc_level" | "locked" | "hide" | "knockout" | "tstamp" | "uuid") => {
            fp_single_atom(child)
        }
        Some("size") => fp_numeric_args(child, &[1, 2]),
        Some("text_height") => fp_single_number(child),
        Some("margins") => fp_numeric_args(child, &[1, 2, 4]),
        _ => false,
    })
}

// upstream: PCB_IO_KICAD_SEXPR_PARSER::parseDIMENSION() —
//   (dimension (type aligned|orthogonal|leader|center|radial) ...)
// parity_status: partial
// local_kind: upstream-native
// divergence: dimension-specific children beyond type/layer/tstamp/uuid/
//   gr_text/pts are accepted structurally (upstream dedicated parsers
//   per dimension flavor unported)
// local_only_reason: none
// replaced_by: none
// remove_when: none
fn fp_validate_dimension(list: &[Token]) -> bool {
    let Some(children) = fp_children(&list[1..]) else {
        return false;
    };
    let Some((type_child, rest)) = children.split_first() else {
        return false;
    };
    if fp_atom(type_child.first()) != Some("type")
        || !matches!(
            fp_atom(type_child.get(1)),
            Some("aligned" | "orthogonal" | "leader" | "center" | "radial")
        )
        || type_child.len() != 2
    {
        return false;
    }
    rest.iter().all(|child| match fp_atom(child.first()) {
        Some("layer" | "tstamp" | "uuid") => fp_single_atom(child),
        Some("gr_text") => {
            // (gr_text "<text>" (at..)(layer..)(effects..)...)
            child.len() >= 2
                && fp_atom(child.get(1)).is_some()
                && fp_children(&child[2..]).is_some_and(|parts| {
                    parts.iter().all(|part| match fp_atom(part.first()) {
                        Some("at") => fp_numeric_args(part, &[2, 3]),
                        Some("layer" | "hide" | "show_name" | "unlocked" | "uuid") => {
                            fp_single_atom(part)
                        }
                        Some("effects") => fp_validate_effects(part),
                        Some("justify") => {
                            part[1..].iter().all(|t| fp_atom(Some(t)).is_some())
                        }
                        _ => false,
                    })
                })
        }
        Some("pts") => fp_validate_pts(child),
        Some("height" | "leader_length" | "orientation") => fp_single_number(child),
        Some("format") => fp_children(&child[1..]).is_some_and(|parts| {
            parts.iter().all(|part| match fp_atom(part.first()) {
                Some("prefix" | "suffix" | "override_value" | "suppress_zeroes") => {
                    fp_single_atom(part)
                }
                Some("units" | "units_format" | "precision") => fp_single_number(part),
                _ => false,
            })
        }),
        Some("style") => fp_children(&child[1..]).is_some_and(|parts| {
            parts.iter().all(|part| match fp_atom(part.first()) {
                Some("thickness" | "arrow_length" | "extension_height" | "extension_offset") => {
                    fp_single_number(part)
                }
                Some("arrow_direction") => {
                    fp_single_atom(part)
                        && matches!(fp_atom(part.get(1)), Some("inward" | "outward"))
                }
                Some("text_position_mode" | "text_frame") => fp_single_number(part),
                Some("keep_text_aligned") => fp_single_atom(part),
                _ => false,
            })
        }),
        Some("feature1" | "feature2") => fp_children(&child[1..]).is_some_and(|parts| {
            parts.len() == 1
                && fp_atom(parts[0].first()) == Some("pts")
                && fp_validate_pts(parts[0])
        }),
        Some("crossbar" | "arrow1a" | "arrow1b" | "arrow2a" | "arrow2b") => {
            fp_children(&child[1..]).is_some_and(|parts| {
                parts.len() == 1
                    && fp_atom(parts[0].first()) == Some("pts")
                    && fp_children(&parts[0][1..]).is_some_and(|points| {
                        points.len() == 2
                            && points.iter().all(|pt| {
                                fp_atom(pt.first()) == Some("xy")
                                    && fp_numeric_args(pt, &[2])
                            })
                    })
            })
        }
        Some("locked") => fp_single_atom(child),
        _ => false,
    })
}

// upstream: PCB_IO_KICAD_SEXPR_PARSER::parsePCB_POINT()
// parity_status: same
// local_kind: upstream-native
// divergence: none
// local_only_reason: none
// replaced_by: none
// remove_when: none
fn fp_validate_point(list: &[Token]) -> bool {
    let Some(children) = fp_children(&list[1..]) else {
        return false;
    };
    children.iter().all(|child| match fp_atom(child.first()) {
        Some("at") => fp_numeric_args(child, &[2, 3]),
        Some("size") => fp_single_number(child),
        Some("layer" | "uuid") => fp_single_atom(child),
        _ => false,
    })
}

fn fp_validate_footprint_child(child: &[Token]) -> bool {
    match fp_atom(child.first()) {
        Some("version") => fp_single_number(child),
        Some("generator" | "generator_version" | "layer" | "descr" | "tags" | "tstamp" | "uuid" | "tedit") => {
            fp_single_atom(child)
        }
        Some("property") => fp_validate_property(child),
        Some("attr") => {
            !child[1..].is_empty() && child[1..].iter().all(|t| fp_atom(Some(t)).is_some())
        }
        Some("duplicate_pad_numbers_are_jumpers") => fp_single_atom(child),
        Some("embedded_fonts") => fp_single_atom(child),
        Some("embedded_files") => fp_validate_structural(child),
        Some(
            "autoplace_cost90" | "autoplace_cost180" | "solder_mask_margin"
            | "solder_paste_margin" | "solder_paste_margin_ratio" | "solder_paste_ratio"
            | "clearance" | "zone_connect" | "thermal_width" | "thermal_gap",
        ) => fp_single_atom(child) || fp_single_number(child),
        Some("private_layers") => {
            child[1..].iter().all(|t| fp_atom(Some(t)).is_some())
        }
        Some("jumper_pad_groups") => fp_children(&child[1..]).is_some(),
        Some("net_tie_pad_groups") => {
            !child[1..].is_empty() && child[1..].iter().all(|t| fp_atom(Some(t)).is_some())
        }
        Some(
            kind @ ("fp_line" | "fp_rect" | "fp_circle" | "fp_arc" | "fp_curve"
            | "fp_poly"),
        ) => fp_validate_shape(child, kind),
        Some("fp_text") => fp_validate_text(child, false),
        Some("fp_text_box") => fp_validate_text_box(child),
        Some("pad") => fp_validate_pad(child),
        Some("model") => fp_validate_model(child),
        Some("zone") => fp_validate_zone(child),
        Some("group") => fp_validate_group(child),
        Some("table") => fp_validate_table(child),
        Some("image") => fp_validate_image(child),
        Some("barcode") => fp_validate_barcode(child),
        Some("dimension") => fp_validate_dimension(child),
        Some("point") => fp_validate_point(child),
        _ => false,
    }
}

fn footprint_file_valid(raw: &str) -> bool {
    let Ok(tokens) = lex(raw) else {
        return false;
    };
    let mut remaining = tokens.as_slice();
    let Some(body) = take_list(&mut remaining) else {
        return false;
    };
    if !remaining
        .iter()
        .all(|token| matches!(token.kind, TokKind::Eof))
        || body.len() < 2
        || fp_atom(body.first()) != Some("footprint")
    {
        return false;
    }
    // Second token is the quoted footprint name.
    if fp_atom(body.get(1)).is_none() {
        return false;
    }
    let Some(children) = fp_children(&body[2..]) else {
        return false;
    };
    children.iter().all(|child| fp_validate_footprint_child(child))
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum FootprintLinkError {
    InvalidIdentifier(String),
    MissingLibrary(String),
    DisabledLibrary(String),
    MissingFootprint { library: String, footprint: String },
}

// upstream: PROJECT_PCB::FootprintLibAdapter / FOOTPRINT_LIBRARY_ADAPTER
// parity_status: partial
// local_kind: upstream-native
// divergence: rows are flattened at load (upstream keeps per-scope
//   LIBRARY_TABLE objects behind the row cache); KiCad, Legacy, Eagle,
//   gEDA, Altium Designer and EasyEDA plugins are implemented — other
//   known plugin types report MissingLibrary instead of dispatching
// local_only_reason: none
// replaced_by: none
// remove_when: none
pub(crate) struct FootprintLibraryManager {
    project_dir: PathBuf,
    #[cfg_attr(not(test), allow(dead_code))]
    global_table_path: Option<PathBuf>,
    global_rows: BTreeMap<String, LibraryTableRow>,
    project_rows: BTreeMap<String, LibraryTableRow>,
    rows: BTreeMap<String, LibraryTableRow>,
    lib_data: AsyncLibData,
}

impl FootprintLibraryManager {
    pub(crate) fn load(schematic_path: &Path) -> Self {
        let global_table_path = user_settings_path().map(|path| path.join("fp-lib-table"));
        Self::load_with_global_table(schematic_path, global_table_path.as_deref())
    }

    // upstream: LIBRARY_MANAGER::LoadGlobalTables/LoadProjectTables for the
    //   FOOTPRINT type (same source layer as the symbol manager)
    // parity_status: partial
    // local_kind: upstream-native
    // divergence: rows are flattened at load instead of kept per-scope with
    //   a row cache; nested-table expansion matches Rows() (disabled/hidden
    //   nested tables skipped, project rows replace global rows)
    // local_only_reason: none
    // replaced_by: none
    // remove_when: none
    pub(crate) fn load_with_global_table(
        schematic_path: &Path,
        global_table_path: Option<&Path>,
    ) -> Self {
        let project_dir = schematic_path
            .parent()
            .unwrap_or_else(|| Path::new("."))
            .to_path_buf();
        let (global_rows, project_rows, rows) =
            Self::load_scope_rows(&project_dir, global_table_path);
        Self {
            project_dir,
            global_table_path: global_table_path.map(Path::to_path_buf),
            global_rows,
            project_rows,
            rows,
            lib_data: AsyncLibData::new(),
        }
    }

    // upstream: LIBRARY_MANAGER::loadTables() for the FOOTPRINT type —
    //   replaces scope tables, clears m_rowCache and cached LIB_DATA
    // parity_status: partial
    // local_kind: upstream-native
    // divergence: explicit &mut reload instead of change notifications
    // local_only_reason: none
    // replaced_by: none
    // remove_when: none
    #[cfg_attr(not(test), allow(dead_code))]
    pub(crate) fn reload(&mut self) {
        // upstream: ProjectChanged() aborts async loads before reload.
        self.lib_data.abort_load();
        let (global_rows, project_rows, rows) =
            Self::load_scope_rows(&self.project_dir, self.global_table_path.as_deref());
        self.global_rows = global_rows;
        self.project_rows = project_rows;
        self.rows = rows;
        self.lib_data.clear();
    }

    // upstream: LIBRARY_MANAGER_ADAPTER::AsyncLoad() over Rows(FOOTPRINT)
    // parity_status: partial
    // local_kind: upstream-native
    // divergence: capped 4-worker pool instead of the KiCad thread pool;
    //   probe is footprint_library_opens (structural) not plugin enumerate
    // local_only_reason: none
    // replaced_by: none
    // remove_when: none
    #[cfg_attr(not(test), allow(dead_code))]
    pub(crate) fn async_load(&self) {
        let mut work: Vec<(String, bool, PathBuf, String)> = Vec::new();
        for nickname in self.rows.keys() {
            let project_scope = self.project_rows.contains_key(nickname);
            let row = if project_scope {
                &self.project_rows[nickname]
            } else {
                &self.global_rows[nickname]
            };
            if !row.row_type.eq_ignore_ascii_case("KiCad")
                && !row.row_type.eq_ignore_ascii_case("Legacy")
                && !row.row_type.eq_ignore_ascii_case("Eagle")
                && !row.row_type.eq_ignore_ascii_case("gEDA / Lepton EDA")
                && !row.row_type.eq_ignore_ascii_case("Altium Designer")
                && !row.row_type.eq_ignore_ascii_case("EasyEDA / JLCEDA Std")
                && !row.row_type.eq_ignore_ascii_case("EasyEDA / JLCEDA Pro")
                && !row.row_type.eq_ignore_ascii_case("CADSTAR PCB Archive")
            {
                continue;
            }
            if matches!(
                self.lib_data.status(nickname),
                Some(LibLoadStatus::Loaded | LibLoadStatus::Loading)
            ) {
                continue;
            }
            work.push((
                nickname.clone(),
                project_scope,
                self.candidate_path(row),
                row.row_type.clone(),
            ));
        }
        self.lib_data.async_load(work, footprint_probe);
    }

    #[cfg_attr(not(test), allow(dead_code))]
    pub(crate) fn block_until_loaded(&self) {
        self.lib_data.block_until_loaded();
    }

    #[allow(dead_code)]
    pub(crate) fn abort_load(&self) {
        self.lib_data.abort_load();
    }

    #[allow(dead_code)]
    pub(crate) fn async_load_progress(&self) -> Option<f32> {
        self.lib_data.async_load_progress()
    }

    #[cfg_attr(not(test), allow(dead_code))]
    pub(crate) fn library_status(&self, nickname: &str) -> Option<LibLoadStatus> {
        self.lib_data.status(nickname)
    }

    fn candidate_path(&self, row: &LibraryTableRow) -> PathBuf {
        let uri = expand_env_var_substitutions(&row.uri, &self.project_dir);
        let path = PathBuf::from(uri);
        if path.is_relative() {
            self.project_dir.join(path)
        } else {
            path
        }
    }

    fn load_scope_rows(
        project_dir: &Path,
        global_table_path: Option<&Path>,
    ) -> (
        BTreeMap<String, LibraryTableRow>,
        BTreeMap<String, LibraryTableRow>,
        BTreeMap<String, LibraryTableRow>,
    ) {
        let global = global_table_path
            .as_deref()
            .and_then(|path| LibraryTable::load_with_root(path, "fp_lib_table"));
        let project =
            LibraryTable::load_with_root(&project_dir.join("fp-lib-table"), "fp_lib_table");
        let mut child_tables = BTreeMap::<String, LibraryTable>::new();
        let mut pending = global
            .iter()
            .chain(project.iter())
            .flat_map(|table| table.rows.iter())
            .filter(|row| row.row_type == TABLE_TYPE_NAME)
            .map(|row| row.uri.clone())
            .collect::<Vec<_>>();

        while let Some(uri) = pending.pop() {
            if child_tables.contains_key(&uri) {
                continue;
            }
            let path = PathBuf::from(expand_env_var_substitutions(&uri, project_dir));
            let Some(child) = LibraryTable::load_with_root(&path, "fp_lib_table") else {
                continue;
            };
            pending.extend(
                child
                    .rows
                    .iter()
                    .filter(|row| row.row_type == TABLE_TYPE_NAME)
                    .map(|row| row.uri.clone()),
            );
            child_tables.insert(uri, child);
        }

        fn visit_table(
            table: &LibraryTable,
            children: &BTreeMap<String, LibraryTable>,
            rows: &mut BTreeMap<String, LibraryTableRow>,
            depth: usize,
        ) {
            if depth > 16 {
                return;
            }
            for row in &table.rows {
                if row.row_type == TABLE_TYPE_NAME {
                    if row.disabled || row.hidden {
                        continue;
                    }
                    if let Some(child) = children.get(&row.uri) {
                        visit_table(child, children, rows, depth + 1);
                    }
                } else if !row.nickname.is_empty() {
                    rows.insert(row.nickname.clone(), row.clone());
                }
            }
        }

        let mut global_rows = BTreeMap::new();
        if let Some(table) = &global {
            visit_table(table, &child_tables, &mut global_rows, 0);
        }
        // upstream: LoadGlobalTables PCM auto-add/auto-remove (footprint
        //   table; save order here is nickname-sorted — footprint rows
        //   are lookup-only in ki2, so order is unobservable)
        let mut global_order: Vec<String> = global_rows.keys().cloned().collect();
        pcm_apply_global(
            "fp_lib_table",
            global_table_path,
            &mut global_rows,
            &mut global_order,
            project_dir,
            PcmKind::Footprint,
        );
        let mut project_rows = BTreeMap::new();
        if let Some(table) = &project {
            visit_table(table, &child_tables, &mut project_rows, 0);
        }
        let mut rows = global_rows.clone();
        rows.extend(project_rows.iter().map(|(k, v)| (k.clone(), v.clone())));

        (global_rows, project_rows, rows)
    }

    // upstream: LIBRARY_MANAGER_ADAPTER::loadIfNeeded + LoadOne +
    //   fetchIfLoaded for the FOOTPRINT type: first use inserts LIB_DATA
    //   (LOADING), FootprintEnumerate settles LOADED/LOAD_ERROR, and the
    //   cached status gates every later HasLibrary() — a LOAD_ERROR entry
    //   is never retried within this manager's lifetime.
    // parity_status: partial
    // local_kind: upstream-native
    // divergence: synchronous is_dir probe instead of plugin enumeration;
    //   LOADING settles immediately
    // local_only_reason: none
    // replaced_by: none
    // remove_when: none
    fn library_loaded(&self, nickname: &str, _merged_path: &Path) -> bool {
        // upstream: loadFromScope PROJECT then GLOBAL; a present project
        //   entry (even LOAD_ERROR) short-circuits fetchIfLoaded without
        //   consulting the global map.
        for project_scope in [true, false] {
            let (scope_rows, cache) = if project_scope {
                (&self.project_rows, self.lib_data.cache(true))
            } else {
                (&self.global_rows, self.lib_data.cache(false))
            };
            let existing = cache.lock().unwrap().get(nickname).copied();
            match existing {
                Some(LibLoadStatus::Loaded) => return true,
                Some(LibLoadStatus::LoadError) => return false,
                // upstream: LoadOne(LIB_DATA*) re-enumerates a LOADING entry.
                Some(LibLoadStatus::Loading) => {}
                None => {
                    if !scope_rows.contains_key(nickname) {
                        continue;
                    }
                    cache
                        .lock()
                        .unwrap()
                        .insert(nickname.to_string(), LibLoadStatus::Loading);
                }
            }
            let row = &scope_rows[nickname];
            let library_path = self.candidate_path(row);
            let status = if footprint_probe(&library_path, &row.row_type) {
                LibLoadStatus::Loaded
            } else {
                LibLoadStatus::LoadError
            };
            cache.lock().unwrap().insert(nickname.to_string(), status);
            return status == LibLoadStatus::Loaded;
        }
        false
    }

    // upstream: CV::testFootprintLink() (cvpcb.cpp) over
    //   FOOTPRINT_LIBRARY_ADAPTER: LoadOne (createPlugin by row type +
    //   FootprintEnumerate, bestEfforts=false) -> HasLibrary(false) ->
    //   HasLibrary(true) (enabled) -> FootprintExists
    // parity_status: partial
    // local_kind: upstream-native
    // divergence: KiCad, Legacy, Eagle, gEDA, Altium Designer and
    //   EasyEDA (Std .json / Pro .efoo) plugins are implemented —
    //   Altium Circuit Maker/Studio rows dispatch-fail via the base
    //   NOT_IMPLEMENTED enumerate (same MissingLibrary outcome),
    //   other registered types and unknown types report
    //   MissingLibrary here, where upstream dispatches to the
    //   registered plugin; legacy module bodies are header/balance-
    //   probed only (upstream loadFOOTPRINT token-parses each module)
    // local_only_reason: none
    // replaced_by: none
    // remove_when: none
    pub(crate) fn check(&self, identifier: &str) -> Result<(), FootprintLinkError> {
        let Some((library, footprint)) = identifier.split_once(':') else {
            return Err(FootprintLinkError::InvalidIdentifier(
                identifier.to_string(),
            ));
        };
        if library.is_empty() || footprint.is_empty() || footprint.contains(':') {
            return Err(FootprintLinkError::InvalidIdentifier(
                identifier.to_string(),
            ));
        }

        let Some(row) = self.rows.get(library) else {
            return Err(FootprintLinkError::MissingLibrary(library.to_string()));
        };

        // upstream: FOOTPRINT_LIBRARY_ADAPTER::createPlugin() —
        //   EnumFromStr(row->Type()) case-insensitive plugin dispatch;
        //   PCB_FILE_UNKNOWN fails before any LIB_DATA exists, so the
        //   tester sees NO_LIBRARY. KiCad, Legacy, Eagle and gEDA
        //   ("gEDA / Lepton EDA") plugins are ported; other registered
        //   plugins are not.
        let is_legacy = row.row_type.eq_ignore_ascii_case("Legacy");
        let is_eagle = row.row_type.eq_ignore_ascii_case("Eagle");
        let is_geda = row.row_type.eq_ignore_ascii_case("gEDA / Lepton EDA");
        let is_altium_designer = row.row_type.eq_ignore_ascii_case("Altium Designer");
        let is_easyeda_std = row.row_type.eq_ignore_ascii_case("EasyEDA / JLCEDA Std");
        let is_easyeda_pro = row.row_type.eq_ignore_ascii_case("EasyEDA / JLCEDA Pro");
        let is_cadstar = row.row_type.eq_ignore_ascii_case("CADSTAR PCB Archive");
        if !is_legacy
            && !is_eagle
            && !is_geda
            && !is_altium_designer
            && !is_easyeda_std
            && !is_easyeda_pro
            && !is_cadstar
            && !row.row_type.eq_ignore_ascii_case("KiCad")
        {
            return Err(FootprintLinkError::MissingLibrary(library.to_string()));
        }

        // upstream: LoadOne() FootprintEnumerate(uri, bestEfforts=false)
        //   throws on an unopenable library -> LOAD_ERROR -> fetchIfLoaded
        //   is empty -> HasLibrary(false) false -> NO_LIBRARY. This check
        //   precedes the enabled check. The settled status is cached in
        //   LIB_DATA: later calls neither re-enumerate nor retry, while
        //   FootprintExists below still probes the filesystem each time.
        let uri = expand_env_var_substitutions(&row.uri, &self.project_dir);
        let mut library_path = PathBuf::from(uri);
        if library_path.is_relative() {
            library_path = self.project_dir.join(library_path);
        }
        if !self.library_loaded(library, &library_path) {
            return Err(FootprintLinkError::MissingLibrary(library.to_string()));
        }

        // upstream: HasLibrary(name, true) — loaded && !row->Disabled()
        if row.disabled {
            return Err(FootprintLinkError::DisabledLibrary(library.to_string()));
        }

        // upstream: KiCad plugin FootprintExists() probes the filesystem
        //   for <name>.kicad_mod; Legacy/Eagle/gEDA FootprintExists()
        //   are the default PCB_IO impl — FootprintLoad() against the
        //   plugin's template/module map (exact name match)
        let exists = if is_legacy {
            legacy_footprint_modules(&library_path)
                .is_some_and(|names| names.iter().any(|name| name == footprint))
        } else if is_geda {
            geda_footprint_files(&library_path)
                .is_some_and(|names| names.iter().any(|name| name == footprint))
        } else if is_altium_designer {
            // upstream FootprintLoad throws on a template miss (the ERC
            // job aborts); ki2 reports MissingFootprint instead
            crate::parser::altium_footprint_names(&library_path)
                .iter()
                .any(|name| name == footprint)
        } else if is_easyeda_std {
            crate::parser::easyeda_std_footprint_names(&library_path)
                .iter()
                .any(|name| name == footprint)
        } else if is_easyeda_pro {
            crate::parser::easyeda_pro_footprint_exists(&library_path, footprint)
        } else if is_cadstar {
            crate::parser::cadstar_footprint_names_list(&library_path)
                .iter()
                .any(|name| name == footprint)
        } else if is_eagle {
            crate::parser::eagle_footprint_packages(&library_path)
                .iter()
                .any(|name| name == footprint)
        } else {
            library_path
                .join(format!("{footprint}.kicad_mod"))
                .is_file()
        };
        if exists {
            Ok(())
        } else {
            Err(FootprintLinkError::MissingFootprint {
                library: library.to_string(),
                footprint: footprint.to_string(),
            })
        }
    }
}

fn stock_footprints_path() -> PathBuf {
    if cfg!(target_os = "macos") {
        PathBuf::from("/Applications/KiCad/KiCad.app/Contents/SharedSupport/footprints")
    } else {
        PathBuf::from("/usr/share/kicad/footprints")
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

#[cfg(test)]
mod tests {
    use super::*;

    // Manager loads consult process env (KICAD_CONFIG_HOME,
    // KICAD10_3RD_PARTY, KICAD10_SYMBOL_DIR) via the PCM pass and URI
    // expansion; serialize env-mutating/reading tests against each other.
    static ENV_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());
    fn env_lock() -> std::sync::MutexGuard<'static, ()> {
        ENV_LOCK.lock().unwrap_or_else(|err| err.into_inner())
    }

    fn temp_dir(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "ki2_symlib_{name}_{}",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .expect("clock")
                .as_nanos()
        ));
        std::fs::create_dir_all(&dir).expect("mkdir");
        dir
    }

    fn write(path: &Path, text: &str) {
        std::fs::write(path, text).expect("write");
    }

    #[test]
    fn parse_reads_row_fields_and_flags() {
        let table = LibraryTable::parse(
            r#"(sym_lib_table (version 7)
                (lib (name "A")(type "KiCad")(uri "${KIPRJMOD}/a.kicad_sym")(options "")(descr "x"))
                (lib (name "B")(type "Legacy")(uri "b.lib")(options "")(descr "")(disabled)(hidden)))"#,
        )
        .expect("table");
        assert_eq!(table.rows.len(), 2);
        assert_eq!(table.rows[0].nickname, "A");
        assert_eq!(table.rows[0].uri, "${KIPRJMOD}/a.kicad_sym");
        assert!(!table.rows[0].disabled);
        assert_eq!(table.rows[1].row_type, "Legacy");
        assert!(table.rows[1].disabled && table.rows[1].hidden);
        assert!(LibraryTable::parse("(fp_lib_table)").is_none());
    }

    #[test]
    fn rows_merge_global_nested_and_project_tables_like_library_manager() {
        let _env_lock = env_lock();
        let dir = temp_dir("rows");
        let nested = dir.join("nested-table");
        let hidden = dir.join("hidden-table");
        write(
            &nested,
            r#"(sym_lib_table (lib (name "Device")(type "KiCad")(uri "${KICAD10_SYMBOL_DIR}/Device.kicad_sym")))"#,
        );
        write(
            &hidden,
            r#"(sym_lib_table (lib (name "Secret")(type "KiCad")(uri "secret.kicad_sym")))"#,
        );
        let global = dir.join("global-table");
        write(
            &global,
            &format!(
                r#"(sym_lib_table
                    (lib (name "KiCad")(type "Table")(uri "{}"))
                    (lib (name "Hidden")(type "Table")(uri "{}")(hidden))
                    (lib (name "Shared")(type "KiCad")(uri "global.kicad_sym")))"#,
                nested.display(),
                hidden.display()
            ),
        );
        let project = dir.join("project");
        std::fs::create_dir_all(&project).expect("mkdir");
        write(
            &project.join("sym-lib-table"),
            r#"(sym_lib_table
                (lib (name "Shared")(type "KiCad")(uri "${KIPRJMOD}/local.kicad_sym"))
                (lib (name "Off")(type "KiCad")(uri "off.kicad_sym")(disabled)))"#,
        );

        let manager = SymbolLibraryManager::load_with_global_table(
            &project.join("root.kicad_sch"),
            Some(&global),
        );
        let names: Vec<&str> = manager
            .rows()
            .iter()
            .map(|row| row.nickname.as_str())
            .collect();
        assert_eq!(names, ["Device", "Shared", "Off"]);
        assert_eq!(
            manager.get_full_uri("Device", false).as_deref(),
            Some("${KICAD10_SYMBOL_DIR}/Device.kicad_sym")
        );
        assert_eq!(
            manager.get_full_uri("Shared", true),
            Some(format!("{}/local.kicad_sym", project.display()))
        );
        assert!(manager.get_row("Secret").is_none());
        assert!(matches!(
            manager.resolve("Off"),
            SymbolLibraryLocation::Unconfigured
        ));
        assert!(matches!(
            manager.resolve("Nope"),
            SymbolLibraryLocation::Unconfigured
        ));
        // upstream: Missing carries GetFullURI(SYMBOL, name, true) —
        //   ${KIPRJMOD} substituted, never re-absolutized
        assert!(matches!(
            manager.resolve("Shared"),
            SymbolLibraryLocation::Missing(ref uri)
                if uri == &format!("{}/local.kicad_sym", project.display())
        ));

        write(&project.join("local.kicad_sym"), "(kicad_symbol_lib)");
        // upstream: LOAD_ERROR is cached in LIB_DATA — the same manager
        //   does not retry; only a reload (fresh manager) sees the file.
        assert!(matches!(
            manager.resolve("Shared"),
            SymbolLibraryLocation::Missing(_)
        ));
        let reloaded = SymbolLibraryManager::load_with_global_table(
            &project.join("root.kicad_sch"),
            Some(&global),
        );
        assert!(matches!(
            reloaded.resolve("Shared"),
            SymbolLibraryLocation::Available(_)
        ));

        let _ = std::fs::remove_dir_all(dir);
    }

    // upstream: ERC_TESTER::TestLibSymbolIssues "was not found at"
    //   prints GetFullURI(SYMBOL, name, true) — a relative row URI
    //   stays relative (native-verified with kicad-cli 10.0.0); only
    //   ${KIPRJMOD}-style substitutions expand
    #[test]
    fn resolve_missing_carries_substituted_uri_not_candidate_path() {
        let _env_lock = env_lock();
        let dir = temp_dir("resolvemissinguri");
        let project = dir.join("project");
        std::fs::create_dir_all(&project).expect("mkdir");
        write(
            &project.join("sym-lib-table"),
            r#"(sym_lib_table
                (lib (name "Rel")(type "KiCad")(uri "missing.kicad_sym"))
                (lib (name "Proj")(type "KiCad")(uri "${KIPRJMOD}/also_missing.kicad_sym")))"#,
        );
        let manager =
            SymbolLibraryManager::load_with_global_table(&project.join("root.kicad_sch"), None);
        assert!(matches!(
            manager.resolve("Rel"),
            SymbolLibraryLocation::Missing(ref uri) if uri == "missing.kicad_sym"
        ));
        assert!(matches!(
            manager.resolve("Proj"),
            SymbolLibraryLocation::Missing(ref uri)
                if uri == &format!("{}/also_missing.kicad_sym", project.display())
        ));
        let _ = std::fs::remove_dir_all(dir);
    }

    // Manual calibration aid (not a CI gate): set KI2_FP_SAMPLE_DIR to a
    //   .pretty directory to validate every .kicad_mod in it against the
    //   token-level probe grammar.
    #[test]
    fn footprint_probe_accepts_stock_sample_dir_when_configured() {
        let Ok(dir) = std::env::var("KI2_FP_SAMPLE_DIR") else {
            return;
        };
        let dir = PathBuf::from(dir);
        let mut rejected = Vec::new();
        for entry in std::fs::read_dir(&dir).expect("read sample dir").flatten() {
            let path = entry.path();
            if path.extension().is_some_and(|ext| ext == "kicad_mod") {
                let raw = std::fs::read_to_string(&path).expect("read sample");
                if !footprint_file_valid(&raw) {
                    rejected.push(path);
                }
            }
        }
        assert!(rejected.is_empty(), "stock files rejected: {rejected:?}");
    }

    // upstream: KIwxExpandEnvVars order — project vars, exact process env,
    //   then KICAD*_SYMBOL_DIR/KICAD*_FOOTPRINT_DIR/KISYS3DMOD pattern
    //   fallback through the versioned variable (env or stock default from
    //   COMMON_SETTINGS::InitializeEnvironment).
    #[test]
    fn expand_env_var_substitutions_pattern_fallbacks_and_defaults() {
        let _env_lock = env_lock();
        struct EnvGuard(Vec<(&'static str, Option<std::ffi::OsString>)>);
        impl EnvGuard {
            fn set(vars: &[(&'static str, Option<&str>)]) -> Self {
                let saved = vars
                    .iter()
                    .map(|(name, _)| (*name, std::env::var_os(name)))
                    .collect::<Vec<_>>();
                for (name, value) in vars {
                    match value {
                        Some(value) => unsafe { std::env::set_var(name, value) },
                        None => unsafe { std::env::remove_var(name) },
                    }
                }
                Self(saved)
            }
        }
        impl Drop for EnvGuard {
            fn drop(&mut self) {
                for (name, value) in &self.0 {
                    match value {
                        Some(value) => unsafe { std::env::set_var(name, value) },
                        None => unsafe { std::env::remove_var(name) },
                    }
                }
            }
        }

        let project_dir = Path::new("/proj");
        let _guard = EnvGuard::set(&[
            ("KICAD10_SYMBOL_DIR", None),
            ("KICAD10_FOOTPRINT_DIR", None),
            ("KICAD10_3DMODEL_DIR", None),
            ("KICAD10_3RD_PARTY", None),
            ("KICAD_DOCUMENTS_HOME", Some("/documents-home")),
            ("KICAD10_TEMPLATE_DIR", None),
        ]);
        let stock_symbols = stock_symbols_path().to_string_lossy().into_owned();
        let stock_footprints = stock_footprints_path().to_string_lossy().into_owned();
        let stock_3dmodels = stock_3dmodels_path().to_string_lossy().into_owned();

        // Pattern fallbacks resolve through the versioned variable default.
        assert_eq!(
            expand_env_var_substitutions("${KICAD9_SYMBOL_DIR}/Device.kicad_sym", project_dir),
            format!("{stock_symbols}/Device.kicad_sym")
        );
        assert_eq!(
            expand_env_var_substitutions("${KICAD_SYMBOL_DIR}/Device.kicad_sym", project_dir),
            format!("{stock_symbols}/Device.kicad_sym")
        );
        assert_eq!(
            expand_env_var_substitutions("${KICAD_FOOTPRINT_DIR}/Lib.pretty", project_dir),
            format!("{stock_footprints}/Lib.pretty")
        );
        assert_eq!(
            expand_env_var_substitutions("${KISYS3DMOD}/x.wrl", project_dir),
            format!("{stock_3dmodels}/x.wrl")
        );
        // Exact versioned variable uses its stock default when unset.
        assert_eq!(
            expand_env_var_substitutions("${KICAD10_SYMBOL_DIR}/a", project_dir),
            format!("{stock_symbols}/a")
        );
        // 3RD_PARTY falls back to the user-documents 3rdparty default
        //   (PATHS::GetDefault3rdPartyPath) through both the exact
        //   versioned name and the KICAD*_3RD_PARTY pattern.
        let expected_3rdparty = format!("/documents-home/kicad/{KICAD_MAJOR_MINOR_VERSION}/3rdparty");
        assert_eq!(
            expand_env_var_substitutions("${KICAD10_3RD_PARTY}/symbols/x.kicad_sym", project_dir),
            format!("{expected_3rdparty}/symbols/x.kicad_sym")
        );
        assert_eq!(
            expand_env_var_substitutions("${KICAD9_3RD_PARTY}/a", project_dir),
            format!("{expected_3rdparty}/a")
        );
        // TEMPLATE_DIR has a registered default upstream but no expansion
        //   pattern consumes it, so it stays literal when unset.
        assert_eq!(
            expand_env_var_substitutions("${KICAD10_TEMPLATE_DIR}/a", project_dir),
            "${KICAD10_TEMPLATE_DIR}/a"
        );
        // Unknown variables stay unexpanded; KIPRJMOD is the project dir.
        assert_eq!(
            expand_env_var_substitutions("${NOPE_VAR_XYZ}/a", project_dir),
            "${NOPE_VAR_XYZ}/a"
        );
        assert_eq!(
            expand_env_var_substitutions("${KIPRJMOD}/a", project_dir),
            "/proj/a"
        );

        // Process env for the versioned variable wins over the default and
        // feeds pattern fallbacks.
        unsafe { std::env::set_var("KICAD10_SYMBOL_DIR", "/custom/symbols") };
        assert_eq!(
            expand_env_var_substitutions("${KICAD10_SYMBOL_DIR}/a", project_dir),
            "/custom/symbols/a"
        );
        assert_eq!(
            expand_env_var_substitutions("${KICAD9_SYMBOL_DIR}/a", project_dir),
            "/custom/symbols/a"
        );
        // Exact-name env wins over the pattern fallback.
        unsafe { std::env::set_var("KICAD9_SYMBOL_DIR", "/legacy/symbols") };
        assert_eq!(
            expand_env_var_substitutions("${KICAD9_SYMBOL_DIR}/a", project_dir),
            "/legacy/symbols/a"
        );
    }

    // upstream: CV::testFootprintLink() ordering — plugin dispatch and
    //   library open (LoadOne/FootprintEnumerate) precede the enabled
    //   check; FootprintExists is last.
    #[test]
    fn footprint_check_dispatches_plugin_and_orders_open_before_enabled() {
        let _env_lock = env_lock();
        let dir = temp_dir("fpcheck");
        let project = dir.join("project");
        std::fs::create_dir_all(&project).expect("mkdir");
        let lib_dir = project.join("Lib.pretty");
        std::fs::create_dir_all(&lib_dir).expect("mkdir lib");
        write(&lib_dir.join("R_0805.kicad_mod"), "(footprint \"R_0805\")");
        let missing_dir = project.join("Missing.pretty");

        write(
            &project.join("fp-lib-table"),
            &format!(
                r#"(fp_lib_table (version 7)
                    (lib (name "Good")(type "KiCad")(uri "{}"))
                    (lib (name "Gone")(type "KiCad")(uri "{}"))
                    (lib (name "Off")(type "KiCad")(uri "{}")(disabled))
                    (lib (name "OffGone")(type "KiCad")(uri "{}")(disabled))
                    (lib (name "Bogus")(type "BogusType")(uri "{}"))
                    (lib (name "Legacy")(type "KiCad-Legacy")(uri "{}")))"#,
                lib_dir.display(),
                missing_dir.display(),
                lib_dir.display(),
                missing_dir.display(),
                lib_dir.display(),
                lib_dir.display(),
            ),
        );
        let manager = FootprintLibraryManager::load_with_global_table(
            &project.join("root.kicad_sch"),
            None,
        );

        // Opened KiCad library: footprint present / absent.
        assert_eq!(manager.check("Good:R_0805"), Ok(()));
        assert!(matches!(
            manager.check("Good:NOPE"),
            Err(FootprintLinkError::MissingFootprint { .. })
        ));
        // Unopenable library -> NO_LIBRARY, including when disabled
        // (open precedes the enabled check).
        assert!(matches!(
            manager.check("Gone:R_0805"),
            Err(FootprintLinkError::MissingLibrary(_))
        ));
        assert!(matches!(
            manager.check("OffGone:R_0805"),
            Err(FootprintLinkError::MissingLibrary(_))
        ));
        // Opened but disabled -> LIBRARY_NOT_ENABLED.
        assert!(matches!(
            manager.check("Off:R_0805"),
            Err(FootprintLinkError::DisabledLibrary(_))
        ));
        // Unknown and unimplemented plugin types dispatch-fail -> NO_LIBRARY.
        assert!(matches!(
            manager.check("Bogus:R_0805"),
            Err(FootprintLinkError::MissingLibrary(_))
        ));
        // The registered PCB legacy plugin name is "Legacy" (EnumFromStr
        //   CmpNoCase); "KiCad-Legacy" is unknown upstream -> dispatch
        //   failure -> NO_LIBRARY (native-verified 2026-12-15).
        assert!(matches!(
            manager.check("Legacy:R_0805"),
            Err(FootprintLinkError::MissingLibrary(_))
        ));
        // No row at all -> NO_LIBRARY; malformed identifiers stay invalid.
        assert!(matches!(
            manager.check("Absent:R_0805"),
            Err(FootprintLinkError::MissingLibrary(_))
        ));
        assert!(matches!(
            manager.check("NoColon"),
            Err(FootprintLinkError::InvalidIdentifier(_))
        ));

        let _ = std::fs::remove_dir_all(dir);
    }

    // upstream: SYMBOL_LIBRARY_ADAPTER::createPlugin dispatch (exact
    //   SCH_IO_MGR::EnumFromStr spellings) + LoadOne enumerate probe
    //   behind TestLibSymbolIssues' IsLibraryLoaded branch.
    #[test]
    fn resolve_dispatches_symbol_plugin_types_and_probes_format() {
        let _env_lock = env_lock();
        let dir = temp_dir("symresolve");
        let project = dir.join("project");
        std::fs::create_dir_all(&project).expect("mkdir");
        write(
            &project.join("good.kicad_sym"),
            "(kicad_symbol_lib (version 20220920) (generator \"x\") (symbol \"R\"))",
        );
        write(&project.join("garbage.kicad_sym"), "not a library at all");
        write(
            &project.join("legacy.lib"),
            "EESchema-LIBRARY Version 2.3\nDEF R U 0 40 Y Y 1 F N\nENDDEF\n",
        );
        write(
            &project.join("table.kicad_sym"),
            "(kicad_symbol_lib (version 20220920))",
        );
        write(
            &project.join("sym-lib-table"),
            r#"(sym_lib_table (version 7)
                (lib (name "Good")(type "KiCad")(uri "good.kicad_sym"))
                (lib (name "Garbage")(type "KiCad")(uri "garbage.kicad_sym"))
                (lib (name "WrongCase")(type "kicad")(uri "good.kicad_sym"))
                (lib (name "Bogus")(type "BogusType")(uri "good.kicad_sym"))
                (lib (name "Eagle")(type "EAGLE")(uri "good.kicad_sym"))
                (lib (name "LegacyGood")(type "Legacy")(uri "legacy.lib"))
                (lib (name "LegacyBad")(type "Legacy")(uri "table.kicad_sym"))
                (lib (name "Off")(type "BogusType")(uri "good.kicad_sym")(disabled)))"#,
        );
        let manager = SymbolLibraryManager::load_with_global_table(
            &project.join("root.kicad_sch"),
            None,
        );

        assert!(matches!(
            manager.resolve("Good"),
            SymbolLibraryLocation::Available(_)
        ));
        assert!(matches!(
            manager.resolve("LegacyGood"),
            SymbolLibraryLocation::Available(_)
        ));
        // Unopenable format -> LOAD_ERROR -> not found at URI.
        assert!(matches!(
            manager.resolve("Garbage"),
            SymbolLibraryLocation::Missing(_)
        ));
        assert!(matches!(
            manager.resolve("LegacyBad"),
            SymbolLibraryLocation::Missing(_)
        ));
        // Dispatch failures (exact spellings upstream) -> Missing, and
        // disabled still wins first (branch 1) even for bogus types.
        assert!(matches!(
            manager.resolve("WrongCase"),
            SymbolLibraryLocation::Missing(_)
        ));
        assert!(matches!(
            manager.resolve("Bogus"),
            SymbolLibraryLocation::Missing(_)
        ));
        assert!(matches!(
            manager.resolve("Eagle"),
            SymbolLibraryLocation::Missing(_)
        ));
        assert!(matches!(
            manager.resolve("Off"),
            SymbolLibraryLocation::Unconfigured
        ));

        let _ = std::fs::remove_dir_all(dir);
    }

    // upstream: LIB_DATA status lifecycle — LoadOne settles LOADED/
    //   LOAD_ERROR once; fetchIfLoaded/IsLibraryLoaded read only the
    //   cache afterwards (no re-probe, no retry), for both managers.
    #[test]
    fn lib_data_status_is_cached_without_reprobe() {
        let _env_lock = env_lock();
        let dir = temp_dir("libcache");
        let project = dir.join("project");
        std::fs::create_dir_all(&project).expect("mkdir");
        let sym_file = project.join("good.kicad_sym");
        write(
            &sym_file,
            "(kicad_symbol_lib (version 20220920) (symbol \"R\"))",
        );
        let fp_dir = project.join("Lib.pretty");
        std::fs::create_dir_all(&fp_dir).expect("mkdir fp");
        write(&fp_dir.join("R_0805.kicad_mod"), "(footprint \"R_0805\")");
        write(
            &project.join("sym-lib-table"),
            "(sym_lib_table (lib (name \"Good\")(type \"KiCad\")(uri \"good.kicad_sym\")) \
             (lib (name \"Late\")(type \"KiCad\")(uri \"late.kicad_sym\")))",
        );
        write(
            &project.join("fp-lib-table"),
            &format!(
                "(fp_lib_table (lib (name \"Good\")(type \"KiCad\")(uri \"{}\")) \
                 (lib (name \"Late\")(type \"KiCad\")(uri \"{}\")))",
                fp_dir.display(),
                project.join("Late.pretty").display()
            ),
        );

        let symbols = SymbolLibraryManager::load_with_global_table(
            &project.join("root.kicad_sch"),
            None,
        );
        assert!(matches!(
            symbols.resolve("Good"),
            SymbolLibraryLocation::Available(_)
        ));
        assert!(matches!(
            symbols.resolve("Late"),
            SymbolLibraryLocation::Missing(_)
        ));
        // Filesystem changes after settling do not change cached status.
        std::fs::remove_file(&sym_file).expect("remove sym");
        write(
            &project.join("late.kicad_sym"),
            "(kicad_symbol_lib (version 20220920) (symbol \"R\"))",
        );
        assert!(matches!(
            symbols.resolve("Good"),
            SymbolLibraryLocation::Available(_)
        ));
        assert!(matches!(
            symbols.resolve("Late"),
            SymbolLibraryLocation::Missing(_)
        ));

        let footprints = FootprintLibraryManager::load_with_global_table(
            &project.join("root.kicad_sch"),
            None,
        );
        assert_eq!(footprints.check("Good:R_0805"), Ok(()));
        assert!(matches!(
            footprints.check("Late:R_0805"),
            Err(FootprintLinkError::MissingLibrary(_))
        ));
        // FootprintExists is re-probed per call (upstream hits the FS),
        // while LOAD_ERROR stays cached even after the library appears.
        std::fs::remove_file(fp_dir.join("R_0805.kicad_mod")).expect("remove mod");
        assert!(matches!(
            footprints.check("Good:R_0805"),
            Err(FootprintLinkError::MissingFootprint { .. })
        ));
        std::fs::create_dir_all(project.join("Late.pretty")).expect("mkdir late");
        write(
            &project.join("Late.pretty").join("R_0805.kicad_mod"),
            "(footprint \"R_0805\")",
        );
        assert!(matches!(
            footprints.check("Late:R_0805"),
            Err(FootprintLinkError::MissingLibrary(_))
        ));

        let _ = std::fs::remove_dir_all(dir);
    }

    // upstream: loadFromScope PROJECT-first + fetchIfLoaded project-map
    //   short-circuit — a project library that fails to load shadows a
    //   good global library of the same nickname; loadTables/reload
    //   clears LIB_DATA and the row cache.
    #[test]
    fn per_scope_lib_data_shadows_global_and_reload_clears_cache() {
        let _env_lock = env_lock();
        let dir = temp_dir("scope_shadow");
        let project = dir.join("project");
        let global_dir = dir.join("global");
        std::fs::create_dir_all(&project).expect("mkdir project");
        std::fs::create_dir_all(&global_dir).expect("mkdir global");

        // Global: good symbol + footprint libraries.
        write(
            &global_dir.join("good.kicad_sym"),
            "(kicad_symbol_lib (version 20220920) (symbol \"R\"))",
        );
        let global_fp = global_dir.join("Good.pretty");
        std::fs::create_dir_all(&global_fp).expect("mkdir fp");
        write(&global_fp.join("R_0805.kicad_mod"), "(footprint \"R_0805\")");
        let global_sym_table = global_dir.join("sym-lib-table");
        write(
            &global_sym_table,
            &format!(
                "(sym_lib_table (lib (name \"Dev\")(type \"KiCad\")(uri \"{}\")))",
                global_dir.join("good.kicad_sym").display()
            ),
        );
        let global_fp_table = global_dir.join("fp-lib-table");
        write(
            &global_fp_table,
            &format!(
                "(fp_lib_table (lib (name \"Dev\")(type \"KiCad\")(uri \"{}\")))",
                global_fp.display()
            ),
        );

        // Project: same nicknames pointing at nonexistent libraries.
        write(
            &project.join("sym-lib-table"),
            "(sym_lib_table (lib (name \"Dev\")(type \"KiCad\")(uri \"missing.kicad_sym\")))",
        );
        write(
            &project.join("fp-lib-table"),
            "(fp_lib_table (lib (name \"Dev\")(type \"KiCad\")(uri \"Missing.pretty\")))",
        );

        let mut symbols = SymbolLibraryManager::load_with_global_table(
            &project.join("root.kicad_sch"),
            Some(&global_sym_table),
        );
        // Project LOAD_ERROR shadows the good global row.
        assert!(matches!(
            symbols.resolve("Dev"),
            SymbolLibraryLocation::Missing(_)
        ));

        let mut footprints = FootprintLibraryManager::load_with_global_table(
            &project.join("root.kicad_sch"),
            Some(&global_fp_table),
        );
        assert!(matches!(
            footprints.check("Dev:R_0805"),
            Err(FootprintLinkError::MissingLibrary(_))
        ));

        // Fix the project libraries on disk; cached LOAD_ERROR persists
        // until reload (loadTables clears LIB_DATA + row cache).
        write(
            &project.join("missing.kicad_sym"),
            "(kicad_symbol_lib (version 20220920) (symbol \"R\"))",
        );
        let project_fp = project.join("Missing.pretty");
        std::fs::create_dir_all(&project_fp).expect("mkdir project fp");
        write(&project_fp.join("R_0805.kicad_mod"), "(footprint \"R_0805\")");
        assert!(matches!(
            symbols.resolve("Dev"),
            SymbolLibraryLocation::Missing(_)
        ));
        assert!(matches!(
            footprints.check("Dev:R_0805"),
            Err(FootprintLinkError::MissingLibrary(_))
        ));

        symbols.reload();
        assert!(matches!(
            symbols.resolve("Dev"),
            SymbolLibraryLocation::Available(_)
        ));
        footprints.reload();
        assert_eq!(footprints.check("Dev:R_0805"), Ok(()));

        let _ = std::fs::remove_dir_all(dir);
    }

    // upstream: EnumerateSymbolLib/FootprintEnumerate with
    //   bestEfforts=false throw on corrupt bodies -> LOAD_ERROR ->
    //   MissingLibrary/"was not found at" branch (not the downstream
    //   symbol/footprint-not-found branch).
    #[test]
    fn corrupt_library_bodies_fail_the_enumerate_probe() {
        let _env_lock = env_lock();
        let dir = temp_dir("corruptprobe");
        let project = dir.join("project");
        std::fs::create_dir_all(&project).expect("mkdir");
        // Symbol library: valid root, corrupt symbol body (unbalanced).
        write(
            &project.join("corrupt.kicad_sym"),
            "(kicad_symbol_lib (version 20220920) (symbol \"R\" (pin passive line (at 0 0",
        );
        write(
            &project.join("good.kicad_sym"),
            "(kicad_symbol_lib (version 20220920) (symbol \"R\"))",
        );
        write(
            &project.join("legacy.lib"),
            "EESchema-LIBRARY Version 2.3\nDEF R U 0 40 Y Y 1 F N\nENDDEF\nDEF BROKEN U 0 40 Y Y 1 F N\n",
        );
        write(
            &project.join("sym-lib-table"),
            "(sym_lib_table (lib (name \"Corrupt\")(type \"KiCad\")(uri \"corrupt.kicad_sym\")) \
             (lib (name \"Good\")(type \"KiCad\")(uri \"good.kicad_sym\")) \
             (lib (name \"LegacyBad\")(type \"Legacy\")(uri \"legacy.lib\")))",
        );
        // Footprint library: good target plus one corrupt sibling.
        let fp_dir = project.join("Lib.pretty");
        std::fs::create_dir_all(&fp_dir).expect("mkdir lib");
        write(&fp_dir.join("R_0805.kicad_mod"), "(footprint \"R_0805\")");
        write(&fp_dir.join("Broken.kicad_mod"), "(footprint \"Broken\"");
        write(
            &project.join("fp-lib-table"),
            &format!(
                "(fp_lib_table (lib (name \"Lib\")(type \"KiCad\")(uri \"{}\")))",
                fp_dir.display()
            ),
        );

        let symbols = SymbolLibraryManager::load_with_global_table(
            &project.join("root.kicad_sch"),
            None,
        );
        assert!(matches!(
            symbols.resolve("Corrupt"),
            SymbolLibraryLocation::Missing(_)
        ));
        assert!(matches!(
            symbols.resolve("LegacyBad"),
            SymbolLibraryLocation::Missing(_)
        ));
        assert!(matches!(
            symbols.resolve("Good"),
            SymbolLibraryLocation::Available(_)
        ));

        let footprints = FootprintLibraryManager::load_with_global_table(
            &project.join("root.kicad_sch"),
            None,
        );
        assert!(matches!(
            footprints.check("Lib:R_0805"),
            Err(FootprintLinkError::MissingLibrary(_))
        ));

        let _ = std::fs::remove_dir_all(dir);
    }

    // upstream: PCB_IO_KICAD_SEXPR::FootprintEnumerate() validateCache
    //   parses every .kicad_mod with the token-level grammar; malformed
    //   bodies (bad numbers, unknown items, wrong shapes) throw ->
    //   LOAD_ERROR even when the requested footprint file itself is fine.
    #[test]
    fn footprint_probe_rejects_corrupt_bodies() {
        let _env_lock = env_lock();
        let dir = temp_dir("fpbodies");
        let fp_dir = dir.join("Lib.pretty");
        std::fs::create_dir_all(&fp_dir).expect("mkdir lib");
        write(&fp_dir.join("R_0805.kicad_mod"), "(footprint \"R_0805\")");
        let project = dir.join("project");
        std::fs::create_dir_all(&project).expect("mkdir project");
        write(
            &project.join("fp-lib-table"),
            &format!(
                "(fp_lib_table (lib (name \"Lib\")(type \"KiCad\")(uri \"{}\")))",
                fp_dir.display()
            ),
        );

        let check = || {
            FootprintLibraryManager::load_with_global_table(
                &project.join("root.kicad_sch"),
                None,
            )
            .check("Lib:R_0805")
        };
        assert_eq!(check(), Ok(()));

        for (name, body) in [
            (
                "badnum",
                "(footprint \"X\" (fp_line (start x y) (end 1 1) (layer \"F.SilkS\") (width 0.1)))",
            ),
            ("unknown", "(footprint \"X\" (bogus_item (start 0 0)))"),
            (
                "badpad",
                "(footprint \"X\" (pad \"1\" smd rect (at 0 0) (size 1 1) (layers \"F.Cu\") (bogus_child 1)))",
            ),
            (
                "badtext",
                "(footprint \"X\" (fp_text user \"T\" (at 0 0) (bogus yes)))",
            ),
            ("wrongroot", "(not_a_footprint \"X\")"),
            (
                "badzone",
                "(footprint \"X\" (zone (layer \"F.Cu\") (bogus_child 1)))",
            ),
            (
                "badgroup",
                "(footprint \"X\" (group \"g\" (bogus_child 1)))",
            ),
            (
                "baddimension",
                "(footprint \"X\" (dimension (type bogus_type)))",
            ),
            (
                "badbarcode",
                "(footprint \"X\" (barcode (at 0 0) (bogus_child 1)))",
            ),
            (
                "badfilledzone",
                "(footprint \"X\" (zone (layer \"F.Cu\") (filled_polygon (layer \"F.Cu\"))))",
            ),
            (
                "badfillseg",
                "(footprint \"X\" (zone (layer \"F.Cu\") (fill_segments (pts (xy 0 0) (xy 1 1) (xy 2 2)))))",
            ),
            (
                "baddimstyle",
                "(footprint \"X\" (dimension (type aligned) (style (arrow_direction sideways))))",
            ),
            (
                "baddimformat",
                "(footprint \"X\" (dimension (type aligned) (format (bogus_token 1))))",
            ),
        ] {
            write(&fp_dir.join(format!("{name}.kicad_mod")), body);
            assert!(
                matches!(check(), Err(FootprintLinkError::MissingLibrary(_))),
                "{name} body must fail enumeration"
            );
            std::fs::remove_file(fp_dir.join(format!("{name}.kicad_mod"))).expect("cleanup");
        }
        assert_eq!(check(), Ok(()));

        let _ = std::fs::remove_dir_all(dir);
    }

    // upstream: PCB_IO_KICAD_LEGACY dispatch (EnumFromStr "Legacy",
    //   case-insensitive) — FootprintEnumerate via LP_CACHE::Load
    //   (PCBNEW-LibModule-V1 header + $MODULE blocks; EOF inside a module
    //   throws -> LOAD_ERROR), FootprintExists via the module map.
    #[test]
    fn footprint_check_dispatches_kicad_legacy_plugin() {
        let _env_lock = env_lock();
        let dir = temp_dir("legacydispatch");
        let project = dir.join("project");
        std::fs::create_dir_all(&project).expect("mkdir");
        write(
            &project.join("legacy.mod"),
            "PCBNEW-LibModule-V1\n#encoding utf-8\n$INDEX\nR_0805\n$EndINDEX\n$MODULE R_0805\nCd RA\nPo 0 0 0 15 0 0\n$EndMODULE\n$MODULE SOT-23\n$EndMODULE\n",
        );
        write(
            &project.join("truncated.mod"),
            "PCBNEW-LibModule-V1\n$MODULE R_0805\nPo 0 0 0 15 0 0\n",
        );
        write(&project.join("badheader.mod"), "NOPE-LibModule-V1\n$MODULE R_0805\n$EndMODULE\n");
        write(
            &project.join("fp-lib-table"),
            &format!(
                "(fp_lib_table (lib (name \"Old\")(type \"Legacy\")(uri \"{}\")) \
                 (lib (name \"Trunc\")(type \"Legacy\")(uri \"{}\")) \
                 (lib (name \"Bad\")(type \"legacy\")(uri \"{}\")) \
                 (lib (name \"OffOld\")(type \"Legacy\")(uri \"{}\")(disabled)))",
                project.join("legacy.mod").display(),
                project.join("truncated.mod").display(),
                project.join("badheader.mod").display(),
                project.join("legacy.mod").display(),
            ),
        );
        let manager = FootprintLibraryManager::load_with_global_table(
            &project.join("root.kicad_sch"),
            None,
        );

        assert_eq!(manager.check("Old:R_0805"), Ok(()));
        assert_eq!(manager.check("Old:SOT-23"), Ok(()));
        assert!(matches!(
            manager.check("Old:NOPE"),
            Err(FootprintLinkError::MissingFootprint { .. })
        ));
        // Truncated module (EOF inside $MODULE) and bad header both fail
        // the enumerate probe -> NO_LIBRARY. Type spelling is
        // case-insensitive (EnumFromStr CmpNoCase).
        assert!(matches!(
            manager.check("Trunc:R_0805"),
            Err(FootprintLinkError::MissingLibrary(_))
        ));
        assert!(matches!(
            manager.check("Bad:R_0805"),
            Err(FootprintLinkError::MissingLibrary(_))
        ));
        assert!(matches!(
            manager.check("OffOld:R_0805"),
            Err(FootprintLinkError::DisabledLibrary(_))
        ));

        let _ = std::fs::remove_dir_all(dir);
    }

    // upstream: PCB_IO_EAGLE dispatch (EnumFromStr "Eagle",
    //   case-insensitive) — FootprintEnumerate via cacheLib() swallows
    //   every load error (LoadOne always LOADED; missing/garbage files
    //   enumerate empty), FootprintExists via template map lookup.
    //   Verified against kicad-cli 10.0.0 ERC probes (missing file,
    //   garbage, malformed XML, empty <layers/>, EAGLE/eagle spellings).
    #[test]
    fn footprint_check_dispatches_eagle_plugin() {
        let _env_lock = env_lock();
        let dir = temp_dir("eagledispatchfp");
        let project = dir.join("project");
        std::fs::create_dir_all(&project).expect("mkdir");
        let layered_lbr = r#"<?xml version="1.0" encoding="utf-8"?>
<eagle version="6.2">
<drawing>
<layers>
<layer number="1" name="Top" color="4" fill="1" visible="yes" active="yes"/>
<layer number="17" name="Pads" color="2" fill="1" visible="yes" active="yes"/>
</layers>
<library>
<packages>
<package name="FOO"><description>test</description></package>
<package name="BAR"/>
</packages>
</library>
</drawing>
</eagle>
"#;
        let layerless_lbr = r#"<?xml version="1.0" encoding="utf-8"?>
<eagle version="6.2">
<drawing>
<layers/>
<library>
<packages>
<package name="FOO"><description>test</description></package>
</packages>
</library>
</drawing>
</eagle>
"#;
        write(&project.join("good.lbr"), layered_lbr);
        write(&project.join("layerless.lbr"), layerless_lbr);
        write(&project.join("garbage.lbr"), "this is not xml at all\n");
        write(
            &project.join("fp-lib-table"),
            &format!(
                "(fp_lib_table (lib (name \"Good\")(type \"Eagle\")(uri \"{}\")) \
                 (lib (name \"Upper\")(type \"EAGLE\")(uri \"{}\")) \
                 (lib (name \"Lower\")(type \"eagle\")(uri \"{}\")) \
                 (lib (name \"NoLayers\")(type \"Eagle\")(uri \"{}\")) \
                 (lib (name \"Missing\")(type \"Eagle\")(uri \"{}\")) \
                 (lib (name \"Garbage\")(type \"Eagle\")(uri \"{}\")) \
                 (lib (name \"OffGood\")(type \"Eagle\")(uri \"{}\")(disabled)))",
                project.join("good.lbr").display(),
                project.join("good.lbr").display(),
                project.join("good.lbr").display(),
                project.join("layerless.lbr").display(),
                project.join("absent.lbr").display(),
                project.join("garbage.lbr").display(),
                project.join("good.lbr").display(),
            ),
        );
        let manager = FootprintLibraryManager::load_with_global_table(
            &project.join("root.kicad_sch"),
            None,
        );

        assert_eq!(manager.check("Good:FOO"), Ok(()));
        assert_eq!(manager.check("Good:BAR"), Ok(()));
        assert_eq!(manager.check("Upper:FOO"), Ok(()));
        assert_eq!(manager.check("Lower:FOO"), Ok(()));
        // cacheLib swallows load errors: missing/garbage/layerless
        // libraries settle LOADED and report MissingFootprint, never
        // MissingLibrary (kicad-cli verified)
        for identifier in ["Good:NOPE", "NoLayers:FOO", "Missing:FOO", "Garbage:FOO"] {
            assert!(
                matches!(
                    manager.check(identifier),
                    Err(FootprintLinkError::MissingFootprint { .. })
                ),
                "{identifier}"
            );
        }
        assert!(matches!(
            manager.check("OffGood:FOO"),
            Err(FootprintLinkError::DisabledLibrary(_))
        ));

        let _ = std::fs::remove_dir_all(dir);
    }

    // upstream: PCB_IO_GEDA dispatch (EnumFromStr "gEDA / Lepton EDA",
    //   case-insensitive) — FootprintEnumerate over a directory of .fp
    //   files via GPCB_FPL_CACHE::Load (any parse error aggregates and
    //   fails enumeration -> LOAD_ERROR); FootprintExists via the cache
    //   map keyed by filename stem. Short spelling "gEDA" is unknown.
    //   Note: kicad-cli 10.0.0 segfaults on a garbage .fp during ERC
    //   (uncaught throw from validateCache in the exists path); ki2
    //   reports the LoadOne LOAD_ERROR instead — recorded divergence.
    #[test]
    fn footprint_check_dispatches_geda_plugin() {
        let _env_lock = env_lock();
        let dir = temp_dir("gedadispatchfp");
        let project = dir.join("project");
        let good = project.join("goodlib");
        let mixed = project.join("mixedlib");
        let bad = project.join("badlib");
        let empty = project.join("emptylib");
        for lib in [&good, &mixed, &bad, &empty] {
            std::fs::create_dir_all(lib).expect("mkdir");
        }
        let fp_ok = "Element [\"test desc\" \"FOO\" \"VAL**\" 0 0 0 100 0 0]\n)\n";
        write(&good.join("FOO.fp"), fp_ok);
        write(&mixed.join("FOO.fp"), fp_ok);
        write(&mixed.join("BAD.fp"), "garbage line\n");
        write(&bad.join("FOO.fp"), "garbage line\n");
        write(
            &project.join("fp-lib-table"),
            &format!(
                "(fp_lib_table (lib (name \"Good\")(type \"gEDA / Lepton EDA\")(uri \"{}\")) \
                 (lib (name \"Upper\")(type \"GEDA / LEPTON EDA\")(uri \"{}\")) \
                 (lib (name \"Short\")(type \"gEDA\")(uri \"{}\")) \
                 (lib (name \"Mixed\")(type \"gEDA / Lepton EDA\")(uri \"{}\")) \
                 (lib (name \"Bad\")(type \"gEDA / Lepton EDA\")(uri \"{}\")) \
                 (lib (name \"Empty\")(type \"gEDA / Lepton EDA\")(uri \"{}\")) \
                 (lib (name \"Absent\")(type \"gEDA / Lepton EDA\")(uri \"{}\")) \
                 (lib (name \"OffGood\")(type \"gEDA / Lepton EDA\")(uri \"{}\")(disabled)))",
                good.display(),
                good.display(),
                good.display(),
                mixed.display(),
                bad.display(),
                empty.display(),
                project.join("absentlib").display(),
                good.display(),
            ),
        );
        let manager = FootprintLibraryManager::load_with_global_table(
            &project.join("root.kicad_sch"),
            None,
        );

        assert_eq!(manager.check("Good:FOO"), Ok(()));
        assert_eq!(manager.check("Upper:FOO"), Ok(()));
        assert!(matches!(
            manager.check("Good:NOPE"),
            Err(FootprintLinkError::MissingFootprint { .. })
        ));
        assert!(matches!(
            manager.check("Empty:FOO"),
            Err(FootprintLinkError::MissingFootprint { .. })
        ));
        // Short spelling is an unknown plugin type; missing directory,
        // garbage .fp, and a valid+garbage mix all fail enumeration.
        for identifier in ["Short:FOO", "Mixed:FOO", "Bad:FOO", "Absent:FOO"] {
            assert!(
                matches!(
                    manager.check(identifier),
                    Err(FootprintLinkError::MissingLibrary(_))
                ),
                "{identifier}"
            );
        }
        assert!(matches!(
            manager.check("OffGood:FOO"),
            Err(FootprintLinkError::DisabledLibrary(_))
        ));

        let _ = std::fs::remove_dir_all(dir);
    }

    // upstream: PCB_IO_ALTIUM_DESIGNER dispatch (registered name
    //   "Altium Designer", case-insensitive) — .PcbLib compound files
    //   enumerate via the Library/Data index over Parameters PATTERN
    //   names; bad/missing compound files fail LoadOne, other suffixes
    //   load empty. Circuit Maker/Studio inherit the base
    //   NOT_IMPLEMENTED enumerate -> LOAD_ERROR. Verified against
    //   kicad-cli 10.0.0 ERC probes (upstream Tracks.v6.PcbLib);
    //   note upstream FootprintLoad throws on a template miss (ERC
    //   job aborts) where ki2 reports MissingFootprint.
    #[test]
    fn footprint_check_dispatches_altium_designer_plugin() {
        let _env_lock = env_lock();
        let dir = temp_dir("altiumdispatchfp");
        let project = dir.join("project");
        std::fs::create_dir_all(&project).expect("mkdir");

        fn record(text: &str) -> Vec<u8> {
            let mut payload = text.as_bytes().to_vec();
            payload.push(0);
            let mut out = (payload.len() as u32).to_le_bytes().to_vec();
            out.extend_from_slice(&payload);
            out
        }
        fn dir_entry(
            name: &str,
            obj_type: u8,
            start: i32,
            size: u64,
            left: i32,
            right: i32,
            child: i32,
        ) -> Vec<u8> {
            let mut entry = vec![0u8; 128];
            let mut units: Vec<u8> = Vec::new();
            for unit in name.encode_utf16().chain(std::iter::once(0)) {
                units.extend_from_slice(&unit.to_le_bytes());
            }
            entry[..units.len()].copy_from_slice(&units);
            entry[64..66].copy_from_slice(&(units.len() as u16).to_le_bytes());
            entry[66] = obj_type;
            entry[68..72].copy_from_slice(&left.to_le_bytes());
            entry[72..76].copy_from_slice(&right.to_le_bytes());
            entry[76..80].copy_from_slice(&child.to_le_bytes());
            entry[116..120].copy_from_slice(&start.to_le_bytes());
            entry[120..128].copy_from_slice(&size.to_le_bytes());
            entry
        }
        // Minimal .PcbLib: Library/Data index (count 1 -> "FOO") and
        // FOO/Parameters with PATTERN=FOO (mini-sector streams).
        let write_pcblib = |path: &Path, with_data: bool| {
            let mut data_stream = record("");
            data_stream.extend_from_slice(&1u32.to_le_bytes());
            data_stream.extend_from_slice(&4u32.to_le_bytes());
            data_stream.extend_from_slice(&[3, b'F', b'O', b'O']);
            let params_stream = record("|PATTERN=FOO|");
            let streams: Vec<&[u8]> = if with_data {
                vec![&data_stream, &params_stream]
            } else {
                vec![&params_stream]
            };
            let mut mini_container: Vec<u8> = Vec::new();
            let mut mini_fat: Vec<i32> = Vec::new();
            let mut stream_starts = Vec::new();
            for content in &streams {
                let start = (mini_container.len() / 64) as i32;
                stream_starts.push(start);
                let sectors = content.chunks(64).count().max(1);
                for i in 0..sectors {
                    let chunk = &content[i * 64..((i + 1) * 64).min(content.len())];
                    mini_container.extend_from_slice(chunk);
                    mini_container.resize(mini_container.len() + (64 - chunk.len()), 0);
                    mini_fat.push(if i + 1 == sectors { -2 } else { start + i as i32 + 1 });
                }
            }
            while mini_container.len() % 512 != 0 {
                mini_container.push(0);
            }
            // Sectors: 0-1=directory (5 entries + padding), 2=mini
            // container, 3=miniFAT, 4=FAT.
            let mut fat = vec![0xFFFF_FFFFu32; 128];
            fat[0] = 1;
            fat[1] = 0xFFFF_FFFE;
            fat[2] = 0xFFFF_FFFE;
            fat[3] = 0xFFFF_FFFE;
            fat[4] = 0xFFFF_FFFD;
            let mut minifat_sector = vec![0xFFu8; 512];
            for (i, value) in mini_fat.iter().enumerate() {
                minifat_sector[i * 4..i * 4 + 4].copy_from_slice(&value.to_le_bytes());
            }
            let mut fat_sector = vec![0xFFu8; 512];
            for (i, value) in fat.iter().enumerate() {
                fat_sector[i * 4..i * 4 + 4].copy_from_slice(&value.to_le_bytes());
            }
            let no_stream: i32 = -1;
            let (data_start, params_start) = if with_data {
                (stream_starts[0], stream_starts[1])
            } else {
                (0, stream_starts[0])
            };
            let mut directory = Vec::new();
            directory.extend(dir_entry("Root Entry", 5, 2, mini_container.len() as u64, no_stream, no_stream, 1));
            directory.extend(dir_entry("Library", 1, 0, 0, no_stream, 3, 2));
            directory.extend(dir_entry("Data", 2, data_start, if with_data { data_stream.len() as u64 } else { 0 }, no_stream, no_stream, no_stream));
            directory.extend(dir_entry("FOO", 1, 0, 0, no_stream, no_stream, 4));
            directory.extend(dir_entry("Parameters", 2, params_start, params_stream.len() as u64, no_stream, no_stream, no_stream));
            directory.resize(1024, 0);

            let mut header = vec![0u8; 512];
            header[..8].copy_from_slice(&[0xD0, 0xCF, 0x11, 0xE0, 0xA1, 0xB1, 0x1A, 0xE1]);
            header[24..26].copy_from_slice(&0x003Eu16.to_le_bytes());
            header[26..28].copy_from_slice(&0x0003u16.to_le_bytes());
            header[28..30].copy_from_slice(&0xFFFEu16.to_le_bytes());
            header[30..32].copy_from_slice(&9u16.to_le_bytes());
            header[32..34].copy_from_slice(&6u16.to_le_bytes());
            header[44..48].copy_from_slice(&1u32.to_le_bytes());
            header[56..60].copy_from_slice(&4096u32.to_le_bytes());
            header[60..64].copy_from_slice(&3u32.to_le_bytes());
            header[64..68].copy_from_slice(&1u32.to_le_bytes());
            header[68..72].copy_from_slice(&0xFFFF_FFFEu32.to_le_bytes());
            header[76..80].copy_from_slice(&4u32.to_le_bytes());
            for i in 1..109 {
                header[76 + i * 4..76 + i * 4 + 4].copy_from_slice(&0xFFFF_FFFFu32.to_le_bytes());
            }
            let mut file = header;
            file.extend_from_slice(&directory);
            file.extend_from_slice(&mini_container);
            file.extend_from_slice(&minifat_sector);
            file.extend_from_slice(&fat_sector);
            std::fs::write(path, file).expect("write pcblib");
        };

        write_pcblib(&project.join("good.PcbLib"), true);
        write_pcblib(&project.join("nodata.PcbLib"), false);
        write_pcblib(&project.join("wrong.txt"), true);
        write(&project.join("garbage.PcbLib"), "not a compound file\n");
        write(
            &project.join("fp-lib-table"),
            &format!(
                "(fp_lib_table (lib (name \"Good\")(type \"Altium Designer\")(uri \"{}\")) \
                 (lib (name \"Lower\")(type \"altium designer\")(uri \"{}\")) \
                 (lib (name \"Maker\")(type \"Altium Circuit Maker\")(uri \"{}\")) \
                 (lib (name \"Short\")(type \"Altium\")(uri \"{}\")) \
                 (lib (name \"NoData\")(type \"Altium Designer\")(uri \"{}\")) \
                 (lib (name \"Garbage\")(type \"Altium Designer\")(uri \"{}\")) \
                 (lib (name \"Absent\")(type \"Altium Designer\")(uri \"{}\")) \
                 (lib (name \"Txt\")(type \"Altium Designer\")(uri \"{}\")) \
                 (lib (name \"OffGood\")(type \"Altium Designer\")(uri \"{}\")(disabled)))",
                project.join("good.PcbLib").display(),
                project.join("good.PcbLib").display(),
                project.join("good.PcbLib").display(),
                project.join("good.PcbLib").display(),
                project.join("nodata.PcbLib").display(),
                project.join("garbage.PcbLib").display(),
                project.join("absent.PcbLib").display(),
                project.join("wrong.txt").display(),
                project.join("good.PcbLib").display(),
            ),
        );
        let manager = FootprintLibraryManager::load_with_global_table(
            &project.join("root.kicad_sch"),
            None,
        );

        assert_eq!(manager.check("Good:FOO"), Ok(()));
        assert_eq!(manager.check("Lower:FOO"), Ok(()));
        assert!(matches!(
            manager.check("Good:NOPE"),
            Err(FootprintLinkError::MissingFootprint { .. })
        ));
        // Wrong suffix loads as an empty library -> MissingFootprint
        assert!(matches!(
            manager.check("Txt:FOO"),
            Err(FootprintLinkError::MissingFootprint { .. })
        ));
        for identifier in ["Maker:FOO", "Short:FOO", "NoData:FOO", "Garbage:FOO", "Absent:FOO"] {
            assert!(
                matches!(
                    manager.check(identifier),
                    Err(FootprintLinkError::MissingLibrary(_))
                ),
                "{identifier}"
            );
        }
        assert!(matches!(
            manager.check("OffGood:FOO"),
            Err(FootprintLinkError::DisabledLibrary(_))
        ));

        let _ = std::fs::remove_dir_all(dir);
    }

    // Minimal stored-entry ZIP writer for container tests (local +
    // central headers + EOCD; CRC fields zero — ki2's reader ignores
    // them, matching wxZipInputStream's sequential tolerance here).
    fn write_test_zip(path: &Path, entries: &[(&str, &[u8])]) {
        fn u16le(v: u16) -> [u8; 2] {
            v.to_le_bytes()
        }
        fn u32le(v: u32) -> [u8; 4] {
            v.to_le_bytes()
        }
        let mut out: Vec<u8> = Vec::new();
        let mut central: Vec<u8> = Vec::new();
        for (name, data) in entries {
            let local_off = out.len() as u32;
            out.extend_from_slice(&0x0403_4b50u32.to_le_bytes());
            out.extend_from_slice(&u16le(20));
            out.extend_from_slice(&u16le(0));
            out.extend_from_slice(&u16le(0));
            out.extend_from_slice(&u16le(0));
            out.extend_from_slice(&u16le(0));
            out.extend_from_slice(&u32le(0));
            out.extend_from_slice(&u32le(data.len() as u32));
            out.extend_from_slice(&u32le(data.len() as u32));
            out.extend_from_slice(&u16le(name.len() as u16));
            out.extend_from_slice(&u16le(0));
            out.extend_from_slice(name.as_bytes());
            out.extend_from_slice(data);
            central.extend_from_slice(&0x0201_4b50u32.to_le_bytes());
            central.extend_from_slice(&u16le(20));
            central.extend_from_slice(&u16le(20));
            central.extend_from_slice(&u16le(0));
            central.extend_from_slice(&u16le(0));
            central.extend_from_slice(&u16le(0));
            central.extend_from_slice(&u16le(0));
            central.extend_from_slice(&u32le(0));
            central.extend_from_slice(&u32le(data.len() as u32));
            central.extend_from_slice(&u32le(data.len() as u32));
            central.extend_from_slice(&u16le(name.len() as u16));
            central.extend_from_slice(&u16le(0));
            central.extend_from_slice(&u16le(0));
            central.extend_from_slice(&u16le(0));
            central.extend_from_slice(&u16le(0));
            central.extend_from_slice(&u32le(0));
            central.extend_from_slice(&u32le(local_off));
            central.extend_from_slice(name.as_bytes());
        }
        let cd_off = out.len() as u32;
        out.extend_from_slice(&central);
        out.extend_from_slice(&0x0605_4b50u32.to_le_bytes());
        out.extend_from_slice(&u16le(0));
        out.extend_from_slice(&u16le(0));
        out.extend_from_slice(&u16le(entries.len() as u16));
        out.extend_from_slice(&u16le(entries.len() as u16));
        out.extend_from_slice(&u32le(central.len() as u32));
        out.extend_from_slice(&u32le(cd_off));
        out.extend_from_slice(&u16le(0));
        std::fs::write(path, out).expect("write zip");
    }

    // ZIP64 variant of write_test_zip: sentinel classic size/offset
    // fields with real values in the 0x0001 extra, plus ZIP64 EOCD
    // locator + record carrying sentinel count/offset
    fn write_test_zip64(path: &Path, entries: &[(&str, &[u8])]) {
        fn u16le(v: u16) -> [u8; 2] {
            v.to_le_bytes()
        }
        fn u32le(v: u32) -> [u8; 4] {
            v.to_le_bytes()
        }
        fn u64le(v: u64) -> [u8; 8] {
            v.to_le_bytes()
        }
        let mut out: Vec<u8> = Vec::new();
        let mut central: Vec<u8> = Vec::new();
        for (name, data) in entries {
            let local_off = out.len() as u64;
            let mut local_extra = Vec::new();
            local_extra.extend_from_slice(&u16le(0x0001));
            local_extra.extend_from_slice(&u16le(16));
            local_extra.extend_from_slice(&u64le(data.len() as u64));
            local_extra.extend_from_slice(&u64le(data.len() as u64));
            out.extend_from_slice(&u32le(0x0403_4b50));
            out.extend_from_slice(&u16le(45));
            out.extend_from_slice(&u16le(0));
            out.extend_from_slice(&u16le(0));
            out.extend_from_slice(&u16le(0));
            out.extend_from_slice(&u16le(0));
            out.extend_from_slice(&u32le(0));
            out.extend_from_slice(&u32le(0xFFFF_FFFF));
            out.extend_from_slice(&u32le(0xFFFF_FFFF));
            out.extend_from_slice(&u16le(name.len() as u16));
            out.extend_from_slice(&u16le(local_extra.len() as u16));
            out.extend_from_slice(name.as_bytes());
            out.extend_from_slice(&local_extra);
            out.extend_from_slice(data);
            let mut central_extra = Vec::new();
            central_extra.extend_from_slice(&u16le(0x0001));
            central_extra.extend_from_slice(&u16le(24));
            central_extra.extend_from_slice(&u64le(data.len() as u64));
            central_extra.extend_from_slice(&u64le(data.len() as u64));
            central_extra.extend_from_slice(&u64le(local_off));
            central.extend_from_slice(&u32le(0x0201_4b50));
            central.extend_from_slice(&u16le(45));
            central.extend_from_slice(&u16le(45));
            central.extend_from_slice(&u16le(0));
            central.extend_from_slice(&u16le(0));
            central.extend_from_slice(&u16le(0));
            central.extend_from_slice(&u16le(0));
            central.extend_from_slice(&u32le(0));
            central.extend_from_slice(&u32le(0xFFFF_FFFF));
            central.extend_from_slice(&u32le(0xFFFF_FFFF));
            central.extend_from_slice(&u16le(name.len() as u16));
            central.extend_from_slice(&u16le(central_extra.len() as u16));
            central.extend_from_slice(&u16le(0));
            central.extend_from_slice(&u16le(0));
            central.extend_from_slice(&u16le(0));
            central.extend_from_slice(&u32le(0));
            central.extend_from_slice(&u32le(0xFFFF_FFFF));
            central.extend_from_slice(name.as_bytes());
            central.extend_from_slice(&central_extra);
        }
        let cd_off = out.len() as u64;
        out.extend_from_slice(&central);
        let rec_off = out.len() as u64;
        out.extend_from_slice(&u32le(0x0606_4b50));
        out.extend_from_slice(&u64le(44));
        out.extend_from_slice(&u16le(45));
        out.extend_from_slice(&u16le(45));
        out.extend_from_slice(&u32le(0));
        out.extend_from_slice(&u32le(0));
        out.extend_from_slice(&u64le(entries.len() as u64));
        out.extend_from_slice(&u64le(entries.len() as u64));
        out.extend_from_slice(&u64le(central.len() as u64));
        out.extend_from_slice(&u64le(cd_off));
        out.extend_from_slice(&u32le(0x0706_4b50));
        out.extend_from_slice(&u32le(0));
        out.extend_from_slice(&u64le(rec_off));
        out.extend_from_slice(&u32le(1));
        out.extend_from_slice(&u32le(0x0605_4b50));
        out.extend_from_slice(&u16le(0));
        out.extend_from_slice(&u16le(0));
        out.extend_from_slice(&u16le(0xFFFF));
        out.extend_from_slice(&u16le(0xFFFF));
        out.extend_from_slice(&u32le(0xFFFF_FFFF));
        out.extend_from_slice(&u32le(0xFFFF_FFFF));
        out.extend_from_slice(&u16le(0));
        std::fs::write(path, out).expect("write zip64");
    }

    // upstream: wxZipInputStream ZIP64 reading (EOCD64 locator/record +
    //   0x0001 extras) behind the EasyEDA container recursion —
    //   verified against kicad-cli with a hand-crafted ZIP64 archive
    #[test]
    fn footprint_check_dispatches_easyeda_std_zip64_containers() {
        let _env_lock = env_lock();
        let dir = temp_dir("easyedastdzip64fp");
        let project = dir.join("project");
        std::fs::create_dir_all(&project).expect("mkdir");
        let board = br#"{"docType":3,"head":{"docType":3},"shape":["LIB~1~2~package`FOO`y`z"]}"#;
        write_test_zip64(&project.join("lib.zip"), &[("board.json", board)]);
        let symdoc = br#"{"docType":2,"head":{"docType":2,"x":100,"y":200,"c_para":{"name":"R","pre":"R1","link":"http://example.com"}},"shape":["P~none~4~1~90~110~0^^90~110^^M90 110 h30^^1~90~100~7~A^^1~95~115~7~1"]}"#;
        write_test_zip64(&project.join("sym.zip"), &[("sym.json", symdoc)]);
        write(
            &project.join("fp-lib-table"),
            &format!(
                "(fp_lib_table (lib (name \"Zipped64\")(type \"EasyEDA / JLCEDA Std\")(uri \"{}\")))",
                project.join("lib.zip").display()
            ),
        );
        write(
            &project.join("sym-lib-table"),
            &format!(
                "(sym_lib_table (lib (name \"Zipped64\")(type \"EasyEDA (JLCEDA) Std\")(uri \"{}\")))",
                project.join("sym.zip").display()
            ),
        );
        let fp_manager = FootprintLibraryManager::load_with_global_table(
            &project.join("root.kicad_sch"),
            None,
        );
        assert_eq!(fp_manager.check("Zipped64:FOO"), Ok(()));
        assert!(matches!(
            fp_manager.check("Zipped64:NOPE"),
            Err(FootprintLinkError::MissingFootprint { .. })
        ));
        let sym_manager = SymbolLibraryManager::load_with_global_table(
            &project.join("root.kicad_sch"),
            None,
        );
        assert!(matches!(
            sym_manager.resolve("Zipped64"),
            SymbolLibraryLocation::Available(_)
        ));
        let loaded = crate::parser::load_flattened_symbol_library_symbol(
            &project.join("sym.zip"),
            "Zipped64",
            "R",
        )
        .expect("load zip64 symbol")
        .expect("symbol present in zip64");
        assert_eq!(loaded.lib_id, "Zipped64:R");

        let _ = std::fs::remove_dir_all(dir);
    }

    // upstream: PCB_IO_EASYEDA::FindBoardInStream() .zip recursion —
    //   entries are dispatched by name suffix (.json documents,
    //   nested .zip containers), first PCB-ish document wins
    #[test]
    fn footprint_check_dispatches_easyeda_std_zip_containers() {
        let _env_lock = env_lock();
        let dir = temp_dir("easyedastdzipfp");
        let project = dir.join("project");
        std::fs::create_dir_all(&project).expect("mkdir");
        let board = br#"{"docType":3,"head":{"docType":3},"shape":["LIB~1~2~package`FOO`y`z"]}"#;
        write_test_zip(&project.join("lib.zip"), &[("board.json", board)]);
        // Nested container: outer zip holds an inner zip with the board.
        let inner_path = project.join("inner.zip");
        write_test_zip(&inner_path, &[("deep/board.json", board)]);
        let inner_bytes = std::fs::read(&inner_path).expect("read inner zip");
        write_test_zip(&project.join("nested.zip"), &[("inner.zip", &inner_bytes)]);
        write_test_zip(&project.join("empty.zip"), &[("readme.txt", b"hello")]);
        write(
            &project.join("fp-lib-table"),
            &format!(
                "(fp_lib_table (lib (name \"Zipped\")(type \"EasyEDA / JLCEDA Std\")(uri \"{}\")) \
                 (lib (name \"Nested\")(type \"EasyEDA / JLCEDA Std\")(uri \"{}\")) \
                 (lib (name \"Empty\")(type \"EasyEDA / JLCEDA Std\")(uri \"{}\")))",
                project.join("lib.zip").display(),
                project.join("nested.zip").display(),
                project.join("empty.zip").display(),
            ),
        );
        let manager = FootprintLibraryManager::load_with_global_table(
            &project.join("root.kicad_sch"),
            None,
        );
        assert_eq!(manager.check("Zipped:FOO"), Ok(()));
        assert_eq!(manager.check("Nested:FOO"), Ok(()));
        assert!(matches!(
            manager.check("Zipped:NOPE"),
            Err(FootprintLinkError::MissingFootprint { .. })
        ));
        assert!(matches!(
            manager.check("Empty:FOO"),
            Err(FootprintLinkError::MissingLibrary(_))
        ));

        let _ = std::fs::remove_dir_all(dir);
    }

    // upstream: PCB_IO_EASYEDAPRO::FootprintEnumerate()/FootprintLoad()
    //   .elibz/.epro/.zip branch — ReadProjectOrDeviceFile finds the
    //   first project.json/device.json/footprint.json/symbol.json
    //   entry; existence needs a title match plus a same-uuid .efoo
    //   entry (native throws/aborts on misses; ki2 reports
    //   MissingFootprint/MissingLibrary instead)
    #[test]
    fn footprint_check_dispatches_easyeda_pro_zip_containers() {
        let _env_lock = env_lock();
        let dir = temp_dir("easyedaprozipfp");
        let project = dir.join("project");
        std::fs::create_dir_all(&project).expect("mkdir");
        let project_json =
            br#"{"footprints":{"uuid-1":{"display_title":"FOO"},"uuid-2":{"title":"BAR"}}}"#;
        let efoo = b"[\"ATTR\",0,0,0,0,0,0,\"Footprint\",\"FOO\"]\n";
        write_test_zip(
            &project.join("good.elibz"),
            &[("project.json", project_json), ("uuid-1.efoo", efoo)],
        );
        write_test_zip(
            &project.join("titleonly.elibz"),
            &[("project.json", project_json)],
        );
        write_test_zip(&project.join("empty.elibz"), &[("readme.txt", b"hello")]);
        write(
            &project.join("fp-lib-table"),
            &format!(
                "(fp_lib_table (lib (name \"Good\")(type \"EasyEDA / JLCEDA Pro\")(uri \"{}\")) \
                 (lib (name \"TitleOnly\")(type \"EasyEDA / JLCEDA Pro\")(uri \"{}\")) \
                 (lib (name \"Empty\")(type \"EasyEDA / JLCEDA Pro\")(uri \"{}\")))",
                project.join("good.elibz").display(),
                project.join("titleonly.elibz").display(),
                project.join("empty.elibz").display(),
            ),
        );
        let manager = FootprintLibraryManager::load_with_global_table(
            &project.join("root.kicad_sch"),
            None,
        );
        assert_eq!(manager.check("Good:FOO"), Ok(()));
        // Title BAR matches the map but has no .efoo entry -> miss
        assert!(matches!(
            manager.check("Good:BAR"),
            Err(FootprintLinkError::MissingFootprint { .. })
        ));
        assert!(matches!(
            manager.check("TitleOnly:FOO"),
            Err(FootprintLinkError::MissingFootprint { .. })
        ));
        assert!(matches!(
            manager.check("Empty:FOO"),
            Err(FootprintLinkError::MissingLibrary(_))
        ));

        let _ = std::fs::remove_dir_all(dir);
    }

    // Generalized minimal CFB writer for container tests: explicit
    // directory entries (name, type, left/right/child, stream bytes);
    // mini-stream only, single miniFAT/FAT sectors (fixtures small)
    fn write_test_cfb(
        path: &Path,
        entries: &[(String, u8, i32, i32, i32, Option<Vec<u8>>) ],
    ) {
        fn dir_entry(
            name: &str,
            obj_type: u8,
            start: i32,
            size: u64,
            left: i32,
            right: i32,
            child: i32,
        ) -> Vec<u8> {
            let mut entry = vec![0u8; 128];
            let mut units: Vec<u8> = Vec::new();
            for unit in name.encode_utf16().chain(std::iter::once(0)) {
                units.extend_from_slice(&unit.to_le_bytes());
            }
            entry[..units.len()].copy_from_slice(&units);
            entry[64..66].copy_from_slice(&(units.len() as u16).to_le_bytes());
            entry[66] = obj_type;
            entry[68..72].copy_from_slice(&left.to_le_bytes());
            entry[72..76].copy_from_slice(&right.to_le_bytes());
            entry[76..80].copy_from_slice(&child.to_le_bytes());
            entry[116..120].copy_from_slice(&start.to_le_bytes());
            entry[120..128].copy_from_slice(&size.to_le_bytes());
            entry
        }
        let mut mini_container: Vec<u8> = Vec::new();
        let mut mini_fat: Vec<i32> = Vec::new();
        let mut starts: Vec<i32> = Vec::new();
        for entry in entries {
            match &entry.5 {
                Some(content) => {
                    let start = (mini_container.len() / 64) as i32;
                    starts.push(start);
                    let sectors = content.chunks(64).count().max(1);
                    for i in 0..sectors {
                        let chunk = &content[i * 64..((i + 1) * 64).min(content.len())];
                        mini_container.extend_from_slice(chunk);
                        mini_container.resize(mini_container.len() + (64 - chunk.len()), 0);
                        mini_fat.push(if i + 1 == sectors { -2 } else { start + i as i32 + 1 });
                    }
                }
                None => starts.push(0),
            }
        }
        while mini_container.len() % 512 != 0 {
            mini_container.push(0);
        }
        let dir_sectors = (entries.len() * 128).div_ceil(512).max(1);
        let mini_sector = dir_sectors as i32;
        let mini_sector_count = (mini_container.len() / 512).max(1) as i32;
        let minifat_sector = mini_sector + mini_sector_count;
        let fat_sector = minifat_sector + 1;
        let mut fat = vec![0xFFFF_FFFFu32; 128];
        for i in 0..dir_sectors {
            fat[i] = if i + 1 < dir_sectors { (i + 1) as u32 } else { 0xFFFF_FFFE };
        }
        for s in mini_sector..fat_sector {
            fat[s as usize] = if s + 1 < fat_sector { (s + 1) as u32 } else { 0xFFFF_FFFE };
        }
        fat[fat_sector as usize] = 0xFFFF_FFFD;
        let mut minifat_sector_bytes = vec![0xFFu8; 512];
        for (i, value) in mini_fat.iter().enumerate() {
            minifat_sector_bytes[i * 4..i * 4 + 4].copy_from_slice(&value.to_le_bytes());
        }
        let mut fat_sector_bytes = vec![0xFFu8; 512];
        for (i, value) in fat.iter().enumerate() {
            fat_sector_bytes[i * 4..i * 4 + 4].copy_from_slice(&value.to_le_bytes());
        }
        let mut directory = Vec::new();
        for (entry_index, (name, obj_type, left, right, child, data)) in
            entries.iter().enumerate()
        {
            let (start, size) = match data {
                Some(content) => (starts[entry_index], content.len() as u64),
                None => (0, 0),
            };
            let start = if *obj_type == 5 { mini_sector } else { start };
            let size = if *obj_type == 5 {
                mini_container.len() as u64
            } else {
                size
            };
            directory.extend(dir_entry(name, *obj_type, start, size, *left, *right, *child));
        }
        directory.resize(dir_sectors * 512, 0);
        let mut header = vec![0u8; 512];
        header[..8].copy_from_slice(&[0xD0, 0xCF, 0x11, 0xE0, 0xA1, 0xB1, 0x1A, 0xE1]);
        header[24..26].copy_from_slice(&0x003Eu16.to_le_bytes());
        header[26..28].copy_from_slice(&0x0003u16.to_le_bytes());
        header[28..30].copy_from_slice(&0xFFFEu16.to_le_bytes());
        header[30..32].copy_from_slice(&9u16.to_le_bytes());
        header[32..34].copy_from_slice(&6u16.to_le_bytes());
        header[44..48].copy_from_slice(&1u32.to_le_bytes());
        header[56..60].copy_from_slice(&4096u32.to_le_bytes());
        header[60..64].copy_from_slice(&minifat_sector.to_le_bytes());
        header[64..68].copy_from_slice(&1u32.to_le_bytes());
        header[68..72].copy_from_slice(&0xFFFF_FFFEu32.to_le_bytes());
        header[76..80].copy_from_slice(&fat_sector.to_le_bytes());
        for i in 1..109 {
            header[76 + i * 4..76 + i * 4 + 4].copy_from_slice(&0xFFFF_FFFFu32.to_le_bytes());
        }
        let mut file = header;
        file.extend_from_slice(&directory);
        file.extend_from_slice(&mini_container);
        file.extend_from_slice(&minifat_sector_bytes);
        file.extend_from_slice(&fat_sector_bytes);
        std::fs::write(path, file).expect("write cfb");
    }

    fn test_record(text: &str) -> Vec<u8> {
        let mut payload = text.as_bytes().to_vec();
        payload.push(0);
        let mut out = (payload.len() as u32).to_le_bytes().to_vec();
        out.extend_from_slice(&payload);
        out
    }

    // upstream: ALTIUM_COMPOUND_FILE::DecodeIntLibStream() behind
    //   SCH_IO_ALTIUM (.SchLib streams) and
    //   PCB_IO_ALTIUM_DESIGNER (.PcbLib streams) IntLib loading —
    //   0x00 raw / 0x02 zlib nested compound files; verified against
    //   kicad-cli with synthetic containers (PCBLib-first storage
    //   order; native traversal misses a PCBLib right-sibling after
    //   SchLib in hand-built trees, a fixture-order artifact)
    #[test]
    fn altium_intlib_containers_dispatch() {
        let _env_lock = env_lock();
        let dir = temp_dir("altiumintlib");
        let project = dir.join("project");
        std::fs::create_dir_all(&project).expect("mkdir");

        // Inner .SchLib via the existing minimal writer
        let mut data = test_record("|RECORD=1|NAME=R_0805|");
        data.extend(test_record(
            "|RECORD=2|NAME=A|DESIGNATOR=1|LOCATION.X=100|LOCATION.Y=50|PINLENGTH=200|PINCONGLOMERATE=0|ELECTRICAL=4|",
        ));
        let schlib_path = project.join("inner.SchLib");
        write_test_schlib(
            &schlib_path,
            "R_0805",
            &data,
            "Protel for Windows - Schematic Library Editor Binary File Version 5.0",
        );
        let schlib_bytes = std::fs::read(&schlib_path).expect("read inner schlib");

        // Inner .PcbLib: Library/Data index + FOO/Parameters
        let mut pcb_data = test_record("");
        pcb_data.extend_from_slice(&1u32.to_le_bytes());
        pcb_data.extend_from_slice(&4u32.to_le_bytes());
        pcb_data.extend_from_slice(&[3, b'F', b'O', b'O']);
        let pcblib_path = project.join("inner.PcbLib");
        write_test_cfb(
            &pcblib_path,
            &[
                ("Root Entry".into(), 5, -1, -1, 1, None),
                ("Library".into(), 1, -1, 3, 2, None),
                ("Data".into(), 2, -1, -1, -1, Some(pcb_data)),
                ("FOO".into(), 1, -1, -1, 4, None),
                (
                    "Parameters".into(),
                    2,
                    -1,
                    -1,
                    -1,
                    Some(test_record("|PATTERN=FOO|")),
                ),
            ],
        );
        let pcblib_bytes = std::fs::read(&pcblib_path).expect("read inner pcblib");

        // Outer .IntLib: PCBLib storage first (zlib entry), then
        // SchLib storage (raw entry) — order validated natively
        use std::io::Write as _;
        let mut encoder = flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::default());
        encoder.write_all(&schlib_bytes).expect("zlib schlib");
        let compressed_schlib = encoder.finish().expect("finish zlib");
        write_test_cfb(
            &project.join("lib.IntLib"),
            &[
                ("Root Entry".into(), 5, -1, -1, 1, None),
                ("PCBLib".into(), 1, -1, 3, 2, None),
                (
                    "FOO.PcbLib".into(),
                    2,
                    -1,
                    -1,
                    -1,
                    Some({
                        let mut v = vec![0x00u8];
                        v.extend_from_slice(&pcblib_bytes);
                        v
                    }),
                ),
                ("SchLib".into(), 1, -1, -1, 4, None),
                (
                    "R_0805.SchLib".into(),
                    2,
                    -1,
                    -1,
                    -1,
                    Some({
                        let mut v = vec![0x02u8];
                        v.extend_from_slice(&compressed_schlib);
                        v
                    }),
                ),
            ],
        );
        write(
            &project.join("fp-lib-table"),
            &format!(
                "(fp_lib_table (lib (name \"AltLib\")(type \"Altium Designer\")(uri \"{}\")))",
                project.join("lib.IntLib").display()
            ),
        );
        write(
            &project.join("sym-lib-table"),
            &format!(
                "(sym_lib_table (lib (name \"AltLib\")(type \"Altium\")(uri \"{}\")))",
                project.join("lib.IntLib").display()
            ),
        );

        let fp_manager = FootprintLibraryManager::load_with_global_table(
            &project.join("root.kicad_sch"),
            None,
        );
        assert_eq!(fp_manager.check("AltLib:FOO"), Ok(()));
        assert!(matches!(
            fp_manager.check("AltLib:NOPE"),
            Err(FootprintLinkError::MissingFootprint { .. })
        ));
        let sym_manager = SymbolLibraryManager::load_with_global_table(
            &project.join("root.kicad_sch"),
            None,
        );
        assert!(matches!(
            sym_manager.resolve("AltLib"),
            SymbolLibraryLocation::Available(_)
        ));
        let loaded = crate::parser::load_flattened_symbol_library_symbol(
            &project.join("lib.IntLib"),
            "AltLib",
            "R_0805",
        )
        .expect("load intlib symbol")
        .expect("symbol present in intlib");
        assert_eq!(loaded.lib_id, "AltLib:R_0805");

        let _ = std::fs::remove_dir_all(dir);
    }

    // upstream: SCH_IO_EASYEDA::FindSchFileInStream() .zip recursion —
    //   first docType 1/2/5 document found wins for both the probe
    //   (CanReadLibrary) and LoadSymbol
    #[test]
    fn resolve_dispatches_easyeda_std_zip_symbol_containers() {
        let _env_lock = env_lock();
        let dir = temp_dir("easyedastdzipsym");
        let project = dir.join("project");
        std::fs::create_dir_all(&project).expect("mkdir");
        let symdoc = br#"{"docType":2,"head":{"docType":2,"x":100,"y":200,"c_para":{"name":"R","pre":"R1","link":"http://example.com"}},"shape":["P~none~4~1~90~110~0^^90~110^^M90 110 h30^^1~90~100~7~A^^1~95~115~7~1"]}"#;
        write_test_zip(&project.join("sym.zip"), &[("sym.json", symdoc)]);
        write(
            &project.join("sym-lib-table"),
            &format!(
                "(sym_lib_table (lib (name \"Zipped\")(type \"EasyEDA (JLCEDA) Std\")(uri \"{}\")))",
                project.join("sym.zip").display()
            ),
        );
        let manager = SymbolLibraryManager::load_with_global_table(
            &project.join("root.kicad_sch"),
            None,
        );
        assert!(matches!(
            manager.resolve("Zipped"),
            SymbolLibraryLocation::Available(_)
        ));
        let loaded = crate::parser::load_flattened_symbol_library_symbol(
            &project.join("sym.zip"),
            "Zipped",
            "R",
        )
        .expect("load zip symbol")
        .expect("symbol present in zip");
        assert_eq!(loaded.lib_id, "Zipped:R");

        let _ = std::fs::remove_dir_all(dir);
    }

    // upstream: PCB_IO_EASYEDA dispatch (registered "EasyEDA / JLCEDA
    //   Std") — FindBoardInStream .json documents by docType;
    //   PCB_COMPONENT requires the "layers" member (from_json j.at);
    //   enumerate names come from LIB shapes (package backtick param)
    //   or the single PCB_COMPONENT c_para package
    #[test]
    fn footprint_check_dispatches_easyeda_std_plugin() {
        let _env_lock = env_lock();
        let dir = temp_dir("easyedastdfp");
        let project = dir.join("project");
        std::fs::create_dir_all(&project).expect("mkdir");
        write(
            &project.join("board.json"),
            r#"{"docType":3,"head":{"docType":3},"shape":["LIB~1~2~package`FOO`y`z","LIB~3~4~x`y"]}"#,
        );
        write(
            &project.join("comp.json"),
            r#"{"docType":4,"head":{"docType":4},"layers":[],"c_para":{"package":"FOO"},"shape":[]}"#,
        );
        write(
            &project.join("nolayers.json"),
            r#"{"docType":4,"head":{"docType":4,"c_para":{"package":"FOO"}},"shape":[]}"#,
        );
        write(&project.join("garbage.json"), "not json");
        // Txt row: same .json content under a .txt name — upstream
        // FindBoardInStream gates on the .json suffix and fails.
        std::fs::copy(project.join("board.json"), project.join("board.txt"))
            .expect("copy board.txt");
        write(
            &project.join("fp-lib-table"),
            &format!(
                "(fp_lib_table (lib (name \"Board\")(type \"EasyEDA / JLCEDA Std\")(uri \"{}\")) \
                 (lib (name \"Comp\")(type \"easyeda / jlceda std\")(uri \"{}\")) \
                 (lib (name \"NoLayers\")(type \"EasyEDA / JLCEDA Std\")(uri \"{}\")) \
                 (lib (name \"Garbage\")(type \"EasyEDA / JLCEDA Std\")(uri \"{}\")) \
                 (lib (name \"Absent\")(type \"EasyEDA / JLCEDA Std\")(uri \"{}\")) \
                 (lib (name \"Txt\")(type \"EasyEDA / JLCEDA Std\")(uri \"{}\")))",
                project.join("board.json").display(),
                project.join("comp.json").display(),
                project.join("nolayers.json").display(),
                project.join("garbage.json").display(),
                project.join("absent.json").display(),
                project.join("board.txt").display(),
            ),
        );
        let manager = FootprintLibraryManager::load_with_global_table(
            &project.join("root.kicad_sch"),
            None,
        );

        assert_eq!(manager.check("Board:FOO"), Ok(()));
        assert_eq!(manager.check("Board:Unknown_3_4"), Ok(()));
        assert_eq!(manager.check("Comp:FOO"), Ok(()));
        for identifier in ["Board:NOPE", "Comp:Unknown_Unknown"] {
            assert!(
                matches!(
                    manager.check(identifier),
                    Err(FootprintLinkError::MissingFootprint { .. })
                ),
                "{identifier}"
            );
        }
        for identifier in ["NoLayers:FOO", "Garbage:FOO", "Absent:FOO", "Txt:FOO"] {
            assert!(
                matches!(
                    manager.check(identifier),
                    Err(FootprintLinkError::MissingLibrary(_))
                ),
                "{identifier}"
            );
        }

        let _ = std::fs::remove_dir_all(dir);
    }

    // upstream: PCB_IO_EASYEDAPRO dispatch (registered "EasyEDA /
    //   JLCEDA Pro") — .efoo ATTR lines name footprints at [8] when
    //   [7]=="Footprint"; FootprintLoad succeeds whenever no Footprint
    //   ATTR mismatches (even with none present or file missing);
    //   malformed ATTR lines fail enumeration in ki2 (upstream throws
    //   uncaught — recorded divergence); .elibz/.epro/.zip project
    //   containers unported
    #[test]
    fn footprint_check_dispatches_easyeda_pro_plugin() {
        let _env_lock = env_lock();
        let dir = temp_dir("easyedaprofp");
        let project = dir.join("project");
        std::fs::create_dir_all(&project).expect("mkdir");
        write(
            &project.join("lib.efoo"),
            "[\"ATTR\",0,0,0,0,0,0,\"Footprint\",\"FOO\"]\n[\"ATTR\",0,0,0,0,0,0,\"Other\",\"X\"]\n",
        );
        write(
            &project.join("noattr.efoo"),
            "[\"ATTR\",0,0,0,0,0,0,\"Other\",\"FOO\"]\n",
        );
        write(&project.join("bad.efoo"), "ATTR not json\n");
        write(
            &project.join("fp-lib-table"),
            &format!(
                "(fp_lib_table (lib (name \"Good\")(type \"EasyEDA / JLCEDA Pro\")(uri \"{}\")) \
                 (lib (name \"Lower\")(type \"easyeda / jlceda pro\")(uri \"{}\")) \
                 (lib (name \"NoAttr\")(type \"EasyEDA / JLCEDA Pro\")(uri \"{}\")) \
                 (lib (name \"Absent\")(type \"EasyEDA / JLCEDA Pro\")(uri \"{}\")) \
                 (lib (name \"Bad\")(type \"EasyEDA / JLCEDA Pro\")(uri \"{}\")) \
                 (lib (name \"OffGood\")(type \"EasyEDA / JLCEDA Pro\")(uri \"{}\")(disabled)))",
                project.join("lib.efoo").display(),
                project.join("lib.efoo").display(),
                project.join("noattr.efoo").display(),
                project.join("absent.efoo").display(),
                project.join("bad.efoo").display(),
                project.join("lib.efoo").display(),
            ),
        );
        let manager = FootprintLibraryManager::load_with_global_table(
            &project.join("root.kicad_sch"),
            None,
        );

        assert_eq!(manager.check("Good:FOO"), Ok(()));
        assert_eq!(manager.check("Lower:FOO"), Ok(()));
        assert!(matches!(
            manager.check("Good:NOPE"),
            Err(FootprintLinkError::MissingFootprint { .. })
        ));
        // Upstream load quirk: no Footprint ATTR (or a missing .efoo
        // file) still "loads" a footprint for any requested name
        assert_eq!(manager.check("NoAttr:ANYTHING"), Ok(()));
        assert_eq!(manager.check("Absent:ANYTHING"), Ok(()));
        assert!(matches!(
            manager.check("Bad:FOO"),
            Err(FootprintLinkError::MissingLibrary(_))
        ));
        assert!(matches!(
            manager.check("OffGood:FOO"),
            Err(FootprintLinkError::DisabledLibrary(_))
        ));

        let _ = std::fs::remove_dir_all(dir);
    }

    // upstream: PCB_IO_CADSTAR_ARCHIVE dispatch (registered
    //   "CADSTAR PCB Archive", case-insensitive) — LoadLibrary parses
    //   the whole archive (throws -> LOAD_ERROR); existence is a clean
    //   template-map lookup. Verified against kicad-cli 10.0.0 ERC
    //   probes with the upstream footprint-with-thermal-pad.cpa.
    //   Note: kicad-cli segfaults on a header-only archive in
    //   loadBoardStackup; ki2 reports LOAD_ERROR there instead.
    #[test]
    fn footprint_check_dispatches_cadstar_plugin() {
        let _env_lock = env_lock();
        let dir = temp_dir("cadstardispatchfp");
        let project = dir.join("project");
        std::fs::create_dir_all(&project).expect("mkdir");
        let archive = "(CADSTARPCB\n (HEADER\n  (FORMAT LIBRARY 2 21)\n )\n (LIBRARY\n  (SYMDEF L0 \"CP_32_7\" \"\" (PT 50000000 50000000))\n )\n)\n";
        write(&project.join("good.cpa"), archive);
        write(
            &project.join("headeronly.cpa"),
            "(CADSTARPCB\n (HEADER\n  (FORMAT LIBRARY 2 21)\n )\n)\n",
        );
        write(&project.join("garbage.cpa"), "not an archive\n");
        write(
            &project.join("unbalanced.cpa"),
            "(CADSTARPCB\n (LIBRARY\n  (SYMDEF L0 \"CP_32_7\" \"\"\n )\n",
        );
        write(
            &project.join("fp-lib-table"),
            &format!(
                "(fp_lib_table (lib (name \"Good\")(type \"CADSTAR PCB Archive\")(uri \"{}\")) \
                 (lib (name \"Lower\")(type \"cadstar pcb archive\")(uri \"{}\")) \
                 (lib (name \"Short\")(type \"CADSTAR\")(uri \"{}\")) \
                 (lib (name \"HeaderOnly\")(type \"CADSTAR PCB Archive\")(uri \"{}\")) \
                 (lib (name \"Garbage\")(type \"CADSTAR PCB Archive\")(uri \"{}\")) \
                 (lib (name \"Unbalanced\")(type \"CADSTAR PCB Archive\")(uri \"{}\")) \
                 (lib (name \"Absent\")(type \"CADSTAR PCB Archive\")(uri \"{}\")) \
                 (lib (name \"OffGood\")(type \"CADSTAR PCB Archive\")(uri \"{}\")(disabled)))",
                project.join("good.cpa").display(),
                project.join("good.cpa").display(),
                project.join("good.cpa").display(),
                project.join("headeronly.cpa").display(),
                project.join("garbage.cpa").display(),
                project.join("unbalanced.cpa").display(),
                project.join("absent.cpa").display(),
                project.join("good.cpa").display(),
            ),
        );
        let manager = FootprintLibraryManager::load_with_global_table(
            &project.join("root.kicad_sch"),
            None,
        );

        assert_eq!(manager.check("Good:CP_32_7"), Ok(()));
        assert_eq!(manager.check("Lower:CP_32_7"), Ok(()));
        assert!(matches!(
            manager.check("Good:NOPE"),
            Err(FootprintLinkError::MissingFootprint { .. })
        ));
        for identifier in [
            "Short:CP_32_7",
            "HeaderOnly:CP_32_7",
            "Garbage:CP_32_7",
            "Unbalanced:CP_32_7",
            "Absent:CP_32_7",
        ] {
            assert!(
                matches!(
                    manager.check(identifier),
                    Err(FootprintLinkError::MissingLibrary(_))
                ),
                "{identifier}"
            );
        }
        assert!(matches!(
            manager.check("OffGood:CP_32_7"),
            Err(FootprintLinkError::DisabledLibrary(_))
        ));

        let _ = std::fs::remove_dir_all(dir);
    }

    // upstream: SCH_IO_EAGLE plugin dispatch — row type "EAGLE" (exact
    //   EnumFromStr spelling) loads .lbr XML via ensureLoadedLibrary;
    //   symbols are deviceset+device concatenations with per-gate pins
    //   numbered sequentially, positions (x,-y) mils->mm.
    #[test]
    fn resolve_dispatches_eagle_symbol_libraries() {
        let _env_lock = env_lock();
        let dir = temp_dir("eagledispatch");
        let project = dir.join("project");
        std::fs::create_dir_all(&project).expect("mkdir");
        write(
            &project.join("parts.lbr"),
            r#"<?xml version="1.0" encoding="utf-8"?>
<eagle version="9.6.2">
 <drawing>
  <library>
   <symbols>
    <symbol name="R-US">
     <pin name="1" x="-300" y="100" length="middle" rot="R0" direction="pas"/>
     <pin name="2" x="300" y="-100" length="short" rot="R180" direction="in"/>
    </symbol>
   </symbols>
   <devicesets>
    <deviceset name="R-" prefix="R">
     <description>Resistor</description>
     <gates><gate name="G$1" symbol="R-US" x="0" y="0"/></gates>
     <devices>
      <device name="US" package="R0805">
       <connects><connect gate="G$1" pin="1" pad="1"/><connect gate="G$1" pin="2" pad="2"/></connects>
      </device>
     </devices>
    </deviceset>
   </devicesets>
  </library>
 </drawing>
</eagle>
"#,
        );
        write(
            &project.join("bad.lbr"),
            "<?xml version=\"1.0\"?>\n<eagle version=\"9.6.2\">\n <drawing>\n  <library>\n</eagle>\n",
        );
        write(
            &project.join("sym-lib-table"),
            "(sym_lib_table (lib (name \"Parts\")(type \"EAGLE\")(uri \"parts.lbr\")) \
             (lib (name \"Bad\")(type \"EAGLE\")(uri \"bad.lbr\")) \
             (lib (name \"WrongCase\")(type \"eagle\")(uri \"parts.lbr\")))",
        );
        let manager = SymbolLibraryManager::load_with_global_table(
            &project.join("root.kicad_sch"),
            None,
        );
        assert!(matches!(
            manager.resolve("Parts"),
            SymbolLibraryLocation::Available(_)
        ));
        assert!(matches!(
            manager.resolve("Bad"),
            SymbolLibraryLocation::Missing(_)
        ));
        assert!(matches!(
            manager.resolve("WrongCase"),
            SymbolLibraryLocation::Missing(_)
        ));

        let loaded = crate::parser::load_flattened_symbol_library_symbol(
            &project.join("parts.lbr"),
            "Parts",
            "R-US",
        )
        .expect("load eagle symbol")
        .expect("symbol R-US present");
        assert_eq!(loaded.lib_id, "Parts:R-US");
        let pins: Vec<_> = loaded
            .units
            .iter()
            .flat_map(|unit| unit.draw_items.iter())
            .filter(|item| item.kind == "pin")
            .collect();
        assert_eq!(pins.len(), 2);
        assert_eq!(pins[0].number.as_deref(), Some("1"));
        assert_eq!(pins[0].name.as_deref(), Some("1"));
        assert_eq!(pins[0].electrical_type.as_deref(), Some("passive"));
        assert_eq!(pins[0].at, Some([-7.62, -2.54]));
        assert_eq!(pins[0].length, Some(5.08));
        assert_eq!(pins[1].number.as_deref(), Some("2"));
        assert_eq!(pins[1].electrical_type.as_deref(), Some("input"));
        assert_eq!(pins[1].at, Some([7.62, 2.54]));
        assert_eq!(pins[1].angle, Some(180.0));
        let reference = loaded
            .properties
            .iter()
            .find(|p| p.kind == crate::model::PropertyKind::SymbolReference)
            .expect("reference field");
        assert_eq!(reference.value, "R");

        let missing = crate::parser::load_flattened_symbol_library_symbol(
            &project.join("parts.lbr"),
            "Parts",
            "NOPE",
        )
        .expect("load absent");
        assert!(missing.is_none());

        let _ = std::fs::remove_dir_all(dir);
    }

    // upstream: SCH_IO_EASYEDAPRO dispatch ("EasyEDA (JLCEDA) Pro"
    //   exact spelling) — EnumerateSymbolLib (.esym ATTR scan / project
    //   "symbols" titles) and LoadSymbol zip branch (title match ->
    //   device attributes -> ParseSymbol pins). Verified against
    //   kicad-cli 10.0.0 with synthetic containers: valid .epro loads,
    //   direct .esym enumerates but LoadSymbol is commented out
    //   upstream (nullptr), missing .esym entry is nullptr, and a
    //   trailing-newline .esym throws upstream (ki2: not-found).
    #[test]
    fn resolve_dispatches_easyeda_pro_symbol_libraries() {
        let _env_lock = env_lock();
        let dir = temp_dir("easyedaproxdispatch");
        let project = dir.join("project");
        std::fs::create_dir_all(&project).expect("mkdir");
        let esym_lines = [
            r#"["HEAD",{"symbolType":2,"originX":0,"originY":0,"version":"0.13.0"}]"#,
            r#"["PART","part1"]"#,
            r#"["PIN","pinA",0,0,-30,0,10,0,0,0]"#,
            r#"["ATTR","a1","pinA","Pin Name","A",0,1,-35,0,0,"font1"]"#,
            r#"["ATTR","a2","pinA","Pin Number","1",0,1,-30,1,0,"font1"]"#,
            r#"["ATTR","a3","pinA","Pin Type","BI",0,1,-30,2,0,"font1"]"#,
            r#"["PIN","pinK",0,0,30,0,10,180,0,0]"#,
            r#"["ATTR","a4","pinK","Pin Name","K",0,1,35,0,0,"font1"]"#,
            r#"["ATTR","a5","pinK","Pin Number","2",0,1,30,1,0,"font1"]"#,
            r#"["ATTR","a6","","Designator","R?",0,1,0,-12,0,"font1"]"#,
            r#"["ATTR","a7","","Symbol","R_0805",0,1,0,0,0,"font1"]"#,
        ];
        // upstream's reader loop is unguarded: real .esym files carry
        // no trailing newline (a trailing one parses "" and throws)
        let esym = esym_lines.join("\n");
        let project_json = r#"{"symbols":{"uuid1":{"source":"s","version":"1","type":2,"title":"R_0805"}},"footprints":{"fpuuid":{"source":"s","version":"1","type":4,"title":"R0402"}},"devices":{"dev1":{"source":"s","version":"1","desc":"A resistor","attributes":{"Symbol":"uuid1","Footprint":"fpuuid","Value":"10k"}}}}"#;
        write_test_zip(
            &project.join("lib.epro"),
            &[
                ("project.json", project_json.as_bytes()),
                ("uuid1.esym", esym.as_bytes()),
            ],
        );
        write_test_zip(
            &project.join("libnl.epro"),
            &[
                ("project.json", project_json.as_bytes()),
                ("uuid1.esym", format!("{esym}\n").as_bytes()),
            ],
        );
        write(&project.join("bad.epro"), "dummy");
        write(&project.join("sym.esym"), &format!("{esym}\n"));
        write(
            &project.join("sym-lib-table"),
            "(sym_lib_table (lib (name \"Pro\")(type \"EasyEDA (JLCEDA) Pro\")(uri \"lib.epro\")) \
             (lib (name \"BadPro\")(type \"EasyEDA (JLCEDA) Pro\")(uri \"bad.epro\")) \
             (lib (name \"Direct\")(type \"EasyEDA (JLCEDA) Pro\")(uri \"sym.esym\")) \
             (lib (name \"Lower\")(type \"easyeda (jlceda) pro\")(uri \"lib.epro\")))",
        );
        let manager = SymbolLibraryManager::load_with_global_table(
            &project.join("root.kicad_sch"),
            None,
        );
        assert!(matches!(
            manager.resolve("Pro"),
            SymbolLibraryLocation::Available(_)
        ));
        assert!(matches!(
            manager.resolve("BadPro"),
            SymbolLibraryLocation::Missing(_)
        ));
        assert!(matches!(
            manager.resolve("Direct"),
            SymbolLibraryLocation::Available(_)
        ));
        assert!(matches!(
            manager.resolve("Lower"),
            SymbolLibraryLocation::Missing(_)
        ));

        let loaded = crate::parser::load_flattened_symbol_library_symbol(
            &project.join("lib.epro"),
            "Pro",
            "R_0805",
        )
        .expect("load pro symbol")
        .expect("symbol R_0805 present");
        assert_eq!(loaded.lib_id, "Pro:R_0805");
        let pins: Vec<_> = loaded
            .units
            .iter()
            .flat_map(|unit| unit.draw_items.iter())
            .filter(|item| item.kind == "pin")
            .collect();
        assert_eq!(pins.len(), 2);
        assert_eq!(pins[0].number.as_deref(), Some("1"));
        assert_eq!(pins[0].name.as_deref(), Some("A"));
        assert_eq!(pins[0].electrical_type.as_deref(), Some("bidirectional"));
        assert_eq!(pins[0].at, Some([-7.62, 0.0]));
        assert_eq!(pins[0].length, Some(2.54));
        assert_eq!(pins[0].angle, Some(0.0));
        assert_eq!(pins[1].number.as_deref(), Some("2"));
        assert_eq!(pins[1].name.as_deref(), Some("K"));
        assert_eq!(pins[1].at, Some([7.62, 0.0]));
        assert_eq!(pins[1].angle, Some(180.0));
        let reference = loaded
            .properties
            .iter()
            .find(|p| p.kind == crate::model::PropertyKind::SymbolReference)
            .expect("reference field");
        assert_eq!(reference.value, "R");
        let value = loaded
            .properties
            .iter()
            .find(|p| p.kind == crate::model::PropertyKind::SymbolValue)
            .expect("value field");
        assert_eq!(value.value, "10k");
        assert!(!value.visible);
        let footprint = loaded
            .properties
            .iter()
            .find(|p| p.kind == crate::model::PropertyKind::SymbolFootprint)
            .expect("footprint field");
        assert_eq!(footprint.value, "lib:R0402");
        assert_eq!(loaded.description.as_deref(), Some("A resistor"));

        let missing = crate::parser::load_flattened_symbol_library_symbol(
            &project.join("lib.epro"),
            "Pro",
            "NOPE",
        )
        .expect("load absent");
        assert!(missing.is_none());
        let direct = crate::parser::load_flattened_symbol_library_symbol(
            &project.join("sym.esym"),
            "Direct",
            "R_0805",
        )
        .expect("load direct esym");
        assert!(direct.is_none());
        let trailing = crate::parser::load_flattened_symbol_library_symbol(
            &project.join("libnl.epro"),
            "Pro",
            "R_0805",
        )
        .expect("load trailing-newline esym");
        assert!(trailing.is_none());

        let _ = std::fs::remove_dir_all(dir);
    }

    // upstream: SCH_IO_EASYEDA dispatch ("EasyEDA (JLCEDA) Std" exact
    //   spelling) — FindSchFileInStream docType recognition, SYMBOL-doc
    //   LoadSymbol via ParseSymbol (pins from "P" shapes, 10-mil coords
    //   origin-relative, elec codes 0-4, path-regex rotation).
    #[test]
    fn resolve_dispatches_easyeda_symbol_libraries() {
        let _env_lock = env_lock();
        let dir = temp_dir("easyedadispatch");
        let project = dir.join("project");
        std::fs::create_dir_all(&project).expect("mkdir");
        let pin_shape = "P~none~4~1~90~110~0^^90~110^^M90 110 h30^^1~90~100~7~A^^1~95~115~7~1";
        write(
            &project.join("r.json"),
            &format!(
                r#"{{"docType":2,"head":{{"docType":2,"x":100,"y":200,"c_para":{{"name":"R","pre":"R1","link":"http://example.com"}}}},"shape":["{pin_shape}"]}}"#
            ),
        );
        write(
            &project.join("bad.json"),
            r#"{"docType":2,"head":{"docType":2,"shape": []}"#,
        );
        write(
            &project.join("sym-lib-table"),
            "(sym_lib_table (lib (name \"Easy\")(type \"EasyEDA (JLCEDA) Std\")(uri \"r.json\")) \
             (lib (name \"Bad\")(type \"EasyEDA (JLCEDA) Std\")(uri \"bad.json\")) \
             (lib (name \"WrongCase\")(type \"EasyEDA\")(uri \"r.json\")))",
        );
        let manager = SymbolLibraryManager::load_with_global_table(
            &project.join("root.kicad_sch"),
            None,
        );
        assert!(matches!(
            manager.resolve("Easy"),
            SymbolLibraryLocation::Available(_)
        ));
        assert!(matches!(
            manager.resolve("Bad"),
            SymbolLibraryLocation::Missing(_)
        ));
        assert!(matches!(
            manager.resolve("WrongCase"),
            SymbolLibraryLocation::Missing(_)
        ));

        let loaded = crate::parser::load_flattened_symbol_library_symbol(
            &project.join("r.json"),
            "Easy",
            "R",
        )
        .expect("load easyeda symbol")
        .expect("symbol R present");
        assert_eq!(loaded.lib_id, "Easy:R");
        let pins: Vec<_> = loaded
            .units
            .iter()
            .flat_map(|unit| unit.draw_items.iter())
            .filter(|item| item.kind == "pin")
            .collect();
        assert_eq!(pins.len(), 1);
        assert_eq!(pins[0].number.as_deref(), Some("1"));
        assert_eq!(pins[0].name.as_deref(), Some("A"));
        assert_eq!(pins[0].electrical_type.as_deref(), Some("passive"));
        assert_eq!(pins[0].at, Some([-2.54, 22.86]));
        assert_eq!(pins[0].angle, Some(0.0));
        assert_eq!(pins[0].length, Some(7.62));
        let reference = loaded
            .properties
            .iter()
            .find(|p| p.kind == crate::model::PropertyKind::SymbolReference)
            .expect("reference field");
        assert_eq!(reference.value, "R");

        let missing = crate::parser::load_flattened_symbol_library_symbol(
            &project.join("r.json"),
            "Easy",
            "NOPE",
        )
        .expect("load absent easyeda symbol");
        assert!(missing.is_none());

        let _ = std::fs::remove_dir_all(dir);
    }

    // Minimal OLE2/CFB writer for Altium tests: one miniFAT, streams
    //   "FileHeader" and "<symbol>/Data" (regular directory layout v3).
    fn write_test_schlib(path: &Path, symbol_name: &str, data_stream: &[u8], header: &str) {
        fn record(text: &str) -> Vec<u8> {
            let mut payload = text.as_bytes().to_vec();
            payload.push(0);
            let mut out = (payload.len() as u32).to_le_bytes().to_vec();
            out.extend_from_slice(&payload);
            out
        }
        fn dir_entry(
            name: &str,
            obj_type: u8,
            start: i32,
            size: u64,
            left: i32,
            right: i32,
            child: i32,
        ) -> Vec<u8> {
            let mut entry = vec![0u8; 128];
            let mut units: Vec<u8> = Vec::new();
            for unit in name.encode_utf16().chain(std::iter::once(0)) {
                units.extend_from_slice(&unit.to_le_bytes());
            }
            entry[..units.len()].copy_from_slice(&units);
            entry[64..66].copy_from_slice(&(units.len() as u16).to_le_bytes());
            entry[66] = obj_type;
            entry[68..72].copy_from_slice(&left.to_le_bytes());
            entry[72..76].copy_from_slice(&right.to_le_bytes());
            entry[76..80].copy_from_slice(&child.to_le_bytes());
            entry[116..120].copy_from_slice(&start.to_le_bytes());
            entry[120..128].copy_from_slice(&size.to_le_bytes());
            entry
        }

        let header_stream = record(&format!("|HEADER={header}|SIZE1=6|"));
        let streams: Vec<&[u8]> = vec![&header_stream, data_stream];
        // Mini container: FileHeader mini sectors then Data mini sectors.
        let mut mini_container: Vec<u8> = Vec::new();
        let mut mini_fat: Vec<i32> = Vec::new();
        let mut stream_starts = Vec::new();
        for content in &streams {
            let start = (mini_container.len() / 64) as i32;
            stream_starts.push(start);
            let sectors = content.chunks(64).count().max(1);
            for i in 0..sectors {
                let chunk = &content[i * 64..((i + 1) * 64).min(content.len())];
                mini_container.extend_from_slice(chunk);
                mini_container.resize(mini_container.len() + (64 - chunk.len()), 0);
                mini_fat.push(if i + 1 == sectors { -2 } else { start + i as i32 + 1 });
            }
        }
        while mini_container.len() % 512 != 0 {
            mini_container.push(0);
        }
        // Sectors: 0=directory, 1=mini container, 2=miniFAT, 3=FAT.
        let mut fat = vec![0xFFFF_FFFFu32; 128];
        fat[0] = 0xFFFF_FFFD;
        fat[1] = 0xFFFF_FFFE;
        fat[2] = 0xFFFF_FFFE;
        fat[3] = 0xFFFF_FFFD;
        let mut minifat_sector = vec![0xFFu8; 512];
        for (i, value) in mini_fat.iter().enumerate() {
            minifat_sector[i * 4..i * 4 + 4].copy_from_slice(&value.to_le_bytes());
        }
        let mut fat_sector = vec![0xFFu8; 512];
        for (i, value) in fat.iter().enumerate() {
            fat_sector[i * 4..i * 4 + 4].copy_from_slice(&value.to_le_bytes());
        }

        let no_stream: i32 = -1;
        let mut directory = Vec::new();
        directory.extend(dir_entry("Root Entry", 5, 1, mini_container.len() as u64, no_stream, no_stream, 1));
        directory.extend(dir_entry("FileHeader", 2, stream_starts[0], streams[0].len() as u64, no_stream, 2, no_stream));
        directory.extend(dir_entry(symbol_name, 1, 0, 0, no_stream, no_stream, 3));
        directory.extend(dir_entry("Data", 2, stream_starts[1], streams[1].len() as u64, no_stream, no_stream, no_stream));
        let _ = directory.len();

        let mut header = vec![0u8; 512];
        header[..8].copy_from_slice(&[0xD0, 0xCF, 0x11, 0xE0, 0xA1, 0xB1, 0x1A, 0xE1]);
        header[24..26].copy_from_slice(&0x003Eu16.to_le_bytes());
        header[26..28].copy_from_slice(&0x0003u16.to_le_bytes());
        header[28..30].copy_from_slice(&0xFFFEu16.to_le_bytes());
        header[30..32].copy_from_slice(&9u16.to_le_bytes());
        header[32..34].copy_from_slice(&6u16.to_le_bytes());
        header[40..44].copy_from_slice(&0u32.to_le_bytes());
        header[44..48].copy_from_slice(&1u32.to_le_bytes());
        header[48..52].copy_from_slice(&0u32.to_le_bytes());
        header[56..60].copy_from_slice(&4096u32.to_le_bytes());
        header[60..64].copy_from_slice(&2u32.to_le_bytes());
        header[64..68].copy_from_slice(&1u32.to_le_bytes());
        header[68..72].copy_from_slice(&0xFFFF_FFFEu32.to_le_bytes());
        header[72..76].copy_from_slice(&0u32.to_le_bytes());
        header[76..80].copy_from_slice(&3u32.to_le_bytes());
        for i in 1..109 {
            header[76 + i * 4..76 + i * 4 + 4].copy_from_slice(&0xFFFF_FFFFu32.to_le_bytes());
        }

        let mut file = header;
        file.extend_from_slice(&directory);
        file.extend_from_slice(&mini_container);
        file.extend_from_slice(&minifat_sector);
        file.extend_from_slice(&fat_sector);
        std::fs::write(path, file).expect("write schlib");
    }

    // upstream: SCH_IO_ALTIUM dispatch ("Altium" exact spelling) —
    //   ensureLoadedLibrary CFB conversion; LoadSymbol via
    //   ALTIUM_BINARY_PARSER records (COMPONENT first, PIN records with
    //   (x,-y) flip and Altium2KiCadUnit scaling).
    #[test]
    fn resolve_dispatches_altium_symbol_libraries() {
        let _env_lock = env_lock();
        let dir = temp_dir("altiumdispatch");
        let project = dir.join("project");
        std::fs::create_dir_all(&project).expect("mkdir");

        fn record(text: &str) -> Vec<u8> {
            let mut payload = text.as_bytes().to_vec();
            payload.push(0);
            let mut out = (payload.len() as u32).to_le_bytes().to_vec();
            out.extend_from_slice(&payload);
            out
        }
        let mut data = record("|RECORD=1|NAME=R_0805|");
        data.extend(record(
            "|RECORD=2|NAME=A|DESIGNATOR=1|LOCATION.X=100|LOCATION.Y=50|PINLENGTH=200|PINCONGLOMERATE=0|ELECTRICAL=4|",
        ));
        write_test_schlib(
            &project.join("parts.SchLib"),
            "R_0805",
            &data,
            "Protel for Windows - Schematic Library Editor Binary File Version 5.0",
        );
        write_test_schlib(
            &project.join("bad.SchLib"),
            "R_0805",
            &data,
            "Something Else Entirely",
        );
        write(
            &project.join("sym-lib-table"),
            "(sym_lib_table (lib (name \"Alt\")(type \"Altium\")(uri \"parts.SchLib\")) \
             (lib (name \"Bad\")(type \"Altium\")(uri \"bad.SchLib\")) \
             (lib (name \"WrongCase\")(type \"altium\")(uri \"parts.SchLib\")))",
        );
        let manager = SymbolLibraryManager::load_with_global_table(
            &project.join("root.kicad_sch"),
            None,
        );
        assert!(matches!(
            manager.resolve("Alt"),
            SymbolLibraryLocation::Available(_)
        ));
        assert!(matches!(
            manager.resolve("Bad"),
            SymbolLibraryLocation::Missing(_)
        ));
        assert!(matches!(
            manager.resolve("WrongCase"),
            SymbolLibraryLocation::Missing(_)
        ));

        let loaded = crate::parser::load_flattened_symbol_library_symbol(
            &project.join("parts.SchLib"),
            "Alt",
            "R_0805",
        )
        .expect("load altium symbol")
        .expect("symbol R_0805 present");
        assert_eq!(loaded.lib_id, "Alt:R_0805");
        let pins: Vec<_> = loaded
            .units
            .iter()
            .flat_map(|unit| unit.draw_items.iter())
            .filter(|item| item.kind == "pin")
            .collect();
        assert_eq!(pins.len(), 1);
        assert_eq!(pins[0].number.as_deref(), Some("1"));
        assert_eq!(pins[0].name.as_deref(), Some("A"));
        assert_eq!(pins[0].electrical_type.as_deref(), Some("passive"));
        // Root (100,50) mil + length 200 along +x -> connection (300,50) mil,
        // ki2 storage flips y: [7.62, -1.27]; RIGHTWARDS -> angle 180.
        assert_eq!(pins[0].at, Some([7.62, -1.27]));
        assert_eq!(pins[0].angle, Some(180.0));
        assert_eq!(pins[0].length, Some(5.08));

        let missing = crate::parser::load_flattened_symbol_library_symbol(
            &project.join("parts.SchLib"),
            "Alt",
            "NOPE",
        )
        .expect("load absent altium symbol");
        assert!(missing.is_none());

        let _ = std::fs::remove_dir_all(dir);
    }

    // upstream: LIBRARY_MANAGER::LoadGlobalTables PCM pass —
    //   PCM_LIB_TRAVERSER adds rows for $3RD_PARTY/symbols/<pkgid>/*.kicad_sym
    //   and footprints/<pkgid>/*.pretty (nicknames PCM_-prefixed and
    //   uniquified), cleanup removes rows under the packages path whose
    //   files vanished, and modified global tables are saved.
    #[test]
    fn pcm_auto_add_and_remove_global_libraries() {
        let _env_lock = env_lock();
        struct EnvGuard(Vec<(&'static str, Option<std::ffi::OsString>)>);
        impl EnvGuard {
            fn set(vars: &[(&'static str, Option<&str>)]) -> Self {
                let saved = vars
                    .iter()
                    .map(|(name, _)| (*name, std::env::var_os(name)))
                    .collect::<Vec<_>>();
                for (name, value) in vars {
                    match value {
                        Some(value) => unsafe { std::env::set_var(name, value) },
                        None => unsafe { std::env::remove_var(name) },
                    }
                }
                Self(saved)
            }
        }
        impl Drop for EnvGuard {
            fn drop(&mut self) {
                for (name, value) in &self.0 {
                    match value {
                        Some(value) => unsafe { std::env::set_var(name, value) },
                        None => unsafe { std::env::remove_var(name) },
                    }
                }
            }
        }

        let dir = temp_dir("pcmautoadd");
        let project = dir.join("project");
        let config_home = dir.join("config");
        let packages = dir.join("packages");
        std::fs::create_dir_all(&project).expect("mkdir project");
        std::fs::create_dir_all(config_home.join(KICAD_MAJOR_MINOR_VERSION)).expect("mkdir cfg");

        // PCM package contents.
        let sym_pkg = packages.join("symbols").join("pkgA");
        std::fs::create_dir_all(&sym_pkg).expect("mkdir sym pkg");
        write(
            &sym_pkg.join("MyLib.kicad_sym"),
            "(kicad_symbol_lib (version 20220920) (symbol \"R\"))",
        );
        let fp_pkg = packages.join("footprints").join("pkgB").join("Fancy.pretty");
        std::fs::create_dir_all(&fp_pkg).expect("mkdir fp pkg");
        write(&fp_pkg.join("R_0805.kicad_mod"), "(footprint \"R_0805\")");

        let _guard = EnvGuard::set(&[
            ("KICAD_CONFIG_HOME", Some(config_home.to_string_lossy().as_ref())),
            (
                "KICAD10_3RD_PARTY",
                Some(packages.to_string_lossy().as_ref()),
            ),
        ]);

        // Pre-existing global rows: nickname collision + stale PCM row.
        let global_sym = config_home
            .join(KICAD_MAJOR_MINOR_VERSION)
            .join("sym-lib-table");
        write(
            &global_sym,
            "(sym_lib_table (lib (name \"PCM_MyLib\")(type \"KiCad\")(uri \"existing.kicad_sym\")) \
             (lib (name \"PCM_Gone\")(type \"KiCad\")(uri \"${KICAD10_3RD_PARTY}/symbols/gone/Gone.kicad_sym\")))",
        );
        let global_fp = config_home
            .join(KICAD_MAJOR_MINOR_VERSION)
            .join("fp-lib-table");
        write(&global_fp, "(fp_lib_table)");

        let symbols = SymbolLibraryManager::load(&project.join("root.kicad_sch"));
        // Uniquified nickname for the colliding PCM symbol library.
        assert!(matches!(
            symbols.resolve("PCM_MyLib_1"),
            SymbolLibraryLocation::Available(_)
        ));
        // Stale PCM row under the packages path was auto-removed.
        assert!(matches!(
            symbols.resolve("PCM_Gone"),
            SymbolLibraryLocation::Unconfigured
        ));
        // Modified global table was saved back.
        let saved_sym = std::fs::read_to_string(&global_sym).expect("saved sym table");
        assert!(saved_sym.contains("PCM_MyLib_1"), "{saved_sym}");
        assert!(!saved_sym.contains("PCM_Gone"), "{saved_sym}");

        let footprints = FootprintLibraryManager::load(&project.join("root.kicad_sch"));
        assert_eq!(footprints.check("PCM_Fancy:R_0805"), Ok(()));
        let saved_fp = std::fs::read_to_string(&global_fp).expect("saved fp table");
        assert!(saved_fp.contains("PCM_Fancy"), "{saved_fp}");

        let _ = std::fs::remove_dir_all(dir);
    }

    // upstream: LIBRARY_MANAGER_ADAPTER::AsyncLoad/BlockUntilLoaded —
    //   rows enter LIB_DATA as LOADING at queue time, workers settle
    //   LOADED/LOAD_ERROR, fetchIfLoaded reads only settled status, and a
    //   synchronous LoadOne re-probes a LOADING entry left by an abort.
    #[test]
    fn async_load_lifecycle_settles_and_blocks() {
        let _env_lock = env_lock();
        let dir = temp_dir("asyncload");
        let project = dir.join("project");
        std::fs::create_dir_all(&project).expect("mkdir");
        write(
            &project.join("good.kicad_sym"),
            "(kicad_symbol_lib (version 20220920) (symbol \"R\"))",
        );
        write(
            &project.join("sym-lib-table"),
            "(sym_lib_table (lib (name \"Good\")(type \"KiCad\")(uri \"good.kicad_sym\")) \
             (lib (name \"Gone\")(type \"KiCad\")(uri \"missing.kicad_sym\")))",
        );
        let fp_dir = project.join("Lib.pretty");
        std::fs::create_dir_all(&fp_dir).expect("mkdir fp");
        write(&fp_dir.join("R_0805.kicad_mod"), "(footprint \"R_0805\")");
        write(
            &project.join("fp-lib-table"),
            &format!(
                "(fp_lib_table (lib (name \"Lib\")(type \"KiCad\")(uri \"{}\")))",
                fp_dir.display()
            ),
        );

        let symbols = SymbolLibraryManager::load_with_global_table(
            &project.join("root.kicad_sch"),
            None,
        );
        symbols.async_load();
        // AsyncLoad queued both rows before returning: LIB_DATA entries
        // exist (LOADING or already settled by a fast worker).
        assert!(symbols.library_status("Good").is_some());
        assert!(symbols.library_status("Gone").is_some());
        assert!(symbols.async_load_progress().is_some());

        symbols.block_until_loaded();
        assert_eq!(symbols.library_status("Good"), Some(LibLoadStatus::Loaded));
        assert_eq!(
            symbols.library_status("Gone"),
            Some(LibLoadStatus::LoadError)
        );
        assert_eq!(symbols.async_load_progress(), Some(1.0));

        // Abort after settle is a no-op for statuses; resolve still works.
        symbols.abort_load();
        assert!(matches!(
            symbols.resolve("Good"),
            SymbolLibraryLocation::Available(_)
        ));

        let footprints = FootprintLibraryManager::load_with_global_table(
            &project.join("root.kicad_sch"),
            None,
        );
        footprints.async_load();
        assert!(footprints.library_status("Lib").is_some());
        footprints.block_until_loaded();
        assert_eq!(footprints.library_status("Lib"), Some(LibLoadStatus::Loaded));
        assert_eq!(footprints.check("Lib:R_0805"), Ok(()));

        let _ = std::fs::remove_dir_all(dir);
    }
}



