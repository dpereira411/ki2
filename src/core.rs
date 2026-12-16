use std::cell::RefCell;
use std::collections::BTreeSet;
use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};

use crate::connectivity::{ReducedProjectNetGraph, collect_reduced_project_net_graph};
use crate::error::Error;
use crate::loader::{
    ActiveSchematicSettings, DrawingSheetSource, HierarchyLink, LoadResult, LoadedProjectSettings,
    LoadedSheetPath, build_intersheet_ref_maps, refresh_current_screen_page_state,
    refresh_current_sheet_intersheet_refs, refresh_live_sheet_variant_state,
    refresh_live_symbol_occurrence_state, reset_reused_screen_symbol_state,
    resolve_drawing_sheet_source_from_embedded_files, resolve_drawing_sheet_text_var,
    resolve_text_variables,
};
use crate::model::{Schematic, Symbol};
use crate::worksheet::{
    WorksheetTextItem, default_reduced_worksheet_text_items, parse_reduced_worksheet_text_items,
    replace_worksheet_backslash_sequences,
};

#[derive(Debug)]
pub struct SchematicProject {
    pub root_path: PathBuf,
    pub project: Option<LoadedProjectSettings>,
    pub project_local_settings: Option<LoadedProjectSettings>,
    pub schematics: Vec<Schematic>,
    pub links: Vec<HierarchyLink>,
    pub sheet_paths: Vec<LoadedSheetPath>,
    // upstream: SCHEMATIC::GetTopLevelSheets() — the roots registered under
    //   the virtual root, in registration order; entry 0 backs RootScreen().
    pub top_level_sheets: Vec<crate::loader::LoadedTopLevelSheet>,
    pub current_sheet_instance_path: String,
    pub current_variant: Option<String>,
    intersheet_ref_values: HashMap<String, String>,
    intersheet_ref_pages_by_label: HashMap<String, BTreeSet<usize>>,
    sheet_pages_by_virtual_page: HashMap<usize, String>,
    by_path: HashMap<PathBuf, usize>,
    sheet_paths_by_instance: HashMap<String, usize>,
    reduced_project_net_graph: RefCell<Option<std::rc::Rc<ReducedProjectNetGraph>>>,
    reduced_project_net_graph_for_board: RefCell<Option<std::rc::Rc<ReducedProjectNetGraph>>>,
    reduced_project_net_map_cache:
        RefCell<Option<std::rc::Rc<Vec<crate::connectivity::ReducedProjectNetEntry>>>>,
    reduced_project_net_map_cache_for_board:
        RefCell<Option<std::rc::Rc<Vec<crate::connectivity::ReducedProjectNetEntry>>>>,
    // Nested by symbol identity, then instance path, so cache
    // hits borrow the path instead of cloning it into a tuple key.
    resolved_symbol_text_state_cache: RefCell<
        HashMap<usize, HashMap<String, std::rc::Rc<crate::loader::ResolvedSymbolTextState>>>,
    >,
    resolved_sheet_text_state_cache:
        RefCell<HashMap<usize, std::rc::Rc<crate::loader::ResolvedSheetTextState>>>,
    sheet_parent_by_instance: HashMap<String, String>,
    sheet_children_by_parent: HashMap<String, Vec<usize>>,
    sheet_paths_by_symbol_path: HashMap<String, Vec<usize>>,
    symbol_traversal_rank_cache:
        RefCell<HashMap<usize, std::rc::Rc<std::collections::BTreeMap<usize, usize>>>>,
    symbol_iteration_order_cache: RefCell<HashMap<usize, std::rc::Rc<Vec<usize>>>>,
    symbol_uuid_rank_cache:
        RefCell<HashMap<usize, std::rc::Rc<HashMap<String, usize>>>>,
    label_traversal_rank_cache:
        RefCell<HashMap<usize, std::rc::Rc<HashMap<(i32, i32), usize>>>>,
    symbol_occurrences_cache:
        RefCell<Option<std::rc::Rc<Vec<crate::erc::SymbolOccurrence>>>>,
    symbol_item_index_cache:
        RefCell<HashMap<usize, std::rc::Rc<HashMap<String, usize>>>>,
    screen_item_index_cache:
        RefCell<HashMap<usize, std::rc::Rc<crate::screen_rtree::ScreenItemIndex>>>,
    rule_area_cache_cache: RefCell<
        HashMap<
            usize,
            HashMap<String, std::rc::Rc<crate::rule_area::ScreenRuleAreaCache>>,
        >,
    >,
}

