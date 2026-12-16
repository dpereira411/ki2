# Parity Backlog

This file is the authoritative execution backlog for parity work in this repository.

## Resume here

Detailed resolved history and probe logs through 2026-12-16 were moved verbatim to
`PARITY_BACKLOG_ARCHIVE.md`.

Verified baseline on `main`:
- Netlist corpus: 31/31 byte-identical `kicadsexpr` (tool/date normalized) and XML membership-identical; `video` exact; SPICE 15/20 byte-identical (5 item-order diffs).
- BOM: byte-identical on `video` (including `--sort-field Value` equivalence-class order).
- ERC corpus: 33/33 category-exact (5 by code-name alias), full `video` 1656=1656, `complex_hierarchy_shared` 144=144.
- Cache-derived component adoption: 0 DSU fallbacks across 119 measured inputs (DSU retained as gate oracle).

Open items:
- [ ] **Priority 1 & 2 upstream test baseline** — see [Test-baseline priority code-areas](#test-baseline-priority-code-areas-2026-12-16) below (5 known baseline failures + live object APIs, annotation, junction helpers, multi-top-level sheets, library ownership, schematic writer).
- [ ] **Live connection-graph & object ownership (Gate 1–3 cutover)** — `SCH_SYMBOL`/`SCH_PIN` live ownership, `SCH_SHEET_PATH` live chain, and retiring the reduced graph + DSU oracle in `src/connectivity.rs`.
- [ ] **Known differential residuals (Gate 2/3 absorption / runtime-fact-parked; do not fit):**
  - `issue19646`: net-code shift in bus-heavy projects (same class as `issue18606`), 1 extra `PWR_FLAG` pin-to-pin marker, 1 extra bus-entry conflict (`/MCU/RES.PWM` vs `RES{RESOLVER}`).
  - `issue13431`: single-pin net naming (`Net-(U1-NI)` native vs `unconnected-(U1-NI-Pad2)` local); parked on unresolved runtime driver/cache state.
  - Standalone `bus_pci`: `pin_not_connected` 22 deterministic vs native 18–21 run-variant (`SYSRST-` / `CompareMarkers` layout sensitivity) and run-variant stub-marker composition; parked (pointer-order class).

## Goal

Short term:
- strict upstream-shaped parity in the KiCad schematic pipeline

Long term:
- a KiCad-compatible CLI for agents
- richer agent-native commands built on the same owning internals

Current priorities:
- strict ERC parity
- strict net naming parity
- strict netlist/export parity
- simulation-model parity last

Completion rule:
- plausible output is not enough
- passing tests is not enough
- a feature is done only when its owning code flow aligns intentionally with upstream, or the
  remaining gap is explicitly blocked with a concrete unblock path

Execution rule:
- after each successful substantial work-unit commit, push upstream before continuing unless a real
  blocker prevents pushing

## Product Lanes

Compatibility lane:
- KiCad-compatible CLI behavior where parity is the goal

Agent lane:
- richer machine-facing commands that intentionally go beyond KiCad CLI

Rule:
- agent-lane commands must not create new owners of connectivity, hierarchy, library, or export
  facts
- agent-lane commands must not take new hard dependencies on `local-only-transitional` routines
  when the missing upstream-shaped owner is the real blocker
- if a transitional helper remains necessary, record what replaces it or the concrete condition
  that removes it before building more surface on top of it

First planned intentional divergence after the strict-parity core:
- one deterministic design-snapshot JSON command exposing schematic, libraries, pins,
  connectivity, net naming, BOM-facing data, and validation-facing detail
- this is an external projection only, not a new owner of any fact

## Current State

Parser:
- parser-only routine work is effectively exhausted
- remaining gap is narrow final diagnostic wording polish

Loader / hierarchy:
- operational and broadly close to upstream
- remaining sign-off gaps are connection-backed shown text, fuller hatch/cache behavior, and any
  richer occurrence-owned state later needed by ERC
- progress 2026-12-15: SCH_SYMBOL::ResolveTextVar special-token branches ported
  (loader::resolve_symbol_special_text_var: SIM.* empty, unset template fields empty,
  FOOTPRINT_LIBRARY/NAME, UNIT, SHORT_REFERENCE, SYMBOL_LIBRARY/NAME/DESCRIPTION/KEYWORDS,
  EXCLUDE_FROM_BOM/BOARD/SIM + DNP sheet-or-symbol flags), wired into the ERC TestTextVars
  symbol-field/lib-text chains and resolved_symbol_text_property_value_with_state;
  verified per-token against kicad-cli 10.0.0 (special tokens resolve; lowercase ${unit}
  and unknown tokens stay unresolved in both). Pin-function branch ported 2026-12-15
  (loader::resolve_symbol_pin_function_text_var: REFERENCE/SHORT_REFERENCE/UNIT(pin)
  over all lib pins with no-separator SubReference, PIN_NAME/BASE/ALT_LIST, and
  NET_NAME/SHORT_NET_NAME/NET_CLASS(pin) through pin connections incl. the
  "/<NO NET>" driverless form and "<Unresolved: pin N>" miss form; verified against
  kicad-cli ERC + netlist values). Remaining in this family: OP(...) operating-point
  tokens ported 2026-12-15 for the no-operating-point-data case
  (loader::resolve_symbol_op_text_var ahead of cross-reference in both symbol
  chains: anchored OP regex incl. the OPACITY quirk, pin match against
  selected-unit lib pins, misses resolve "?", found signals resolve "--"
  via the empty operating-points map, "gnd"/"0" spice signals resolve "";
  verified token-for-token against kicad-cli netlist value + ERC counts;
  label-side OP branch ported 2026-12-15 (root-sheet Connection() lookup
  resolves through the final local name — "gnd"/"0" -> "", else "--" — while
  child sheets miss the lookup and resolve "?"; verified against kicad-cli
  driver-naming probes: root net "--", child net "?"); any real
  operating-point data remains out of scope); rule-area flag contribution to
  ResolveExcluded* ported 2026-12-15 (SCH_ITEM::ResolveExcluded* rule-area half:
  connectivity::reduced_symbol_in_excluded_rule_area over the cached rule-area
  containment, flags read from the area item itself — verified against kicad-cli
  inside/outside probes; edge divergence remains the reduced field-box projection
  for symbols whose raw token field text is wider than its shown text);
  instance unit-selection in delegated NET_*/PIN_NAME search and
  the loader-chain cross-reference branch ported 2026-12-15 (GetUnitSelection per
  candidate sheet path in resolve_symbol_pin_text_var + cross-ref-first ordering in
  resolved_symbol_text_property_value_with_state; SCHEMATIC::ResolveCrossReference
  miss forms aligned: not-found "<Unresolved: REF>", wrong-type KIID
  "<Unknown reference: REF>", field miss "<Unresolved: REF:FIELD>" — verified
  against kicad-cli on reused-sheet probes),
  netlist component field texts now resolve through shown text with the project
  graph threaded into the loader chain (2026-12-15, incl. NET_*(pin) values
  matching native export); SCH_PIN::compare ordering for pin-function lib-pin
  searches ported 2026-12-15 (candidates sorted by cmp_kicad_draw_order at the
  REFERENCE-family, BASE/ALT_LIST, delegated NET_*/PIN_NAME, and alt-unit
  pin-unit searches, so storage order no longer matters for converter-built
  lib symbols; sexpr/legacy parser storage was already compare-sorted);
  local-power vs global-power prepend distinction in NET_NAME(pin) ported
  2026-12-15 (recacheName rule in resolve_reduced_project_net_connection_name_
  for_symbol_pin: local-power drivers prepend the sheet path, global-power
  and normal-pin drivers return the bare local name; verified against
  kicad-cli: root local "/LGND", global "VCC", child local "/A/LGND")

Connection graph:
- this is the primary active subsystem
- reduced connectivity is not the end target
- strict ERC/net naming/export work still depends on fuller live graph ownership

ERC:
- reduced ERC engine and first `erc` CLI command are live
- remaining major gaps are drawing-sheet text-vars, fuller pin-to-pin exactness, and checks blocked
  on missing symbol-library / footprint-library subsystems

Export:
- first local `netlist --format xml` command is live
- remaining export parity is graph-owned connectivity fidelity plus fuller CLI/report schema
  fidelity

Simulation:
- deferred unless it blocks ERC or net naming

## Active Queue

Sequencing note (2026-12-16): consult the
[Test-baseline priority code-areas](#test-baseline-priority-code-areas-2026-12-16)
below first; those code-areas are the current priority map derived from the full
upstream test baseline. Items 5 and 6 here are explicitly deprioritized.

1. Connection-graph parity
   - prioritize the Gate 1 source port and focused tests
   - port later graph routines with explicit inputs while earlier acceptance cases are open
   - apply the relevant acceptance gates before switching production callers
   - the owner must cover exercised connection points, connected subgraphs, driver selection,
     item-to-subgraph lookup, resolved net names, and exporter-visible net ownership
   - once a shared graph owner exists for an exercised fact, move callers onto it instead of
     adding one-off scans
   - Ki2 already has live handles for propagation, drivers, and pin export. Construction and
     same-name absorption still run on reduced entries before those handles are built. See the
     [subgraph migration plan](#connection_subgraph-migration) for what to port next and when
     dependent ERC and export work can proceed.

2. Remaining connection-backed shown-text exactness
   - keep this tied to graph/settings ownership, not ad hoc text-variable helpers
   - `sheet_path_human_readable(..., escape_sheet_names = true)` now uses the shared
     `EscapeString(..., CTX_NETNAME)` port, including slash escaping and CR/LF removal. Sheet-name
     `GetShownText()` now resolves `#`, `##`, `SHEETPATH`, project/sheet fields, and parent sheet
     variables through an explicit caller context. A native CLI differential on a temporary
     `hierarchical.kicad_sch` fixture with `Page-${#}` and an explicit page instance confirmed
     `/Page-2/` for the design header and `/Page-/` for component sheet paths/properties; without
     that page instance, the design header emits `/Page-/`. The resolver regression captures the
     no-page and explicit-page cases, and the graph driver's expected local name now uses the
     human-readable path. This closes only the observed sheet-name resolver slice: broader token,
     variant, and live hierarchy ownership parity remain open. Keep the fixture
     evidence scoped to these calls; do not infer general `GetShownText()` parity from it.
     Long root-name form (`aUseShortRootName = false`) ported 2026-12-15: ki2 now
     prefixes the root screen's file stem (`hierarchical/Page-2/`), matching upstream
     `SCH_SHEET_PATH::PathHumanReadable(false, ...)`; the short form remains the
     default for netlist/export callers.

3. Loader / hierarchy 1:1 sign-off gaps
   - finish only the remaining ownership-visible gaps
   - do not expand loader convenience that re-derives graph-owned facts

4. Netlist / export connectivity parity
   - keep export consuming graph-owned net state
   - remaining CLI/report work is schema/config fidelity, not local connectivity rebuilds

5. Final parser diagnostic wording polish [LOW PRIORITY: no upstream-test
   baseline leverage; take after the test-baseline priority code-areas]
   - CLI exit codes aligned 2026-12-16 (`CLI::EXIT_CODES`: args=1,
     unknown/write-fail=2, invalid input=3, output-conflict=4,
     violations=5) with native stderr messages for netlist/erc/bom/
     python-bom failure modes (regression
     `cli_exit_codes_match_kicad_cli`); remaining wording gaps are the
     flat ki2 usage text vs native per-command argparse help and wx
     timestamped write-error lines

6. Simulation-model parity last [LOWEST PRIORITY; keep after priority code-areas]

### Test-baseline priority code-areas (2026-12-16)

Measured over all 578 upstream eeschema Boost cases during the 2026-12-16 baseline audit:
130 passing (111 newly ported green + 19 already-green), 5 baseline-fail,
182 blocked, 261 out-of-scope.
Note (2026-12-16 hygiene pass): the detached `upstream-tests-baseline` worktree that held
`test_port_inventory/*.tsv` and `tests/upstream_port_*.rs` was pruned without being merged
to `main`; those files are not present in this checkout, so use the priority list below and
`TEST_PARITY.md` as the sequencing signal (and port each Priority 1 test directly onto `main`
when fixing its owning routine). Prefer code-areas that flip a `baseline-fail` case or unblock
a `blocked` case over cosmetic or unmeasured performance work. Keep ports source-driven and
ownership-first; do not retune test expectations or add production structure only to satisfy a test.

Priority 1 — flip the 5 remaining baseline-fail cases (port each case from `tests/upstream/kicad/`
when fixing its owning routine; upstream expected values are unchanged):
- `test_resolve_drivers.cpp::PowerSymbolPinPrecedence` — global power-pin
  precedence in ResolveDrivers (expected `GLOBALVCC`, got `/P`).
- `test_resolve_drivers.cpp::SheetPinOutputBias` — output sheet-pin bias
  (expected `/OUT`, got `/IN`).
- `erc/test_erc_four_way.cpp::ERCFourWayJunctions` — issue17870 four-way junction
  count is 4 locally vs upstream 6 (`erc-four-way-junction`; connection-graph
  junction point semantics).
- `test_lib_part.cpp::DefaultDrawings` — `LIB_SYMBOL` default fields must be
  5 draw items; `LibSymbol::new` stores them as properties with 0 draw items.
- `test_sch_sheet_list.cpp::TestSheetListPageProperties` — loader pre-assigns sheet
  pages (children 1/2, root path None) instead of leaving all pages empty for
  `SetInitialPageNumbers()` (root=1,2,3); add the `AllSheetPageNumbersEmpty` /
  `SetInitialPageNumbers` API and loader initialization order.

Priority 2 — largest blocked upstream-case clusters, ranked by case count:
- Live object API surface (`SCH_PIN`, `SCH_SYMBOL`, `SCH_SHEET`, `SCH_SHEET_PATH`,
  `SCH_SCREEN`, `SCH_ITEM`): `test_sch_pin.cpp` (15), `test_sch_symbol.cpp` (22,
  incl. variant registry and field APIs), `test_sch_sheet.cpp` (5),
  `test_sch_sheet_path.cpp` (5), `test_ee_item.cpp` (4), `test_sch_screen.cpp` (2),
  `test_sch_group.cpp` (2), `test_pin_numbers.cpp` (1),
  `test_stacked_pin_conversion.cpp` (2), `test_sch_netclass.cpp` (1). Expose
  upstream-shaped live methods/mutators instead of snapshot-only carriers.
- Annotation / reference subsystem: `REFDES_TRACKER`, `SCH_REFERENCE`,
  `SCH_REFERENCE_LIST`, `SCHEMATIC::RefreshHierarchy` / stale `SHEET_LIST` — 25
  blocked cases across `test_annotation_refdes_tracker_units.cpp` (6),
  `test_annotation_units_conflicts.cpp` (5), `test_annotation_units_integration.cpp`
  (5), `test_sch_reference_list.cpp` (4), `test_issue22651_sheet_annotation.cpp` (3),
  `test_issue22620_group_annotation.cpp` (2).
- `JUNCTION_HELPERS::AnalyzePoint(EE_RTREE)` / `POINT_INFO` — 14 blocked cases
  (`test_junction_helpers.cpp`); shares point classification with the ERC four-way
  junction baseline-fail above.
- Multi-top-level-sheet subsystem: `SCHEMATIC` virtual root, `TOP_LEVEL_SHEET_INFO`,
  project `top_level_sheets`, `BuildSheetList` over multiple roots — 15 blocked
  (`test_multi_top_level_sheets.cpp` 7, `test_flat_hierarchy.cpp` 7,
  `test_issue23403_shared_subsheet_screen.cpp` 1).
- Library ownership / persistence: `LIB_SYMBOL` API (`test_lib_part.cpp` 9),
  `LIBRARY_MANAGER` / `SYMBOL_LIBRARY_ADAPTER` tables+async
  (`test_symbol_library.cpp` 3), symbol-editor library buffer
  (`test_symbol_library_manager.cpp` 5), parse-error save prevention (2), embedded
  symbol files (`test_symbol_embedded_files.cpp` 3).
- Schematic writer / Save-As: `SCH_IO_KICAD_SEXPR::SaveSchematicFile`,
  `PrepareSaveAsFiles`, duplicate-UUID save — `test_save_load_schematic.cpp` (3),
  `test_saveas_copy_subsheets.cpp` (3), `test_design_block_duplicate.cpp` (2),
  `test_project_name_instances.cpp` (1).
- Smaller blocked clusters: `SCH_RTREE`/`EE_RTREE` public surface (4),
  `SCH_TEXTBOX::GetMinSize` font metrics (6), `SCH_FIELD`/`SCH_SYMBOL` transform /
  autoplace (5), `SCH_TABLE` `operator<` (3), `SCH_BIU` scale (2).

Explicit non-priorities:
- Parser diagnostic wording polish and flat CLI help wording: no blocked or failing
  upstream case depends on it; keep after the test-baseline priorities.
- Simulation-model parity stays last.
- Unmeasured performance work (caching, indexing, borrowing refactors): the CLI is
  one-shot and the largest fixture (`video`) already runs ERC ~3.3s / netlist ~2.9s
  / BOM ~0.18s in a debug build; recent perf commits moved zero baseline rows.
  Do only with a profile showing a real regression or timeout.
- Runtime-fact-parked residuals (issue13431 weak-pin naming, standalone bus_pci
  pin_not_connected run-variance, legacy_sources rect variant): keep recorded and
  continue source-defined work; do not fit or chase without the missing native fact.

## CONNECTION_SUBGRAPH migration

Implement the graph in upstream order. Start Gate 1 with item identity, duplicate-number
child binding, and jumper selection. Gate 2 construction can proceed against controlled
adjacency inputs while Gate 1 cases are open. Apply the relevant acceptance gates before
production cutover. Use the reduced graph as a temporary comparison path and retire its
helpers as their callers migrate.

Independent work can proceed when it adds no second owner or dependency on unfinished graph
facts. Reassess after at most two independent feature commits, or sooner if a planned feature
needs an unfinished graph fact.

### Implementation evidence

The source-item membership and occurrence lookup have now reached an exercised label-query path:
label UUID resolves to its source screen-item index, then to occurrence-scoped live membership.
UUID-less synthetic labels are accepted only when their point/kind key is unique in that
occurrence. This remains a reduced projection and does not complete live item membership. Keep the
reused-screen and same-point/different-label regressions as identity gates. The cache-builder pass
is now in progress. Focused Rust fixtures currently exercise same-layer wire joins, wire/bus
separation, junction midpoint joins, the two-line label-overlap threshold, bus-entry wire/bus
ownership, shared-unit pin slots, jumper groups, and no-connect pin propagation. These are branch
regressions, including per-occurrence unit selection and reused-screen cache separation; they are
not KiCad differential proof. Do not broaden label/link projections as a substitute for that cache.

Point-member snapshots now also retain a child slot for each projected symbol pin and sheet pin,
matching KiCad's distinction between the parent screen item and its individual pin objects. The
snapshot's local keys remain screen-scoped; the new cache wraps them by sheet occurrence. The live
subgraph source map still flattens them to parent screen indexes. Treat the cache as in-progress
groundwork only, not a passed item-cache gate, until the identities and adjacency values match
KiCad's cache on focused fixtures. A focused source-mapped propagation matrix now covers the
`SCH_LINE`, `SCH_PIN`, `SCH_BUS_WIRE_ENTRY`, and default `SCH_ITEM` propagation branches; it is
Rust-side branch coverage and does not replace execution of KiCad's owner or the direct Gate 1
differential. The bus pre-scan in the same pass uses `GetBus(point)`, which forwards to
`SCH_SCREEN::GetLine` and floors accuracy to 1 before `HitTest` adds `GetPenWidth()/2`
(threshold `pen/2 + 1` IU, inclusive); boundary regression
`update_item_connectivity_bus_prescan_uses_getbus_floored_accuracy` covers `pen/2 + 1`
(connects) vs `pen/2 + 2` IU (does not). Correction to the earlier zero-accuracy reading:
the signature default is 0 but `GetLine` floors it, so accuracy 1 at both local sites is
upstream-correct. The same pass now also ports the
`SCH_LABEL_BASE::UpdateDanglingState` bus/wire segment branch reached via
`SCH_SCREEN::TestDanglingEnds` (label anchored in a wire/bus interior gains bidirectional
ConnectedItems edges; `TestSegmentHit(..., accuracy=1)` on end pairs). A differential
cache-vs-DSU harness on bundled fixtures shows 0 membership mismatches on
`complex_hierarchy_shared` (all screens), `test_multiunit_reannotate_5`, and the
`bus_connection` root sheet; remaining child-sheet differences there are bus-entry
`m_connected_bus_item` + `processSubGraphs` bus-link membership, which raw ConnectedItems
components intentionally do not model — characterized 2026-12-15
(`bus_connection_child_cache_refines_dsu_only_at_bus_entries`): on all three
child screens every cache/DSU disagreement is a DSU-only merge inside a
bus-entry-containing component (a.kicad_sch 100 pairs, a2 12, b 140), never a
cache-only merge and never outside bus-entry components, so the cache is a
strict refinement of the DSU oracle exactly where upstream bus propagation
takes over. Native adjacency membership re-verified 2026-12-15 by recreating
the re-signed kicad-cli LLDB capture (AddConnectionTo hook, KIID at object
offset 40): on the focused bus fixture (`tests/fixtures/gate1_bus_adjacency.kicad_sch`)
native undirected membership matches ki2's cache exactly (7/7 pairs,
`gate1_bus_fixture_adjacency_matches_native_capture`), including no
bus↔bus-entry ConnectedItems edge on either side (upstream links via
`m_connected_bus_item`); vector ordering remains pointer/ASLR-ordered
upstream vs ki2's deterministic placeholder order, established
non-load-bearing for membership outcomes. The parked `tstamps` screen-rectangle unit is
recorded under Blockers; Gate 1/2 production cutover remains the active queue item.

Current cache boundary: `ReducedProjectNetGraph` stores the first per-occurrence adjacency pass,
per-item connection types, projected default pin names, initialized global-power names, and the
global-power pin inventory, but subgraph construction does not consume it. It does not yet port live
per-item connection objects and their reset/dirty lifecycle. Pin-name projection now uses the
per-occurrence unit and selected pin alternate's shown name and electrical type; pin positions are
snapped to integer IU after rotation/mirror like `SCH_PIN::GetPosition()`'s integer transform. A
large-coordinate rotation/mirror regression covers the final rounding step. Exact reference/value
fallback behavior and broader alternate cases still need coverage. The reduced base-pin initializer now
leaves ordinary/local-power names unset and seeds global-power names; the separate driver fallback
remains transitional. Candidate collection now builds a `ScreenItemIndex` once per schematic screen
and reuses it across sheet occurrences, while keeping each occurrence's connected-item cache
separate. Cache item insertion now follows that index traversal, matching `Recalculate()`'s
`SCH_SCREEN::Items()` iteration, with symbol pins expanded in projected `GetPins()` order. A
regression fixture verifies that indexed order differs from parser order and that the cache follows
it. This establishes modeled item order, not native pointer ordering inside
`ConnectedItems()` vectors or item-by-item cache parity. Source review shows these vectors store raw
pointers: their `std::sort`/`std::unique` and `AddConnectionTo()` ordering/equality use pointer values,
not virtual item comparators. Local source identity is only a deterministic placeholder for native
address order. A reused-screen
regression now selects unit 1 on one sheet
path and unit 2 on another, verifying that the occurrence caches retain five versus two projected
pin owners (the shared pin plus unit 2's pin) instead of collapsing their membership. This checks
occurrence scoping locally; a native
item-by-item adjacency comparison remains open. A focused regression now also checks explicit
`jumper_pin_groups` across inactive and selected units: KiCad's `GetPins(sheet)` filters the active
unit for duplicate-number groups, while `GetPin(number)` used by explicit groups scans the full
placed-symbol pin vector. The local cache keeps that edge symmetric without adding the inactive pin
to active `item_order`; native child-pin identity and pointer order remain part of Gate 1. This fixture uses
unique pin numbers across units and also exercises partially and wholly invalid group numbers,
matching KiCad's null-safe `GetPin()` branch. A companion regression gives unit 2 the same number as
unit 1 and verifies the duplicate-number jumper rule does not bridge to the inactive unit, matching
its `GetPins(sheet)` source. Duplicate-number explicit groups remain an open identity case.
`GetPin(number)` scans the placed symbol's `m_pins` vector in its existing order. The S-expression
parser appends serialized pin records to that vector before `UpdatePins()`; `UpdatePins()` walks
`LIB_SYMBOL::GetPins()` to bind library pins to those records, but does not reorder `m_pins`. For
duplicate numbers, it selects an unassigned placed pin through a `std::set<SCH_PIN*>`, so binding
order depends on native child-pointer ordering. `LIB_SYMBOL::GetPins()` delegates to
`GetGraphicalPins()`, which walks `m_drawings[SCH_PIN_T]` after `LIB_SYMBOL::AddDrawItem()` sorts it
with `SCH_PIN::compare()`: unit, body style, privacy, natural pin number, integer position, then
library pin length/orientation/shape/type/visibility/text sizes/alternates. The Rust projection now
sorts library pins by those parsed fields, binds same-number serialized records in their vector
order, reuses remaining records for missing library pins, then appends any still-unbound pins. Its
focused fixture confirms existing child order and symbol-wide ordinal gaps. It approximates the
native `std::set<SCH_PIN*>` ordering used for duplicate binding and missing-pin reuse, so neither
child identity nor duplicate-number `GetPin()` first-match behavior is proven. Port the
source-defined binding steps and test their sensitivity to order. Typed point queries for labels,
junctions, and bus
discovery replace repeated whole-screen scans. Two-point polylines are converted by KiCad's parser
to `SCH_LINE` on `LAYER_NOTES`; they participate in label-overlap counting and line propagation but
remain outside connectable-item order. This differs from longer `SCH_SHAPE` polylines, which are
not selected by the `SCH_LINE_T` label-overlap query. Two-point line bounds now follow integer-IU
`SCH_LINE::GetBoundingBox()` and `EE_RTREE::insert()` inflation. `ScreenItemIndex` construction
follows KiCad's symbol reinsertion and group append sequence. The final filters remain local
translations: label overlap models `SCH_LINE::HitTest(point, -1)`'s integer-IU tolerance; junction
midpoints model `IsPointOnSegment()` with integer-IU cross/dot checks. KiCad's midpoint query
ignores line endpoints, which are already present through the normal endpoint map; a regression now
covers both a true midpoint and that endpoint interaction. `GetBus()` now uses its
default zero-accuracy `HitTest()` plus half the effective pen width. A boundary regression places a
bus entry exactly one IU outside that threshold; the earlier extra-IU tolerance incorrectly chose
the bus. Non-line item rectangles can still alter R-tree split and
first-match order; effective live pen widths and native line objects remain unverified. The
no-connect index rectangle now models the parser-time `GetPenWidth() == 1 IU` result and has a
focused bounds regression; this closes that one known bounds mismatch, not the broader non-line
ordering gap. Bus-entry index bounds now follow KiCad's integer position/size conversion,
`(height, width)` x/y storage, integer bbox expansion, and full-pen R-tree expansion; a focused
bounds regression covers non-integer-mm inputs and asymmetric dimensions. Junction index bounds
now round center/diameter to IU and truncate the radius with KiCad's integer division, including
the one-IU minimum; a focused odd-diameter regression covers this. The live connection
cache now computes bus-entry endpoints by rounding position and size independently to IU before
adding, matching KiCad's integer operation order. A focused native CLI differential exposed a
missing driverless bus-only subgraph candidate: KiCad 10.0.0 reported no unconnected-entry warning
while ki2 did. Retaining local subgraphs for driverless bus components fixes that case. The saved
fixture `tests/fixtures/bus_entry_fractional_rounding.kicad_sch` produces matching ERC diagnostic
counts against KiCad: 1 wire-dangling, 1 unconnected-wire-endpoint, 3 endpoint-off-grid, and no
unconnected-bus-entry warning. Full-suite verification then exposed an existing bus-side overlap
regression: the component projection kept a bus entry on the wire layer where `GetBus(point)` vetoes
wire propagation. Layering now moves bus-entry membership onto the bus point at such overlaps.
Both the fractional-endpoint case and the existing bus-touching-wire-side case pass. This covers
those branches, not the full `buildItemSubGraphs()` surface. Do not broaden ERC/netlist consumers
or declare the cache authoritative until the item cache is compared item-by-item against KiCad.
Adjacency is stored as vectors keyed by local item identity. KiCad's `SCH_ITEM_VEC` is
`std::vector<SCH_ITEM*>`; `std::sort` and `std::unique` operate on pointer values, and
`AddConnectionTo()` calls `lower_bound` and pointer inequality on the same type. Therefore native
identity and address order determine both duplicate removal and vector order. The cache currently
uses local identities to preserve distinct objects and provide deterministic placeholder order; it
cannot reproduce KiCad pointer ordering or reused child-pointer identity. Build a native diagnostic
that emits per-occurrence pointer identities and vectors before treating the cache as an owner.

Latest bounded check (2026-12-12): KiCad schematic coordinates use 10,000 IU/mm
(`SCH_IU_PER_MM`), not the earlier 1,000,000-unit surrogate. The R-tree and connectivity geometry
now use the upstream scale; focused integer transform and index-bound tests pass. A second upstream
comparison found `parseInternalUnits()` applies `KiROUND()` after clamping. The local parser now
rounds shared coordinates and dimensions to integer IU; positive/negative half-IU and sub-half-IU
values have a regression test, and all nine internal-unit clamp tests pass with rounded limits. A
separate loader parity gap was fixed: `SetInitialPageNumbers()` now skips the virtual root as
KiCad does. The previously failing
`initializes_sheet_pages_when_all_sheet_instance_pages_are_missing` regression now passes. The
latest default-suite verification on 2026-12-12 passes 480 library and 586 validation tests with no
failures; 44 fixture-backed tests are ignored by default. The fixture-enabled command
`KI2_QA_DIR=/Users/Daniel/Desktop/kicad/qa/data/eeschema cargo test --offline --locked --tests -- --include-ignored`
passes all 1,110 tests: 489 library, 4 ERC, 1 hierarchy-order, 16 upstream netlist, and 600
validation tests. Upstream source inspection confirmed the bus-entry parser's integer
`height`/`width` placement and bbox/pen operation order. The focused `kicad-cli sch erc` vs `ki2`
fixture now matches diagnostic counts after retaining and correctly layering the driverless bus
owner. A wider native CLI audit (2026-12-12) also matches ERC diagnostic type/severity/message
counts on six upstream fixtures covering unconnected bus entries, issue12814 driver/use cases, bus
junctions, directive-label connectivity, and label behavior. Net/pin memberships match on eight
export fixtures covering bus entries, bus junctions, hierarchical bus connections, reordered and
prefixed aliases, weak vector disambiguation, hierarchical no-connect pins, and multiunit symbols.
Those eight native netlist membership comparisons were rerun after the projected-pin IU rounding
change and still match exactly. These are strong consumer-level branch checks, but they compare
outputs rather than direct
`ConnectedItems(sheet)` adjacency and do not close Gate 1. Continue the item-level port and
use the acceptance criteria below for the remaining gaps. General consumer cutover remains
gated on those owners, but a reproduced parity issue pulls its specific upstream routine forward.
This checkpoint is open because the live cache is not yet a full, 10,000-IU-scale item-by-item
comparison against KiCad; matching diagnostic totals for the saved bus-entry case is branch evidence
only. Reassess at every gate and revise the owner before expanding consumers if identity/adjacency
or native ordering cannot be established.

The upstream fixture suites are now exercised directly as opt-in tests: `netlist_upstream_qa`
passes 16/16 and `erc_lib_symbol_mismatch` passes 4/4 with
`KI2_QA_DIR=/Users/Daniel/Desktop/kicad/qa/data/eeschema`. The latest default
`cargo test --offline --locked --quiet` suite passes (480 library and 586 validation tests; 9
library, 14 validation, 4 ERC, 1 hierarchy-order, and 16 upstream-QA tests are marked ignored by
default). These results reduce uncertainty in important downstream branches, but they do not
prove native
`ConnectedItems` adjacency, child-item identity, pointer-sorted vector ordering, or
pointer-identity duplicate removal. Keep Gate 1 open and use these fixtures as regression
protection while obtaining that owner-level comparison.

A focused project-settings differential now also covers `SCH_PIN::GetDefaultNetName()` unit
suffixes: changing `subpart_first_id` to numeric and `subpart_id_separator` to `-` on a copied
`test_multiunit_reannotate_5` project produced exact native/local XML net-name and pin-membership
agreement across all 24 nets. The opt-in regression asserts the affected unit pin nets. This closes
that net-name branch, not the broader graph gate.

For cases that require native observation, the local tooling state is: this machine has KiCad 10's `kicad-cli` and QA
test sources, but no configured KiCad build tree or `qa_eeschema` test executable (`tools/build`
contains only helper scripts). An out-of-tree CMake configure under `/tmp/ki2-kicad-qa-build`
stopped at the first missing development dependency, GLM (headers/version); `wx-config` and the
wxWidgets development package are also absent. CLI exports can verify transitive net membership
but cannot expose the direct `SCH_ITEM::ConnectedItems(sheet)` adjacency vectors. A full upstream
configure/build remains one possible route, but first compare its dependency/setup cost with an
existing native harness or reproducible external CI artifact. Any chosen path must emit
per-occurrence item identities and adjacency vectors for focused fixtures. Compare owner identity,
native pointer identity and the vector ordering produced by pointer sorting; confirm duplicate
removal and `AddConnectionTo()` suppression operate on repeated pointers only.

#### Pointer-order correction (2026-12-12)

A source audit corrected the earlier adjacency-order assumption. `SCH_ITEM_VEC` is
`std::vector<SCH_ITEM*>`; `std::sort(connection_vec.begin(), connection_vec.end())`,
`alg::remove_duplicates(connection_vec)` (`std::unique`), and `AddConnectionTo()`'s
`lower_bound` / `*it != aItem` therefore operate on raw pointer values. They do not dispatch to
`SCH_ITEM::operator<`, `SCH_ITEM::operator==`, or `SCH_PIN::compare()`. The upstream connectivity
unit tests currently assert membership, not vector order. The installed `kicad-cli` executable's symbol table exposes no graph-owner names. Its bundled
`_eeschema.kiface` does contain local symbols for `CONNECTION_GRAPH::updateItemConnectivity`,
`SCH_ITEM::AddConnectionTo`, `SCH_ITEM::ConnectedItems`, and `SCH_SYMBOL::UpdatePins`, but carries
no DWARF type information and no app-bundled `.dSYM` is present. LLDB launch was denied by macOS
with `attach failed (Not allowed to attach to process)`; the QA executable also remains unavailable.
A bounded re-check on 2026-12-13 (LLDB batch launch of the installed `kicad-cli` against
`CONNECTION_GRAPH::ercCheckNoConnects` in `_eeschema.kiface`) hit the same denial before process
creation. This is historical evidence for the installed binary. The later re-signed copy
produced the captures recorded under [Resume here](#resume-here).

The local projection now deduplicates repeated projected identities while retaining distinct objects.
It orders them by stable local identity solely as a deterministic placeholder; this is not native
pointer order. This removes a known false merge in the cache but does not establish parity.
Use the existing `AddConnectionTo()` capture for the exercised explicit jumper case. If a
different fixture leaves library-pin binding unresolved, target the post-`UpdatePins()`
`m_pins` order, selected child, and resulting per-sheet adjacency. Follow the scoped LLDB
instructions in [AGENTS.md](AGENTS.md#graph-ports-and-native-evidence).
Keep affected consumer migrations staged while behavior-changing identity gaps remain open. Do
not spend an open-ended interval on a full KiCad dependency build without a scoped cost/benefit review.

KiCad QA sources include `qa/tests/eeschema/test_update_items_connectivity.cpp` and
`test_issue23058_jumper_pin_groups.cpp`. Use a scoped native build or runnable artifact for
specific unresolved cases. Earlier configure and debugger failures identify prerequisites for
those routes.

### Port sequence and acceptance gates

1. Finish and validate the item-to-item connection owner used by `SCH_ITEM::ConnectedItems(sheet)`
   and `CONNECTION_GRAPH::updateItemConnectivity()`. The worktree has a first cache-builder pass;
   review it branch by branch against upstream and add differential fixtures before treating this
   stage as complete. Replace the top-level `(screen item index,
   member kind)` projection with an identity that can represent each actual owner: generic screen
   items, each projected symbol pin, and each sheet pin, all scoped to a sheet occurrence. KiCad's
   `m_items` contains individual `SCH_PIN`/`SCH_SHEET_PIN` items; the current source map collapses
   those to their parent symbol/sheet and a set of kinds, so it must not become authoritative as-is.
   Preserve the owning identity and sheet path on every edge. Match upstream's endpoint,
   intersection, junction, bus-entry, label-overlap, and symbol-pin branches before using this
   cache to create subgraphs. Point snapshots and geometric component scans cannot stand in for
   this cache because an item's connected-item set is not the same thing as all points in its
   geometric component.
   **Gate:** source mapping and focused tests establish occurrence-scoped owner identity,
   repeated-object deduplication, and adjacency for the supported branches. Audit downstream
   uses of order and test permutations for suspected order dependencies. Compare native
   binding or effective order where a concrete behavior-changing case remains unresolved.
   Accept arbitrary ordering differences only when their lack of effect is established.
   Final ERC and netlist agreement alone cannot establish item-level parity.
    DSU-oracle divergence found 2026-12-14: a pin at a bus-segment interior
    point with a bus-entry member (no junction) is merged into the bus
    component by the DSU geometric assignment (any non-pin member qualifies),
    while the cache correctly keeps it separate (upstream bus_connection_ok
    blocks entry-pin pairing when a bus is present). Restricting DSU interior
    assignment to Junction/Label(>=2 segments) regressed massively (video ERC
    1656 -> 3045, 7 unit tests) because the permissive assignment is
    load-bearing for the cache-adoption gate oracle; the fix belongs to the
    adoption criteria (prefer cache when DSU differs only by interior merges),
    not to DSU assignment. Probe: pin at bus interior + bus entry, no junction
    (native: pin unconnected singleton; ki2 pre-fix: joined to bus net).
    Merge-direction Level-D acceptance (adopt when layered coarsens DSU
    constituents linked by shared bus-entry parents) initially broke
    erc_two_wires_at_bus_entry and was rejected; re-landed 2026-12-14 after
    porting the SCH_BUS_WIRE_ENTRY dangling state machine into both
    dangling-endpoint producers (bus-entry ends now emit from state alone,
    bypassing owner checks; upstream connects only the first matching wire
    end via flags, not edges). Adoption-rate measurement 2026-12-14 (instrumented gate-fail counter):
    zero DSU fallbacks across all 31 corpus projects plus video, standalone
    bus_pci, reannotate_5 and the interior-pin probe — cache-derived
    components are adopted on every measured sheet occurrence, so the DSU
    builder now serves only as gate oracle on these inputs. Retirement of
    the DSU builder as fallback remains gated on non-corpus inputs.
    Update 2026-12-14: instrumented sweep over 119 inputs (31 corpus
    projects' sheets + 47 top-level QA fixtures + sub-sheets) via the ERC
    path shows ZERO gate fallbacks and ZERO missing-occurrence fallbacks,
    so the non-corpus retirement criterion is met on measured inputs;
    the DSU builder itself stays as the adoption-gate oracle regardless.
    CleanUp audit 2026-12-14: upstream CLI load runs SCHEMATIC::CleanUp
    (GLOBAL_CLEANUP) before connectivity rebuild; probe with duplicate
    junctions/NC markers and overlapping collinear wires shows identical
    ERC counts and netlist membership vs ki2 (producers dedup by
    point/subgraph), so no CleanUp port is needed for CLI-load observables;
    in-session GUI cleanup remains out of scope for this loader.
    Directive-label audit 2026-12-14: SCH_DIRECTIVE_LABEL derives from
    SCH_LABEL_BASE (connectable), so ki2's inclusion of directive labels in
    the label-overlap and dangling-segment cache branches is upstream-correct;
    an exclusion experiment broke multinetclasses netclass assignment
    (corpus 30/31) and was reverted. The SCH_TEXT::IsDangling comment at the
    directive producer is stale wording only.
    Narrow variant (only BusEntry-only interior points disqualified) fixes
    the probe membership but flips standalone adoption cascade (lib 118,
    endpoints 186, footprint 21) and breaks the dangling-bus-entry test —
    also rejected 2026-12-14. Level D adoption landed 2026-12-14:
    cache-derived components are adopted when the layered partition
    refines the DSU constituent partition at identity level (plus
    pairwise propagation/bus_connection_ok filtering inside layered
    point copies); interior-pin probe membership now matches native
    (regression cli_netlist_keeps_interior_bus_pin_unconnected_without_junction).
2. Port `CONNECTION_GRAPH::buildItemSubGraphs()` and `CONNECTION_SUBGRAPH::AddItem()` over that
   per-item cache. Use explicit adjacency fixtures while Gate 1 cases are unresolved. Verify
   that a reused screen can share schematic items while each sheet occurrence retains its own item connections and
   membership. Keep the reduced membership as a temporary differential oracle.
   **Gate:** compare item membership and connection-code assignment by occurrence against KiCad
   before routing additional consumers through the live owner.
3. Port `Absorb()` and its caller's driver resolution sequence. Check which live items move,
   when their connection codes change, and which driver survives or is selected again. Compare
   same-name merges, secondary drivers, and bus links with KiCad. Exercise the existing reused
   sheet and hierarchy regressions, and compare affected ERC findings and exported net membership.
   **Gate:** same-name and non-merge branches, driver survival/reselection, bus links, and mutation
   order have differential evidence; unexplained differences block consumer cutover.
4. Use live membership for `GetNetclassesForDriver()` and the `Recalculate()` netclass sweep.
   Follow the netclass blocker below for the rule area and field prerequisites. Compare netclass
   assignments and exported classes for direct fields, rule area directives, and bus members
   before deleting the point-scan path. Preserve the old path until comparison passes, then remove
   it in the same feature that migrates its final caller.
   Progress 2026-12-15: rule-area cache + child-field collection landed (`src/rule_area.rs`,
   refresh sweep over `source_items`); point-scan netclass paths deleted. Exported classes
   match KiCad on `multinetclasses` (upstream TestMultiNetclasses), `component_classes`, and
   `hierarchical_component_classes`; 31/31 netlist corpus byte-identical. Remaining: live
   `m_items` pointer membership (Gate 1 class), not class-fact ownership.
   **Gate:** no point-scan ownership remains for migrated class facts; direct fields, rule areas,
   and bus-member results match KiCad.

### Safe deferrals

- Keep the present deferral bounded to the downstream cutover. Do not start `buildItemSubGraphs()`
  as authoritative until the connected-item cache gate passes; do not defer that gate while adding
  more reduced item ownership. Reassess immediately after the cache gate and again after
  `AddItem()`/membership, using the remaining parity gaps and active consumers to choose the next
  work unit.
- Defer broad ERC/export rewiring until live membership and absorption pass their gates. This is a
  bounded deferral: do not add new reduced ownership to those consumers, and revisit immediately
  when the relevant graph gate passes or an active parity issue requires the consumer.
- Defer simulation-model parity; it does not currently unblock ERC, net naming, or export.
  Probe evidence 2026-12-16 (kicad-cli 10.0.0): `TestSimModelIssues` is
  gated by `ERCE_SIMULATION_MODEL` (rule key `simulation_model_issue`,
  default IGNORE — it appears in the ignored-checks list unless the
  project enables it via top-level `erc.rule_severities`). When enabled,
  markers carry the trimmed multi-line `SIM_LIB_MGR::CreateModel`
  reporter text at the symbol position, e.g. a missing `Sim.Library`
  produces "Simulation model library not found at '...'. File ...
  does not exist. Error loading simulation model: could not find base
  model '...' in library '...'" plus `Sim.Pins` grammar errors
  ("Sim.Pins field:1:1: expected end of string"). Porting this requires
  the `SIM_LIB_MGR`/`SIM_MODEL` creation branches (device inference,
  parameter grammar, SPICE library search) as a subsystem, not a slice.
  Update 2026-12-16: TestSimModelIssues slice ported —
  `check_sim_model_issues` (erc-simulation-model-issue, phase 6 after
  field-name-whitespace) emits the library-resolution messages
  (not-found with SPICE_LIB_DIR form, File-does-not-exist, no
  Sim.Name, could-not-find-base) and Sim.Pins grammar errors with
  pegtl token positions, verified against kicad-cli probe220
  (U1/U3/U5/U9/U10 forms). Unknown-param/pin errors are swallowed
  by the raw fallback upstream when no base model exists (verified
  U4/U6/U7: no markers); with a Sim.Library present the
  Create(baseModel) catch reports them (probe225: unknown pin,
  malformed Sim.Params "Sim.Params field:1:4: expected '='",
  unknown parameter), ported 2026-12-16 with pin matching in
  upstream order (exact model pin name before strtol 1-based
  index fallback — subckt formal pin "99" matches by name, fixing
  false markers on legacy_sallen_key/legacy_laser_driver).
  ReadTypeFromFields "No simulation model definition found."
  branch ported 2026-12-16 for no-library symbols whose non-empty
  Sim.Type matches no (Sim.Device, Sim.Type) pair from the full
  TypeInfo/DeviceInfo table (probe226: R2/C1 report, R4 device-only
  and V1 valid V/DC silent; missing-library + missing-Sim.Name
  3-line form unchanged). SPICE library parse-error lines
  ported 2026-12-16 for `.model` statements (pegtl backtracking
  positions verified on probe220 U2 form `.model foo R(1)` ->
  1:14 expected newline; malformed files register zero models in
  resolution too). `.subckt` header validation ported 2026-12-16
  (probe219 shapes: params-as-pin backtracking, committed
  if_must separator, missing-.ends EOF message).
  Full SPICE_GRAMMAR `spiceSource` validation ported 2026-12-16
  in `src/spice_grammar.rs`: byte-stream PEGTL-semantics evaluator
  (rewind_mode required/active/dontcare, must/if_must partial
  consumption raise positions, seq/sor/star/plus/opt/list/until/
  not_at) over the full library grammar including `.subckt` bodies
  (`modelUnit`, nested `.subckt`, `.control ... .endc`, `.title`,
  `.inc`, `.model` AKO/CPL, dotLine/kLine/unknownLine, continuations
  and comments). Verified against 798-case PEGTL differential corpus
  and all 32 probe227/probe227b native error positions; local list
  guard avoids upstream's non-terminating star loop on `.model x CPL
  a=1`. Per-include parse-error catch semantics ported 2026-12-16
  (`collect_spice_library_reading_messages` in erc.rs, probes
  228/228b): ReadFile's reporter accumulation now walks the
  filesystem library tree in document order — this file's parse
  error (parse throws before any node), then per root-level include
  the pathResolver not-found report + SafeReadFile
  "File '<raw>' does not exist." (ResolveEmbeddedLibraryPath's two
  ResolveLibraryPath calls), recursing into resolvable includes;
  failed includes never stop the outer loop and reports fire even
  when the wanted model resolves from the top file. Env-var/SPICE_LIB_DIR
  include-resolution ported 2026-12-16
  (`erc.rs::resolve_spice_include_path` = ResolveEmbeddedLibraryPath +
  ResolveLibraryPath): relative includes join against the resolved
  including library's directory first (raw path restored when the join
  misses), then FILENAME_RESOLVER::ResolvePath (env-expanded as-given /
  CWD-relative, then project-dir), the env-expanded absolute path, the
  project-relative path, and SPICE_LIB_DIR before the not-found report;
  the not-found message now follows PROJECT::AbsolutePath (unresolved
  "${" prefixes stay raw in the project path while the SPICE_LIB_DIR
  alternative joins them — probe230d), and SafeReadFile's
  File-does-not-exist report fires for resolved paths that are not
  files. Probes 230a-230e native vs local: env-var include resolved,
  SPICE_LIB_DIR include resolved, set-var missing file reports the
  expanded abs path, unset-var keeps the raw ${VAR} form with the
  joined "or" alternative, nested beside-library include resolves.
  IBIS ERC branch structure ported 2026-12-16 (probes 230f/230g,
  native kicad-cli): a valid .ibs library with a Sim.Name matching a
  component name is silent, a missing component reports
  could-not-find-base with the resolved absolute path (component names
  are the IBIS model names upstream, matched case-insensitively by
  FindModel); IBIS libraries no longer run the SPICE
  grammar/include walk (SIM_LIBRARY::Create branches on the .ibs
  extension). Remaining IBIS gap: the invalid-file branch — KIBIS
  parse reporter messages (e.g. garbage file -> "Missing keyword." +
  "Error on line 1") followed by "Invalid IBIS file '<abs path>'" and
  the could-not-find-base line (probe230h) — needs the IbisParser port
  (eeschema/sim/kibis/ibis_parser.cpp ParseFile/getNextLine/onNewLine
  line loop plus the per-context keyword readers, ~3k lines) as a
  subsystem; ki2's lightweight IBIS scanner
  (sim.rs::resolve_ibis_model) covers valid-file component/model
  resolution only.
  `SPICE_LIBRARY_PARSER::parseFile`'s root-level
  parse-tree node walk ported 2026-12-16 (`library_nodes` in
  `src/spice_grammar.rs` + document-order resolution in
  `resolve_spice_model_from_source`): root-level modelUnit (incl.
  `.subckt` name enqueue and star<commentLine> source prefix) and
  dotInclude (inner unquoted path child) nodes in document order,
  with include recursion in place; nested `.subckt`-interior nodes
  are parse-tree children and never visited, matching upstream. This
  replaced the raw-text `.include` scan (`collect_spice_include_paths`
  removed), which had wrongly followed includes inside `.subckt`
  bodies and resolved main-file models before includes regardless of
  document position (upstream `SIM_LIBRARY::FindModel` returns the
  first matching queue entry). Regressions: three `library_nodes_*`
  grammar tests plus `resolves_symbol_sim_model_in_include_document_order`
  and `resolves_symbol_sim_model_skipping_subckt_interior_models`.
  Legacy Spice_Model migration
  formatting ported 2026-12-16 (SI notation conversion, V/I +/- pins,
  PWL raw fallback, TRNOISE/TRRANDOM SpiceInfo mapping, BJT .model
  pin templates C/B/E): spice_netlists/legacy_sources,
  legacy_laser_driver, and issue13112 export byte-identical.
  Remaining sim gaps: full
  CreateModel reporter branches, operating-point data. The
  non-BJT .model pin-template gap closed 2026-12-16: the remaining
  divergence was the library-token + level combination (NPN/PNP
  level 4 = VBIC, 8 = HICUM2 vs default/1 GUMMELPOON; other
  families share pin names across levels and were already covered)
  — `spice_ngspice_bjt_pin_template` (ReadTypeFromSpiceStrings +
  ModelInfo pinNames) now drives the ERC unknown-pin check and the
  netlist unknown-pin/param gating in addition to the exporter's
  pin sequence (probes 229/229b: level-8 NPN with Sim.Pins 5=S
  produces no marker, level-1/default reports Unknown simulation
  model pin 'S'; regression
  `erc_simulation_model_level_selects_bjt_pin_template`).
  SPICE/spicemodel netlist exporters ported 2026-12-16
  (NETLIST_EXPORTER_SPICE/_MODEL, SPICE_GENERATOR{,_SOURCE,_IDEAL,
  _RAW_SPICE,_SUBCKT,_SWITCH,_R_POT,_TLINE} branches over
  loader-synced SimModel snapshots): model-pin sequences via
  createPins zip + Sim.Pins overrides with NGSPICE pin templates
  (BJT C/B/E/<S>, VBIC/HICUM2 level variants, diode A/K, MOS
  D/G/S/B), source param autofill (SIM_MODEL_SOURCE::
  doSetParamValue) with TRNOISE/TRRANDOM function names, raw-spice
  fallback when InferSimModel-generated Sim.Params is malformed
  (embedded quotes), explicit Sim.Params winning over the Value
  field (ParseParams/ParseValue), .model lines for potentiometer/
  SW/CSW/LTRA and required NGSPICE overrides, instance params
  gated on Sim.Pins grammar success (bare-token Sim.Pins aborts
  ReadDataFields before ParseParams upstream). Byte-identical to
  kicad-cli 10.0.0 on 15 of 20 spice_netlists fixture projects;
  fliege_filter, instance_params, legacy_pot, legacy_sources, and
  potentiometers differ only in item order (sets equal) from
  remaining EE_RTREE rect fidelity gaps (non-symbol item rects
  and/or symbol rects for specific field shapes; insert-time
  shown-text field boxes ported this unit fixed rlc/directives).
  SW_I item lines verified 2026-12-16 (probe218: enabled SW_I
  switch with named pins + params byte-identical incl. CSW model
  line and WK2 two-line form); NGSPICE definition-order model
  lines ported 2026-12-16 (generated ModelInfo param tables in
  src/ngspice_model_params.rs drive .model emission order,
  ctor-filtered instance params, SpiceInfo type/level, and
  unknown-parameter truncation / raw-spice fallback when no
  base model exists; probe224 byte-identical). Spicemodel shares
  the body with
  sim-command directives suppressed (no OPTION_SIM_COMMAND),
  companion-.kicad_pro project name (empty without one), and
  model-less symbols emitted as `Ref __Ref` placeholders;
  verified byte-identical on the same 15 fixtures (5 order-only)
  plus complex_hierarchy. Junction rect fix 2026-12-16:
  SCH_JUNCTION diameter 0 now resolves to the settings default
  (9144 IU) in EE_RTREE rects (was radius 1), which made
  fliege_filter, instance_params, legacy_pot, and potentiometers
  byte-identical too (19/20; legacy_sources remains order-only,
  sets equal — remaining rect divergence needs native rectangles).
  Parse-time field snapshot 2026-12-16: parser captures
  parse_time_state (properties+unit at Append time) and the
  initial/linked R-tree passes project from it, so fields removed
  by sim migration (e.g. visible Spice_Model) keep their
  insert-time boxes upstream-style; broad corpus unchanged.
  Bitmap rects 2026-12-16: BITMAP_BASE::GetBoundingBox is
  origin-centered (position never applied); empty bitmaps now
  index at the origin. legacy_sources variant search exhausted
  in the validated Python R-tree simulator (text-as-point,
  wire-pen-0, label-point, body-only, no-Spice-fields variants
  all screened against the native order; none matches) —
  remaining delta needs native rectangles (LLDB-blocked).
  Broad corpus unchanged
  (84 OK, same 4 recorded DIFFs). Allegro exporter ported 2026-12-16
  (last CLI netlist format): main file + devices/*.txt
  byte-identical across the qa corpus except the recorded
  issue19646 net-naming residuals; lib-symbol user fields are
  searched in draw-item fields (ki2 stores lib user properties
  there, not in LibSymbol.properties).
- Defer unrelated CLI/report schema work only when it would depend on unfinished graph ownership;
  independent parser, library, and formatting tasks remain available in parallel.
- Do not defer discovery of upstream branches, identity semantics, or fixtures. Those are needed
  before implementation so delayed work does not turn into a late architectural surprise.

Decision rule for work between gates: prioritize graph work whenever a current parity issue or
planned feature needs connected-item membership, occurrence identity, absorption, or graph-owned
netclass facts. Otherwise, independent parser/library/report work may proceed, provided it adds no
new consumer dependency on reduced graph ownership. This makes the deferral reversible: the next
consumer that crosses that boundary pulls its graph prerequisite forward.

Independent parser, library, and report-format work can proceed in parallel. Broader ERC and
export migration can wait where callers already read the graph through a stable interface. Keep
reduced structures as projections for facts that have moved to the live owner and retire each
replaced helper once its callers have migrated.

Before taking on a task that needs new reduced item state, repeats a graph query in a consumer,
or relies on same-name absorption or occurrence identity, check whether it depends on an
unfinished step above. If it does, port that prerequisite first. If a port cannot go forward,
record the exact upstream branch, the missing owner or state, and a fixture that exposes the
gap. Function-level parity requires matching upstream ownership, branch behavior, and mutation
order as well as output.

## Blockers

Screen R-tree rectangle fidelity for `tstamps` ordering (resolved 2026-12-13):
- The parked unit was restored and finished: no-connect pen is the schematic
  default line width (`SCH_NO_CONNECT::GetPenWidth()` once attached),
  `SCH_SHEET::GetPenWidth()` returns a set border width even when sub-mil,
  label/hier-label text offset uses project `drawing.text_offset_ratio`
  (plumbed loader → `Screen.text_offset_ratio` → `label_bounds`), hier-label
  spin derives from angle+justify (`SCH_LABEL_BASE::GetSpinStyle()`), and
  non-root screens replay one extra linked `UpdateLocalLibSymbolLinks` pass
  (native insert sequences: root initial + 3 relinks, children initial + 4).
  All native rectangles and per-symbol insert sequences now match the local
  projection on `complex_hierarchy_shared`, and the full 31-project
  `kicadsexpr` corpus is byte-identical (31/31), as is XML membership.
  The type-axis values remain a uniform -1 from `KICAD_T` counting, which is
  ordering-invariant (identical relative gaps) and does not affect traversal.

Netclass ownership in the live connection graph:
- blocker:
  - exporter netclass projection still reads reduced `subgraph.netclasses` snapshots, but they
    are now gathered the upstream way (2026-12-15): `src/rule_area.rs` ports
    `UpdateRuleAreasInScreens`/`RefreshContainedItemsAndDirectives` (border-only directive
    attachment via integer-IU `CollideEdge(point, 5)`, wire/bus segment, label point,
    symbol/sheet rect + pin containment) per (screen, sheet occurrence), and the
    `Recalculate()` refresh sweep unions `GetNetclassesForDriver()` over each subgraph's
    owned `source_items` (rule-area cache directives + all direct canonical "Netclass"
    child fields with non-empty shown text). Component classes likewise ported
    (`GetComponentClassNames` / `getSheetComponentClasses` /
    `getComponentClassNamesForAllSymbolUnits` with multi-unit gating and sheet-class merge;
    byte-identical to kicad-cli on both upstream fixtures). Remaining gaps: subgraph items
    are reduced indexes rather than live `m_items` pointers, rule-area caches rebuild
    fresh per occurrence instead of reset/refresh in place, symbol/sheet collision boxes
    are the reduced mm Bounds projection, and shown text resolves through
    without-connectivity label tokens
  - live label and hierarchical-port driver identities now retain sheet occurrence, but the graph
    still lacks the per-item/per-sheet `ConnectedItems` cache from `updateItemConnectivity()`
    as the authoritative construction/absorption membership source
- unblock path:
  1. port `updateItemConnectivity()` and its per-item/per-sheet connected-item cache
     (projection exists; make it authoritative for construction/absorption)
  2. use that cache for `buildItemSubGraphs()`, `AddItem()`, and `Absorb()`
  3. [x] port rule area cache attachment and direct child field access in the relevant sheet occurrence
     for `GetNetclassesForDriver()` (2026-12-15, `src/rule_area.rs`)
  4. [x] run `CONNECTION_GRAPH::Recalculate()` netclass-driver aggregation against those owned items
     (2026-12-15 refresh sweep over `source_items` + cache; bus-member expansion unchanged)
  5. [x] make net-map/export consumers read the graph-assigned effective netclass directly and remove
     reduced snapshot class aggregation (2026-12-15: refresh sweep pass 2 derives
     `subgraph.class` from NET_SETTINGS assignments + GetEffectiveNetClass; the first-found
     point-scan snapshot chain ReducedNetSubgraph.class -> pending -> identity is deleted.
     ${NET_CLASS} driver-label naming RESOLVED 2026-12-15: upstream resolves driver
     names in ResolveDrivers against the just-Reset label connection (cached Name()
     "<NO NET>"), so ${NET_CLASS} yields the "<NO NET>" effective class (pattern
     matches plus Default) before the sweep assigns field classes — native probe:
     net "Default" class "FAST,Default", wildcard-pattern variant net
     "FAST,Default"; ki2 now matches all four probe variants (field/prefixed/local/
     pattern-*) via no_net_effective_netclass in project settings plus root-sheet,
     non-bus driver candidacy. Child-sheet scope ported 2026-12-15: the token
     resolves empty upstream (Connection() current-sheet lookup misses), so ki2
     resolves "" on non-root sheets and admits the label as a driver candidate
     when no local/hierarchical label drives the component; empty driver
     names map to "<NO NET>" at connection build
     (recacheName), verified against kicad-cli (single-child net "<NO NET>"/
     Default). RESOLVED 2026-12-16: the local/hierarchical exclusion is
     removed, so a child-sheet ${NET_CLASS}
     global outranks local/hierarchical labels by GLOBAL priority and
     "<NO NET>" subgraphs merge project-wide (regressions
     `netlist_child_sheet_net_class_global_merges_over_local_labels` and
     the three intersheet-refs tests, whose merged "A,B,Default" keys match
     the native merged-net sweep classes; native probes verified per-wire
     local, hierarchical, second-child, and directive-field variants).
     Also RESOLVED 2026-12-16: the bus/bus-entry candidacy skip is removed
     — kicad-cli probes show the wire-side ${NET_CLASS} global winning over
     local labels and bus-member rename on child sheets ("<NO NET>") and
     naming the root named-vector-bus entry net "Default" (regression
     `netlist_net_class_global_wins_on_bus_entry_wire_side`; the former
     bus-member intersheet expectation encoded the skip and now expects
     the native "Default" key).
     Also RESOLVED 2026-12-16: cross-reference ${REF:NET_CLASS(pin)}
     driver naming — found pins resolve the default class alone (pin
     connection cached Name() "" after Reset; no pattern merge), pin /
     symbol misses resolve "<Unresolved: pin N>" / "<Unresolved: REF>"
     and outrank local labels (regression
     `netlist_cross_reference_net_class_driver_naming`, native-verified
     incl. a "<NO NET>"->FAST pattern present). Also RESOLVED
     2026-12-16: direct ${NET_NAME}/${SHORT_NET_NAME} and cross-reference
     ${REF:NET_NAME(pin)} driver naming at ResolveDrivers time (reset /
     current-sheet connection state, incl. global-power pin names;
     regression `netlist_net_name_driver_tokens_resolve_at_driver_time`),
     candidacy now gated by a ${...} token scan instead of substrings,
     and the XML exporter unescapes value/footprint/datasheet/
     description/field text at emission like upstream. Remaining in
     family: a pre-existing
     omission of single floating-pin "unconnected-(...)" nets when a
     cross-reference global label is present on the sibling pin's wire
     (native emits the pin2 net only in that shape — plain literal
     globals do not trigger it; ki2 emits such nets in the video
     corpus context, so the trigger is a ResolveCrossReference side
     effect on netmap eligibility, unidentified from source).
     LLDB recreation attempted 2026-12-16 and blocked by OS signing
     policy: every get-task-allowed re-sign variant (ad-hoc, Apple
     Development identity, merged/original entitlements, with/without
     runtime flag) is SIGKILLed pre-dyld (exit 137, zero dyld output)
     on macOS 26.6.2, including a clang-built hello control — while
     the same hello without the entitlement debugs fine. The route
     that worked on 2026-12-13..15 no longer launches; revisit if a
     provisioning-profile-signed build path appears. Source audit
     confirms GetPins/ResolveTextVar/GetName carry no pin2-relevant
     mutation, so the mechanism likely sits in ResolveDrivers
     thread-pool timing or driver-name caching, not text resolution
     proper
     RESOLVED 2026-12-16: the XML/sexpr exporter net `class` attribute
     now follows upstream `makeNets` — the first driver-bearing
     subgraph's driver item resolves `GetEffectiveNetClass()` through
     the current/root sheet, so a child-sheet first driver exports only
     the default class while root-first nets (incl. root+child globals)
     keep the sweep union (regression
     `netlist_export_class_falls_back_to_default_for_child_sheet_driver`,
     native-verified incl. kicadsexpr; 31/31 corpus byte-identical in
     both formats). Sweep-time field reads ported
     2026-12-15 (patterns-only effective class against the final net name via
     resolved_label_text_property_values_with_net_class, plus the upstream
     effective-class cache effect: nets whose sweep fields resolved
     ${NET_CLASS} keep the patterns-only class at export —
     sweep_netclass_token_seen in the sweep pass and net-map collect;
     verified against kicad-cli on SIG* and /SIG* pattern probes).
     Cross-reference sweep tokens ported 2026-12-16
     (`${REF:NET_CLASS(pin)}` resolves patterns-only through the pin
     connection on any sheet and populates the cache; regression
     `netlist_sweep_cross_reference_net_class_token_resolves_patterns_only`).
     Sequential sweep ported 2026-12-16: checkNetclassDrivers now runs
     per net in simulated m_net_name_to_subgraphs_map order with the
     NET_SETTINGS effective-class cache populated from assignments
     appended so far, and cross-reference reads resolve through the
     referenced pin's net (exact-sheet then first any-sheet);
     `sweep_netclass_token_seen` deleted. Regression
     `netlist_sweep_cross_reference_net_class_other_net_populates_cache`
     (SIG1 collects `XSLOW,Default`; OTHER1 exports stale cached
     `SLOW,Default`; native-verified deterministic across runs).
     Remaining approximation: sweep map insertion order from reduced
     subgraph order;
     project-file `netclass_assignments` are likewise dropped by the
     unconditional CLI-load `Recalculate` (verified 2026-12-16: `SIG1`
     and `"<NO NET>"` assignment keys both export `Default` natively,
     matching ki2's not-loaded state); the merged-net sweep-class union matches native
     (pin NET_CLASS values "A,B,Default" on the reused-sheet probe) and
     its exporter class now resolves through the same first-driver rule)

Drawing-sheet text-vars:
- blocker:
  - no local equivalent of KiCad's full drawing-sheet item/view path (DS_DATA_MODEL
    singleton, DS_DRAW_ITEM_LIST painter, dummy per-ERC values); the ERC-facing slice is
    ported (2026-12-15): worksheet parser now rejects unknown top-level items and unknown
    tbtext children like upstream `Unexpected()`, and `TestTextVars`' drawing-sheet branch
    iterates items per sheet with assertion suppression, " (in drawing sheet)" suffix,
    and marker positions. RESOLVED 2026-12-15: native kicad-cli ERC never loads the
    custom worksheet at all — EESCHEMA_JOBS_HANDLER::JobErc only constructs the
    DS proxy view, and BuildDrawItemsList falls back to the built-in default
    worksheet from the unloaded DS_DATA_MODEL singleton (only the GUI frame and
    plot InitRenderSettings load the project worksheet); verified with three
    fixture variants (minimal/full project, ${KIPRJMOD} and absolute paths,
    assertion-form tbtext) all producing zero DS violations natively. ki2's ERC
    branch now walks the default worksheet only
    (default_drawing_sheet_*_for_erc), matching CLI behavior; the GUI
    custom-load path remains unmodeled (not a CLI-lane behavior).
  - graphic worksheet item bodies are validated token-wise (2026-12-15:
    parseGraphic/parsePolygon/parseBitmap token sets + repeat range, plus the
    legacy bare-`end` tolerance ported 2026-12-16) but values are
    discarded and image payloads are not decoded; ERC shown-text resolution now uses upstream's
    dummy TestTextVars context (page "1", dummyFilename/dummySheet/dummyLayer,
    empty sheet path/variant) with the actual title-block/project fallthrough.
    Native verification resolved 2026-12-15 as above: CLI drawing-sheet ERC
    counts are default-worksheet-only in both binaries
- unblock path:
  1. expand beyond reduced `tbtext`-only carrier (text items done; graphics carry no text)
  2. [x] model non-`tbtext` worksheet items (strictness + graphic body validation done)
  3. [x] port fuller drawing-sheet shown-text / painter semantics only as needed by the owning ERC path
     (per-sheet TestTextVars branch; full painter/title-block resolver still open)

Library-symbol ERC issues:
- blocker:
  - project table rows and filesystem URIs feed both library checks
  - full global library tables, plugins, and cache ownership remain unported
  - progress 2026-12-15: global sym-lib-table/fp-lib-table lookup already loads from
    the user settings path (KICAD_CONFIG_HOME override honored); env expansion unified
    on upstream KIwxExpandEnvVars order (project vars -> exact env -> KICAD*_SYMBOL_DIR/
    FOOTPRINT_DIR/3DMODEL_DIR/3RD_PARTY + KISYS3DMOD pattern fallbacks through the
    versioned variable with COMMON_SETTINGS stock defaults). Remaining:
    stock-root derivation from an install, plugin/cache ownership
    (2026-12-15: 3RD_PARTY stock default ported — user-documents
    kicad/<ver>/3rdparty via default_3rdparty_path, verified end-to-end
    against kicad-cli with a fake-HOME library; TEMPLATE_DIR/
    DESIGN_BLOCK_DIR defaults are registered upstream but unreachable
    through KIwxExpandEnvVars patterns, so they correctly stay literal)
- unblock path:
  1. [x] extend the project source layer to global table lookup and KiCad environment defaults
  2. route library reads through the adapter and cache as their exercised paths are ported
     (progress 2026-12-15: SYMBOL_LIBRARY_ADAPTER dispatch + enumerate probe ported into
     SymbolLibraryManager::resolve — exact KiCad/Legacy type spellings, openable-format
     probe, disabled-first branch order; LIB_DATA load-status cache ported for both
     managers (LOADING->LOADED/LOAD_ERROR settled once, dispatch failures uncached,
     fetchIfLoaded/IsLibraryLoaded read cache only, rows flattened into the row cache
     at load); per-scope project/global LIB_DATA maps with loadFromScope PROJECT-first
     shadowing and reload() invalidation (loadTables clearing LIB_DATA + row cache);
     PCM auto-add/auto-remove ported (settings-gated package scan, PCM_ nickname
     uniquification, global table save via LIBRARY_TABLE format;
     Remaining: full plugin/cache ownership; graphics conversion in
     the dispatched symbol plugins),
     change-notification reload; async LIB_DATA lifecycle ported 2026-12-15
     (AsyncLoad worker pool with LOADING-at-queue-time, BlockUntilLoaded,
     abortLoad, AsyncLoadProgress, LOADING-retry on synchronous LoadOne);
     enumerate probing is
     whole-file parse for KiCad symbols, header+DEF-balance for Legacy,
     structural (lex/root/name) per .kicad_mod file for footprints)

Footprint-link ERC issues:
- blocker:
  - no footprint-library / CvPcb-side subsystem exists yet
  - progress 2026-12-15: reduced manager now follows
    FOOTPRINT_LIBRARY_ADAPTER/CV::testFootprintLink ordering — row-type plugin
    dispatch (unknown types report NO_LIBRARY), opened-library probe before
    the enabled check,
    then FootprintExists; LIB_DATA load-status cache ported (settled
    LOADED/LOAD_ERROR never re-probed, FootprintExists still hits the FS).
    Remaining: full plugin object parsing (enumerate probes are
    structural only; see the symbol_library dispatchers);
    full .kicad_mod object parsing (enumerate probe is
    token-level validation incl. dedicated zone/filled_polygon/
    fill_segments/group/table/image/barcode/dimension-flavor/point
    grammars, verified against all 155 stock .pretty dirs),
    async load/timestamps/preload
- unblock path:
  1. [x] add reduced footprint-library table / project source layer
  2. [x] add reduced footprint-link resolution for symbols with assigned footprints
  3. [x] port the CvPcb-facing mismatch checks (TestFootprintLinkIssues caller +
     testFootprintLink ordering); full plugin object parsing remains open above

Fuller pin-to-pin exactness:
- blocker:
  - reduced ERC settings support exists, but fuller marker ranking/selection exactness and the
    fuller live graph owner do not
- [x] Match `SCH_PIN::IsStacked()`'s type compatibility in the `TestPinToPin()` suppression branch:
  same-owner, same-position, same-name pins are stacked when their types match or either type is
  passive / `PT_NIC` (`passive` / `free`). The reduced helper now follows that rule while retaining
  occurrence identity; focused regressions cover incompatible types and both compatibility cases.
  This closes only the stacked-pin predicate. Live pin identity, marker ranking/selection, and full
  graph ownership remain open.
- [x] Match `ERC_TESTER::TestPinToPin()`'s default case-sensitive `StrNumCmp()` for references and
  pin numbers, including numeric runs where leading-zero variants compare equal. Focused regressions
  cover numeric order, leading zeroes, and case. The final comparator still uses a reduced
  coordinate tie-break instead of `ERC_SCH_PIN_CONTEXT::operator<`'s live identity/hash fallback;
  keep that ranking gap open.
- [x] Keep `needsDriver` candidate ranking separate from default marker selection. KiCad prefers a
  visible `needsDriver` candidate, but when non-power driven pins exist it marks the first such pin
  in sorted order even if hidden. The reduced helper now preserves that distinction; the focused
  regression covers a hidden first non-power pin and a later visible one.
- unblock path:
  1. keep remaining pin-to-pin marker ranking/selection logic aligned with upstream
     `ERC_TESTER::TestPinToPin()` on top of the graph-owned pin inventory now in place
  2. widen the remaining exercised KiCad ERC settings surface only where that ranking needs it
  3. continue replacing reduced carriers with the fuller live pin / `SCH_CONNECTION` /
     `CONNECTION_SUBGRAPH` owner where reduced pin context still limits strict parity

## Sign-Off Criteria

Parser:
- parser-only routine work exhausted except narrow diagnostic wording polish

Loader / hierarchy:
- no remaining ownership-visible gaps for exercised current-sheet, occurrence, page, and
  intersheet-reference behavior

Connection graph:
- exercised connectivity, driver, net naming, and exporter-visible net ownership come from one
  shared graph owner rather than ad hoc scans

ERC:
- exercised checks consume graph-owned, library-owned, and hierarchy-owned state instead of
  rebuilding it locally

Export:
- exercised exports consume graph-owned net state and output parity-relevant schema/config fields
  at the intended fidelity

## Testing Strategy

The KiCad schematic QA sources and fixtures now live under `tests/upstream/kicad/`.
`cargo test` runs the fixture-only Rust cases from that snapshot. The remaining
opt-in cases require the installed KiCad symbol libraries. Historical commands
below using `KI2_QA_DIR` describe runs before the fixtures were bundled.

Required layers:
- direct tests for parity-relevant leaf/helpers where isolation is honest
- branch-oriented tests for important owning routines
- subsystem integration tests for parser/loader/graph/ERC/export interactions
- real-project regression packs
- differential comparisons against upstream KiCad or `kicad-cli` where practical

Policy:
- every upstream-significant branch should have executable evidence somewhere
- local-only helpers should either have direct tests or be explicitly justified as covered by a
  higher-level owner test
- prefer testing owning parity behavior over locking in repo-local decomposition

Documentation policy:
- for active subsystems, missing parity headers on older functions should be treated as tracked
  legacy debt
- when a routine is touched, prefer also updating `PARITY_INDEX.md` if the routine is important to
  the current subsystem queue
- `local-only-transitional` entries should record either `replaced_by` or `remove_when` in their
  inline header or ledger note so they cannot quietly become permanent architecture
