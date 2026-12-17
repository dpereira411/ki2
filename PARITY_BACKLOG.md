# Parity Backlog

This file is the authoritative **Phase 1** execution backlog. Keep it concise (~200 lines max):
move resolved history and long-form probe logs to `PARITY_BACKLOG_ARCHIVE.md`, and keep routine
status in `PARITY_INDEX.md`.

## Phase 1 Scope

Active entrypoints: `validate`, `erc`, non-SPICE `netlist` (`kicadsexpr`, `kicadxml`, `cadstar`,
`pads`, `orcadpcb2`, `allegro`), `bom`, and `python-bom`.

Out of scope for Phase 1 (see `SCOPE.md` and `AGENTS.md` Phase 1 Scope Gate):
- SPICE / IBIS simulation and simulation netlists (existing `src/sim.rs` / `src/spice_grammar.rs` frozen)
- Agent Lane commands and PCB (Phase 2+; see `CLI_ROADMAP.md`)
- GUI / editor-only flows and third-party non-KiCad CAD importers
- Reproducing C++ non-determinism, stdlib-specific tie-breaking, or UB (see `determinism.md`)

## Verified Baseline

- **Netlist corpus:** 31/31 upstream QA projects byte-identical `kicadsexpr` (tool/date normalized)
  and XML membership-identical; `video` exact.
- **BOM:** byte-identical on `video` (including `--sort-field Value`).
- **ERC corpus:** 33/33 QA projects category-exact (5 by code-name alias), full `video` 1656=1656,
  `complex_hierarchy_shared` 144=144.
- **Cache-derived components:** sole production path (0 DSU fallbacks across 119 measured inputs before the gate was removed; DSU oracle is `#[cfg(test)]`-only).
- **Hermetic test suite:** `just test` / `cargo test` passes 100% hermetically (1,328 tests);
  `just test-host` (`--include-ignored`) covers the 11 stock-KiCad-library tests.
- **Test scoreboard (2026-12-17):** 0 `gap` rows across all 577 rows of
  `PHASE1_TEST_SCOREBOARD.tsv` — every upstream QA case is `covered`, `partial` (with concrete
  blocker), or out-of-scope with upstream caller evidence in `TEST_PARITY.md`.

## Active Phase 1 Queue

Sequence work using the CLI call-graph reachability map (`tools/phase1_reachability.py`) and
non-GUI upstream test baseline (`TEST_PARITY.md`). Port owning routines from `/Users/Daniel/Desktop/kicad`;
never retune test expectations to fit a shortcut.

### Priority 1 — CLI-reachable upstream test failures
Port each case from `tests/upstream/kicad/` when fixing its owning routine (note: the detached
`upstream-tests-baseline` worktree was pruned without merging `test_port_inventory/*.tsv` or
`tests/upstream_port_*.rs` to `main`):

- [x] `test_resolve_drivers.cpp::PowerSymbolPinPrecedence` — global power-pin precedence in
  `ResolveDrivers` (expected `GLOBALVCC`, got `/P`). Fixed by porting
  `SCH_PIN::GetDefaultNetName()`'s power branch (symbol Value for global/local
  power lib parents) into `reduced_power_pin_driver_text` and the
  `merge_inputs_from_cache` adapter; regression
  `connectivity::tests::subgraphs_and_drivers::resolve_drivers_power_symbol_pin_precedence`.
- [x] `test_resolve_drivers.cpp::SheetPinOutputBias` — output sheet-pin bias in `ResolveDrivers`
  (expected `/OUT`, got `/IN`). Ranking already matched upstream in all paths; locked in with
  `connectivity::tests::subgraphs_and_drivers::resolve_drivers_sheet_pin_output_bias`
  (plus existing merge-path G5).
- [x] `erc/test_erc_four_way.cpp::ERCFourWayJunctions` — `issue17870` now reports the
  upstream 6 findings. `check_four_way_junction` ports
  `ERC_TESTER::TestFourWayJunction`'s connMap (per-occurrence symbol pins deduped
  per pin stack + non-graphic lines incl. buses, count ≥ 4) instead of graph
  component counting; `JUNCTION_HELPERS::AnalyzePoint`/`POINT_INFO` ported to
  `src/junction_helpers.rs` with unit tests mirroring `test_junction_helpers.cpp`.
  Regressions: `tests/erc.rs::erc_four_way_junctions_issue17870_reports_six`,
  `junction_helpers::tests::*`. Verified native-vs-ki2 on bus/wire fixtures.