impl SchematicProject {
    pub fn from_load_result(load: LoadResult) -> Self {
        let by_path = load
            .schematics
            .iter()
            .enumerate()
            .map(|(index, schematic)| (schematic.path.clone(), index))
            .collect();
        let sheet_paths_by_instance = load
            .sheet_paths
            .iter()
            .enumerate()
            .map(|(index, sheet_path)| (sheet_path.instance_path.clone(), index))
            .collect();
        // Parent/children sheet indexes built once with the same
        // descendant-plus-longest-match selection the former
        // per-call scans used (sheet_paths are immutable here).
        let mut sheet_parent_by_instance: HashMap<String, String> = HashMap::new();
        let mut sheet_children_by_parent: HashMap<String, Vec<usize>> = HashMap::new();
        let mut sheet_paths_by_symbol_path: HashMap<String, Vec<usize>> = HashMap::new();
        for (index, sheet_path) in load.sheet_paths.iter().enumerate() {
            if !sheet_paths_by_symbol_path
                .contains_key(sheet_path.symbol_path.as_str())
            {
                sheet_paths_by_symbol_path
                    .insert(sheet_path.symbol_path.clone(), Vec::new());
            }
            sheet_paths_by_symbol_path
                .get_mut(sheet_path.symbol_path.as_str())
                .expect("symbol-path bucket just ensured")
                .push(index);
        }
        for (index, sheet_path) in load.sheet_paths.iter().enumerate() {
            if sheet_path.instance_path.is_empty() {
                continue;
            }
            if let Some(parent) =
                crate::loader::parent_loaded_sheet_path(&load.sheet_paths, sheet_path)
            {
                sheet_parent_by_instance.insert(
                    sheet_path.instance_path.clone(),
                    parent.instance_path.clone(),
                );
                if !sheet_children_by_parent.contains_key(parent.instance_path.as_str()) {
                    sheet_children_by_parent
                        .insert(parent.instance_path.clone(), Vec::new());
                }
                sheet_children_by_parent
                    .get_mut(parent.instance_path.as_str())
                    .expect("child-sheet bucket just ensured")
                    .push(index);
            }
        }

        Self {
            root_path: load.root_path,
            project: load.project,
            project_local_settings: load.project_local_settings,
            schematics: load.schematics,
            links: load.links,
            sheet_paths: load.sheet_paths,
            top_level_sheets: load.top_level_sheets,
            current_sheet_instance_path: load.current_sheet_instance_path,
            current_variant: load.current_variant,
            intersheet_ref_values: load.intersheet_ref_values,
            intersheet_ref_pages_by_label: load.intersheet_ref_pages_by_label,
            sheet_pages_by_virtual_page: load.sheet_pages_by_virtual_page,
            by_path,
            sheet_paths_by_instance,
            reduced_project_net_graph: RefCell::new(None),
            reduced_project_net_graph_for_board: RefCell::new(None),
            reduced_project_net_map_cache: RefCell::new(None),
            reduced_project_net_map_cache_for_board: RefCell::new(None),
            resolved_symbol_text_state_cache: RefCell::new(HashMap::new()),
            resolved_sheet_text_state_cache: RefCell::new(HashMap::new()),
            sheet_parent_by_instance,
            sheet_children_by_parent,
            sheet_paths_by_symbol_path,
            symbol_traversal_rank_cache: RefCell::new(HashMap::new()),
            symbol_iteration_order_cache: RefCell::new(HashMap::new()),
            symbol_uuid_rank_cache: RefCell::new(HashMap::new()),
            label_traversal_rank_cache: RefCell::new(HashMap::new()),
            symbol_occurrences_cache: RefCell::new(None),
            symbol_item_index_cache: RefCell::new(HashMap::new()),
            screen_item_index_cache: RefCell::new(HashMap::new()),
            rule_area_cache_cache: RefCell::new(HashMap::new()),
        }
    }

    pub fn root(&self) -> Option<&Schematic> {
        self.schematic(&self.root_path)
    }

