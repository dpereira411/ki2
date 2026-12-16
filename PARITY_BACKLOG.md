# Parity Backlog

This file is the authoritative execution backlog for parity work in this repository.

## Resume here

- [x] SCH_SHEET_PATH parent derivation consolidated (2026-12-16):
  `parent_loaded_sheet_path` in loader.rs is now the single owner
  (upstream SCH_SHEET_PATH pop_back parent; longest-ancestor fallback
  preserved for legacy paths); loader finalization, text-var parent
  resolution, core rebuild, and connectivity all consume it instead
  of re-deriving rsplit+max scans. Regression
  `parent_loaded_sheet_path_exact_fallback_and_root`.
- [ ] issue19646 full-project residuals (broad differential 2026-12-16):
  net codes shift vs native (ki2 +3V3=8 vs native 2; implicit-entry
  count/order in bus-heavy projects, same class as issue18606), one
  extra ki2 pin-to-pin marker (PWR_FLAG #FLG03/#FLG04 power-out pair
  on +3V3 — native emits none; mechanism unresolved: pair collection
  or stacked/power-pin handling in TestPinToPin differs), one extra
  ki2 bus-entry-conflict (`/MCU/RES.PWM` vs bus `RES{RESOLVER}`).
  Lib-symbol-mismatch extras on this fixture are FIXED (flattened
  library subset now carries the source file version). Pin-to-pin
  grouping also diverges in the other direction on minimal probes
  (probe214: native flags flag/regulator power-out pairs, ki2
  silent; probe215: native flags flag/flag pair, ki2 silent) —
  ki2 groups by net name (entries_by_name) while upstream groups by
  (name, netcode) m_nets entries after processSubGraphs absorption,
  so both over- and under-grouping occur for power-flag nets.
  Update 2026-12-16: probes 214/215 used nonstandard per-symbol
  instance paths ("/{root}/{symbol}"; real files use sheet-only
  paths), which starved ki2's annotated-driver eligibility — with
  corrected fixtures (probe216: flag+regulator, probe217: +power_in
  pin on the net) ki2 matches native pin-to-pin markers exactly
  (matrix PwrO/PwrO=ERR, ispowerNet does not suppress pairs). The
  remaining issue19646 delta traces to net-code/absorption
  fidelity above (and possibly comparator-class marker drops);
  do not fit grouping to it.
- [ ] issue13431 single-pin net naming: native exports
  `Net-(U1-NI)` for U1 pin 2 (input, dangling wire stub, no NC marker)
  while ki2 renames to `unconnected-(U1-NI-Pad2)`. Upstream's
  weakly-driven rename task (`updateItemConnectionsTask`,
  connection_graph.cpp) should fire for a lone weak pin, yet native
  keeps the plain default name — unresolved mechanism (driver/cache
  state at task time; needs LLDB runtime fact, currently OS-blocked).
  ki2's `live_subgraph_is_self_driven_symbol_pin` condition may be
  over-firing (its weak-pin shortcut also triggers when strong
  drivers exist elsewhere); do not fit without the runtime fact.
- [ ] SCH_SYMBOL/SCH_PIN live ownership (active): pointer-ordered
  `std::set<SCH_PIN*>` child binding in `SCH_SYMBOL::UpdatePins()` vs
  ki2 serialized order (equivalent on fresh CLI parses per probes;
  divergence reachable only via GUI ops — do not fit). SCH_SHEET_PATH
  live chain object remains snapshot `LoadedSheetPath` with the
  loader-owned parent index above.
- [x] BOM `--sort-field Value` equivalence-class order RESOLVED (2026-12-14):
  root cause was screen R-tree input order, not the sort. Upstream CLI load
  churns each screen's symbols once per sheet-path occurrence via
  `SCH_SHEET_PATH::UpdateAllScreenReferences()` + `SCH_SCREEN::Update()`
  (after parser-end and helper-loader `UpdateLocalLibSymbolLinks()` passes);
  ki2 now stamps `Screen::sheet_path_occurrences` in the loader and replays
  `[linked, linked] + [applied × occurrences]` in `build_screen_rtree`.
  Video BOM `--sort-field Value` is byte-identical to native; regression
  `cli_bom_sort_by_value_matches_native_equivalence_class_order`. Remaining
  Gate 1 item below is unchanged.