- [x] ERC `erc/` QA-battery scoreboard closure (2026-12-16): all 27 previously unmapped
  `erc/` upstream cases are mapped in `TEST_PARITY.md` — 23 equivalent, 3 out of scope
  (the two `test_erc_signal_pin_to_pin.cpp` cases are orphaned upstream: unregistered in
  `qa/tests/eeschema/CMakeLists.txt`, referencing a `GetPotentialSignals()` API and
  fixtures that do not exist in the tree; `ERCRuleAreaItemDeletion` is an editor
  delete-then-rerun pointer-lifetime regression unreachable from batch `JobSchErc`),
  and 1 partial (`Issue1768_NetlistPreferUserNet_ReverseOrder`: missing ordering-flip +
  `unconnected-(` duplicate unit for the private `create_base_pin_list` dedupe).
  New `tests/erc_upstream_fixture_parity.rs` replays 14 previously unused bundled QA
  fixtures through the full `erc::run` battery with upstream severity configs
  (ground-pin matrix + rule toggle, 7-fixture no-connect table, single-global counts
  issue13212→3 / erc_label_test→7, issue9367→13, issue16897 similar triplet,
  label-not-connected table, erc_wire_endpoints→4, erc_multiple_pin_to_pin→2,
  hierarchical totals 3/0/2, issue19646→5). No missing owning routine found: every
  `ERC_TESTER::Test*` / `CONNECTION_GRAPH::ercCheck*` branch these cases exercise was
  already ported; ki2 == kicad-cli 10.0.0 code-for-code on issue16897.
- [ ] `test_lib_part.cpp::DefaultDrawings` — **Deferred (non-CLI internal API).**
  Upstream's ctor stores the 5 default fields as `SCH_FIELD` draw items;
  ki2's `LibSymbol::new` stores the same 5 defaults as properties. No Phase 1
  CLI output distinguishes the carriers (native-vs-ki2 XML libparts + BOM
  byte-identical on a fields-omitting fixture, 2026-12-16); the draw-item
  count itself is unreachable from CLI observables. Revisit only if a CLI
  consumer of `LIB_SYMBOL` draw items appears.
- [x] `test_sch_sheet_list.cpp::TestSheetListPageProperties` — loader no longer
  pre-assigns sheet pages: CLI load leaves pages empty unless file
  sheet-instance tokens carry them (`SetInitialPageNumbers` is GUI-only),
  and `${#}` resolves to the token page. Ported 2026-12-16; regression
  `tests/bom_export.rs::bom_page_token_uses_sheet_instance_page_tokens`
  (native-verified root `"1"` / child `"7"`, empty without tokens).

### Priority 2 — Connection-graph cutover & retiring `src/connectivity/reduced.rs`
1. **Freeze `src/connectivity/reduced.rs` and `SchematicProject` caches** — add no new transitional
   fields, helpers, or unmeasured caches.
2. [x] **Move the DSU oracle under `#[cfg(test)]`** — done 2026-12-16: production
   DSU fallback branch removed (cache-derived components are the sole
   production path in the net-graph build and at-point lookups); `DisjointSet`
   and `collect_connection_components*` are `#[cfg(test)]` differential oracles
   only. Measured 0 production fallbacks across 119 inputs before removal;
   full suite + 31/31 byte-identical netlist corpus retained after.