    // upstream: SCHEMATIC::RootScreen() — the virtual root's screen is only a
    //   container; callers want the first top-level sheet's screen
    //   (eeschema/schematic.cpp:407-415).
    pub fn root_screen(&self) -> Option<&Schematic> {
        self.top_level_sheets
            .first()
            .and_then(|sheet| self.schematic(&sheet.schematic_path))
    }

    // upstream: SCHEMATIC::GetTopLevelSheets() (eeschema/schematic.cpp:2050)
    pub fn top_level_sheets(&self) -> &[crate::loader::LoadedTopLevelSheet] {
        &self.top_level_sheets
    }

    // upstream: SCHEMATIC::IsTopLevelSheet() membership test
    //   (eeschema/schematic.cpp:2123-2125)
    pub fn is_top_level_schematic(&self, schematic_path: &Path) -> bool {
        self.top_level_sheets
            .iter()
            .any(|sheet| sheet.schematic_path == schematic_path)
    }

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
        self.schematic(&current_sheet_path.schematic_path)
    }

    pub fn current_variant(&self) -> Option<&str> {
        self.current_variant.as_deref()
    }

    // Upstream parity: project-facing wrapper around the loader-owned occurrence/variant-aware
    // symbol text resolver used by KiCad callers that ask live symbols for `GetRef()` /
    // `GetFieldText()` on a sheet path. This is not a 1:1 KiCad API because the Rust tree still
    // routes through reduced loaded-path carriers instead of live `SCH_SHEET_PATH` / `SCH_SYMBOL`
    // methods, but it keeps project/CLI callers on the same owner as loader and netlist export
    // instead of re-reading raw parser-owned properties directly. Remaining divergence is the same
    // reduced loaded-path carrier behind the loader helper.
    pub fn resolved_symbol_property_value(
        &self,
        sheet_path: &LoadedSheetPath,
        symbol: &Symbol,
        field_name: &str,
    ) -> Option<String> {
        let graph = self.cached_reduced_project_net_graph(false);
        crate::loader::resolved_symbol_text_property_value_with_state(
            &self.schematics,
            &self.sheet_paths,
            sheet_path,
            self.project.as_ref(),
            self.current_variant(),
            symbol,
            &self.cached_resolved_symbol_text_state(symbol, &sheet_path.instance_path),
            field_name,
            graph.as_deref(),
        )
    }

    // Upstream parity: reduced local analogue for KiCad's current drawing-sheet source selection
    // on the project-facing API. This is not 1:1 because the tree still lacks a schematic-global
    // worksheet owner and full page-layout model, but it keeps the current-sheet ERC path on the
    // same source-selection behavior as `LoadResult`.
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

    // Upstream parity: reduced local analogue for the drawing-sheet `DS_DRAW_ITEM_TEXT` list on
    // the project-facing API. This is not 1:1 because the local tree still only parses `tbtext`
    // items and lacks the full worksheet draw-item model, but it keeps ERC on the same reduced
    // default/custom worksheet carrier as loader callers, including the exercised page-one
    // filtering KiCad applies before drawing-sheet text reaches ERC.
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
    //   loader::resolve_drawing_sheet_text_var_for_erc)
    // parity_status: partial
    // local_kind: upstream-native
    // divergence: same fallthrough divergences as the for_erc resolver;
    //   item positions/page gating use the current sheet instead of the
    //   dummy page-1 environment BuildDrawItemsList is built with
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
        Ok(self.shown_drawing_sheet_items_for_erc(raw_items, loaded_path))
    }

    // upstream: DS_DRAW_ITEM_LIST::BuildDrawItemsList() on the CLI ERC
    //   jobs path — EESCHEMA_JOBS_HANDLER::JobErc never loads the custom
    //   worksheet into the DS_DATA_MODEL singleton (only the GUI frame
    //   and plot InitRenderSettings do), so the singleton falls back to
    //   the built-in default worksheet (LoadDrawingSheet(""))
    // parity_status: partial
    // local_kind: upstream-native
    // divergence: item positions/page gating use the current sheet instead
    //   of the dummy page-1 environment BuildDrawItemsList is built with
    // local_only_reason: none
    // replaced_by: none
    // remove_when: none
    pub fn default_drawing_sheet_text_items_for_erc(
        &self,
    ) -> Result<Vec<WorksheetTextItem>, Error> {
        let Some(current) = self.current_schematic() else {
            return Ok(Vec::new());
        };
        default_reduced_worksheet_text_items(
            self.current_virtual_page_number(),
            current.screen.paper.as_ref(),
        )
    }

    pub fn default_drawing_sheet_shown_text_items_for_erc(
        &self,
    ) -> Result<Vec<WorksheetTextItem>, Error> {
        let Some(loaded_path) = self.current_sheet_path() else {
            return Ok(Vec::new());
        };

        let raw_items = self.default_drawing_sheet_text_items_for_erc()?;
        Ok(self.shown_drawing_sheet_items_for_erc(raw_items, loaded_path))
    }

    fn shown_drawing_sheet_items_for_erc(
        &self,
        raw_items: Vec<WorksheetTextItem>,
        loaded_path: &crate::loader::LoadedSheetPath,
    ) -> Vec<WorksheetTextItem> {
        raw_items
            .into_iter()
            .map(|mut item| {
                item.text = resolve_text_variables(
                    &item.text,
                    &|token| {
                        crate::loader::resolve_drawing_sheet_text_var_for_erc(
                            &self.schematics,
                            &self.sheet_paths,
                            loaded_path,
                            self.project.as_ref(),
                            self.current_variant(),
                            token,
                        )
                    },
                    0,
                );
                item.text = replace_worksheet_backslash_sequences(&item.text);
                item
            })
            .collect()
    }

    // Upstream parity: reduced local analogue for `DS_DRAW_ITEM_TEXT::GetShownText()` on the
    // project-facing ERC path. This is not 1:1 because the local tree still lacks the full
    // worksheet painter/title-block resolver stack, but it reuses the same reduced worksheet
    // shown-text slice plus reduced worksheet backslash-sequence handling as the loader API.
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
                            self.current_variant(),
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

    // Upstream parity: local current-sheet selection helper for project callers. This is not a
    // 1:1 KiCad routine because the reduced Rust project view still exposes selection directly on
    // `SchematicProject`, but it now reuses the same loader-owned occurrence refresh helpers as
    // `LoadResult` while keeping current-sheet intersheet-ref refresh scoped to the selected sheet.
    // Remaining divergence is limited to the same settings/display/model gaps as the loader path.
    pub fn set_current_sheet_path(&mut self, instance_path: &str) -> bool {
        if self.sheet_paths_by_instance.contains_key(instance_path) {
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
            let schematic_settings =
                ActiveSchematicSettings::from_project_settings(self.project.as_ref());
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
            refresh_live_symbol_occurrence_state(
                &mut self.schematics,
                &self.sheet_paths,
                &self.current_sheet_instance_path,
                self.current_variant.as_deref(),
            );
            refresh_live_sheet_variant_state(
                &mut self.schematics,
                &self.sheet_paths,
                &self.current_sheet_instance_path,
                self.current_variant.as_deref(),
            );
            true
        } else {
            false
        }
    }

    // Upstream parity: local project-view analogue for `SCHEMATIC::SetCurrentVariant()`. This is
    // not a 1:1 KiCad boundary because the reduced Rust project view still exposes selection
    // directly on `SchematicProject`, but it now shares the same occurrence refresh path as
    // `LoadResult`, including variant-sensitive intersheet-ref recompute and reduced project-graph
    // cache invalidation. Remaining divergence is limited to broader sheet-occurrence semantics
    // and the broader unported text-variable resolver surface.
    pub fn set_current_variant(&mut self, variant: Option<&str>) {
        self.current_variant = variant
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .map(str::to_string);
        self.clear_reduced_project_net_graph_cache();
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
        let schematic_settings =
            ActiveSchematicSettings::from_project_settings(self.project.as_ref());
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

    pub fn schematic(&self, path: &Path) -> Option<&Schematic> {
        // Exact stored-path hit first (the common case: sheet paths
        // carry the schematic path as loaded); canonicalized lookup
        // remains the fallback for non-canonical query paths.
        if let Some(index) = self.by_path.get(path) {
            return self.schematics.get(*index);
        }
        let canonical = path.canonicalize().unwrap_or_else(|_| path.to_path_buf());
        self.by_path
            .get(&canonical)
            .and_then(|index| self.schematics.get(*index))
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

    pub fn parents_of<'a>(
        &'a self,
        path: &'a Path,
    ) -> impl Iterator<Item = &'a HierarchyLink> + 'a {
        let canonical = path.canonicalize().unwrap_or_else(|_| path.to_path_buf());
        self.links
            .iter()
            .filter(move |link| link.child_path == canonical)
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

    pub fn child_sheet_path_for_uuid<'a>(
        &'a self,
        parent_instance_path: &str,
        sheet_uuid: Option<&str>,
    ) -> Option<&'a LoadedSheetPath> {
        self.sheet_children_by_parent
            .get(parent_instance_path)
            .and_then(|indexes| {
                indexes
                    .iter()
                    .filter_map(|index| self.sheet_paths.get(*index))
                    .find(|child| child.sheet_uuid.as_deref() == sheet_uuid)
            })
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

    // Upstream parity: reduced local analogue for the project-owned
    // `SCHEMATIC::ConnectionGraph()` access path. This is not a 1:1 KiCad graph owner because the
    // current tree still stores a reduced Rust net graph instead of a mutable
    // `CONNECTION_GRAPH`, but it keeps graph-owned net map and item-lookup state on
    // `SchematicProject` instead of rebuilding it independently in ERC/export helpers. Remaining
    // divergence is the still-missing full subgraph/driver object model behind that owner.
    pub(crate) fn reduced_project_net_graph(
        &self,
        for_board: bool,
    ) -> std::rc::Rc<ReducedProjectNetGraph> {
        let cache = if for_board {
            &self.reduced_project_net_graph_for_board
        } else {
            &self.reduced_project_net_graph
        };

        if let Some(graph) = cache.borrow().clone() {
            return graph;
        }

        let graph = std::rc::Rc::new(collect_reduced_project_net_graph(
            &self.schematics,
            &self.sheet_paths,
            self.project.as_ref(),
            self.current_variant(),
            for_board,
        ));
        *cache.borrow_mut() = Some(graph.clone());
        graph
    }

    // upstream: SCHEMATIC::ConnectionGraph() cache read without forcing a
    //   build — used by shown-text resolution so NET_*(pin) tokens can
    //   consume an already-built graph without recursing into graph
    //   construction itself
    // parity_status: partial
    // local_kind: upstream-native
    // divergence: none beyond the reduced graph cache above
    // local_only_reason: none
    // replaced_by: none
    // remove_when: none
    pub(crate) fn cached_reduced_project_net_graph(
        &self,
        for_board: bool,
    ) -> Option<std::rc::Rc<ReducedProjectNetGraph>> {
        if for_board {
            self.reduced_project_net_graph_for_board.borrow().clone()
        } else {
            self.reduced_project_net_graph.borrow().clone()
        }
    }

    pub(crate) fn cached_reduced_project_net_map(
        &self,
        for_board: bool,
    ) -> Option<std::rc::Rc<Vec<crate::connectivity::ReducedProjectNetEntry>>> {
        let cache = if for_board {
            &self.reduced_project_net_map_cache_for_board
        } else {
            &self.reduced_project_net_map_cache
        };
        cache.borrow().clone()
    }

    pub(crate) fn store_reduced_project_net_map(
        &self,
        for_board: bool,
        entries: std::rc::Rc<Vec<crate::connectivity::ReducedProjectNetEntry>>,
    ) {
        let cache = if for_board {
            &self.reduced_project_net_map_cache_for_board
        } else {
            &self.reduced_project_net_map_cache
        };
        *cache.borrow_mut() = Some(entries);
    }

    pub(crate) fn cached_resolved_symbol_text_state(
        &self,
        symbol: &Symbol,
        instance_path: &str,
    ) -> std::rc::Rc<crate::loader::ResolvedSymbolTextState> {
        let symbol_key = symbol as *const Symbol as usize;
        if let Some(state) = self
            .resolved_symbol_text_state_cache
            .borrow()
            .get(&symbol_key)
            .and_then(|by_path| by_path.get(instance_path))
        {
            return state.clone();
        }
        let state = std::rc::Rc::new(crate::loader::resolved_symbol_text_state(
            symbol,
            instance_path,
            self.current_variant(),
        ));
        self.resolved_symbol_text_state_cache
            .borrow_mut()
            .entry(symbol_key)
            .or_default()
            .insert(instance_path.to_string(), state.clone());
        state
    }

    pub(crate) fn cached_symbol_traversal_ranks(
        &self,
        schematic: &Schematic,
    ) -> std::rc::Rc<std::collections::BTreeMap<usize, usize>> {
        let key = schematic as *const Schematic as usize;
        if let Some(ranks) = self.symbol_traversal_rank_cache.borrow().get(&key) {
            return ranks.clone();
        }
        let ranks: std::rc::Rc<std::collections::BTreeMap<usize, usize>> = std::rc::Rc::new(
            self.cached_symbol_iteration_order(schematic)
                .iter()
                .copied()
                .into_iter()
                .enumerate()
                .map(|(rank, item_index)| (item_index, rank))
                .collect(),
        );
        self.symbol_traversal_rank_cache
            .borrow_mut()
            .insert(key, ranks.clone());
        ranks
    }

    pub(crate) fn cached_symbol_occurrences(
        &self,
    ) -> Option<std::rc::Rc<Vec<crate::erc::SymbolOccurrence>>> {
        self.symbol_occurrences_cache.borrow().clone()
    }

    pub(crate) fn store_symbol_occurrences(
        &self,
        occurrences: std::rc::Rc<Vec<crate::erc::SymbolOccurrence>>,
    ) {
        *self.symbol_occurrences_cache.borrow_mut() = Some(occurrences);
    }

    pub(crate) fn cached_symbol_iteration_order(
        &self,
        schematic: &Schematic,
    ) -> std::rc::Rc<Vec<usize>> {
        let key = schematic as *const Schematic as usize;
        if let Some(order) = self.symbol_iteration_order_cache.borrow().get(&key) {
            return order.clone();
        }
        let order = std::rc::Rc::new(crate::screen_rtree::symbol_iteration_order(
            &schematic.screen,
        ));
        self.symbol_iteration_order_cache
            .borrow_mut()
            .insert(key, order.clone());
        order
    }

    pub(crate) fn cached_symbol_uuid_ranks(
        &self,
        schematic: &Schematic,
    ) -> std::rc::Rc<HashMap<String, usize>> {
        let key = schematic as *const Schematic as usize;
        if let Some(ranks) = self.symbol_uuid_rank_cache.borrow().get(&key) {
            return ranks.clone();
        }
        let order = self.cached_symbol_iteration_order(schematic);
        let mut ranks: HashMap<String, usize> = HashMap::new();
        for (rank, item_index) in order.iter().enumerate() {
            if let crate::model::SchItem::Symbol(symbol) = &schematic.screen.items[*item_index] {
                if let Some(uuid) = symbol.uuid.clone() {
                    // Insert (not or_insert): duplicate UUIDs keep the
                    // last rank, matching the former HashMap collect.
                    ranks.insert(uuid, rank);
                }
            }
        }
        let ranks = std::rc::Rc::new(ranks);
        self.symbol_uuid_rank_cache
            .borrow_mut()
            .insert(key, ranks.clone());
        ranks
    }

    pub(crate) fn cached_label_traversal_ranks(
        &self,
        schematic: &Schematic,
    ) -> std::rc::Rc<HashMap<(i32, i32), usize>> {
        let key = schematic as *const Schematic as usize;
        if let Some(ranks) = self.label_traversal_rank_cache.borrow().get(&key) {
            return ranks.clone();
        }
        let index = self.cached_screen_item_index(schematic);
        let order = index.traversal_with_inserts(
            &[],
            crate::screen_rtree::Rect {
                min: [66, i32::MIN, i32::MIN],
                max: [66, i32::MAX, i32::MAX],
            },
        );
        let mut ranks: HashMap<(i32, i32), usize> = HashMap::new();
        for (rank, item_index) in order.iter().enumerate() {
            if let Some(crate::model::SchItem::Label(label)) =
                schematic.screen.items.get(*item_index)
            {
                ranks.insert(crate::erc::marker_iu(label.at), rank);
            }
        }
        let ranks = std::rc::Rc::new(ranks);
        self.label_traversal_rank_cache
            .borrow_mut()
            .insert(key, ranks.clone());
        ranks
    }

    pub(crate) fn cached_screen_item_index(
        &self,
        schematic: &Schematic,
    ) -> std::rc::Rc<crate::screen_rtree::ScreenItemIndex> {
        let key = schematic as *const Schematic as usize;
        if let Some(index) = self.screen_item_index_cache.borrow().get(&key) {
            return index.clone();
        }
        let index = std::rc::Rc::new(crate::screen_rtree::ScreenItemIndex::new(
            &schematic.screen,
        ));
        self.screen_item_index_cache
            .borrow_mut()
            .insert(key, index.clone());
        index
    }

    // upstream: SCH_RULE_AREA::UpdateRuleAreasInScreens per screen, read
    //   through SCH_ITEM::GetRuleAreaCache() by subgraph/exporter owners
    // parity_status: partial
    // local_kind: upstream-native
    // divergence: cached per (schematic, sheet occurrence) instead of
    //   refreshed in place on the screen; symbol pin unit selection uses
    //   the occurrence sheet path the caller supplies
    // local_only_reason: none
    // replaced_by: none
    // remove_when: none
    pub(crate) fn cached_rule_area_cache(
        &self,
        schematic: &Schematic,
        sheet_instance_path: Option<&str>,
    ) -> std::rc::Rc<crate::rule_area::ScreenRuleAreaCache> {
        let schematic_key = schematic as *const Schematic as usize;
        let instance_key = sheet_instance_path.unwrap_or_default();
        if let Some(cache) = self
            .rule_area_cache_cache
            .borrow()
            .get(&schematic_key)
            .and_then(|by_instance| by_instance.get(instance_key))
        {
            return cache.clone();
        }
        let index = self.cached_screen_item_index(schematic);
        let cache = std::rc::Rc::new(crate::rule_area::build_rule_area_cache(
            schematic,
            &index,
            sheet_instance_path,
        ));
        self.rule_area_cache_cache
            .borrow_mut()
            .entry(schematic_key)
            .or_default()
            .insert(instance_key.to_string(), cache.clone());
        cache
    }

    pub(crate) fn symbol_item_index_for_uuid(
        &self,
        schematic: &Schematic,
        uuid: &str,
    ) -> Option<usize> {
        let key = schematic as *const Schematic as usize;
        if !self.symbol_item_index_cache.borrow().contains_key(&key) {
            let mut by_uuid: HashMap<String, usize> = HashMap::new();
            for (index, item) in schematic.screen.items.iter().enumerate() {
                if let crate::model::SchItem::Symbol(symbol) = item {
                    if let Some(uuid) = symbol.uuid.as_ref() {
                        if !by_uuid.contains_key(uuid.as_str()) {
                            by_uuid.insert(uuid.clone(), index);
                        }
                    }
                }
            }
            self.symbol_item_index_cache
                .borrow_mut()
                .insert(key, std::rc::Rc::new(by_uuid));
        }
        self.symbol_item_index_cache
            .borrow()
            .get(&key)
            .and_then(|by_uuid| by_uuid.get(uuid).copied())
    }

    pub(crate) fn cached_resolved_sheet_text_state(
        &self,
        sheet_path: &LoadedSheetPath,
    ) -> Option<std::rc::Rc<crate::loader::ResolvedSheetTextState>> {
        let key = sheet_path as *const LoadedSheetPath as usize;
        if let Some(state) = self.resolved_sheet_text_state_cache.borrow().get(&key) {
            return Some(state.clone());
        }
        let state = std::rc::Rc::new(crate::loader::resolved_sheet_text_state(
            &self.schematics,
            &self.sheet_paths,
            sheet_path,
            self.current_variant(),
        )?);
        self.resolved_sheet_text_state_cache
            .borrow_mut()
            .insert(key, state.clone());
        Some(state)
    }

    fn clear_reduced_project_net_graph_cache(&self) {
        *self.reduced_project_net_graph.borrow_mut() = None;
        *self.reduced_project_net_graph_for_board.borrow_mut() = None;
        *self.reduced_project_net_map_cache.borrow_mut() = None;
        *self.reduced_project_net_map_cache_for_board.borrow_mut() = None;
        self.resolved_symbol_text_state_cache.borrow_mut().clear();
        self.resolved_sheet_text_state_cache.borrow_mut().clear();
        *self.symbol_occurrences_cache.borrow_mut() = None;
    }
}