- [x] ERC corpus residuals (2026-12-14): `noconnects` now exact (23=23).
  Dangling state is screen-level by item type upstream
  (`SCH_LINE::UpdateDanglingState`): a pin at a wire endpoint owns it
  even when the pin is PT_NC (connections don't propagate, but the
  endpoint is not dangling) — ki2's subgraph-scoped owner check flagged
  the stub's near end; layered live copies of one wire also duplicated
  floating/endpoint events (deduped per sheet occurrence in the live
  producers). `TestOffGridEndpoints` ported faithfully: integer-IU grid
  modulus, at most one marker per line (start else end), per bus-entry
  point, and per symbol (first off-grid non-NC pin per unique screen;
  ki2 previously deduped pins per schematic file: 25 vs native 35 on
  complex_hierarchy_shared, now 35=35), marker positions threaded into
  the equivalence filter. QA ERC corpus re-measured 2026-12-14:
  30/33 projects category-exact (3 remaining diffs are ki2 code-name
  aliases, counts equal); complex_hierarchy_shared residuals RESOLVED
  2026-12-14: LLDB InsertRect capture (re-signed kicad-cli works via the
  old /private/var kdbg copy) showed ki2's load insert sequence is
  identical to upstream's on ampli_ht (268/268 geometry-equal) with no
  extra ERC-time wave inserts before markers, so the equivalence
  filter's clone-side ERC-wave churn (which double-churned after the
  occurrence-aware load passes landed) was removed. Both len2 flip
  pairs now match (wire_dangling 32=32, different_unit_net 3=3, fixture
  total 144=144); full video (1656), standalone bus_pci lib/endpoints/
  footprint, and reannotate_5 unchanged. Remaining ERC residual is
  standalone bus_pci pin_not_connected 22 vs native 18-21 (normal-run
  variance established 2026-12-15: 12 direct runs of the installed
  kicad-cli gave 10x total 382/pnc 18 and 2x total 385/pnc 21 with all
  other categories constant; exactly two label compositions — 18
  labels in every run, plus PTBE-[0..3]/PTWR/PTBURST- together in the
  21-runs; ki2's deterministic 22 is that 21-set plus SYSRST-,
  appearing in 0/12 normal runs. This supersedes the earlier 'stable across
  repeated normal native runs' note and the per-capture 'creates no
  PTBE/PTWR/PTBURST- in normal runs' observation: trio creation in
  normal runs is layout-dependent (~2/12 sampled). Native marker
  uuids regenerate per run at identical positions; compare by label
  description. Traced further 2026-12-14 by LLDB InsertRect capture:
  ki2's load insert sequence is geometry-identical to upstream's
  (1395/1395) and DFS equals the upstream iterator on this tree, but
  upstream marker creation order diverges from ki2's
  phase/creation-rank order from the first markers (upstream inserts
  upstream-only stub markers at (3060700,1562100) etc.). Source
  inspection 2026-12-15 (connection_graph.cpp ercCheckHierSheets,
  erc_settings.cpp visitMarkers, vector2d.h operator<): root-hier
  pnc markers are created unconditionally per top-level hier label
  in screen order; visitMarkers inserts all screen markers into a
  std::set ordered by squared position length (exact-position ties
  by serialized form), so later same-length markers are dropped as
  equivalents. That fully explains DQ[0..31] (its length collides
  with a wire-endpoint marker at (19558,22479) present in native
  output; ki2 matches). SYSRST- has no length collision with any
  other visible marker or file item position, and its exact-position
  isolated_pin_label pair serializes differently (settings key), so
  set equivalence alone cannot drop it under a consistent
  ordering: for the same-position pair plus any same-length third
  marker, every insertion order yields both SYSRST markers present
  or both absent — yet native output always has
  isolated_pin_label present and pin_not_connected absent
  (12/12 normal runs). CompareMarkers is not a strict weak ordering
  once same-position pairs share a squared-length class with a
  third marker (equivalence is not transitive), so std::set
  behavior there is tree-shape/layout dependent. Decisive
  experiment 2026-12-15: in a /tmp copy of the fixture with only
  the SYSRST- label moved (y 196.85 -> 200.85), native normal runs
  show the SYSRST- pnc marker in 8/8 runs (totals 386/pnc 20 x6 and
  389/pnc 23 x2; the move also changes the label's own wire
  connectivity), while an unmodified control copy replicates
  382/18 and 385/21 with SYSRST- absent. So the marker is created
  at the original position and dropped downstream there — the
  visitMarkers set with its inconsistent comparator (exact-position
  pair plus a same-length class whose visible/file-position
  members were not found) — not creation-side absence as concluded
  in 9494ca5, which is superseded. Exhaustive computed-position
  search 2026-12-15 (ki2 projection over every bus_pci item: placed
  symbol pins, wire/bus/polyline points, junctions, labels, texts,
  sheet pins, bus entries, no-connects): the only positions at
  SYSRST-'s squared length are the SYSRST- label itself and a wire
  endpoint at its exact position. With only the exact-position
  isolated/pnc pair in that length class, set equivalence keeps
  both regardless of insertion order, so B's absence in normal
  runs remains unexplained by the set alone (creation-side
  absence at the original position despite the unconditional loop
  in source, or an unidentified same-length marker source outside
  item positions). Follow-up search 2026-12-15:
  only four checks default to IGNORE severity (single_global_label,
  footprint_filters, simulation_model, four_way_junction — exactly
  the ignored_checks in native output), project drc_exclusions is
  empty, and no same-length marker exists at global-label, symbol,
  junction, wire-endpoint, or any visible native marker position;
  computed pin positions are covered exhaustively by the visible
  native marker items. So no third same-length marker is available
  to the set at all in normal runs, yet the moved-label experiment
  shows creation+visibility at a different position — the drop
  mechanism at the original position remains unresolved between
  creation-side absence (position-dependent somehow) and an
  unidentified same-length marker source. Gate 1 pointer-order
  class; do not fit.
  Partial progress 2026-12-14: live_subgraph_creation_rank was changed
  to exact member-identity positions (pin members resolve to their own
  SymbolPin cache entry instead of collapsing to their symbol's first
  pin) and REVERTED same day: it regressed
  test_multiunit_reannotate_5 (58 vs 56) via filter tree-shape
  sensitivity, while standalone totals were unchanged (386). The
  screen-index minimum remains the measured-best basis across
  fixtures; remaining order divergence is in upstream marker
  creation sequence itself (upstream-only stub markers at
  (3060700,1562100) etc. from subgraphs ki2 merges into driven nets).
  Stub trace 2026-12-14: standalone netlist membership is identical
  (141 nets), so the stub subgraphs at the U11 breakout east edge
  ((302.26,186.69), (302.26,209.55), (306.07,156.21) junction south/east
  segments) are absorbed into the same nets in both; upstream keeps
  them driverless pre-absorption at ERC time (separate floating
  markers per segment) while ki2's adapter gives them drivers —
  Gate 2/3 absorption/driver-resolution divergence, not junction
  grouping (minimal junction repro matches upstream exactly).
  Refined same day: native floating markers at those junctions list
  ONLY the south+east stub wires — the west segment (to the U11 pin)
  is in a different upstream subgraph, while ki2 joins west+south+east
  into one driverless subgraph (marker at the west start). LLDB
  AddItem capture at buildItemSubGraphs (2026-12-14, both graph
  builds in the process) shows upstream DOES join west+south+east
  into one subgraph at build time, so the split happens between
  buildItemSubGraphs and RunERC — i.e. in processSubGraphs
  absorption/driver resolution (west segment absorbed into the U11
  net subgraph, south+east left driverless), not at the junction
  point group. Standalone wire_dangling counts already match (8=8);
  only marker positions/composition differ. Follow-up capture of all
  non-buildItemSubGraphs AddItem calls (Absorb/processSubGraphs)
  shows none of the three stub wires ever moves subgraph, and zero
  RemoveItem/ExchangeItem calls occur in the whole run; yet at ERC
  time the native marker's wires are [south, east] with south first
  despite the west wire's lower address in LLDB captures. A fresh
  normal (non-LLDB) native run shows the opposite composition
  (west wire first, marker at the west start — matching ki2), so
  upstream stub-marker composition is itself run-variant
  (pointer-order set iteration over ASLR-varying heap layout);
  ki2's deterministic west-first output matches one observed native
  variant. No deterministic fix exists; treat as Gate 1
  pointer-order residual. Single-run combined capture 2026-12-14
  (InsertRect + all AddItem callers in one process) confirms within
  one run: west+south+east joined at buildItemSubGraphs in both
  builds, never moved by absorption, west-first stub markers, and
  pin_not_connected 18 — the south/east-only composition in other
  runs is the same pointer-order variance, not a split mechanism.
  Generation-order experiment 2026-12-14:
  ordering hier-label pnc markers by simulated OfType traversal
  rank (instead of graph-event order) is count-identical on
  standalone bus_pci, full video, complex_hierarchy_shared and
  reannotate_5 — generation order among hier markers is not
  load-bearing (filter traversal is geometric); experiment reverted.
  Post-phase0 traversal test 2026-12-14:
  ki2's iterator port on the simulated post-phase-0 tree (phase-0
  markers inserted, hier pnc excluded) still yields all 23 hier
  labels including PTWR/PTBE/PTBURST-/SYSRST-, so the normal-run
  skip is not reproduced by tree shape alone in ki2's simulation —
  it depends on upstream's exact allocator-ordered shapes that
  LLDB captures themselves perturb.
  Partial progress 2026-12-14: ercCheckMultipleDrivers secondary
  selection now follows upstream (first eligible driver in
  m_drivers pointer order instead of ki2's max-ranked pick), fixing
  multiple-net-names marker positions on standalone bus_pci
  (GND/VSS secondary is now the #PWR080 pin at (317500,2743200),
  +5V/VCC the #PWR081 pin at (215900,2235200), matching upstream's
  first two captured marker inserts); standalone totals unchanged
  (386, pin_not_connected still 22).
  Strict netlist corpus re-verified 2026-12-14: 31/31 projects
  byte-identical kicadsexpr (tool/date lines normalized) and XML
  membership-identical, plus issue14818/issue16003 sexpr identical.
- [ ] Finish Gate 1's source port. Start with duplicate-number child binding in
  `SCH_SYMBOL::UpdatePins()` and explicit jumper selection through `GetPin(number)`.
  KiCad uses a pointer-ordered set when matching children and chooses the first matching
  child in `m_pins`. Ki2 uses serialized child order. Port the source-defined behavior,
  test alternate orders, and resolve differences that affect binding or propagation.
  See the [migration plan](#connection_subgraph-migration).
  Duplicate-binding probes (2026-12-13): with duplicate lib pins "1" across units 1/2,
  upstream binds the first serialized child to the unit-1 lib pin in both file orders
  (ERC marker UUID follows file order), matching the local projection — allocation
  order equals serialized order for fresh parses in these fixtures. Explicit jumper
  groups: the DSU builder now selects first-by-number across all units (GetPin
  semantics) instead of unioning all selected-unit pins; unit-2 placement netlist
  matches upstream (regression `netlist_explicit_jumper_selects_first_pin_by_number`).
  UpdatePins alt/body-style branches ported into the local projection
  (`projected_symbol_pin_info_with_unit`): `altPinMap` keeps the last placed pin with a
  non-empty alternate per number (a trailing empty-alt duplicate no longer clears it;
  regression `update_pins_alt_map_keeps_last_nonempty_alternate_and_body_style_gate`), and
  the body-style gate now matches upstream literally (skipped when either side is 0).
  Remaining: pointer-ordered `std::set<SCH_PIN*>` binding vs serialized order (probes show
  allocation order equals serialized order for fresh parses; re-verified
  2026-12-14 with reversed-uuid duplicate fixture — native ERC marker UUID
  follows file order, counts identical 6=6 — pointer divergence only
  reachable via in-session GUI ops, not CLI load). The altPinDefs
  shape/type fallback is unreachable on fresh CLI load (upstream placed-pin
  parser accepts only alternate-name/uuid tokens, so altPinDefs is empty by
  construction; it only fires on in-session GUI rebinding) — closed
  2026-12-14 with the mechanism recorded at the projection site.
  Native LLDB route is now viable via a re-signed kicad-cli copy (get-task-allowed):
  EE_RTREE rectangles for reannotate_5/complex_hierarchy_shared captured. The
  systematic 2787 IU deltas were implicit-field visibility: upstream SCH_FIELD ctor
  defaults visible=true, so absent Footprint/Datasheet/Description fields merge
  empty-text boxes into symbol bounds — local defaults now match. Field bounds
  now apply the symbol TRANSFORM direction like SCH_FIELD::GetBoundingBox
  (text-angle minus symbol-angle composition corrected): symbol rect diffs on
  complex_hierarchy_shared dropped 45 -> 5 pairs (body rotation direction also
  corrected to TRANSFORM +angle), and the tstamps diff shrank to one adjacent
  pair swap (1371/136d). Remaining
  rectangle diffs by type: symbols 5 pairs, labels 5, sheets
  3, no-connects 2 — the uniform 1213 IU symbol delta (1371 max_y native
  +11430 rel origin vs local +10217) is now resolved: it was never field
  height (upstream GetTextAsGlyphs bbox height is exactly glyphSize.y, as
  audited). The local Value field box at +10217 was correct; the missing
  +11430 edge is the R body rectangle (x extent ±1.016 mm + 0.127 mm
  half-stroke), whose end corner the parser stores in `LibDrawItem.end`
  while `lib_draw_bounds` only unioned `points` (the start corner),
  collapsing the rectangle to one inflated point. `lib_draw_bounds` now
  unions `end` for library rectangles like `SCH_SHAPE::GetBoundingBox`
  (regression `library_rectangle_bounds_include_parser_end_corner`).
  Full-corpus rerun: `test_multiunit_reannotate_5` is now byte-identical
  and `complex_hierarchy_shared` dropped from 8 to 4 differing lines (the
  same 1371/136d adjacent swap at both occurrences); `kicadsexpr` is now
  30/31 (see the strict-netlist item below). Update: the screen-rectangle
  unit was later restored and finished (per-type pen widths, project
  text-offset ratio, hier-label spin derivation, extra linked relink pass
  for non-root screens), bringing the corpus to 31/31 byte-identical in both
  `kicadsexpr` and XML membership. R-tree algorithm itself
  matches upstream header
  (PickBranch/PickSeeds/ChoosePartition audited identical).
  Gate 2 port landed (`build_item_subgraphs` over the cache, explicit-adjacency
  tests); Gate 3 port landed (`Absorb` + processSubGraphs merge loop over explicit
  MergeSubgraph inputs with tests for same-name/secondary merges, bus links, and
  power-pin secondary matching). The cutover adapter `merge_inputs_from_cache` now
  builds MergeSubgraph inputs from the ConnectedItems cache (derived
  driver/secondary names, bus-neighbor/parent links from `connected_bus_items`);
  segmented differential on bundled fixtures shows pre-merge build partitions
  equal to DSU components and post-merge unions name-consistent (production
  keeps same-name subgraphs separate by name, so partition equality against
  production entries is not the post-merge oracle). `ResolveDrivers()` ranking
  is now ported into the adapter (priority tiers, strong-set filtering, PIN
  exclusion for excluded-from-netlist symbols, bus-superset / power-parent /
  output-sheet-pin / "-Pad" / alphabetical candidate ordering) with a focused
  ranking regression. The cache build is now wired into production graph
  construction at the components seam: `cache_derived_connection_components`
  regroups DSU member lists by the pre-merge cache partition per sheet
  occurrence and is adopted only when the universe-restricted partitions match
  the DSU components exactly (otherwise DSU is kept). Bus-entry interior
  membership now also passes at the helper level: post-merge bus-linked
  groups (via `connected_bus_items` neighbor/parent links, mirroring
  `m_connected_bus_item` + `processSubGraphs` bus linking) equal the unsplit
  DSU components on all `bus_connection` screens. Production adoption of the
  unioned bus-linked partition was attempted and reverted (6 netlist QA
  failures: downstream bus naming expects layered components), but layered
  synthesis from cache snapshot members (level C: member copies split by
  bus/wire layer, unioned by same-point and same-layer cache edges) now
  passes the split-DSU partition gate on `bus_entries` and all
  `bus_connection` screens, so the production loop adopts cache-derived
  layered components there too; downstream bus-item derivation still runs
  on the layered members exactly as with DSU split components.
  Post-merge regrouping was tried and reverted after it changed
  `legacy_power` ERC outcomes (3 → 2 power-pin-not-driven findings):
  downstream pending-subgraph absorption by name remains authoritative.
  Retry after the ResolveDrivers port reproduced the same divergence with
  a precise mechanism: adapter absorptions on `legacy_power` are clean
  (+3.3V×2 and GND groups merge, hidden VCC pin stays separate), and
  adapter-driven pending driver names (including `local_name`, the field
  `reduced_project_strong_driver_name` reads) clear the spurious
  `erc-multiple-net-names`, but merged components still drop one
  power-pin-not-driven finding (2 vs 3): ki2's `check_pin_to_pin` emits
  missing-driver markers per subgraph, while upstream `TestPinToPin`
  groups pins by net name across subgraphs and marks the first
  non-power needing-driver pin (or the upgraded needsDriver pin) once per
  name — coincidentally also 3 on this fixture (+3.3V, VCC, GND undriven).
  Update: the per-name emission is now ported in `check_pin_to_pin`
  (grouping reduced net-map entries by name before pin/missing-driver
  checks; full suite and corpus remain green). Post-merge regrouping was
  then re-attempted with adapter-driven pending driver names and
  reverted again: it breaks 8 lib tests and drops the corpus to 11/31,
  because adapter short names do not match downstream full/shown driver
  naming (sheet prefixes, shown-text resolution) that pending-subgraph
  construction and ERC rely on. Correction: the loader sync below is
  retained, but post-merge regrouping itself was reverted again after a
  third attempt (regrouping + seed-only adapter chosen-driver override with
  merge-time reselection): regrouped components change downstream
  absorption interactions (multi-pin power identity resolves VCC instead
  of GND; dynamic-power text driver names lose shown-text preservation)
  and the corpus drops to 30/31. The loader's
  `FixLegacyPowerSymbolMismatches` instance sync is retained as
  independently correct (it aligns cache/downstream derivations), and
  the variable-name guard remains in the helper. Update: a third
  regrouping attempt (post-merge synthesis + seed-only adapter
  chosen-driver override + merge-time reselection inside
  `merge_inputs_from_cache`) was also reverted: regrouped components
  change downstream rename/absorption interactions (multi-pin power
  identity resolves VCC instead of GND; dynamic-power text driver names
  lose shown-text preservation; corpus drops to 30/31). The remaining
  blocker is downstream pending-subgraph naming (weak-conflict rename +
  member-based name resolution), which must be ported to upstream
  driver-connection ownership before regrouping can land. A fourth
  attempt (merge+reselection inside the adapter, seed-only override
  retained, downstream absorption skipped for adopted sheets) was also
  reverted for the same downstream naming interactions; the retained
  state is regrouping + seed override with downstream absorption
  running (no-op for already-merged same-name groups). Update: net
  naming in the production loop now resolves cache-adopted components
  from the adapter's chosen driver first (full/shown derivation via
  `reduced_driver_full_name`, skipped for unresolved-variable names),
  which keeps pin-identity and dynamic-power naming correct with
  regrouping active; a fifth attempt to skip downstream absorption
  for adopted sheets was reverted (bus-secondary absorption and
  multi-pin power identity still depend on it).
  Production consumers still use reduced absorption until the native
  adjacency comparison passes. Hierarchical promotion probe: with
  downstream absorption skipped, child nets resolve `/matrixes1/ROW0`
  instead of promoted `/ROW0` — upstream `propagateToNeighbors` clones
  the parent driver connection across the sheet pin, a
  cross-occurrence naming step the per-occurrence adapter cannot
  reproduce from child members alone. Update: adapter bus connections now carry
  vector members (bus-member absorption fires in the adapter), and
  cache-adopted components are named from the adapter's chosen driver in
  the production resolver; skipping downstream absorption for adopted
  sheets was attempted and reverted again (hierarchical renaming and
  multi-pin power identity depend on downstream absorption/promotion
  interactions the adapter does not yet replicate). Update: adapter
  power-pin driver names now use per-pin names (matching
  `reduced_power_pin_driver_text`), so adapter secondary absorption
  merges multi-pin power symbols like downstream; a promotion-at-pending
  attempt (parent-pending name resolution in the adapter-first resolver
  plus pending/bus-member name sync, with absorption skipped) was
  reverted: it perturbed net-code ordering in test_hier_renaming and
  broke issue18119/issue18299 ERC fixtures and video PCRD escaping.
  Downstream absorption/promotion naming remains authoritative. Update:
  live propagation now consumes hierarchy-chain bus-neighbor recurse
  targets with clone-back (upstream recurse inside
  propagate_bus_neighbors), runs stale-member replay before
  bus-parent-member refresh, skips the hierarchy self-clone for the
  best handle (upstream self-clone on the shared connection object),
  and clones bus members into the effective chosen-driver connection
  when it is a distinct handle. Update: stale clone-back now compares
  full member names (target name against both member name and full name,
  matching upstream `Name()` semantics); spurious stale entries whose
  local name differed only by the leading slash previously overwrote
  genuine upgrades during replay. With that fix both measured
  residuals close: issue18119 J4 takes the GND code and issue18299
  test1:b/test2:b share one net code (regressions
  `upstream_issue18119_bus_hierarchy` and
  `upstream_issue18299_bus_member_rename`). Update: downstream
  same-name absorption is now skipped for cache-adopted sheets —
  level-C synthesis merges layered components back per adapter
  true-absorption survivor (bus-neighbor-linked groups stay layered),
  gated against the survivor parent partition with DSU fallback per
  sheet. Full suite (incl. segmented differential, issue18119/18299
  ERC, video PCRD) and 31/31 corpus in both formats pass with the
  skip active. Gate audit: test_hier_renaming and video
  bus_pci/pal-ntsc sheets now genuinely adopt (merged-back layered
  groups pass the survivor-merged DSU constituent gate; bus-entry
  bus-side copies at segment midpoints union along segment
  containment, mirroring DSU grouping, and survivor resolution
  prefers DSU constituents of absorbed survivors for
  junction/bus-entry-only components). Fallback audit across all
  bundled fixtures (31 corpus projects + issue dirs): zero
  occurrences take the DSU/helper-none/no-occurrence fallback and
  zero take the variable-name fallback, so downstream absorption
  currently never runs on bundled inputs; the fallbacks are
  defensive only. Update: the processSubGraphs weak-rename loop
  is now ported into the adapter merge (same-occurrence collisions
  suffixed before absorption, reselection preserves the suffix for
  an unchanged chosen driver, production pendings adopt it for PIN
  drivers with base-pin reseeding), and downstream weak rename is
  skipped for cache-adopted sheets — full suite (incl.
  `duplicate_placed_unit_references_keep_distinct_pin_nets`) and
  31/31 corpus pass. The earlier rename-skip revert predates the
  adapter port and the base-pin reseeding it needs.
  Native adjacency capture status:
  EE_RTREE rectangle capture works (entry + InsertRect call-site breakpoints).
  AddConnectionTo capture works only with a hit limit (unbounded hits hang under
  LLDB Python callbacks); on the jumper fixture it shows exactly one pin-pin
  adjacency pair, between the first serialized "1" child and first "2" child
  (UUIDs read from object memory), confirming GetPin first-by-number linking
  natively. ConnectedItems vectors captured via slide-computed address breakpoint
  (name breakpoint never resolves; the getter is inlined at most call sites): all
  28 sampled vectors are pointer-sorted with no duplicates, matching the local
  cache invariants (local order remains the identity placeholder). Local cache
  adjacency on the same jumper fixture matches the native pairs set-for-set
  (wire/pin/label links and the single C1<->C3 jumper pair, identities confirmed
  by UUIDs read from native object memory). Native buildItemSubGraphs
  first-build capture on the jumper fixture (AddItem entry, m_code at object
  offset 48): codes 1-4 in encounter order pinTop1, pinTop2, pinBot2, pinBot1
  with per-pin wire/label groups; labels at wire endpoints do not appear as
  separate AddItem entries in that build and the jumper pair is not yet merged
  (absorption is a later phase), so Gate 2 membership comparisons must segment
  by build and phase. Downstream
  order audit stands: no production reader of cache order exists yet.
  Downstream order audit: the cache `by_item` vectors
  currently have no production readers (tests only), so placeholder ordering cannot
  affect current ERC/netlist outputs; it becomes load-bearing at Gate 2 cutover.
  Sign-off checklist vs Gate 1/2 criteria (2026-12-14):
  - Duplicate-number child binding / jumper GetPin selection: VERIFIED
    matching on fresh parses (native probes; allocation order equals
    serialized order; pointer divergence only via in-session GUI ops).
  - UpdatePins alt/body-style branches: VERIFIED (ported + regression).
  - Cache-derived components adoption: VERIFIED zero DSU fallbacks on
    31 corpus projects + 119 measured inputs (ERC path sweep).
  - Netlist parity: VERIFIED 31/31 byte-identical kicadsexpr
    (tool/date normalized) + XML membership-identical; video exact.
  - BOM parity: VERIFIED byte-identical on video incl. Value-sort
    equivalence classes (libc++ sort emulation + occurrence-aware
    R-tree pass model).
  - ERC parity: VERIFIED category-exact on 33/33 corpus projects
    (5 by code-name alias only), full video 1656=1656,
    complex_hierarchy_shared 144=144.
  - Remaining (open): pointer-ordered live SCH_PIN/ConnectedItems
    ownership (reduced projections remain the production owners;
    adjacency order is placeholder-ordered where upstream is
    pointer-ordered); layout-dependent standalone bus_pci
    pin_not_connected creation (ki2 22 = upstream envelope max,
    normal-run native stable at 18, LLDB runs 18-22) and stub
    marker composition (run-variant upstream). These do not affect
    any corpus-verified output; closing them needs allocator-order
    live graph construction, not fitted variants.
    Update 2026-12-14: cache by_item neighbor ordering experiment
    (enum order vs item_order position order) measured identical
    counts on standalone bus_pci, full video, complex_hierarchy_shared
    and reannotate_5 — adjacency order is not load-bearing for any
    measured output (BFS membership is order-insensitive here);
    reverted, no port landed. Wire-item order slice landed same day:
    reduced subgraph wire_items now keep screen (file/allocation)
    order instead of geometry sorting, matching upstream's
    pointer-ordered m_items set iteration for sequentially parsed
    wires; counts unchanged everywhere (standalone 386, video 1656,
    chs 144, reann5 56, ERC corpus 28 strict + 5 alias). Same slice
    applied to bus_items the same day, also count-identical; label_links
    moved to source_item_index order the same day (was geometry/name
    sorted), also count-identical everywhere measured; no_connect_points
    moved to screen-index allocation order the same day (was geometry
    sorted, point-dedup by first allocation occurrence), also
    count-identical everywhere measured (standalone 386, video 1656,
    chs 144, reann5 56, noconnects 23; netlist corpus 31/31 both formats).
    Hier sheet-pin/port links likewise kept in screen allocation order
    (was Ord-sorted, exact-dedup by first occurrence), count-identical.
    Cross-sheet (path,point) sorts removed from dangling directive /
    four-way junction / junction endpoint lists the same day: upstream
    ercCheckDirectiveLabels/TestFourWayJunction iterate m_sheetList in
    sheet order with per-sheet builders; count-identical everywhere.
    Bus-entry conflict audit 2026-12-14: upstream test_names is
    std::set<wxString> (sorted builders kept), but the reported net
    name is m_driver_connection->Name(), not a test_names pick; ki2 now
    uses fallback_net_name (driver connection) with set fallback only
    when empty. Native probe on the ADDR9/ALT9 fixture reports /ALT9;
    validate expectation updated accordingly. bus_members object sort
    kept: aggregated unions feed cross-subgraph equality, unlike the
    single-label ConfigureFromLabel expansion order (vector_index).
    Directive-label dangling links now computed per final graph-builder
    component (collect_reduced_subgraph_directive_label_links: same
    dangling helper + rule-area exclusion) instead of a separate
    per-schematic snapshot scan; label-only components included.
    Count-identical everywhere measured. Four-way junction points
    likewise computed per final component (connectable-member count
    >=4 at each point, occurrence-scoped) instead of the per-schematic
    snapshot scan; count-identical everywhere measured. Junction
    endpoints likewise derived from final components' Junction members
    (deduped by point; consumers are existence queries) instead of a
    screen-item scan; count-identical everywhere measured. Bus-entry
    wire-side point snapshot in the occurrence loop likewise scoped to
    the sheet occurrence (projected pins) instead of the unprojected
    schematic snapshot; count-identical everywhere measured. Naming
    fallback component lookup likewise runs over the occurrence's
    final components instead of an unprojected DSU recompute;
    netlist corpus byte-identical (naming-sensitive), counts unchanged.
    Split-screen gate oracle likewise occurrence-scoped (projected
    pins, bus-entry segments kept) instead of unprojected DSU;
    count-identical everywhere measured. collect_reduced_net_map
    pin enumeration likewise per-occurrence
    (projected_symbol_pin_info_for_sheet, upstream GetPins(&sheet))
    instead of symbol.unit-only projection; count-identical, netlist
    corpus byte-identical. TestNoConnectPins qualified points likewise
    graph-builder-owned (nc_pin_connected_points over final components,
    grouped by point across the occurrence since NC pins drain into
    their own components); ERC snapshot scan removed, counts unchanged.
    collect_reduced_net_map pin enumeration now member-driven
    (component SymbolPin members in screen/pin order, per-symbol
    occurrence projection cached once per call) instead of a
    per-component screen scan matched back against members;
    count-identical, netlist corpus byte-identical. Hierarchy
    membership (sheet-pin/hier-label links) likewise member-driven
    from SheetPin/hier-label members by source identity instead of
    a per-component screen scan matched by point; count-identical.
    Label-link enumeration in local membership likewise member-driven
    (Label members by source screen-item identity, point guard
    retained) instead of per-member screen scan with a consumed
    matched set; count-identical, netlist corpus byte-identical.
    Wire/bus/bus-entry candidates and wire/line-overlap segments now
    computed once per occurrence in the graph builder and passed to
    local membership/dangling checks, instead of per-component screen
    scans and per-label segment recomputation; count-identical.
    Directive links likewise member-driven with rule-area polygons
    precomputed once per occurrence; count-identical. Strong-driver
    collection likewise member-driven (unified label/sheet-pin/
    symbol-pin members in screen/pin order, occurrence-projected
    symbol pins cached per symbol) instead of a per-component screen
    scan matched by point; count-identical, netlist byte-identical.
    Driver-name candidate resolution likewise member-driven with
    occurrence-projected symbol pins threaded from the graph builder;
    count-identical, netlist byte-identical. Symbol-pin inventory pins
    likewise occurrence-projected (GetPins(&sheet)) instead of
    symbol.unit-only projection; count-identical everywhere measured.
    Netclass-at component-label branch likewise member-driven by
    source identity (priority/text ordering unchanged); identical.
    Netclass-at bus-member branch now caches shown text per label
    (sort comparator recomputed it per comparison); identical.
    Netclass refresh sweep now computes components/segments/junctions
    once per schematic (on-component internal variants) instead of per
    subgraph point; collect-branch label scan member-driven; identical.
    Directive/rule-area indices and netclass-fields flag likewise
    hoisted per schematic into both netclass on-component variants;
    identical. Label-component snapshots likewise member-driven by
    source identity instead of point-matched screen scan; identical.
    At-point name resolution (loader fallbacks) likewise
    occurrence-scoped: component lookup and candidate pins use the
    caller's sheet path; identical everywhere measured. At-point
    netclass wrappers likewise occurrence-scoped (loader passes
    loaded_path); identical everywhere measured. Netclass refresh sweep
    likewise occurrence-scoped (per-occurrence components in its cache,
    sheet path threaded into on-component name resolution); identical.
    Graph-builder schematic line facts (segments, rule polygons,
    wire/bus candidates, netclass flag) now cached once per schematic
    across occurrences; identical everywhere measured. At-point DSU
    components now cached process-locally keyed by (path, instance,
    content fingerprint) for loader fallbacks; identical measured. Adapter
    power-pin names and DSU jumper grouping likewise
    occurrence-projected; identical everywhere measured. Bus-entry
    wire-side selection likewise uses cached wire/bus segment lists
    instead of two screen scans per entry; identical. Test-only
    snapshot chain (label-component snapshots, dangling-directive
    points, four-way snapshot points) deleted; tests assert the
    graph-owned owners directly. Live point
    lookups now use a first-wins live point index built at graph
    construction (epsilon scan retained as fallback); identical.
    Netclass at-point wrappers likewise consume the same cached
    point inputs (segments/junctions/indices/flag); identical. Live
    sheet-pin lookups likewise use a first-wins live sheet-pin index
    built at graph construction (scan retained as fallback); identical.
    Live item lookups likewise use a first-wins live item index; identical.
    Live handle-by-projection lookups likewise use a first-wins
    position index (scan retained as fallback); identical. Live
    symbol-pin lookups likewise use strict/loose and by-name/
    by-number indexes built at graph construction; identical. Live
    label-owner lookup likewise uses a UUID index (UUID-less labels
    keep the geometric scan); identical everywhere measured. Live
    no-connect lookups likewise use a first-wins index; identical. Live
    bus-entry owner/connection lookups likewise indexed; identical.
    Reduced hierarchy child->parents likewise indexed at construction
    (scan fallback for hand-built graphs); identical measured. Reduced
    same-sheet pin endpoint-owner likewise uses a per-path base-pin
    point index built at construction (same epsilon match, scan
    fallback for hand-built graphs); identical measured. Live same-sheet
    pin endpoint-owner likewise scopes its index-miss path to the
    per-path range of live_base_pin_points (scan fallback for
    hand-built graphs); identical measured. Live symbol-pin snapshot
    lookup likewise stops at a strict/loose double miss when the
    indexes are built (scan matches exactly those key fields; scan
    fallback for hand-built graphs); identical measured. Live point
    lookup likewise scopes its exact-index miss to the per-instance
    range of the live point index, earliest handle position winning
    (scan fallback when the position index is absent); identical.
    Live no-connect lookup likewise scopes its exact-index miss to
    the per-instance range of the live no-connect index (scan
    fallback when the position index is absent); identical. Live
    sheet-pin lookup likewise scopes its exact-index miss to the
    per-instance range of the live sheet-pin index, filtered by
    child uuid and earliest handle position (scan fallback when
    the position index is absent); identical measured. Live
    by_name/by_number symbol-pin lookup likewise scopes its
    exact-index miss to the per-symbol range of the respective
    index, epsilon/number/name filtered, earliest handle position
    winning (scan fallback when the position index is absent);
    identical measured. Bus-entry wire-owner/bus-connection owner
    lookups likewise stop at index misses when those indexes are
    built (scan conditions are exactly the index keys/conditions;
    scan fallback for hand-built graphs); identical measured. Connected-bus
    projection in project_onto_reduced likewise stops at a
    connection_positions miss when the map is built (sole caller
    builds it from the same live slice with the identical identity
    test; scan fallback for empty maps); identical measured. Label lookup's
    item-index fallback likewise stops at a miss when
    live_item_subgraph_identities is built (populated per
    source_items key with the identical condition; scan fallback
    for hand-built graphs); identical measured. Label geometric scan
    likewise stops after the second match (only uniqueness is
    observable downstream); identical measured. Reduced geometric
    connected-bus fallback likewise skipped on builder-built graphs
    (live handle positions present; live lookup final on the indexes
    built in the same loop; geometric retained for hand-built or
    reduced-only graphs); identical measured everywhere. Handle-by-projection
    lookup likewise stops at a position-index miss when the index
    is built (populated per live handle at construction; scan
    fallback for hand-built graphs); identical measured. Bus-entry
    attachment likewise uses a once-built earliest endpoint-owner
    map so per-item interior scans stop at the endpoint owner
    (first-match semantics preserved); identical measured. Reduced
    point-index fallback in resolve_*_index_at likewise scoped to
    the per-instance BTreeMap range (same iteration subset/order);
    identical measured. Reduced sheet-pin fallback in
    resolve_*_index_for_sheet_pin likewise scoped to the
    per-instance BTreeMap range, child-uuid filtered; identical.
    Reduced symbol-pin fallbacks in
    resolve_*_index_for_symbol_pin likewise scoped to the
    per-(instance, symbol) ranges of both reduced pin indexes;
    identical measured. Reduced label fallback in
    resolve_*_index_for_label likewise scoped to the per-instance
    BTreeMap range, kind filtered; identical measured. Hierarchy
    membership child-sheet cache likewise position-indexed (no
    per-member linear find by instance path); identical measured.
    Adapter subgraph lookups in the occurrence builder likewise
    indexed by source item once per occurrence (earliest
    unabsorbed candidate; identical measured). Projected pin
    lookups by pin_index likewise use the position fast path with
    scan fallback (constructor pin_index values are unique);
    identical measured. Propagation bus-link refresh likewise
    derives the existing member from the single existing-link
    scan instead of rescanning per parent; identical measured.
    Propagation bus-link refresh finds likewise compare link weak
    handles directly (targets alive for the walk) instead of
    upgrading per candidate; identical measured. Bus-neighbor
    refresh likewise decorate-sorts links with once-computed
    (name, index) keys and hoists the per-link target index;
    identical measured. Bus-member handle equality likewise
    rejects on scalar fields before recursive snapshot clones;
    identical measured. Bus-member handle ordering likewise
    compares live scalar fields then recurses into member handles
    (snapshot-Ord field order preserved); identical measured.
    Connection snapshot equality/ordering likewise scalar-gated
    before member-tree snapshot clones; identical measured. Optional
    strong-driver snapshot eq/cmp likewise gated on kind/priority
    (and identity for eq; connection excluded as shown-text
    overrides can mask raw differences); identical measured. Subgraph
    equality's driver zip likewise reuses that gated helper;
    identical measured. Subgraph equality's base-pin zip likewise
    compares live pin fields plus snapshot-only reference/visible/
    power/preserve flags instead of cloning both pin snapshots;
    identical measured. No-connect unique-pin counts likewise read
    live pin payloads directly instead of projected snapshots;
    identical measured. Live pin-not-connected candidates likewise
    sort/dedup base pins by live snapshot-Ord without projected
    snapshots; identical measured. ERC pin-to-pin pin sort likewise
    decorate-sorts with once-computed natural-num keys (exact
    str-num comparator semantics); identical measured. Net-map
    grouping likewise snapshots base pins only at insertion (key-set
    dedup, lazy fallback vec); identical measured. Net-map export-node
    records likewise only projected when the net exports nodes;
    identical measured. Bus-entry conflict member names likewise
    collected from live member handles; identical measured. Primary-driver
    fallback likewise ranks live drivers by decorated keys instead of
    snapshots; identical measured. Bus-member projection likewise
    projects fresh members recursively instead of snapshot clones;
    identical measured. Connection member projection likewise
    projects fresh members in discard/append branches; identical.
    Clone/project member helpers likewise clone existing members
    only in the preserved both-bus branch (connection-to-member
    clone included); identical measured. Clone/project helpers likewise
    check existing local name in place instead of cloning it; identical.
    Live multiple-drivers check likewise early-exits on the second
    qualifying driver; identical measured. Strong-driver count likewise
    early-exits as existence (all callers tested zero); identical.
    Reduced hierarchy driver gate likewise reuses the early-exit
    predicate; identical measured. Sheet-pin/label count thresholds
    likewise early-exit via nth(1); identical measured. Loader
    occurrence-count thresholds likewise early-exit; identical.
    Netclass label assignments likewise reuse the grouping-pass
    effective driver connection; identical measured. Weak-conflict rename
    likewise reuses its cloned effective connection; identical measured.
    Pending-to-reduced conversion likewise moves fields instead of
    cloning them; identical measured. Pending drivers/points likewise
    move at construction; identical measured. Pending base pins likewise
    move and are read back from the pushed pending; identical measured.
    Export-node pin snapshots likewise skipped for pins without nodes;
    identical measured. Local-driver predicate likewise early-exits
    as existence; identical measured. No-connect unique counts likewise
    capped at two / existence; identical measured. Point collections likewise
    sort+dedup vecs instead of BTreeSet collects; identical measured.
    Propagation refresh component list likewise clones handles directly;
    identical measured. Propagation component collection likewise moves
    popped handles instead of cloning (hierarchy-chain walk included);
    identical measured. Secondary-driver promotions likewise return
    borrowed handles; identical measured. Hierarchy-chain best depth likewise
    cached across candidates; identical measured. Candidate depth/name
    likewise lazy in that selection; identical measured. Bus-neighbor refresh
    likewise hoists the parent sheet path per parent; identical measured.
    Bus-neighbor current-link lookup likewise reuses decorated parent-order
    indexes; identical measured. Hierarchy name matching likewise precomputes
    child port names; identical measured. Hierarchy walks likewise hoist
    handle connection type per node; identical measured. Sheet-pin promotion
    likewise precomputes child port names; identical measured. Dirty recurse
    targets likewise borrowed from the live slice; identical measured. Refreshed
    link application likewise removes map entries instead of cloning; identical.
    Symbol iteration order likewise cached per schematic per exporter run;
    identical measured. ERC marker ordering likewise reuses one screen index
    build; identical measured. Wire-owner index likewise carries item
    positions; identical measured. ERC marker dedup likewise pre-serializes
    per group; identical measured. Builder nets base-pin dedup likewise
    key-set seeded; identical measured. Reduced net-map dedup likewise
    key-set; identical measured. Property-name matching likewise compares
    case-insensitively without uppercase allocations; identical measured.
    Directive netclass lookups likewise; identical measured. Loader property
    matching likewise drops sole-purpose uppercase copies; identical measured.
    Dead fixture debug stubs in Level-D gate likewise removed; identical
    measured. Level-C synthesis likewise precomputes universe sets per
    component; identical measured. Label overlap hits likewise collected once;
    identical measured. Point bus-hit likewise found once per point;
    identical measured. Overlapping-line queries likewise cached per point;
    identical measured. Connection-point key resolution likewise cached per
    exact coordinate; identical measured. Cached point inputs likewise index
    components by snapped point; identical measured. Subgraph class refresh
    likewise reuses shared cached point inputs; identical measured. Split-screen
    DSU oracle likewise reuses shared cached components; identical measured.
    Bus-parent refresh likewise hoists child sheet clone; identical measured.
    Bus-parent refresh likewise compares parent sheet in place; identical
    measured. Neighbor sheet/name checks likewise in place; identical
    measured. Bus-link refresh likewise memoizes parent connections;
    identical measured. Neighbor-link lookup likewise finds in place without
    vec clone; identical measured. Bus-parent link loops likewise iterate
    borrowed vecs; identical measured. DSU owned-snapshot points likewise move
    instead of clone; identical measured. Reduced link/index sets likewise
    taken at assembly; identical measured. Absorb likewise iterates items in
    place without the dead descendants collect; identical measured. Merge
    candidates likewise precomputed per sheet; identical measured. Adapter
    candidate ranking likewise decorate-sorts; identical measured. Netlist/BOM
    natural-num sorts likewise decorate-sort; identical measured. ERC marker
    orderings likewise cache sort keys; identical measured. Loaded sheet paths
    likewise decorate-sort; identical measured. Connection snapshot eq/cmp
    likewise compare live members; identical measured. Bus-member eq likewise
    recurses live; identical measured. Model float sorts likewise cache keys;
    identical measured. Driver ranking bus subsets likewise precomputed;
    identical measured. Library pin draw-order likewise cached-key sorted;
    identical measured. Live handle-id sorts likewise cache keys; identical
    measured. Builder point ordering likewise caches keys; identical measured.
    Creation ranks likewise use per-occurrence rank maps; identical measured.
    Adapter seed target likewise resolved once; identical measured. Netclass
    refresh likewise indexes sheet/schematic lookups; identical measured. Graph
    builder likewise indexes schematic lookup; identical measured. Symbol-pin
    inventory likewise indexes schematic lookup; identical measured. Bus-entry
    conflicts likewise index candidate lookups; identical measured. Sheet
    parent lookup likewise avoids per-candidate allocation; identical measured.
    Ancestor path checks likewise share the allocation-free helper; identical measured.
    Core/parser path checks likewise use the helper; identical measured. ERC/netlist
    uppercase checks likewise avoid repeat allocation; identical measured. Property
    token lookups likewise match allocation-free; identical measured. BOM field
    lookup likewise reuses built symbol state; identical measured. ERC shown-text
    likewise builds symbol state once per symbol; identical measured. Netlist
    component state likewise shares the base build; identical measured. Sheet
    flag checks likewise skip property clones; identical measured. Sheet/name
    index likewise nested for borrowed lookups; identical measured. Child-sheet,
    label, and traversal-rank indexes likewise nested; identical measured. Remaining
    tuple-keyed lookup maps likewise nested; identical measured. Live subgraphs
    likewise own net code/class for net-map identity; identical measured. Net
    identity queries likewise read code/class from live owners; identical measured.
    Bus-entry candidates likewise read connected bus from live owner; identical measured.
    Connected-bus candidate check likewise reads live owner; identical measured.
    Bus-entry identity indexes likewise nested; identical measured. Symbol-pin
    identity indexes likewise nested; identical measured. Live point identities
    likewise nested; identical measured. Live sheet-pin/no-connect identities
    likewise nested; identical measured. Reduced point identities likewise nested;
    identical measured. Reduced sheet-pin/no-connect identities likewise nested;
    identical measured. Reduced label identities likewise nested; identical measured.
    Reduced pin-by-location identities likewise nested; identical measured. Symbol-pin
    inventories likewise nested by symbol; identical measured. Pin-subgraph
    identities likewise nested by base-pin key; identical measured. Live base-pin
    points likewise nested by path; identical measured. NC connected points
    likewise nested by path; identical measured. Junction endpoints likewise
    nested by path; identical measured. Symbol-pin snapshots likewise resolve
    via the by-number index; identical measured. Projected symbol inventories
    likewise cached on the graph; identical measured. Project net map likewise
    cached on the project; identical measured. BOM symbol states likewise cached
    on the project; identical measured. ERC symbol states likewise cached on the
    project; identical measured. Netlist symbol states likewise cached on the
    project; identical measured. Netlist property values likewise resolve from
    cached symbol states; identical measured. Project property wrapper likewise
    resolves from cached symbol state; identical measured. Screen traversal
    indexes likewise cached on the project; identical measured. Symbol iteration
    orders likewise cached on the project; identical measured. ERC schematic
    lookups likewise use the path index; identical measured. Connected-wire
    labels likewise resolve via the project index; identical measured. Symbol
    occurrences likewise cached on the project; identical measured. Sheet parent/child lookups likewise indexed at
    construction; identical measured. Load-result sheet lookups likewise indexed
    at construction; identical measured. Per-sheet live handles likewise borrowed
    from the instance index; identical measured. ERC sheet states likewise cached
    on the project; identical measured. BOM group values likewise memoized per
    symbol/field; identical measured. BOM row sort values likewise decorated once.
    identical measured. Label name caches likewise nested by sheet; identical
    measured. ERC dedup sets likewise nested for borrowed checks; identical
    measured. Remaining ERC dedup sets likewise borrowed; identical measured.
    Intersheet-refs key check likewise allocation-free; identical measured.
    Named label entries likewise cached on the graph; identical measured. Label
    name caches likewise cached on the graph; identical measured.
    Hierarchical-sheet name sets likewise memoized per sheet item; identical
    measured. Child-sheet-by-UUID lookups likewise use the children index;
    identical measured. Core symbol-path sheet lookup likewise indexed;
    identical measured. BOM wildcard matching likewise allocation-free per
    offset; identical measured. Footprint wildcard matching likewise case-folds
    in place; identical measured. Symbol UUID ranks likewise cached on the
    project; identical measured. Label traversal ranks likewise cached on the
    project; identical measured. Screen full-traversal order likewise memoized
    in the screen index; identical measured. Connected-bus candidates likewise
    grouped by sheet path; identical measured. Stacked-pin membership likewise
    allocation-free (differential-tested against expansion); identical measured.
    Stacked-pin validity and first-expanded likewise allocation-free
    (differential-tested); identical measured. Stacked-pin values likewise
    iterate lazily in model/netlist pin lists (differential-tested); identical measured.
    Net-map stacked expansion likewise lazy (count via nth(1)); identical measured.
    Builder neighbor lists likewise iterate by copy, not clone; identical measured.
    Global power pins likewise a set for membership; identical measured. Built
    subgraph drivers likewise set-backed membership (Vec order kept); identical measured.
    NC-split kept-uuid lookup likewise borrowed; identical measured. Projected-pin
    binding maps likewise borrowed keys; identical measured. Leftover pin reuse
    likewise bool-array scan; identical measured. BOM group-value cache likewise
    nested borrowed lookup; identical measured. Symbol text-state cache likewise
    nested borrowed lookup; identical measured. Symbol-pin projection caches
    likewise nested borrowed lookup; identical measured. Child-sheet-path cache
    likewise nested borrowed lookup; identical measured. Live sheet+name handle
    index likewise nested borrowed lookup; identical measured. Net-map node
    dedup map likewise nested borrowed lookup; identical measured. Remaining
    grouped/nets node maps likewise nested; identical measured. Builder nets
    write-only node/base-pin cluster likewise removed; identical measured. Builder
    candidates map likewise nested borrowed lookup; identical measured. Net-map
    candidate maps likewise nested borrowed lookup; identical measured. Builder
    candidate payload likewise stripped (dead since nets reduction); identical measured.
    Net-map driven sets likewise nested borrowed lookup; identical measured. Net-map
    grouped maps likewise nested; identical measured. Netlist primary-symbol
    uuid selection likewise borrowed; identical measured. BOM ref-number access
    likewise borrowed; identical measured. Marker-equivalence grouping likewise
    consumes index groups without cloning; identical measured. ERC library
    caches likewise get-then-insert lookup; identical measured. Net-map grouped
    entries likewise get-then-insert lookup; identical measured. Grouped base-pin
    key sets likewise get-then-insert lookup; identical measured. Driven-set
    inserts likewise probe before cloning; identical measured. Name-index buckets
    likewise probe before cloning; identical measured. Net-code assignment likewise
    probe before cloning; identical measured. Strong-codes/bus-endpoint/export-node
    buckets likewise probe before cloning; identical measured. Merge bus-neighbor
    buckets likewise probe before cloning; identical measured. Identity-cache
    sheet buckets likewise ensured once per subgraph; identical measured. DSU/
    projected-pin grouping buckets likewise probe before cloning; identical measured.
    ERC grouping/dedup and loader occurrence counts likewise probe; identical measured.
    Builder occurrence caches likewise probe before cloning; identical measured.
    ERC dedup/grouping buckets likewise probe before cloning; identical measured.
    Loader/core sheet-index buckets likewise probe before cloning; identical measured.
    Ordered sheet paths likewise iterate without
    collecting; identical measured. Connected-bus owners likewise indexed by
    connection pointer; identical measured. Live wire/bus items likewise indexed by
    path for dangling checks; identical measured. Loader text-resolution schematic loops
    likewise index by path; identical measured. Parity index likewise records
    the index/cache ownership state; identical measured. Empty-insert traversal
    likewise skips the tree clone; identical measured. Schematic lookup likewise exact-hits before canonicalizing; identical
    measured. Netlist BOM-exclusion checks likewise use indexed sheet lookup
    and cached sheet state; identical measured. Symbol-by-UUID lookups likewise
    indexed per schematic; identical measured.
    Sheet
    path prefix now computed once per occurrence and threaded into
    membership/hierarchy builders; identical measured. Live
    base-pin endpoint presence likewise indexed by (path, point); identical.
    Connected-bus projection during live-to-reduced application likewise
    uses a first-wins connection-position map; identical measured. Live
    name maps now stored on the graph (Cow accessors with on-demand
    build for hand-built graphs); identical everywhere measured. Run-ERC
    subgraph handle order likewise cached on the graph; identical. Live
    creation ranks likewise cached per source index at construction
    (screen-index-minimum basis unchanged); identical measured. Live
    handles likewise indexed by sheet instance at construction.
    Builder shown-text child-sheet lookups likewise cached per
    (parent instance, sheet uuid); identical measured. Occurrence
    point snapshot now built once in the builder and shared by cache
    builder, DSU oracle, gate synthesis, and bus-entry selection. DSU
    wire/bus segments, source-item alignment, junctions, and bus-entry
    flag likewise cached per schematic and shared; identical measured.
    DSU jumper grouping now indexes layered points by pin identity and
    skips non-jumper symbols entirely; identical measured. Connected-wire
    label lookup likewise reuses cached point inputs; identical. Split-layer
    hit tests shortcut exact endpoint hits via endpoint sets; identical.
    DSU point->component assignment restructured to one pass per point
    (endpoint map + single interior scan); identical measured. DSU
    segment-item/root merges likewise hoisted/deduped; identical.
    Level-C gate synthesis likewise consumes the shared segment view.
    Strong-driver
    symbol cache likewise shared across components in one graph build.
    Candidate-resolution symbol cache likewise shared across builder
    components (separate cache: different shown-reference callback).
    Secondary-driver selection now reads kind/local name directly
    from owners instead of snapshotting each driver; identical.
    Driver-conflict primary/secondary names and floating-wire
    non-pin-driver check likewise snapshot-free; identical.
    Primary-driver fallback now snapshots each driver once instead of
    per comparison (max_by semantics preserved); identical measured.
    Live link/pin/label equality+ordering now short-circuit on shared
    connection/driver Rc identity before snapshotting; identical.
    Bus-member handle equality/comparison likewise ptr fast path.
    Subgraph equality reordered cheap-first with zip snapshot
    comparisons (no vec clones); identical measured. Live no-connect
    outcome unique counts hoisted out of the per-point loop; identical.
    Hierarchy parent projection likewise uses a child->parents map
    built in the apply pass; propagation walks now reuse one map built
    per dirty-root pass (direct test callers pass empty-map scan
    fallback); identical measured.
    Connected-wire segment traversal now indexed by endpoint/junction
    containment (same sorted result); identical everywhere measured. DSU
    segment grouping likewise indexed (discovery/stack order preserved).
    Propagation walks now build that map once per walk via the shared
    helper; identical everywhere measured. Hierarchy-chain bus recursion
    now reuses the caller-collected global list (stable: stored driver
    priorities, static membership); identical measured. At-point component lookups
    now clone only the matching component from the cache entry
    (borrow-scoped pure closures); identical measured. Cache entries
    now Rc-shared (no whole-entry clone per wrapper call, no cache
    borrow held across callbacks); identical measured. Schematic cache
    fingerprint now structured allocation-free hashing (was Debug format
    per item per call); identical keys within a run, identical outputs.
    Project graph cache now returns Rc<graph> (no deep clone per query;
    one mutating test clones explicitly); identical measured. Adapter
    seed pin projections likewise cached per symbol in the builder.
    Merge-pass power-pin projections likewise cached per symbol
    within merge_inputs_from_cache; identical measured.
    The map is now also stored
    on the graph (live_hierarchy_parents) for graph-based parent
    queries (scan fallback when empty); identical measured.
    Net-map symbol-pin cache now shared across occurrences within
    one graph build (keyed instance+schematic+symbol); identical.
- [x] Replace epsilon-based point-on-segment checks in connectivity consumers with the source-mapped
  integer-IU `kimath::IsPointOnSegment()` projection. Boundary regressions cover coordinates that
  round onto and just beyond an endpoint or line. The full Rust suite passes; the video ERC
  differential remains unchanged at 1,662 total / 1,005 unconnected endpoints / 371 library issues,
  so this closes a geometry helper gap without resolving the remaining corpus findings. The
  `SCH_LINE::HitTest()` projection now follows `TestSegmentHit()` and `SEG::SquaredDistance()`'s
  rounded integer distance threshold, including a half-IU regression and degenerate segments. Its
  native screen candidate filtering and effective pen-width inputs remain reduced projections;
  native pointer identity and adjacency ordering remain open.
- [x] Sort parsed library pins by source-mapped `SCH_PIN::compare()` fields and model existing
  serialized child-pin order before appending missing library pins. Regressions cover comparator
  ordering, symbol-wide ordinals, a placed pin order that differs from library order, and reuse of
  a leftover serialized child for a missing library pin. This is still a projection: native
  child-pointer ordering and duplicate-number binding remain Gate 1 gaps.
- [x] Match `SCH_CONNECTION::IsBusLabel()` vector/group syntax parsing instead of treating every
  bracket or brace as bus syntax; malformed text and plain bus-alias names do not take the
  bus-label syntax path.
- [x] Keep a plain bus-alias name out of the label's `IsBusLabel()` flag while allowing parsed
  vector/group syntax to set it; a focused label-owner regression covers both cases.
- [x] Bound `unescape_string_netname()` brace-decoding recursion at 64 nested groups to prevent
  stack exhaustion and cap repeated nested rescanning on malformed project text.
- [x] Correct `rectangle_intersects_polygon()` collinear segment handling with inclusive
  on-segment checks, preventing disjoint collinear edges from being treated as intersections.
- [x] Remove `_tail_of_attachment.txt`, an accidental conversation-capture artifact with no
  project purpose.
- [x] Make the historical hierarchy ERC check runnable against the upstream QA
  checkout, with a missing fixture reported explicitly.
- [x] Reproduce the intermittent hierarchy ERC worker stack overflow and capture its stack.
- [x] Defer sheets linked in both directions to the forced pass and verify the hierarchy overflow regression.
- [x] Match KiCad's net names and pin membership on `bus_connection`.
- [x] Resolve the remaining extra multiple-net-names ERC finding on `bus_connection`.
- [x] Match KiCad's per-sheet net names on the dynamic power fixture.
- [x] Run external QA tests from one KiCad checkout using `KI2_QA_DIR`.
- [x] Run the ignored upstream netlist QA regressions against the KiCad QA tree: 16/16 pass.
  Correct the video fixture assertion to compare KiCad's escaped internal `/{slash}PCRD` name;
  the XML exporter unescapes it to `//PCRD`. This was a test expectation mismatch, not a netlist
  output difference. The ignored library-symbol ERC regressions also pass 4/4 against the same
  fixture tree. These checks complement, but do not replace, item-level Gate 1 evidence.
- [x] Match KiCad's library warning defaults and missing project library URI diagnostic.
- [x] Match the dynamic-power fixture's five ERC findings by rule, severity, and message.
- [x] Match default unit and pad suffixes in unnamed pin nets.
- [x] Project the selected pin alternate's shown name as well as its electrical type, matching
  `SCH_PIN::GetShownName()` and its use by `GetDefaultNetName()`; the alternate-name regression
  expects the selected alternate in the generated unconnected net. Duplicate pin-number records
  follow `SCH_SYMBOL::UpdatePins()`'s last alternate assignment for that number.
- [x] Preserve the library pin's base name for hidden legacy power-input defaults; KiCad uses
  `GetLibPin()->GetName()` in that branch even when an alternate is selected.
- [x] Honor project `subpart_first_id` and `subpart_id_separator` through the reduced project
  driver/name owner, following `SCHEMATIC_SETTINGS::SubReference()`. A copied
  `test_multiunit_reannotate_5` project with numeric suffixes and `-` separator matches KiCad's
  native XML net names and pin membership across all 24 nets; the opt-in QA regression checks the
  affected unconnected pin nets.
- [x] Load all eight `video` sheets for validation without building a connectivity graph.
- [x] Match `group_bus_matching` by member name when group labels list members in reverse order.
- [x] Export the `video` hierarchy and match all 486 KiCad net names and pin memberships.
- [x] Match the unequal descending ranges in `weak_vector_bus_disambiguation` and its clean ERC.
- [x] Match ERC drive checks on the `legacy_power` fixture.
- [x] Match no-connect names and stacked pin annotations across the hierarchy.
- [x] Preserve separate placed-unit and unannotated pin membership in XML export.
- [x] Separate overlapping bus and wire geometry in `bus_entries`.
- [x] Reproduce the 31-project KiCad XML comparison with a repository test tool.
- [x] Compare nested bus-vector members for prefixed alias ERC.
- [x] Match the library graphics comparison for legacy resistor copies.
- [ ] Resolve remaining ERC differences on the QA corpus. A QA-wide JSON rule/severity count
  comparison on 2026-12-13 (all `netlists/` projects except `video`, severity-normalized) found:
  `test_multiunit_reannotate_4` now matches fully after splitting `TestMissingUnits` into the
  upstream `missing_unit`/`missing_input_pin`/`missing_power_pin`/`missing_bidi_pin` codes with
  upstream messages; RunERC driver de-duplication across reused-screen occurrences (stripped
  sheet occurrence in the SymbolPin dedup key, candidates iterated via the RunERC handles)
  fixed `test_hier_renaming` pin_not_connected doubling and `hierarchical_component_classes`
  (+6); `test_multiunit_reannotate*` retain a +1 `pin_not_connected`/
  `power_pin_not_driven` (and `different_unit_net` on `_5`) from one duplicated-placement pin
  (bisected to the first duplicate U2 unit-3 pin 8, which upstream does not flag; a same-name
  absorption mirror in the RunERC handles over-suppressed to 16 vs 23 because upstream
  absorption keys on secondary-driver connection names with narrower conditions than the
  reduced driver short name — needs Gate-1-class subgraph identity fidelity, do not re-add
  the simple name-keyed skip);
  `complex_hierarchy` emits
  `lib_symbol_issues` where upstream emits `lib_symbol_mismatch` is fixed by the legacy
  `.lib` parser port (`SCH_IO_KICAD_LEGACY_LIB_CACHE::LoadPart` shape in
  `load_flattened_symbol_library_symbol`): `complex_hierarchy` ERC counts now match fully
  (110=110) — remaining legacy conversion divergences are documented on the parser
  (invisible texts dropped, stroke style SOLID vs embedded DEFAULT driving mismatch).
  nonexistent library directory as NO_LIBRARY and de-duplicating reused-screen symbols by
  (schematic, symbol UUID, message); `noconnects` now matches fully (23=23): its missing
  `wire_dangling` was traced to `SCH_PIN::ConnectionPropagatesTo` returning false for PT_NC
  pins (pin 16 stub wire is its own driverless subgraph upstream), not to the previously
  recorded `IsAnnotated` instance-matching theory, which kicad-cli probes disproved (passive
  pin 16 clears the marker, unconnected pin 14 gains it); `multinetclasses` now matches
  fully (22=22, all categories): the former R7 pin-1 `pin_not_connected` residual
  (90°-rotated placement) is resolved by the traversal-ordered equivalence filter —
  the marker at (774700,1219200) is squared-length-equivalent to the native
  isolated-pin-label `BUS.A2` marker at the swapped coordinates (1219200,774700),
  which precedes it in traversal order (verified in native JSON collision search and
  ki2 EQDROP trace), not by subgraph absorption as previously hypothesized;
  label_dangling there is fixed by counting bus segments as
  label connections in `label_is_dangling_on_component`; `test_hier_renaming` now matches fully. The earlier
  count comparison on 2026-12-12 found that local footprint-filter mismatch findings were incorrectly
  reported as footprint-link issues; KiCad's footprint_filter rule defaults to Ignore. The local
  rule now has its own identity and honors that default plus project overrides. On video, this
  removes 124 false footprint-filter findings (local count 1641 -> 1517). The filesystem-backed
  footprint-link checker now matches KiCad on video exactly: both report 150 findings with the
  same severity and message distribution. The local checker also now aggregates repeated
  conflicts for the same pair of global power-pin names across sheet subgraphs, matching KiCad's
  project-level global-name behavior. On video, multiple-net-name findings now match in count,
  severity, and message (2 vs 2). The full video ERC count is local 1662 versus KiCad 1656.
  Remaining count differences are 5 extra unconnected-wire endpoints (1005 vs 1000) and 1 extra
  library-symbol issue (371 vs 370). UUID comparison identifies the unmatched local library issue
  as `#FLG076` (`00000000-0000-0000-0000-00004174d9fb`) in `bus_pci.kicad_sch`; upstream contains
  all other 370 local issue UUIDs. The source path is now traced: the S-expression parser calls
  `SCH_SCREEN::Append` for every `(symbol)`, `Append` inserts the item into `EE_RTREE`, and
  `UpdateLocalLibSymbolLinks()` collects symbols from `Items().OfType(SCH_SYMBOL_T)`, then removes,
  links by the exact embedded key `video_schlib:PWR_FLAG`, and reinserts each one. The parent sheet
  directly includes `bus_pci.kicad_sch`, and the root project has the matching instance path.
  `ERC_TESTER` constructs `SCH_SCREENS` from the root sheet; `buildScreenList()` recursively visits
  every child sheet item and only deduplicates repeated screen pointers, so the child screen is in
  the checker set. No intentional screen/type filter explains the omission. `TestLibSymbolIssues()`
  skips only when the live cached library-symbol reference is null; local ERC reports the instance
  because its project symbol-library table has no `video_schlib` row. Runtime state for this symbol
  remains unobserved (LLDB attach was denied by macOS); a launch-under-LLDB attempt also exited
  before creating a process, so neither attempt yielded runtime state. Do not add a UUID-specific
  suppression or claim a verified null link. The remaining check is whether the symbol unexpectedly
  disappears from its R-tree or has a null live reference after `UpdateLocalLibSymbolLinks()`.
  The local `check_lib_symbol_issues()` now follows the upstream early skip for a null schematic-side
  library-symbol reference, using the parsed embedded-copy option as its current approximation; a
  focused regression passes for an unresolved placed symbol. A fresh video ERC remains at 1,662
  findings, so this branch closure does not resolve `#FLG076`. Its live KiCad reference state and
  screen ownership remain unobserved; keep the issue open and do not infer the native state from the
  local cache copy.
  A fresh KiCad 10.0.0 CLI run on the current fixture again reports 1,656 total ERC violations and
  370 library-symbol issues, with `#FLG076` still absent. The fixture's project files contain no
  ERC exclusion, and the local parser has a cache copy for the instance.
  A focused 2026-12-13 rerun with `bus_pci.kicad_sch` as the CLI root keeps `#FLG076` absent from
  native ERC (117 native library-issue markers versus 119 local); the full video run still has only
  the one `#FLG076` extra locally. The standalone run also changes the `W3` marker because that
  sheet is being treated as root, while the full hierarchy reports it on the correct occurrence.
  This isolates `#FLG076` from parent-sheet traversal, but does not distinguish an absent R-tree
  item from a null live library-symbol reference. Do not treat standalone totals as full-project
  parity or add an item-specific suppression; the next useful evidence must expose that symbol's
  native screen membership and `GetLibSymbolRef()` after `UpdateLocalLibSymbolLinks()`.
  2026-12-13 minimal-repro update: the symbol is NOT absent from the loaded schematic — upstream
  netlist export of the minimal file includes it with its pin node in both cases. A ddmin-style
  bisection of `bus_pci.kicad_sch` (standalone root) reduced the absence to two items: one wire
  `(195.58,194.31)-(210.82,194.31)` plus the `#FLG076` placement at `(38.1,273.05)`. With only
  those two items upstream ERC omits both the `lib_symbol_issues` marker and the pin-not-connected
  marker for the symbol; moving either the wire start (exact to 0.01 mm) or the symbol restores
  both markers, a label at the same point also suppresses, and bus/junction/text/polyline at the
  same point do not. Adding the other three `PWR_FLAG` placements back restores the marker, so
  the trigger is an `EE_RTREE` shape/iteration quirk (same Gate 1 native-order blocker), not a
  null library reference. LLDB update (re-signed kicad-cli, minimal repro): relink succeeds in both variants
  (`SetLibSymbol` non-null), `TestLibSymbolIssues` iterates the symbol and calls
  `GetRow("video_schlib")`, constructs the marker and `Append`s it to the screen in both
  variants — the exact-wire variant loses it only in report-side
  `Items().OfType(SCH_MARKER_T)` iteration (`SHEETLIST_ERC_ITEMS_PROVIDER::visitMarkers`),
  i.e. EE_RTREE iterator pruning, not library linking. Ki2 iterates loader items directly;
  matching requires ERC marker/symbol iteration through the simulated EE_RTREE OfType
  traversal. Ignored regression `cli_erc_bus_pci_standalone_matches_native_lib_issue_count`
  (119 local vs 117 native standalone) tracks this. Follow-up LLDB: the lib marker is never
  `SerializeToString`-compared during `visitMarkers` in the exact variant (only wire markers
  are), and `ERC_SETTINGS::GetSeverity(32)` is never queried inside provider frames there,
  while the moved variant queries it — the marker is not yielded by the report-side
  `OfType(SCH_MARKER_T)` iteration at all. Root-tree-filtered insert capture (by tree
  pointer) shows upstream performs 10 inserts on the root tree before report time (wire,
  symbol, three relink reinsertions, five ERC markers — no field items; the other four
  inserts are `SCH_SHEET` items on unrelated trees), and the root dump at `visitMarkers`
  entry shows a single leaf with 7 branches including both symbol-position markers
  (type 56, identical rects across variants); the marker is never removed after `Append`
  in either variant, and marker object dumps show no excluded-flag byte difference in the
  first 2048 bytes. Ki2's exhaustive DFS and a verbatim `FindNextData` port on the
  ki2-shaped tree both find every marker in both variants, so the drop sits in
  upstream's report-side iteration/set/visitor handling over a tree shape ki2 does not
  reproduce post-ERC. `GetPosition` capture during `visitMarkers` shows the lib marker
  does reach ordered-set insert comparisons in the exact variant (compared only against
  the wire-dangling marker, never serialized against the pin marker at the same position),
  and the `SetSeverities` visitor lambda is invoked only for the three wire markers there
  (six invocations in the moved variant, lib first), so the drop is inside `visitMarkers`'
  set-insert/visitor handling with the precise branch unidentified without DWARF; next
  capture is a breakpoint at the visitor-call site in disassembled `visitMarkers` to read
  which pre-visitor check (type/sheet-specific/first-time) fires for the lib marker. The five extra
  local wire endpoints are the same iteration-owner class (upstream omission at
  `ConnectedItems(sheet)`/`m_items` still not directly observed). Do not suppress by UUID; matching this requires reproducing native
  R-tree rects/order (see the `tstamps` blocker above).
  RESOLVED 2026-12-13: the precise branch is the `CompareMarkers` equivalence
  itself. `VECTOR2<int>::operator<` compares squared length, and the dangling
  wire endpoint (1955800,1943100) and the symbol position (381000,2730500)
  have exactly equal squared lengths (7600791250000); the lib marker is
  equivalent to the already-inserted dangling marker in `orderedMarkers`
  (`std::set` discards it) and likewise the pin marker at the symbol position.
  It was never compared against the pin marker because both were already
  blocked by the dangling entry (LLDB `CompareMarkers` call-pair capture).
  Moving the wire 0.01 mm breaks the tie. Ki2 now ports this:
  `apply_marker_equivalence_filter` in `src/erc.rs` groups diagnostics carrying
  marker position/identity (lib-symbol issues, dangling/floating wire markers,
  pin-not-connected, pin-to-pin conflicts/not-driven) per schematic path and
  drops later distinct-position squared-length (wrapping i32 dot) ties;
  insertion order uses (y,x,serialized) which matches the three measured
  bus_pci collision pairs (upstream insertion is post-ERC R-tree traversal
  order, not yet reproduced). Same-position duplicates stay (serialized
  comparison needs occurrence identity ki2 lacks; issue10926 reused-screen
  pin conflicts are per-occurrence). `cli_erc_bus_pci_standalone_matches_native_lib_issue_count`
  unignored and passing at 117. Full video: total now 1656 (native 1656);
  four of the five extra endpoints were equivalence drops (all absent
  natively). One swapped pair remains: at (302.26,217.17) native keeps the
  lib marker and drops its collision partner endpoint (337.82,156.21) in
  the full hierarchy (both absent standalone), while ki2's (y,x) order
  keeps the endpoint (1001 vs 1000) and drops the lib marker (369 vs 370).
  Resolving that pair needs upstream post-ERC traversal insertion order
  (Gate 1 class), not a different equivalence rule.
  Traversal-order attempt (2026-12-13): the upstream `RTree::Iterator`
  (`FindNextData`) is now ported in `screen_rtree.rs::overlapping_upstream`
  (validated against DFS overlap on a synthetic split tree;
  `upstream_iterator_matches_dfs_overlap_on_split_tree`) with
  `ScreenItemIndex::traversal_with_inserts` for marker inserts (rect
  `[55,pos]..[55,pos+19500]`, the exact `GetBoundingBoxMarker` box).
  Driving the equivalence filter from ki2's simulated traversal on
  standalone bus_pci places the #FLG076 lib marker at rank 103 and its
  dangling-endpoint partner at rank 302 — opposite to the native LLDB
  capture (dangling compared first) — so the filter would keep the lib
  marker and drop the endpoint (118 vs 117). The simulated tree diverges
  from upstream's post-ERC tree: ki2 inserts only position-carrying
  diagnostics (44+ upstream markers on this screen — isolated-pin-label,
  footprint-link, multiple-net-names — carry no position locally and are
  absent from the simulation, affecting splits), in ki2 check order rather
  than upstream's per-subgraph `CONNECTION_GRAPH::RunERC` creation order
  followed by `TestPinToPin`/`TestLibSymbolIssues` sequence. The filter
  therefore keeps the (y,x,serialized) order; reproducing the pair needs
  full marker-position threading plus upstream creation-order tree
  insertion (Gate 1 class).
  Second traversal attempt (2026-12-13, after threading): marker positions
  now threaded through label-connectivity (label `at`/uuid), multiple-driver
  conflicts (secondary driver identity `at`), and footprint-link issues
  (symbol position, upstream `symbol->GetPosition()`), and the simulated
  traversal re-measured with inserts sorted into upstream RunErc phases
  (RunERC → TestPinToPin → TestLibSymbolIssues → TestFootprintLinkIssues).
  Ranks barely moved (lib 99, dangling partner 327; standalone would give
  118 vs 117), so the divergence is ki2's simulated tree *shape* for this
  screen (insertion/split history), not marker omission or creation order.
  Threading kept: standalone bus_pci footprint-link (20) and pin_not_driven
  (8) now match native exactly (previously +1 each); full video is 1655 vs
  native 1656 (lib 369, footprint 149, endpoints 1001 — the same swapped
  pair at (302.26,217.17) now also drops that symbol's footprint marker,
  whose position collides with the kept endpoint partner).
  Third attempt (2026-12-13, traversal adopted): with missing-unit markers
  threaded at the base reference occurrence (sheet ordinal + R-tree
  traversal rank, upstream `refList.GetItem(0)`) and lib-mismatch markers
  threaded at symbol positions, the equivalence filter now drives its
  insertion order from simulated post-ERC traversal (phase-ordered
  inserts). Results: full video **exact** (1656 total; lib 370, footprint
  150, endpoints 1000, label-dangling 134, multiple-net-names 2 — the
  swapped pair is fixed); `test_multiunit_reannotate` base **exact**
  (45=45, all categories — the U2C pin-8 suppression is the
  squared-length collision with U99B's lib-mismatch marker at
  (1295400,1193800), bisected by fixture-deletion probes);
  `test_multiunit_reannotate_5` improves to 57 vs 56 (only
  different_unit_net +1 remains). Standalone bus_pci as root diverges
  _5 residual root cause (2026-12-13): `TestMultUnitPinConflicts`
  markers are now threaded (trigger-pin position/uuid) with their own
  RunErc phase. The remaining pin-8 marker sits at the *other* copy's
  pin (db06 `(1549400,1117600)`) because ki2's subgraph order assigns
  the plain net name to the first-in-file copy while upstream assigns
  it to the traversal-first copy (db06) — invisible in netlists (both
  copies are `(U2,8)` nodes) but it moves the marker off the colliding
  position `(1549400,838200)`. Netcode-order iteration was measured
  and rejected: it reverses the synthetic-fixture message order that
  matches native (`NET_B and NET_A`, verified with kicad-cli), because
  upstream encounter order is the unordered_map hash order. Fixing
  this needs Gate-1 subgraph processing order (R-tree traversal).
  Adapter-order measurement (2026-12-13): _5's root sheet goes through
  the cache adapter rename loop (downstream loop never sees the V+
  subgraphs); merged order for the three V+ subgraphs is screen items
  6, 7, 11. Copy assignment actually matches upstream (db06 plain,
  3f20 `_1` — the rename loop suffixes the first-processed subgraph
  when the name class is non-unique, and ki2's adapter does the same);
  the remaining divergence is purely `TestMultUnitPinConflicts`
  encounter order: upstream iterates the libc++ `unordered_map`
  m_nets (wxString hash ^ netcode*19937, incremental prime-bucket
  growth), ki2 iterates inventories in file order. Native encounter
  order always triggers on the `_1` copy in _5 (7/7 pairs) and on
  NET_B in the synthetic fixture; offline policy search over
  djb2 variants × growth policies × within-bucket orders found no
  simulator satisfying all 8 constraints, so do not fit one blind.
  Next evidence: LLDB capture of DUN marker creation order on _5
  (SCH_MARKER ctor filtered to ERCE_DIFFERENT_UNIT_NET) to get ground
  truth m_nets iteration order for validating a simulator.
  Captured (2026-12-13, re-signed kicad-cli under LLDB, SCH_MARKER ctor
  breakpoint filtered by caller frame): DUN markers created in pin
  order 7, 6, 8, 4, 3, 2, 5, 1 at trigger positions (1371600,927100),
  (1219200,952500), (1549400,838200), (1549400,990600), (914400,901700),
  (914400,952500), (1219200,901700), (1066800,927100) — i.e. m_nets
  iteration triggers on _1 nets in code order 12, 20, 22, 24, 14, 16,
  18, 10, with each plain net encountered before its _1 pair.
  Simulator search against this oracle: wx hash is libc++
  std::hash<wstring> (CityHash64 over UTF-32LE bytes; wx/string.h
  forwards to it), key hash = that ^ netcode*19937. The modern libc++
  __do_rehash/__node_insert_unique_perform scheme fails the synthetic
  pair; the classic bucket-begin scheme with CityHash satisfies all
  8 pair constraints + synthetic but not the trigger sequence, so
  insertion order into m_nets (m_driver_subgraphs order after
  processSubGraphs mutations) and/or exact growth mechanics remain
  unidentified. Do not land a fitted simulator without the
  m_driver_subgraphs insertion sequence from the same LLDB session.
  Insertion sequence captured (2026-12-13, LLDB __emplace_unique_key_args
  on the NET_MAP instantiation, key names decoded in-probe): two waves
  of 24 into m_net_code_to_subgraphs_map — wave 1 during
  processSubGraphs, then clear + wave 2 rebuild in
  buildConnectionGraph. Wave 2 order begins with the _1 nets (Pad1_1,
  Pad2_1, Pad3_1, Pad4_1, Pad8_1, then plains interleaved).
  Two-wave simulation (wave1 sequential codes, clear retaining bucket
  count, wave2 final codes): modern scheme 7/8 pairs with trigger
  order off by one net (Pad5_1 too early); classic scheme 8/8 pairs
  (prepend, grow-after) but trigger sequence still not exact. Exact
  libc++ version mechanics in the shipped binary remain
  unidentified; do not land a fitted simulator.
  Final order captured directly (LLDB walk of the m_nets list at
  TestMultUnitPinConflicts entry, ERC_TESTER+224, bucket_count=47):
  Pad8(U2C), U2A-Pad2, U2-Pad7, U2C-Pad4, U2B-Pad6, U2B-Pad5,
  U1-Pad7, U1B-Pad6, U1B-Pad5, U2A-Pad3, U2-Pad7_1, U2B-Pad6_1,
  U1A-Pad3, U1A-Pad2, U1C-Pad8, U1C-Pad4, U2C-Pad8_1, U2-Pad1,
  U2C-Pad4_1, U2A-Pad3_1, U2A-Pad2_1, U2B-Pad5_1, U1-Pad1, U2-Pad1_1.
  Against this oracle: modern scheme 5/24 exact positions (7/8
  pairs), hybrid classic-insert/modern-growth 2/24 (8/8 pairs),
  classic 0/24. wx hash verified exact vs system
  std::hash<wstring>. Remaining unknown is the shipped
  __node_insert_unique_perform/__do_rehash inlined in
  __emplace_unique_key_args — disassemble that tail to pin it.
  Disassembly (2026-12-14, LLDB disassemble of the NET_MAP
  __emplace_unique_key_args instantiation in the re-signed binary):
  the inlined perform matches main-branch semantics (empty bucket ->
  insert after sentinel at list head with bucket-next fixup; non-empty
  -> insert after bucket_list[chash] predecessor), growth target
  max(2bc+!pow2, size+1) rounded via __next_prime (>=), final bc=47
  confirmed. wxString is 40 bytes in this build (netcode at key+40,
  node key at +0x10). Despite this, the two-wave modern simulation
  still differs by local swaps (e.g. U2A-+-Pad3 plain: empty bucket 35
  inserted 22nd in wave 2, simulation puts it at position 1, truth
  at 9), so some wave-1/wave-2 state interaction (bucket_list
  retention through clear, or wave-1 do_rehash leftovers) remains
  unidentified. Do not land a fitted simulator.
  RESOLVED (2026-12-14): the wave-2 key netcodes at insertion time are
  sequential (1..N in m_driver_subgraphs order), not final XML codes
  (LLDB bucket dump at first wave-2 insert: Pad1_1 lands in bucket 42
  = code 1). With sequential codes the modern-scheme simulator
  reproduces the captured final order **exactly (24/24)**. Ported to
  `erc.rs::simulated_net_map_order` (CityHash64 + modern
  __hash_table mechanics, two-pass with clear retaining bucket
  count) and used for `TestMultUnitPinConflicts` encounter order.
  `test_multiunit_reannotate_5` now matches native exactly (56=56,
  pin-8 marker dropped by equivalence at the colliding position);
  regression `simulated_net_map_order_matches_captured_libcxx_order`.
  Full video and reannotate base remain exact; standalone root-mode
  divergence unchanged.
  Final linked-list order captured at TestMultUnitPinConflicts entry
  (LLDB walk of m_nets, ERC_TESTER+224, bucket_count=47, size=24):
  Pad8(U2C plain), U2A-Pad2, U2-Pad7, U2C-Pad4, U2B-Pad6, U2B-Pad5,
  U1-Pad7, U1B-Pad6, U1B-Pad5, U2A-Pad3, U2-Pad7_1, U2B-Pad6_1,
  U1A-Pad3, U1A-Pad2, U1C-Pad8, U1C-Pad4, U2C-Pad8_1, U2-Pad1,
  U2C-Pad4_1, U2A-Pad3_1, U2A-Pad2_1, U2B-Pad5_1, U1-Pad1, U2-Pad1_1.
  Modern-scheme simulation matches 5/24 positions exactly (7/8
  pairs); a first-node bucket_list variant matches 6/24. The shipped
  insert/rehash detail (likely the __node_insert_unique_perform
  empty-bucket fixup or __do_rehash splice order in the exact Apple
  libc++ version) remains unidentified — do not land a fitted
  simulator. wx hash verified exact against system libc++
  std::hash<wstring> (CityHash64 over UTF-32LE).
  (lib 118 vs native 117, endpoints 186 vs 187, footprint 21 vs 20):
  root relink pass count (3 vs 4) was experimentally ruled out, so the
  root-mode simulated tree shape still differs from upstream's.
  Further ruled out (2026-12-14): applied-values final pass (skipping
  it for root screens changes nothing) and is_root_screen flagging
  (confirmed true standalone). Ki2's populated diagnostic set for
  bus_pci legitimately differs by mode (361 standalone vs 330 in
  full hierarchy: isolated-pin labels connect via parent sheet pins
  in full mode), so both trees are correct-by-construction per mode
  yet traversal order of the FLG076 pair still flips only in root
  mode — residual simulated-tree shape divergence on this large
  screen (Gate 1 class; native rect capture for bus_pci would be
  needed to localize the differing split).
  RESOLVED for standalone (2026-12-14): native rect capture diffed
  against ki2's projection localized two bugs: junction default
  diameter was 914400 IU (100x; fixed to the 36mil settings default
  9144) and hier-label bounds differed by 1 IU on 12 labels (fixed by
  integer GetBodyBoundingBox arithmetic). Standalone now matches
  native on lib (117) and endpoints (187); footprint remains 21 vs
  native 20 — the extra marker is the (302.26,217.17) symbol's
  footprint marker, the same-rect twin of its lib marker: ki2 keeps
  both twins (lib traverses at filter ordinal ~310, footprint ~311)
  and drops endpoint (3378200,1562100) at ~323 instead. Native
  standalone winners by equivalence class: endpoint (3378200,1562100)
  over W3 lib+footprint (len²=13852391650000), and lib #GND087
  (546100,647700) over endpoint (342900,774700)
  (len²=717740500000) — ki2 standalone keeps the endpoint there.
  Root-wave/insertion variants measured 2026-12-14 (all filter-only):
  symbols+lines wave (lib 118/endpoints 186, base breaks),
  all-items root wave (lib 119/endpoints 185), lib/footprint
  insertion in symbol-traversal order (118/186), reversed phase-0
  insertion (breaks full flip + _5/base), reversed phase≥3 insertion
  (118/186 standalone, full exact), root relink passes 3→4 (neutral).
  Footprint stays 21 under every variant: in native the endpoint
  traverses before both twins (same-leaf insertion order), in ki2
  the twins' leaf precedes the endpoint's — east-region leaf-split
  divergence in the simulated tree (Gate 1 class). R-tree mechanics
  audited vs upstream rtree.h 2026-12-14: PickBranch tie-breaks,
  PickSeeds waste>=worst, ChoosePartition diff>biggestDiff with
  count tie-break, DisconnectBranch swap-with-last, MAX/MIN 8/4 —
  all match ki2. Builder refupd extra pass (symbols+global
  labels+shapes after applied pass) measured: ERC counts neutral
  everywhere (footprint still 21) but breaks _5 corpus kicadsexpr
  byte-identity — rejected. Remaining divergence is insert-sequence
  history (marker creation order / load waves), Gate 1. Clean
  native creation-sequence capture 2026-12-14 (rect_run2.log):
  symlinking the real footprints+template dirs into the LLDB
  kdbg app copy removes the fp-library artifact (footprint 20,
  390 markers created vs ki2 361 generated). Native-only inserts:
  31, mostly erc-wire-dangling stubs (e.g. (3060700,1562100),
  (3022600,1866900)), hier-label pin_not_connected anchors
  (2743200/2832100/2895600 series) and U11 pin markers — ki2
  generates none of the wire-dangling set: its live graph (170
  subgraphs standalone) has zero driver-less wire subgraphs
  (all 12 label-less wire subgraphs carry PowerPin/Pin chosen
  drivers), so floating stubs are merged into driven subgraphs
  upstream keeps separate (Gate 1/2 connectivity). Those missing
  inserts also shift east-region splits. Future LLDB captures
  must symlink SharedSupport/footprints+template first. Stub
  trace (2026-12-14): the (306.07,156.21) wire_dangling subgraph
  is the south+east segments meeting at a junction item; ki2's
  netlist joins the whole network (west segment too) into driven
  net Net-(U11-MODE_16/32) via W1 pin2 (306.07,158.75) and R5
  pin1 (311.15,156.21), both symbols placed at 90 degrees.
  Upstream source audit: ercCheckFloatingWires fires iff
  m_driver null after ResolveDrivers; pin drivers require
  SCH_CONNECTION::IsDriver (power pin or symbol IsAnnotated for
  the sheet path — instance-based, reference not ending '?');
  ki2's cache builder implements the same annotated gate from
  field reference text. Why upstream keeps south+east separate
  and driver-less (pin transform at 90 degrees, instance
  annotation state synthesized at load, or junction point
  grouping in updateItemConnectivity) is unresolved — needs
  LLDB inspection of the subgraph at ercCheckFloatingWires.
  RESOLVED mechanism (2026-12-14): LLDB at ercCheckFloatingWires
  shows 25/170 upstream subgraphs driver-less (m_drivers empty,
  m_driver null) standalone. Root cause: SCH_CONNECTION::IsDriver
  admits regular pins only when power pins or the symbol has an
  instance for the subgraph sheet path (IsAnnotated);
  bus_pci.kicad_sch has no instances section and standalone CLI
  load creates none (root legacy instances apply only in full
  hierarchy via UpdateSymbolInstanceData from video.kicad_sch),
  so passive-pin subgraphs are driver-less upstream. Ported: DSU
  adapter Pin driver creation now gates on instance annotation
  for the sheet path (collect_reduced_strong_drivers), and
  floating-wire detection drops its base_pins exclusion (upstream
  fires on driver-null regardless of pins). Result standalone:
  wire_dangling 8 generated, footprint-link 20 exact; remaining
  diffs are the #GND087 len2 pair — RESOLVED 2026-12-14 by
  inserting phase-3/4 markers in symbol traversal order
  (upstream TestLibSymbolIssues appends in OfType symbol order;
  standalone lib 117/endpoints 187 now exact) — and
  pin_not_connected anchoring (23 vs 19; after
  threading RootHierLabel marker positions 2026-12-14: 21, with
  collateral isolated_pin_label 21/pin_not_driven 9; after
  creation-rank phase-0 insertion (buildItemSubGraphs encounter
  order from cache item_order) 2026-12-14: isolated 22 and
  pin_not_driven 8 exact, pin_not_connected 22 — native itself
  varies 18..21 across runs for this category (HSINS capture run
  reported 21 with PTWR present), so remaining diffs are within
  upstream pointer-order variance). BST search-path insertion measured
  2026-12-14: count-identical to linear scan on all fixtures —
  reverted. LLDB HSINS capture shows PTBE-[0..3] root pnc marker
  IS created upstream (22 hier-label markers; SYSRST- missing in
  that run) but dropped at visitMarkers; rect_run2 absence was
  run-to-run variance. Native standalone pnc is itself
  nondeterministic: SYSRST- flips between runs (18 vs 19 total;
  lib/endpoints stable at 117/187) via pointer-ordered
  subgraph/set iteration feeding marker Append order and screen
  R-tree splits. Exact composition for these len2 classes is not
  deterministically reproducible upstream. Standalone
  XML exporter net count resolved 2026-12-14:
  reduced/live is_net_map_driver now mirrors upstream
  updateDirtySubgraphs directly (drivers list non-empty =
  m_driver exists; the reference-text proxy was dropped) —
  standalone XML is now membership-identical to native (141
  nets); synthetic netlist/ERC fixtures gained instances sections
  (modern files carry them; verified native also omits the net
  for an instance-less fixture). Cache-builder annotated change was
  reverted at the time: it dropped NC-pin singleton subgraphs
  from pin inventories (reduced_project_no_connect_pin_owner
  test). Re-landed 2026-12-14 with the fix: NC-pin singleton
  components now receive a unique placeholder net name in the
  resolver closure so the normal collect path builds their
  subgraph + base pins (upstream buildItemSubGraphs keeps them;
  net-map export still excludes them via driver eligibility).
  All fixtures/corpus unchanged.
  The same rect fixes flip the
  full-video pair the other way (lib 369, endpoints 1001): with
  rects now verified exact vs native (initial 888/888, linked
  multiset equal in both modes), the remaining full-mode divergence
  is marker insertion order: ki2 now generates the same created
  counts per category as native in full mode (endpoints 1005, lib
  371, footprint 189 per-occurrence with same-position equivalence
  dedup for non-sheet-specific duplicates, labels 134, multiple 2).
  Phase-0 inserts sort by upstream check order within the subgraph
  (rank threading by subgraph was measured and reverted 2026-12-14:
  inverted-rank ordering broke reannotate_5 to 58 with no full-mode
  benefit, ascending broke standalone composition; round-robin by
  generation also measured no flip). Remaining cause is likely the
  ERC-time reinsert wave (resolved pens/rects at second
  build) not modeled in ki2's load-time tree simulation.
  Gate 1 class. Native bus_pci insert sequence in full mode also
  shows an UpdateAllScreenReferences remove/reinsert wave (119
  symbols) after the load relink waves; ki2's applied pass
  approximates it. Non-root pass count 3 vs 4 measured irrelevant
  to the flip (full stays 369, tstamps pass either way).
  ERC-time reinsert wave experiments (2026-12-14): symbols-only wave
  is neutral everywhere (full still 369, standalone exact, corpus
  tstamps pass). All-items wave (root gated to symbols-only) flips
  full to exact (370/1000) but breaks corpus kicadsexpr byte-identity
  on complex_hierarchy_shared and test_multiunit_reannotate_5
  (tstamps order changes) — rejected in that shared-builder form.
  RESOLVED (2026-12-14): the same wave applied only to the cloned
  tree inside the equivalence filter's traversal simulation
  (ScreenItemIndex::traversal_with_inserts_after_erc_wave: root
  screens symbols-only, child screens all items, current rects, in
  traversal order) flips full to exact (lib 370/endpoints 1000)
  with standalone/reannotate/multinetclasses unchanged and corpus
  kicadsexpr byte-identity intact (load-time tree untouched).
  Flipped pair identified by native-vs-ki2 diff: lib marker
  #GND087 at (546100,647700) vs endpoint at (342900,774700), equal
  len²=717740500000. Also fixed in the same unit: filter len2 now
  i64 (upstream VECTOR2<int> extended_type is int64_t; i32 wrap was
  count-neutral on all fixtures but source-wrong).
  Non-root-only refupd wave (symbols+global labels+shapes after
  groups) also measured neutral for the flip (full stays 369,
  everything else exact) — reverted. Ascending deduped-handle rank
  (no inversion) also measured: _5/base/multinetclasses exact but
  standalone composition breaks (isolated 21, pin_not_driven 9) and
  full stays flipped — no rank basis derived from ki2's handle walk
  satisfies all fixtures; true fix is Gate-1 subgraph creation
  order in graph construction itself. Creation-rank experiment
  (2026-12-14): ranks recomputed as min ConnectedItems cache
  item_order position over each subgraph's source items (true
  buildItemSubGraphs encounter order) — standalone lib drops to 116
  (wrong drop), full still flipped, _5/base/multinetclasses exact.
  Reverted; phase-only ordering remains best measured state.
  Parser-order rank experiment (2026-12-14): ranks = min
  source_items screen index per live subgraph, both directions —
  ascending breaks _5 (58) and standalone composition (isolated 21,
  pin_not_driven 9); inverted reproduces current HEAD exactly
  (ki2 handle walk is already reverse parser order). Full stays
  flipped in both. Also: the rect3_full LLDB capture's footprint
  phase is non-authoritative (libraries unloaded under LLDB:
  189 missing-library markers vs native final 150; ki2 generation
  matches native in both modes — full generated 150 final 150,
  standalone generated 21 with the extra being the filter-drop
  twin documented above, not a generation gap).
  Measured eliminations for the full-mode flip
  (2026-12-14): reverse-Vec insertion order flips full to exact but
  breaks _5/standalone composition (coincidence, rejected);
  relink pass order via upstream iterator instead of DFS filtered
  walk changes nothing (standalone stays exact, tstamps pass).
  Remaining identified cause at the time: upstream's final tree at
  ERC time has been through the second buildConnectionGraph (ERC
  recalc) remove/reinsert wave with resolved pens, which ki2's
  load-time simulation did not model (now modeled filter-side, see
  RESOLVED above). Native bus_pci creation order captured
  in full mode (LLDB by-tree filter): 342 markers created
  (endpoints 188, lib 119, footprint 33, multiple-drivers 2 —
  ki2 now matches every category count), beginning with the two
  multiple-net-names markers then dangling endpoints in subgraph
  creation order; ki2's simulated insert sequence diverges from
  the first marker (inverted-rank endpoints first), so creation
  order within the RunERC phase (true m_subgraphs order) remains
  the unidentified detail. Creation-rank experiment (2026-12-14):
  ranking phase-0 markers by position in ki2's live_subgraphs vec
  (ascending, no inversion) breaks standalone composition
  (isolated 21, pin_not_driven 9) while full stays flipped, so
  ki2's live vec order is itself reverse-creation and the inverted
  deduped-handle rank (current) remains the best approximation;
  reverted. Junction/wire/bus-entry
  pen resolution now mirrors upstream project netclass widths
  (unset -> -1 propagated through BOX2I inflate semantics; 2-point
  polylines use default line width via LAYER_NOTES conversion).
  `cli_erc_bus_pci_standalone_matches_native_lib_issue_count`
  restored asserting 117.
  Continue investigating
  unconnected endpoints at marker/item identity level before adding suppression. A fresh KiCad
  10.0.0 JSON report groups all endpoint markers under the root sheet, so its reported sheet path
  cannot identify the source sheet; compare wire item geometry across the hierarchy instead. Source
  tracing shows that KiCad recalculates dangling flags by scanning all screen items and their
  children, and `SCH_LINE::UpdateDanglingState()` clears an endpoint only for a compatible item at
  that exact position. The five candidate wire records are serialized as wire-layer lines and pass
  the source-level `IsConnectable()` condition. That does not prove that `ConnectedItems(sheet)`
  places each one in `CONNECTION_GRAPH::m_items`, or that `buildItemSubGraphs()` retains it in the
  subgraph checked by ERC; keep omission at either owner stage as a live hypothesis until the direct
  comparison exists. The reduced local check instead infers dangling state from graph-owned point
  owners. A coordinate scan against embedded symbol pins found exact pin matches at one end of each wire:
  `(55.88,77.47)` on `BUSPCI-5V`, `(355.6,156.21)` on `RR8`, and `(71.12,199.39)`,
  `(287.02,30.48)`, `(256.54,99.06)` on `SIM4X32`. Their other ends have no serialized point
  owner, crossing wire, or junction.
  Three of those other ends have labels 1.27 mm away along the wire, which does not match KiCad's
  exact endpoint pass. The five local-only geometries are `bus_pci.kicad_sch`
  `(34.29,77.47)-(55.88,77.47)` and
  `(337.82,156.21)-(355.6,156.21)`, plus `rams.kicad_sch` `(71.12,199.39)-(60.96,199.39)`,
  `(287.02,30.48)-(276.86,30.48)`, and `(256.54,99.06)-(271.78,99.06)`. These were rechecked
  against KiCad JSON item positions and lengths after accounting for the report's 0.01-mm numeric
  scale (`pos × 100`, description length × 100); neighboring wires with the same orientation and
  length produce markers at their source starts, while the five listed candidates do not. This
  confirms the count mismatch, but the missing owner item for each endpoint is still unresolved.
  A fresh CLI rerun on the current worktree still reports 1,656 native versus 1,662 local total
  violations, including 1,000 versus 1,005 unconnected-wire endpoints. Next compare those exact
  wire identities at `ConnectedItems(sheet)`, `m_items`, and cached dangling state before changing
  the endpoint rule; output-marker totals alone cannot distinguish a construction omission from a
  dangling-state mismatch.
  The live endpoint check previously counted the wire item being evaluated as its own owner,
  unlike KiCad `SCH_LINE::UpdateDanglingState()`, which skips the current item before checking
  endpoint types. The live scan now receives the wire-item handle and excludes that exact owner.
  The focused live T-junction and same-name neighboring-wire unit tests pass; the full video ERC
  rerun remains at 1,662 local violations, so this self-owner correction does not resolve the five
  corpus differences. `SCH_BUS_WIRE_ENTRY::UpdateDanglingState()` is now separately source-mapped
  as its two-end wire/bus state machine: wire-wire and bus-bus contacts connect only the first
  matching end, while a wire on one end and bus on the other connect both. Focused local regressions
  pass, and a native KiCad CLI schematic containing both the wire-at-entry case and two-wire case
  reports the same two bus-entry endpoint findings as ki2. This does not account for the five video
  ordinary-wire endpoints; keep their missing `ConnectedItems(sheet)` / subgraph owner unresolved.
  The pin-to-pin marker ranking now compares full reduced sheet-occurrence UUID paths, matching the
  `SCH_SHEET_PATH::Cmp()` boundary before measuring distance. The cross-sheet tie behavior also
  matches the upstream loop: cross-sheet conflicts replace earlier cross-sheet candidates until a
  same-sheet candidate exists, while same-sheet equal-distance ties keep the earlier candidate.
  Focused regressions cover reused-screen occurrences, differing schematic paths, distance priority,
  and tie ordering. This closes the reduced ranking branch only; live sheet/pin ownership, full ERC
  settings, and marker attachment remain partial. KiCad's source contains a
  `SM_VIOLATION_COUNT` branch, but a repository-wide check found that current `ERC_SETTINGS`
  initializes only `SM_HEURISTICS` and has no setter or persistence path for the alternate metric.
  Treat this as a dormant upstream branch to watch, not a current user-configurable mismatch; reopen
  it if KiCad adds an assignment or settings input.
- [x] Format the `kicadsexpr`/`kicad` netlist through ported `XNODE::Format` and
  `KICAD_FORMAT::Prettify` (`src/kicad_format.rs`).
- [x] Add the compatibility-lane `ki2 python-bom` command (`JobExportPythonBom` slice: full XML
  netlist export with `GNL_OPT_BOM` component and pin-node filtering). Parsed components and
  nets match upstream `kicad-cli sch export python-bom` on `bus_connection`, `video`, and
  synthetic excluded-symbol fixtures (including stacked-pin nodes). This marks the command as
  landed, not full pin-node parity: upstream filters each owning pin/sheet occurrence during
  subgraph traversal before stacked-pin expansion, while the local exporter decides exclusion
  by each expanded node's owning base pin (sheet occurrence + symbol identity) before
  dedup/emission — same outcome and ordering relative to the remaining exporter steps, but
  the reduced net map has already flattened stacked pins (see `PARITY_INDEX.md`).
- [x] Add the compatibility-lane `ki2 bom` command (`JobExportBom` default-preset slice in
  `src/bom.rs`, built on the hierarchy/occurrence field owners): default CSV, `--group-by`,
  `--exclude-dnp`, generated/attribute fields, wildcard and `__`-hidden fields, format
  presets/delimiters, and ref-range shorthand all match `kicad-cli sch export bom` byte-for-byte
  on the `video` and `bus_connection` fixtures (default, grouped, TSV/Semicolons, filter,
  sort-by-reference). Schematic-settings presets (`bom_presets`/`bom_fmt_presets`) and template
  field names (`drawing.field_names`) are loaded from the project file and match upstream.
  Remaining BOM divergences: built-in `--preset` names render empty output locally to match
  upstream 10.0.0's dangling-pointer lookup in `JobExportBom`; global app-settings template
  field names now merge in the settings loader (project precedence, unconditional PARAM_LAMBDA
  tail; verified byte-identical wildcard BOMs with/without `KICAD_CONFIG_HOME` globals and with
  project-overridden names); `--sort-field Value` diverges only inside
  `ValueStringCompare` equivalence classes
  (`22uF`/`22uH`, both 22e-6 after `ApplyModifier`): upstream `cmp()` falls back to first-reference
  order only on exact string equality, so modifier-equivalent rows are ordered solely by
  implementation-defined `std::sort` instability over data-model rows built in
  `SCH_SHEET_PATH::GetSymbols` EE_RTREE traversal order, while the local sort is stable over
  loader occurrence order (video: only the six 22u rows differ, re-verified 2026-12-13).
  Unblock: native EE_RTREE row order (Gate 1 class) plus the KiCad build's libc++ `std::sort`
  variant — do not emulate either blind; `--sort-asc` is a bare boolean flag upstream
  (`--sort-asc=false` crashes with `bad_any_cast`, reproduced as exit 255).
- [x] Fill the export-tree content KiCad emits on `bus_entries` (shared by XML and
  S-expression): `Sheetname`/`Sheetfile` component properties, `libsource` description,
  unit names (`A` not `R_1_1`), the `libraries` section, net class `Default`, and net
  `code` numbering (including implicit bus-member records and unannotated pin nets).
- [x] Preserve implicit bus-member subgraphs in the reduced net map with upstream
  `CONNECTION_SUBGRAPH::GetNetName()` empty names, so they consume net codes exactly like
  `generateBusAliasMembers()` and no longer shift later nets.
- [ ] Resolve remaining strict netlist parity gaps. Latest full comparison (2026-12-13, after
  the screen-rectangle unit was restored and finished): 31/31 projects match KiCad XML
  net names and pin membership, and 31/31 full `kicadsexpr` files are byte-identical.
  The last diff (`complex_hierarchy_shared` 1371/136d `tstamps` swap) closed with the
  per-type EE_RTREE rectangle fixes (no-connect/sheet pen widths, project text-offset
  ratio, hier-label spin derivation) and the extra linked relink pass for non-root
  screens; see the resolved Blockers entry. The rectangle end-corner fix also supersedes
  the earlier "extra 2426 IU native field height" characterization in the Resume
  section: the missing edge was the library rectangle end corner, not text height.
  `video` now matches byte-for-byte (34,327 lines), including net-code ordering. The six escaped
  slash mismatches were caused by decoding net names in the XML text adapter shared with the
  S-expression formatter, plus unescaped slash characters in generated pin-default names. XML
  still decodes those names; S-expression output now preserves KiCad's `{slash}` representation.
  After the rectangle end-corner fix, the only remaining full-format diff was the
  `tstamps` ordering in `complex_hierarchy_shared` (4 lines), since closed by the
  finished screen-rectangle unit (see Blockers).
  A full differential rerun on 2026-12-13 after the bus-entry `GetBus()` tolerance fix confirms
  XML net names and pin membership at 31/31 and `kicadsexpr` at 29/31; the focused residual diffs
  remain 8 lines and 6 lines respectively, with no new project mismatch.
  A fresh full run also caught root-sheet ordering drift that the earlier note missed: legacy
  child paths with page numbers sorted ahead of the synthetic empty-path root, which reordered
  design sheets and components. The exporter now puts the root occurrence first and preserves
  loaded page order for child occurrences across the design, component, class, and group walks,
  matching `NETLIST_EXPORTER_XML::makeDesignHeader()`'s hierarchy traversal. The focused QA
  regression passes; a full rerun restores byte identity for `complex_hierarchy`,
  `test_global_promotion_2`, and `video`. XML remains 31/31 and S-expression output 29/31, with
  only the two duplicate-unit timestamp groups still differing.
  KiCad collects duplicate symbol units from `SCH_SCREEN::Items().OfType(SCH_SYMBOL_T)` and
  retains that R-tree traversal order in `extra_units`; local export originally retained parser item
  order. `SCH_SCREEN::UpdateLocalLibSymbolLinks()` also reads symbols in the initial R-tree order,
  removes them one by one, and reinserts them after relinking. The Rust exporter now ports the
  three-dimensional R-tree insertion, split, removal, and traversal behavior, projects screen-item
  bounds from parsed geometry, and uses that walk to order duplicate units. The exercised default
  stroke-font metrics and per-item R-tree pen-width inflation are projected; symbol-field and label
  bounds also follow their upstream bounding-box paths more closely. The focused U1/U99 QA
  regression passes, and full comparison improved from 26/31 to 29/31 byte-identical files; the
  formerly divergent `test_multiunit_reannotate`, `_4`, and `_same_value` now match. The projected
  screen-item bounds still differ from KiCad's exact item bounding boxes. On 2026-12-12, the initial
  index was corrected to use KiCad's 400 mil dummy symbol body before library linking, then remove
  each symbol with that original box and reinsert its linked geometry. This reduced the
  `complex_hierarchy_shared` difference from three duplicate groups (24 changed lines) to one
  duplicate group (16 changed lines, repeated at two occurrences). The R-tree delete path also now
  follows KiCad's prepend-ordered orphan reinsertion and root-collapse timing, and coordinates use
  full KiCad internal-unit precision. Full `kicadsexpr` comparison remains 29/31; the remaining
  mismatches are that single group in `complex_hierarchy_shared` and the U2 group in
  `test_multiunit_reannotate_5`. Next, refine the linked-symbol bounds for those fixtures, especially
  Diagnostic update: for `test_multiunit_reannotate_5`, the captured 15-item Rust rectangles replay
  to the same initial walk and every remove/reinsert stage in KiCad's C++ RTree as in Rust. This
  rules out the local RTree algorithm for that capture; the remaining comparison is against the
  actual KiCad item rectangles. `KI2_DUMP_SCREEN_RTREE=1` temporarily emits Rust rectangles and
  stage walks. Remove that instrumentation after capturing comparable upstream rectangles.
  2026-12-13 update: the CLI load path runs `UpdateLocalLibSymbolLinks()` twice (parser
  `ParseSchematic()` end, then `EESCHEMA_HELPERS::LoadSchematic()`), and the projection now
  replays both passes. Replaying the captured rectangles through KiCad's C++ RTree with two
  passes still leaves the U2 encounter order wrong (`cf05` before `e6c8`), so the remaining
  divergence is in the projected rectangles themselves (most likely placed-field text boxes for
  the LM2903 units), not the pass count or tree algorithm. Unblock path: capture native
  `SCH_SYMBOL::GetBoundingBox()` rectangles for this fixture from a KiCad QA harness (same
  native-artifact blocker as Gate 1) and diff them against the projection; do not tune by UUID.
  the two-pin Unit 3 body and placed-field text boxes in `test_multiunit_reannotate_5`, then rerun
  the full 31-project comparison. On 2026-12-12, after removing the temporary bounds dump test,
  `multiunit_tstamps_match_kicad_order` passed and focused full-format comparisons reproduced exactly
  four changed lines in `test_multiunit_reannotate_5` and the 16-line repeated-group diff in
  `complex_hierarchy_shared`. The dump showed that the affected symbols mix explicit and
  instance-resolved `LM2903` values and have both default and explicit field effects. Do not patch
  ordering by fixture or UUID: compare KiCad's actual `SCH_FIELD::GetBoundingBox()` and linked symbol
  rectangles against the projection first, then adjust the general bounds model and rerun both
  fixtures. Follow-up source checks aligned text centering to `EDA_TEXT::GetTextBox` integer
  division, added the one-IU border from `PIN_LAYOUT_CACHE::GetPinBoundingBox`, and corrected sheet
  boxes to include the default border pen while excluding sheet pins (which `SCH_SHEET::GetBoundingBox`
  does not merge). These source-based adjustments built successfully, but the focused comparisons
  kept the exact same diffs. The loader also retains each symbol field's file value before applying
  a sheet-path instance value, and the R-tree projection uses that file value: KiCad constructs the
  screen R-tree before resolving path-specific display text. Later source checks corrected the
  positive-angle convention for `SCH_FIELD::GetBoundingBox`, the schematic default junction
  diameter (36 mil), and the integer no-connect radius `(pen + size) / 2`; the screen is attached to
  `SCHEMATIC` while parsing, so its default pen settings apply. After all of these edits, the
  focused multi-unit timestamp test passes, XML net names and pin membership match on 31/31
  projects, and full `kicadsexpr` remains 29/31 with the same two timestamp-order diffs. The remaining
  challenge is therefore an interaction among R-tree insertion bounds/order in these two projects,
  rather than these individual text, pin, sheet, or instance-value details.

  A bounded source re-audit on 2026-12-13 compared `LIB_SYMBOL::GetBodyBoundingBox()`,
  `SCH_SYMBOL::doGetBoundingBox()`, `SCH_FIELD::GetBoundingBox()`, and
  `EDA_TEXT::GetTextBox()`. The local projection follows the body/unit/style/private-item filters,
  transforms and offsets the body, then merges visible fields using the two-corner field rotation.
  Remaining text differences are in the reduced metrics path: KiCad selects a font and measures
  shown/marked-up text with its effective pen and style flags, while the local projection uses a
  fixed stroke-glyph width table and does not model all font/markup states. The target duplicate
  units use plain field strings, so this general gap does not yet explain either ordering diff.
  A focused source case found that `EDA_TEXT::GetTextBox()` offsets centered and right-justified
  italic text by `KiROUND(fontSize.y * ITALIC_TILT)`; the local projection now matches that branch.
  The two full-format diffs are unchanged, so this correction does not explain their ordering. Do
  not repeat the high-level bounds walk; reopen only with comparable native per-item rectangles or
  another source case that distinguishes the candidate bounds, otherwise continue independent work.

  On 2026-12-12, free schematic text boxes were corrected to rotate by their stored angle using the
  two-corner `RotatePoint` path in `SCH_TEXT::GetBoundingBox()`. This source-based bounds correction
  builds and passes formatting checks, but the full `kicadsexpr` comparison remains 29/31 with the
  same two timestamp-order diffs. XML net names and pin membership still match 31/31 projects.

  A temporary C++ probe using KiCad's `RTree` header and the current Rust projection's exact
  per-item rectangles reproduces the Rust initial and linked symbol walks on
  `test_multiunit_reannotate_5`; this confirms the current discrepancy is in projected item
  bounds, not the R-tree walk for those rectangles. Source review also found that empty text has no
  glyph box before `FONT::StringBoundaryLimits()` pen inflation, so the projection no longer adds a
  synthetic 0.2 em width to blank fields. That correction builds, but leaves the same U2 ordering
  diff. Latest full comparisons remain XML 31/31 and `kicadsexpr` 29/31. Next compare the
  `SCH_SYMBOL::GetBoundingBox()` body and visible field bounds for the four U2 placements directly
  against their projected rectangles, then repeat for the shared-sheet resistor group.

  Follow-up source review found that `LIB_SYMBOL::GetBodyBoundingBox()` merges each graphic item's
  `GetBoundingBox()`. An audit on 2026-12-13 corrected an earlier source-reading error here:
  `SCH_SHAPE::GetBoundingBox()` delegates to `EDA_SHAPE::getBoundingBox()`, which inflates by
  `max(0, GetWidth()) / 2` in integer IU; `EE_RTREE::insert()` then separately adds the item's full
  pen width. The projection had omitted the first inflation for schematic shapes and library graphic
  shapes. Both paths now include the integer half-width before the R-tree inflation, with a 3-IU
  regression that checks truncation. The fresh QA rerun remains XML 31/31 and `kicadsexpr` 29/31;
  the same 8-line `complex_hierarchy_shared` and 6-line `test_multiunit_reannotate_5` timestamp-order
  differences remain. This correction does not change the separate arc-geometry approximation or
  resolve those diffs, confirming that this margin was not the deciding rectangle for either walk.
  The arc-box follow-up now ports `EDA_SHAPE::computeArcBBox()` and `SetArcGeometry()` for
  three-point schematic and library arcs, including integer `CalcArcCenter()`, midpoint-driven end
  swapping, swept cardinal extrema, filled-center inclusion, and the legacy library center/endpoints
  representation. Thirteen focused R-tree regressions and the full test suite pass. XML remains 31/31;
  `kicadsexpr` remains 29/31 with the same two timestamp-order groups, so this general geometry
  correction does not close either residual ordering difference. KiCad's pre-20230122
  `parseSymbolArc()` center adjustment for three-point library arcs ported 2026-12-15:
  for file versions <= 20230121 the parser now swaps >180deg arcs to their complement
  and recomputes exactly-180deg centers at 179.5deg (kimath chord-center port in
  `screen_rtree::legacy_library_arc_adjustment_mm`, gated in `parse_symbol_arc`);
  version 20230122+ parses unchanged. The fixture-
  enabled suite also exposed a page-token regression in
  `dynamic_power_fixture_child_local_power_value_uses_sheet_number_text`: symbol shown-text
  resolution passed only the current child path, so its parent sheet and serialized page were
  unavailable. It now receives the full loaded sheet-path list; the focused test returns
  `REF2/REF3/REF4`, and the complete fixture-enabled suite passes 1,121/1,121 tests. This fixes the
  shown-text resolver input ownership while leaving the broader live `SCH_SHEET_PATH` gap explicit.
  The linked symbol's `SCH_PIN` box path was checked through the end of
  `PIN_LAYOUT_CACHE::GetPinBoundingBox()`: the pin pen contributes zero, but KiCad still adds one IU
  of safety margin. That margin remains in the projection. Build and touched-file rustfmt checks
  pass; the full XML comparison remains 31/31, and full `kicadsexpr` remains 29/31. Next inspect
  per-field `GetTextBox()` dimensions and the relink/update sequence against the projection before
  changing R-tree ordering again.

  The schematic parser source showed a further screen-index distinction: `parseSchPolyLine()` turns
  every two-point polyline into `SCH_LINE`, while longer polylines remain `SCH_SHAPE`. The Rust
  projection now gives two-point polylines the line type, default line pen, and line bounding-box
  edge treatment. This changes the `test_multiunit_reannotate_5` local timestamp sequence (from
  four changed lines to six) but still does not match KiCad; `complex_hierarchy_shared` remains at
  the same 16-line diff. Full `kicadsexpr` remains 29/31, while XML name/pin comparison remains
  31/31. Keep this parser-derived conversion and continue tracing the exact item set and bounding
  boxes used by KiCad's `SCH_SCREEN` index. The one-IU pin margin was briefly removed after an
  incomplete source read, then restored after checking the full cache function; the current code
  retains KiCad's safety margin. All 95 ASCII advance widths in the Rust stroke-font table were
  compared against KiCad's `newstroke_font.cpp` entries; every width matches. Empty text now also
  omits the synthetic glyph height: KiCad's markup walker leaves an empty box and
  `StringBoundaryLimits()` adds only pen inflation. This correction builds and passes touched-file
  rustfmt checks, but the two focused ordering diffs remain unchanged. The full XML comparison is
  still 31/31 and full `kicadsexpr` is 29/31. The remaining text check should focus on the complete
  integer `EDA_TEXT::GetTextBox()` and `SCH_FIELD::GetBoundingBox()` transformation path, rather than
  glyph advance data.

  Latest full validation on 2026-12-12 rebuilt `ki2` and reran both corpus comparisons:
  XML net names/pin membership remain 31/31, and full `kicadsexpr` remains 29/31 with the same
  timestamp-only order differences in `complex_hierarchy_shared` and
  `test_multiunit_reannotate_5`. A source recheck of `RotatePoint` confirms its positive-angle
  mapping `(x, y) -> (y, -x)` matches the Rust property and symbol rotations, so that sign
  convention is ruled out as the remaining cause. The last bounds adjustments did not change
  either order. A further check of `FONT::StringBoundaryLimits()` and
  `STROKE_FONT::GetTextAsGlyphs()` confirms the box is built from the glyph cursor advances, then
  inflated by the text pen; it does not merge per-stroke glyph extents. The current width table and
  cursor calculation follow that path, so glyph overhang is also ruled out. Next compare KiCad's
  actual linked symbol and field rectangles with the Rust projected rectangles for the specific
  duplicate-unit groups; continue to avoid fixture-specific order overrides.

  The R-tree projection now also follows KiCad's object-lifecycle order for groups: it inserts
  parsed schematic items, relinks and reinserts symbols, then inserts groups as
  `resolveGroups()` does. This general correction builds and passes touched-file formatting, but
  focused comparisons of the two remaining fixtures are unchanged; neither fixture contains group
  objects, so this could not explain their ordering differences. Continue with the group-free
  screens' exact linked-symbol bodies and field boxes. A full rerun after this change confirms no
  corpus regression: XML remains 31/31 and `kicadsexpr` remains 29/31, with the same two timestamp
  ordering differences. The projection now also restores the loader-captured symbol unit and field
  set before deriving R-tree rectangles, so selected-occurrence or variant updates after parsing do
  not mutate the simulated load-time index. This builds and formats cleanly; the two focused orders
  and full-corpus totals are unchanged, as the remaining QA fixtures do not use those state changes
  to explain their mismatch.

  A source recheck of `parseSchField()` and `SCH_FIELD::GetBoundingBox()` found that serialized
  field positions are inverse-transformed into symbol-local coordinates on load, then the text box
  is transformed back with the symbol. The R-tree projection now follows that order for symbol
  fields. The project builds, but the full `kicadsexpr` corpus remains 29/31: the known shared-sheet
  timestamp diff changed from 16 to 24 lines, while `test_multiunit_reannotate_5` remains at six.
  This confirms the projection still disagrees with one or more exact boxes; retain the general
  source-derived transform and compare its integer local/world field corners and linked body bounds
  directly before further changes. Do not tune per fixture or UUID.

  Quarter-turn rotations now use exact axis swaps/sign changes instead of floating-point trigonometry,
  matching KiCad's integer `TRANSFORM` matrices for symbols and the 0/90-degree field angles in
  these fixtures. Focused comparisons remain unchanged (24 differing lines in
  `complex_hierarchy_shared`, six in `test_multiunit_reannotate_5`), so floating-point rotation
  noise is ruled out. Build and formatting pass. Continue by comparing the linked library body and
  field rectangle edges, including each intermediate integer rounding point.

  A temporary angle-sign change for library pins was based on stale geometry artifacts and a
  misread of KiCad's pin orientation. The current source shows that the parser flips pin Y
  coordinates, while `parseSymbolPin()` maps serialized 90/270 degrees to internal PIN_UP/PIN_DOWN.
  For Unit 3, the pin roots lie at y = +/-7.62 mm and both pin lines extend inward. The positive
  angle experiment instead projected endpoints 3.81 mm outward, as confirmed by a fresh Rust
  rectangle trace. That experiment is reverted; the projection retains the negated angle. The
  current linked U2 Unit 3 rectangle is x=154.939999..158.972250 mm, y=83.819999..99.060001 mm,
  including R-tree pen inflation. The focused comparisons after the revert reproduce the same six
  differing lines for `test_multiunit_reannotate_5` and 24 for `complex_hierarchy_shared`. The pin
  angle is therefore restored to the pre-experiment behavior and does not account for the order
  gaps. Continue comparing current field/body rectangles; treat the older `/private/tmp` rectangle
  dumps as exploratory approximations, not KiCad's authoritative boxes.

  A direct replay of the current projected screen rectangles through KiCad's `RTree` header exposed
  a split-order bug: partition membership was correct, but Rust appended branches in classification
  order while KiCad's `LoadNodes()` restores their original branch order. Rust now records each
  branch's partition and rebuilds the two split nodes in input order. For the shared child screen,
  Rust and the KiCad header now produce identical item traversal after every initial insertion and
  every symbol relink, using the same projected rectangles. This reduced the focused
  `complex_hierarchy_shared` full-format diff from 24 to 8 lines; the remaining difference is one
  resistor duplicate group, repeated in its two sheet occurrences. `test_multiunit_reannotate_5`
  remains at six lines, with its U2 duplicate group. Full comparison remains 29/31; XML net names
  and pin membership remain 31/31. `cargo fmt --check`, `cargo build --offline --locked --bin ki2`,
  and `git diff --check` pass. The R-tree walk is now ruled out for the shared child given these
  projected boxes; continue by comparing the linked symbol rectangles against KiCad's exact
  `GetBoundingBox()` results, especially the remaining resistor and U2 fields/bodies. Avoid
  fixture- or UUID-specific ordering overrides.

  A differential sweep replayed KiCad's upstream R-tree against the saved current shared-sheet
  rectangles. Perturbing any one edge of any initial or linked item rectangle by ±1, 2, 3, 4, 5,
  8, 10, 16, 32, 64, 100, or 1000 IU never produced the required resistor order; perturbing any
  pair of linked edges on the three affected resistors by up to 10 IU also did not. This makes a
  single-edge rounding fix unlikely and shifts the next check to aggregate symbol boxes, especially
  whether our projected library item set and integer union match `LIB_SYMBOL::GetBodyBoundingBox()`
  before `SCH_SYMBOL::doGetBoundingBox()` merges fields. The upstream `EE_RTREE::insert()` path
  applies `GetPenWidth()` to the completed box; `SCH_ITEM`'s default is zero and `SCH_SYMBOL` does
  not override it, so symbol-level pen inflation is not missing from the projection. A second sweep
  perturbed every pair of initial/linked edges across all 35 symbol rectangles by ±1 IU and still
  found no traversal matching the upstream timestamp order. Parser source also confirms schematic
  items are appended in file order before `UpdateLocalLibSymbolLinks()`, matching the projected
  insertion lifecycle. The next useful evidence must compare the exact upstream per-symbol boxes or
  item inventory against the projection; further arbitrary small-edge tuning is not supported.

  A source audit found one general body-box mismatch: KiCad's `LIB_SYMBOL::GetBodyBoundingBox()`
  unions integer `BOX2I` results per library drawing item, while the projection had kept fractional
  millimeters through that union. `symbol_bounds()` now rounds each library item box to IU before
  merging, matching the upstream aggregation order. `cargo fmt --all -- --check` and
  `cargo build --offline --locked --bin ki2` pass. Focused full-format comparisons remain unchanged
  at 8 differing lines for `complex_hierarchy_shared` and 6 for `test_multiunit_reannotate_5`, so
  this semantic correction does not explain the residual groups. The full 31-project
  `kicadsexpr` comparison after the correction remains 29/31, with no new mismatch. An attempt to
  inspect actual installed-KiCad `SCH_SYMBOL::doGetBoundingBox()` returns under LLDB was denied by
  macOS (`attach failed (Not allowed to attach to process)`); the executable is hardened and runtime
  boxes were not observed. Continue seeking exact geometry evidence without assuming the source
  correction resolves the known order gaps.

  A pin-box audit found another upstream contribution missed by the projection. Parsed library
  `SCH_PIN` objects default to dangling, and `PIN_LAYOUT_CACHE::GetPinBoundingBox()` merges the
  15 mil dangling-marker circle at the root before its one-IU safety inflation. The projected
  library pin box now includes that circle except for no-connect/free pins, whose upstream
  `IsDangling()` is false. The build and formatting check pass. Focused comparisons remain at 8 and
  6 differing lines respectively; a full 31-project `kicadsexpr` comparison remains 29/31 with no
  new differences. The marker contribution is source-backed but does not explain the two remaining
  traversal orders. Continue auditing exact box inputs and do not infer a fix from these changes.

  On 2026-12-13, source comparison found `SCH_FIELD::GetBoundingBox()` measures
  `EDA_TEXT::GetTextBox()` after `GetShownText(true)`, which adds the field name when `show_name` is
  enabled. The R-tree projection now includes the canonical field key in that case, with a focused
  bounds regression. The full Rust suite passes (483 unit and 586 validation tests); full QA netlist
  comparisons remain 31/31 for XML names/pin membership and 29/31 byte-identical S-expression
  files. The focused timestamp diffs remain exactly 8 and 6 lines, so this general field-bounds
  correction does not explain them. Generated field names now use the token-body display form;
  resolved field-value text and the remaining screen/library geometry still use reduced projections.

  Follow-up lifecycle review confirms this pin-box branch matches at index construction: schematic
  parsing calls `UpdateLocalLibSymbolLinks()` before `resolveGroups()`, `SCH_SYMBOL::SetLibSymbol()`
  invokes `UpdatePins()`, and placed pins begin dangling. `SCH_PIN::IsDangling()` then forces false
  only for `PT_NC` and `PT_NIC`, parsed from `no_connect` and `free`, respectively. The projection's
  marker inclusion/exclusion follows those states, so dangling-marker eligibility is not a remaining
  candidate for the two timestamp-order diffs.

  A fresh source check against the local KiCad checkout verified that `TEXT_ATTRIBUTES` defaults
  both horizontal and vertical alignment to center, matching `parse_eda_text()` and
  `TextEffects::default()`; omitted field effects are not the cause of the U2 ordering mismatch.
  `EDA_TEXT::GetTextBox()` does apply italic-aware font extents and an italic alignment offset, but
  the affected U2 properties in `test_multiunit_reannotate_5` are not italic. Re-running the
  focused full-format comparison on the current worktree confirms the same six `tstamps` lines
  differ. The exact linked-symbol or field rectangles remain unobserved, so continue with direct
  per-symbol geometry evidence rather than changing the default alignment or adding ordering
  exceptions.

  The screen-index pin projection now includes the source-defined graphical decoration boxes for
  inverted, clock, active-low, and non-logic pins, in addition to the pin line and dangling marker.
  This follows `PIN_LAYOUT_CACHE::getUntransformedDecorationBox()` and its fallback sizes from the
  pin name and number text sizes. `cargo build --offline --locked --bin ki2` succeeds. The complete
  `kicadsexpr` corpus remains 29/31 with no new differences; both known timestamp-order gaps are
  unchanged, and their pins use the plain `line` shape. Continue with another general source-backed
  screen-index bounds gap, then return to direct geometry capture for the two residual orders.

Baseline: `aa83fa0` plus the self-contained `sym-lib-table` fix in
`erc_reports_symbol_and_sheet_field_name_whitespace`. Run the historical hierarchy
check explicitly with the upstream QA directory:

```sh
KI2_QA_DIR=/path/to/kicad/qa/data/eeschema cargo test --test erc_lib_symbol_mismatch \
  cli_erc_reports_top_level_hier_gnd_library_mismatches -- --ignored --nocapture
```

On 2026-12-09 the explicit regression first reproduced a `SIGABRT` in
`LiveReducedSubgraph::propagate_neighbors_from_selected_start`. Ordinary
revisits were repeatedly scheduling sheets that the hierarchy walk deliberately
left dirty for the forced pass. After deferring those revisits, five runs in
each report format and the JSON findings check passed with the existing worker
stack size.

The `bus_connection` QA regression now exercises the exported net projection:
`KI2_QA_DIR=/path/to/kicad/qa/data/eeschema cargo test --test netlist_upstream_qa -- --ignored`.
Project-wide alias expansion, implicit bus-member subgraphs, and per-visit
stale-member replay now produce the same `/top.x`, `/top.y`, and `/top.z`
names and J1/J2 pin pairs as KiCad. The hierarchy stack regression still passes.
Taking a bus name from the selected bus driver prevents the sheet-local wire
name from incorrectly causing bus-group absorption. The ERC differential on
this fixture now matches KiCad's 38 findings by rule and count.
The full `kicadsexpr` differential is now 20/31. `bus_connection`,
`bus_junctions`, `group_bus_matching`, `hierarchy_aliases`, and
`test_multiunit_reannotate_4` are byte-identical after the net-map entries for
implicit bus members stopped borrowing the member connection name: upstream
`CONNECTION_SUBGRAPH::GetNetName()` returns `""` for the driver-less subgraphs
created by `generateBusAliasMembers()`, so they still consume net codes but
never emit a `<net>` node or shift later codes.
The `ERC_dynamic_power_symbol_test` regression now also passes. Pin
projection uses the placed-symbol transform on the parser's Y-inverted library
coordinates. The graph resolves power-driver text in the current sheet
occurrence and seeds that name into the live pin owner. The exported GND and
`REF2`/`REF3`/`REF4` pin membership matches KiCad.

Run the full suite including upstream fixtures with:

```sh
KI2_QA_DIR=/path/to/kicad/qa/data/eeschema cargo test --tests -- --include-ignored
```

The fixture path now comes from the KiCad QA tree for all tests that require
it. On this working tree, 1,055 tests passed with the QA fixtures enabled.
The default suite passed 1,014 tests and skipped 41 that require external
fixtures or libraries.
The dynamic-power ERC comparison now matches KiCad 10 after applying
ERC-specific pin comparison and library warning defaults. The hierarchy
fixture still reports its two GND mismatches.

All 31 QA netlist projects now match KiCad 10 by XML net name and
reference/pin membership. Run the same comparison against freshly exported
files from temporary project copies:

```sh
cargo build
python3 tests/compare_netlists.py /path/to/kicad/qa/data/eeschema --kicad-cli /path/to/kicad-cli
```

Reordered group members and unequal descending vector ranges now preserve
pin membership. Root symbol instances use the correct reference when a
file stores the root UUID. Duplicate placed units retain distinct pin
nets, and pin-driven nets containing only unannotated pins are omitted from
export. Bus-entry geometry keeps `D0` and `D1` separate through overlapping
bus segments. The comparison covers names and reference/pin membership.
Export metadata and unrelated project files have their own parity work.
On 2026-12-11 the `kicadsexpr` output on `bus_entries` matched KiCad 10
line for line in layout after porting `XNODE::Format` and `Prettify`.
Ignoring date, tool and absolute source, 67 differing lines remain. They
all come from the content gaps in the open item above, which the XML
export shares. Reproduce with `kicad-cli sch export netlist --format
kicadsexpr` against `ki2 netlist --format kicadsexpr` on a copy of the
fixture.

ERC finding counts by rule matched on 17 of the 31 projects after
normalizing rule ID punctuation. On `video`, KiCad reported 150
footprint-link issues, 370 library issues, two multiple-net-name findings,
and 1,000 unconnected wire endpoints. ki2 reported 124, 371, seven, and
1,005 respectively. `complex_hierarchy` exercises the Legacy
symbol-library adapter and remains a concrete library parity target.
The `bus_entries` and `prefix_bus_alias` projects now report zero findings.
The `legacy_power` fixture matches KiCad on its three power-drive errors
and three library warnings.

On `video`, intersheet reference grouping now skips graph creation for
literal labels, bringing `validate --tree` below 0.1 seconds locally. The
export now takes about five seconds in a debug build after sharing the
sheet's components and computing the bus-entry wire endpoint once per
item. Applying the placed mirror after rotation, recognizing legacy
hidden power-input pins, and keeping leading slashes in local label
text brought all 486 nets into agreement with KiCad. The projected pin
default-name path and XML netlist output now honor project subpart separator
and numbering settings. A native CLI differential on the 24-net
`test_multiunit_reannotate_5` fixture with numeric suffixes and a custom
separator matches all net names and pin membership. This proves that pin-name
branch, not the broader `ConnectedItems` owner gate.

On 2026-12-12, the current worktree built with `cargo build --offline --locked`. Full XML
net-name/pin-membership comparison matched 31/31 projects; full `kicadsexpr` matched 26/31, with
`video` now identical at 34,327 lines. Remaining failures are only the five multi-unit timestamp
orders above; local source iteration differs from KiCad's screen R-tree traversal. The focused
`reduced_project_subgraph_driver_names_use_sheet_pin_shown_text` unit regression passes after
preserving structural sheet-pin path separators. The all-tests command
`KI2_QA_DIR=... CARGO_INCREMENTAL=0 cargo test --offline --locked --tests -- --include-ignored`
stopped at the first library suite with 458 passed and one failed: the sheet-pin path escaping
regression above. After temporarily preserving sheet-pin shown text, that focused unit passed, but
the prior all-tests result has not been rerun against the latest edits. Rerun after resolving the
multi-unit R-tree traversal ordering. A standalone C++ probe against KiCad's `RTree` now matches
U99 and three affected fixture families when all top-level items are included with approximate
bounds; it still misses three complex-hierarchy groups and U2 in `test_multiunit_reannotate_5`.
Treat this as a diagnostic only; no R-tree ordering code has been added to the product.

Update this section after each work session with the tested revision, what
actually ran, and the next step.

It should stay small. Its job is to tell an agent:
- what the current target is
- what subsystem should be worked on next
- what is blocked versus merely unfinished
- what "done enough to move on" means

Use other docs for detail:
- `PARITY_INDEX.md`: routine-level parity ledger
- `ARCHITECTURE_OWNERSHIP.md`: owner boundaries
- `CLI_ROADMAP.md`: command-surface planning
- `PARITY_BACKLOG_ARCHIVE.md`: archived long-form notes if they are still worth keeping

Documentation migration rule:
- old parity-relevant functions without parity headers are legacy documentation debt
- do not stop the whole backlog to document the entire tree at once
- instead, use a touch-it-document-it policy: any materially touched legacy function must be
  brought up to the current header/comment standard in the same work unit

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

Source of truth: `TEST_PARITY.md` full upstream baseline inventory and
`test_port_inventory/*.tsv`, measured over all 578 upstream eeschema Boost cases:
130 passing (111 newly ported green + 19 already-green), 5 baseline-fail,
182 blocked, 261 out-of-scope. Use this as the sequencing signal for choosing the
next work unit: prefer code-areas that flip a `baseline-fail` case or unblock a
`blocked` case over cosmetic or unmeasured performance work. Keep ports source-driven
and ownership-first; do not retune test expectations or add production structure only
to satisfy a test.

Priority 1 — flip the 5 remaining baseline-fail cases (faithful Rust ports already
exist in `tests/upstream_port_*.rs`; upstream expected values are unchanged):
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