3. **Complete live `CONNECTION_SUBGRAPH` / `SCH_CONNECTION` ownership** (Gates 1–3): move
   remaining `connection_graph.rs` and `connection_subgraph.rs` consumers off reduced projections
   in `reduced.rs`, including `SCH_SYMBOL`/`SCH_PIN` live ownership and `SCH_SHEET_PATH` live chain.
   - [x] 2026-12-16 cutover units A–C (see `PARITY_INDEX.md` connection-graph entry for the exact
     list): net-code assignment + subgraph snapshot helpers → `connection_subgraph.rs`;
     SCH_CONNECTION naming helpers → `sch_connection.rs`; `PointKey` helpers +
     `ReducedProjectConnectionType` predicates → `mod.rs`; `reduced_subgraph_driver_connection`
     inlined away. `src/connectivity/reduced.rs`: 7064 → 6839 lines,
     `local-only-transitional` markers 29 → 27; full suite green, 31/31 semantic netlist corpus.
   - [x] 2026-12-16 retirement milestone 1 (`d2a7f22`): deleted the provably dead `None =>`
     branch in `collect_reduced_project_net_graph_from_inputs` component synthesis (occurrence
     inserted before the match; no intervening continue), dropped the always-`Some` adapter
     round-trip, inlined `build_adapter_item_index`. Premise correction recorded: the
     variable-name fallback in `cache_derived_connection_components` fires on real inputs
     (probe: `intersheet_refs_group_global_labels_by_rule_area_net_class`), so the
     weak-rename/same-name-absorption passes were LIVE and stayed (until M3 stage 2).
     6839 → 6815 lines, markers 217 → 216.
   - [x] 2026-12-16 retirement milestone 2 (`2bd8bbd`): split schematic facts from component
     synthesis — new `ReducedSchematicFacts` + `cached_schematic_facts()` built WITHOUT
     `update_item_connectivity`/`cache_derived_connection_components`; four fact-only production
     consumers rewired onto it (wire-label full names, netclass sweep, directive rule areas,
     excluded-rule-area check); component synthesis now serves only loader at-point resolvers.
     `schematic_content_fingerprint`, `resolve_reduced_driver_name_candidate_on_component`,
     `resolve_reduced_netclass_on_component`, `connection_component_at_for_sheet` are
     load-bearing and retained. 6815 → 6861 lines (facts split added; M3/M4 must compensate).
   - [x] 2026-12-16 retirement milestone 4 (`37cfa29`): test-only DSU oracle moved out of
     `reduced.rs` into `src/connectivity/tests/dsu_oracle.rs` (with two test-only
     source-item-kind helpers from `sch_connection.rs`); the oracle lost its dead
     point_snapshot/segments override parameters; production dropped the oracle-only
     `segment_source_items`/`junctions` fields, 2 of 10 line-cache tuple slots, and
     `cache_derived_connection_components` takes plain wire/bus slices. 6861 → 6115 lines.
   - [x] 2026-12-16 M3 stage 1 (`ee5e514`): layered bus/wire synthesis (the Gate-1 prerequisite)
     moved into `connection_subgraph.rs::synthesize_layered_connection_components` (identity×layer
     union-find over point snapshots, bus-neighbor gate, Absorb() survivor merge-back); the
     bus-entry midpoint link now reads `connected_bus_items` (upstream `m_connected_bus_item`);
     6115 → 5691 lines; Gate 1 unblock path consumed. Stage 2 (`6d76830`): with bus-entry
     linking owned by `connected_bus_items` the `merged_on_variable_name` fallback provably
     never fires (zero probes across the suite + 31/31 semantic corpus), so the downstream
     reduced passes are dead: deleted the weak-rename/same-name-absorption passes, 10 helper
     fns, both call sites, the fallback return leg, 23 pinning tests; 5691 → 5674, markers 213.
   - [x] 2026-12-16 M3 stage 3a (`d069fa8`) + 3b-i (`13676fd`): deleted the
     `PendingProjectSubgraph` carrier (drafts accumulate directly as `ReducedProjectSubgraphEntry`)
     and `cache_derived_connection_components` from `reduced.rs` (per-occurrence pipeline now
     owned by `connection_subgraph.rs::build_occurrence_connection_components`); 5674 → 5623.
   - [ ] **Milestone 3 stage 3b-ii (direct `LiveReducedSubgraph` construction) — in progress.**
     - [x] 2026-12-17 3b-ii part 1: `collect_reduced_net_map` de-genericized (closure params
       folded into internal closures keyed off `ReducedProjectGraphInputs`) and flattened to `Vec<ReducedNetSubgraph>` (`ReducedNetMapEntry` + its `pub(crate)`
       re-export deleted from `mod.rs`; `ReducedNetSubgraph` gained the owned `name`).
       5623 → 5616 lines; markers 213 (unchanged).
     - [ ] Remaining: converting merge output → `ConnectionComponent` →
       `collect_reduced_net_map` naming → `collect_reduced_strong_drivers` +
       `build_pending_reduced_subgraph_driver_connection` → live handles. Those three are
       upstream-shaped owners whose divergence is placement + reduced projections, not
       existence; deletion requires the ~1,700-line per-occurrence build to name subgraphs
       from `MergeSubgraph::driver_connection` (shown-text rollback for `${...}`, NC
       placeholders, split-bus fallbacks), caller-by-caller.
   - [ ] **`update_item_connectivity` graduation to `connection_graph.rs` — condition not met.**
     It still consumes 12 `reduced.rs` production helpers (`collect_connection_points_for_sheet`,
     `line_item_hit_test_*`, `segment_hit_test_ius`, `connection_item_member_at`,
     `member_kind_for_line`, projected-pin naming, …) shared with the M3 stage-3 path; moving
     the fn alone would be a file-only shuffle. Graduates with the stage-3 cutover.

### Priority 3 — CLI-reachable blocked upstream clusters
Filter against `tools/phase1_reachability.py` to skip GUI/editor/save-as/SPICE-only cases:
- [x] `JUNCTION_HELPERS::AnalyzePoint(EE_RTREE)` / `POINT_INFO` — ported to
  `src/junction_helpers.rs` (`8a97eac`) with unit tests mirroring `test_junction_helpers.cpp`,
  unblocking `ERCFourWayJunctions` above.
- [x] Multi-top-level-sheet loading (`SCHEMATIC` virtual root, `TOP_LEVEL_SHEET_INFO`,
  `top_level_sheets`, `BuildSheetList` over multiple roots — 15 upstream cases) — done
  2026-12-16: `load_schematic_trees` multi-root load + `TopLevelSheetInfo` project-file
  parsing/migration landed; 13 active cases mapped in TEST_PARITY.md (10 equivalent,
  2 partial editor-only mutation, 1 skipped-upstream/commented-out); runtime
  `AddTopLevelSheet`/`RemoveTopLevelSheet` editor mutation APIs remain unported
  (no CLI-reachable caller).
- [ ] CLI-reachable `SCH_PIN` / `SCH_SYMBOL` / `SCH_SHEET` / `SCH_SHEET_PATH` / `SCH_SCREEN` /
  `LIB_SYMBOL` methods needed by load, ERC, netlist, and BOM.
- [x] Non-determinism test-oracle migration, part 1 (see `determinism.md`) — done 2026-12-16:
  semantic oracles shipped (`compare_netlists.py --semantic` 31/31; `assert_bom_equivalence_class_order`
  and `assert_erc_semantic_multiset` in `tests/support/integration.rs`), differential tests
  migrated, and `cityhash64`/`LibcxxHashTableSim`/`simulated_net_map_order` plus `libcpp_sort`
  retired (deterministic `BTreeMap` / tie-broken `sort_by` replacements). Remaining:
  `apply_marker_equivalence_filter` (CompareMarkers UB emulation) — kept, documented in
  `determinism.md` #3 for a separate gate/flag decision.

### Explicit Non-Priorities (Do Not Pick Up Unprompted)
- SPICE / IBIS simulation and simulation netlists (out of scope for Phase 1).
- Agent Lane and PCB commands (Phase 2+).
- Unmeasured performance work (caching, indexing, borrow refactors).
- Parser/CLI diagnostic wording polish.
- Emulating C++ non-determinism, stdlib quirks, or UB (see `determinism.md`).

## Open Blockers & Parked Residuals

1. **Transitional connectivity ownership (`src/connectivity/reduced.rs`)**
   - **Blocker:** Subgraph construction, same-name absorption, and some netclass/pin-to-pin queries
     still run through reduced carriers and index snapshots rather than live `m_items` /
     `SCH_CONNECTION` / `CONNECTION_SUBGRAPH` objects.
   - **Unblock path:** ~~Move DSU to `#[cfg(test)]`~~ (done 2026-12-16) →
     ~~move the test-only DSU oracle out of `reduced.rs`~~ (done 2026-12-16,
     `37cfa29`: oracle + segment views now live in `src/connectivity/tests/dsu_oracle.rs`;
     production line cache and segment views shrank with it) →
     ~~port layered bus/wire split into the live `CONNECTION_SUBGRAPH` owner~~ (done 2026-12-16,
     `ee5e514`: `synthesize_layered_connection_components` in `connection_subgraph.rs`;
     bus-entry link reads `connected_bus_items`) → delete dead weak-rename/absorption passes
     (done 2026-12-16, `6d76830`) → direct `LiveReducedSubgraph` construction from merge output
     (M3 stage 3 above) → graduate `update_item_connectivity`.

2. **Full library plugin/cache ownership (`src/symbol_library.rs`)**
   - **Blocker:** Global/project tables and `LIB_DATA` status caching exist, but full KiCad
     footprint-object parsing and stock-root configuration remain partial.
   - **Unblock path:** Keep KiCad-format (`KiCad` / `Legacy`) library paths aligned as CLI-reachable
     ERC/netlist checks require them; do not expand third-party CAD importers.

3. **Known differential residuals (parked — do not fit):**
   - `issue19646`: net-code shift in bus-heavy projects (same class as `issue18606`), 1 extra
     `PWR_FLAG` pin-to-pin marker, 1 extra bus-entry conflict (`/MCU/RES.PWM` vs `RES{RESOLVER}`).
     Traces to Gate 2/3 absorption fidelity.
   - `issue13431`: single-pin net naming (`Net-(U1-NI)` native vs `unconnected-(U1-NI-Pad2)` local);
     parked pending deterministic runtime verification (re-signed macOS LLDB is SIGKILLed on
     macOS 26.6.2; use Linux `kicad/kicad` container if needed).
   - Standalone `bus_pci`: `pin_not_connected` (22 deterministic vs native 18–21 run-variant from
     `CompareMarkers` UB) and run-variant stub-marker wire order (ASLR pointer order). Classified
     non-deterministic in `determinism.md` — do not fit.
   - `ERCE_UNRESOLVED_VARIABLE` marker position for text/text-box children *inside* symbols:
     upstream (erc.cpp:300/321) places the marker at the transformed text bounding-box centre
     (`transform(bbox.Centre()) + symbol pos`); ki2 (erc.rs:2025-2040) uses the transformed
     symbol anchor (`project_symbol_pin_at`). Diverges only for rotated/mirrored symbols or
     text whose box centre ≠ anchor. Found in the test_sch_symbol/label-bounding-box audit
     (2026-12-17); unblock path: port the `GetBoundingBox()`-centre branch in the
     unresolved-variable marker pass with a focused rotated-symbol regression.

## Sign-Off Criteria (Phase 1)

- **Parser (`src/parser.rs`):** routine work complete for KiCad schematic/symbol formats.
- **Loader / hierarchy (`src/loader.rs`):** no ownership-visible gaps for exercised sheet-path,
  occurrence, page-number, and intersheet-reference behavior.
- **Connection graph (`src/connectivity/`):** exercised connectivity, driver selection, net naming,
  and exporter-visible net ownership come from one upstream-shaped graph owner with `reduced.rs`
  retired or strictly quarantined.
- **ERC (`src/erc.rs`):** exercised checks consume graph-, library-, and hierarchy-owned state.
- **Export (`src/netlist.rs`, `src/bom.rs`):** non-SPICE netlist and BOM exports consume
  graph-owned state and pass semantic-equivalence differential checks (`determinism.md`).

## Testing Strategy

- Upstream QA sources and fixtures live under `tests/upstream/kicad/` (revision `0feeca2a80`).
- `just test` / `cargo test`: hermetic suite against bundled fixtures (0 host dependencies).
- `just test-host` (`cargo test -- --include-ignored`): includes the 11 tests requiring installed
  stock KiCad libraries.
- Differential checks against native `kicad-cli` must follow `determinism.md` (semantic
  equivalence over non-deterministic ties/UB rather than brittle macOS-`libc++` byte matching).
