# Parity Index

This file is the central routine ledger that complements inline function comments.

It is intentionally lighter than a full routine-by-routine narrative. The goal is to give humans
and agents one place to record parity status, evidence, and blockers in a consistent shape.

## Record Shape

Use this shape when adding or updating entries:

```text
- upstream: CONNECTION_GRAPH::Recalculate
  local: recompute_connection_graph
  status: partial
  local_kind: upstream-native
  evidence:
    - tests/test_name.rs::connection_graph_reused_sheet_case
  blocker: missing live subgraph mutation ownership
  replaced_by: CONNECTION_GRAPH-backed live subgraph owner
  remove_when: local graph cache is fed by live `SCH_CONNECTION` / `CONNECTION_SUBGRAPH` objects
  notes: driver ranking still uses reduced snapshot ordering
```

Allowed `status` values:
- `same`
- `partial`
- `blocked`
- `local-only`

Allowed `local_kind` values:
- `upstream-native`
- `local-only-transitional`
- `local-only-permanent`

## Minimum Rules

- Every materially touched nontrivial function should still carry an inline comment.
- Use this index for the higher-level ledger, not as a replacement for inline comments.
- If a routine is `blocked`, record the concrete unblock path.
- If a function is `local-only`, explain why it exists and whether it is transitional.
- If a function is `local-only-transitional`, record either `replaced_by` or `remove_when`.
- Older functions without parity headers are legacy debt; when they are materially touched, add the
  header as part of the same work unit.

## Initial Anchors

- upstream: parser-only routine map
  local: parser-only routines in `src/parser.rs` and supporting parser files
  status: same
  local_kind: upstream-native
  evidence:
    - parser-only routine work marked effectively exhausted in `PARITY_BACKLOG.md`
  blocker: none
  notes: remaining gap is narrow final diagnostic wording polish

- upstream: connection-graph owning routines
  local: reduced and evolving connectivity ownership in `src/connectivity/`
  status: partial
  local_kind: local-only-transitional
  evidence:
    - current shared reduced connectivity carrier noted in `PARITY_BACKLOG.md`
    - 2026-12-16 cutover units retired from `src/connectivity/reduced.rs`
      (7064 → 6839 lines, `local-only-transitional` markers 29 → 27):
      net-code assignment (`assign_reduced_connection_net_codes`,
      `assign_reduced_bus_member_net_codes`) + `reduced_sheet_path_depth` +
      `reduced_subgraph_driver_connection` (inlined) →
      `src/connectivity/connection_subgraph.rs`; SCH_CONNECTION naming
      (`schematic_subreference`, `schematic_subreference_with_separator`,
      `reduced_short_net_name`, `is_auto_generated_net_name`,
      `reduced_effective_pad_number`, `reduced_text_has_bus_syntax`,
      `reduced_force_no_connect_net_name`) → `src/connectivity/sch_connection.rs`;
      `PointKey` helpers + `ReducedProjectConnectionType` predicates →
      `src/connectivity/mod.rs` beside their owning types. DSU oracle
      (`DisjointSet` / `collect_connection_components*`) verified
      `#[cfg(test)]`-gated with 0 production fallbacks. Full suite + 31/31
      `compare_netlists.py --semantic` retained.
    - 2026-12-16 retirement session (commits `d2a7f22`, `2bd8bbd`, `37cfa29`):
      dead `None =>` synthesis branch deleted; schematic facts split from
      component synthesis (`ReducedSchematicFacts` + `cached_schematic_facts()`);
      test-only DSU oracle moved to `src/connectivity/tests/dsu_oracle.rs`,
      which also absorbed the test-only source-item-kind helpers and the
      segment view structs; production line cache shrank 10 → 8 tuple slots
      and `cache_derived_connection_components` takes plain wire/bus slices
      (`collect_reduced_wire_bus_segments`). Net: 7064 → 6115 lines in
      `reduced.rs` (−949).
    - 2026-12-16 M3 stages 1–3b-i (commits `ee5e514`, `6d76830`, `d069fa8`,
      `13676fd`): layered bus/wire synthesis moved to
      `connection_subgraph.rs::synthesize_layered_connection_components`
      (bus-entry midpoint link reads `connected_bus_items`); with the
      fallback provably dead, deleted the weak-rename/same-name-absorption
      passes + 10 helper fns from `mod.rs` (−425), their 2 production call
      sites, the fallback return leg, and 23 pinning tests; deleted the
      `PendingProjectSubgraph` carrier (drafts are entries from birth) and
      the `cache_derived_connection_components` wrapper (pipeline owned by
      `build_occurrence_connection_components`). Net: 6115 → 5623 lines in
      `reduced.rs`; `local-only-transitional` markers 216 → 213. 3b-ii parts 1–3
      (2026-12-17): `collect_reduced_net_map` de-genericized + flattened to
      `Vec<ReducedNetSubgraph>`; `ReducedNetMapEntry` deleted from `mod.rs`
      (5623 → 5621); adapter driver names (`merge_inputs_from_cache::
      derived_name`) resolve shown text per upstream `driverName` (`76a96f8`);
      the net-map closure's `${...}` fall-through deleted as provably dead
      (`f157c75`); part 4 (`2b6a819`) ported `driverName()` forceNoConnect —
      `MergeSubgraph.has_no_connect` (OR-merged in `absorb()`) applied in the
      SymbolPin branch after the power branch (probe: 196 markered subgraphs,
      zero naming divergences); part 5 (`94c0e58`) resolved hierarchical-label
      drivers in the net-map closure adapter-side (probes: 248 skip-class
      flows, only 11 SheetPin divergences, all absorbed by the graph-level
      sweep; Path B hits 550 → 297). Part 7 (2026-12-17, outer-loop cutover): the
      net-map and driverless passes iterate the non-absorbed `MergeSubgraph`
      list from `merge_inputs_from_cache` directly; layered components are one
      per non-absorbed subgraph (bus-linked DSU group merge and Absorb()
      survivor merge-back deleted); the component→subgraph bridges
      (`adapter_sg_for_component`/`adapter_seed_index_for`/
      `build_adapter_item_index`) are deleted in favor of the direct
      `adapter_seed_index_for_subgraph` join. Remaining: M3 stage 3b-ii direct
      `LiveReducedSubgraph` construction (see `PARITY_BACKLOG.md`).
  blocker: fuller live `SCH_CONNECTION` / `CONNECTION_SUBGRAPH` analogue still missing
  notes: treat reduced snapshot helpers as scaffolding, not destination architecture

## Active Subsystem Audit

- upstream: `EE_RTREE::insert` and `SCH_IO_KICAD_SEXPR_PARSER::resolveGroups`
  local: `src/screen_rtree.rs::{indexed_item_rect,symbol_iteration_order}`
  status: partial
  local_kind: mixed
  evidence:
    - `src/screen_rtree.rs::rtree_type_axis_tests::indexed_type_axis_matches_kicad_item_types_and_group_append_box`
    - `src/screen_rtree.rs::rtree_type_axis_tests::pin_decoration_font_size_is_converted_from_internal_units_to_mm`
    - `src/screen_rtree.rs::field_bounds_tests::shown_field_name_contributes_to_schematic_field_bounds`
    - `src/screen_rtree.rs::field_bounds_tests::italic_center_and_right_justification_match_eda_text_box_offset`
    - `src/screen_rtree.rs::rtree_type_axis_tests::library_rectangle_bounds_include_parser_end_corner`
    - strict `kicadsexpr` comparison: 31/31 projects byte-identical (both full-format and
      XML membership), including `complex_hierarchy_shared` (2455 lines) after the
      screen-rectangle unit finished; native EE_RTREE rectangles and per-symbol insert
      sequences captured under LLDB all match the local projection
  blocker: linked symbol bounds still have reduced text/library geometry projections in
    unexercised niches (marked-up text, outline fonts, legacy arc fixup), but no
    remaining corpus-visible traversal divergence. The projection replays the CLI-load
    `UpdateLocalLibSymbolLinks()` passes (root: parser + file-loader + helper with
    applied values last; non-root screens: one extra linked pass, matching native
    insert sequences) and unions the library-rectangle `end` corner in
    `lib_draw_bounds`.
  notes: item-type coordinates now map to KiCad's `KICAD_T` values; group insertion uses the empty
    box indexed before parser-side membership resolution; shown field names contribute to field
    bounds, generated names use the token-body display form, and shape boxes include the integer
    half-stroke from `EDA_SHAPE::getBoundingBox()` before `EE_RTREE` adds the full pen width;
    three-point and legacy-center arcs include the swept cardinal extrema from
    `EDA_SHAPE::computeArcBBox()`; centered/right-justified italic text uses the upstream
    `ITALIC_TILT` offset. Pre-20230122 library three-point arc adjustment ported 2026-12-15
    (`screen_rtree::legacy_library_arc_adjustment_mm` gated in `parser::parse_symbol_arc`:
    >180deg arcs swap to their complement, 180deg centers recompute at 179.5deg);
    marked-up text, outline font selection, and resolved field text remain unmodeled.

- upstream: CONNECTION_GRAPH::buildItemSubGraphs / CONNECTION_SUBGRAPH::AddItem / Absorb + processSubGraphs merge loop
  local: `src/connectivity/::{build_item_subgraphs,merge_subgraphs,merge_inputs_from_cache}`
  status: partial
  local_kind: upstream-native
  evidence:
    - `connectivity::tests::build_item_subgraphs_assigns_codes_in_encounter_order_over_explicit_adjacency`
    - `connectivity::tests::merge_subgraphs_absorbs_same_name_and_secondary_drivers`
    - `connectivity::tests::gate2_adapter_segmented_build_and_merge_on_upstream_fixtures`
    - `connectivity::tests::connected_items_cache_matches_dsu_components_on_upstream_fixtures`
    - `connectivity::tests::bus_connection_child_cache_refines_dsu_only_at_bus_entries`
      (child-sheet cache/DSU disagreements are exactly DSU-only merges inside
      bus-entry components: a=100, a2=12, b=140 pairs)
    - `connectivity::tests::subgraphs_and_drivers::resolve_drivers_power_symbol_pin_precedence`
      + `::resolve_drivers_sheet_pin_output_bias` (test_resolve_drivers.cpp fixture sequence;
      power driver name = symbol Value per `SCH_PIN::GetDefaultNetName`, native-verified)
    - `connectivity::tests::gate1_bus_fixture_adjacency_matches_native_capture`
      (re-signed kicad-cli LLDB AddConnectionTo capture on the focused bus
      fixture: native undirected membership matches ki2's cache 7/7 pairs;
      bus↔bus-entry link is via m_connected_bus_item on both sides)
  blocker: pre-merge cache build is wired into production component construction as the sole path (DSU oracle removed from production 2026-12-16; level C layered synthesis from cache snapshot members vs split DSU on bus screens, adopted on bus_entries/bus_connection); ResolveDrivers() ranking is ported but annotation/excluded-from-netlist checks use reduced symbol carriers, bus-neighbor/parent links come from the cache map rather than live state, unioned post-merge regrouping is reverted (downstream name absorption remains authoritative), and native pointer-ordered ConnectedItems vectors remain a placeholder ordering
  notes: segmented differential shows pre-merge build partitions equal DSU components on bundled fixtures and post-merge survivors are unions of build groups with name-consistent absorptions; production keeps same-name subgraphs separate by name, so post-merge partition equality against production entries is not the oracle. Graph identity/point indexes and project-level caches (net map, projected symbol inventories, symbol/sheet text states, symbol occurrences, screen traversal indexes, sheet parent/children/symbol-path indexes) are nested/borrowed-lookup structures built once at assembly or load; they change cost, not behavior, and every conversion was verified count-identical on the ERC/netlist corpora.

- upstream: CONNECTION_GRAPH::GetNetMap / GetSubgraphForItem / FindSubgraphByName family
  local: `src/connectivity/` shared graph-owner entrypoints
  status: partial
  local_kind: local-only-transitional
  evidence:
    - `collect_reduced_project_net_graph_from_inputs`
    - `collect_reduced_project_net_map`
    - `collect_reduced_project_subgraphs`
    - `live_reduced_subgraph_is_net_map_driver`
    - `live_reduced_subgraph_is_implicit_bus_member`
    - `live_reduced_subgraph_exports_nodes`
    - `connectivity::tests::live_net_map_implicit_member_check_reads_live_chosen_driver`
    - `connectivity::tests::live_net_map_entries_read_live_driver_and_base_pin_owner`
    - subgraph lookup helpers in `src/connectivity/`
  blocker: still reduced graph ownership; no full live `CONNECTION_SUBGRAPH` analogue
  notes: this owner boundary is comparatively well-commented already and should remain the primary
    integration point for ERC/export work; sampled comments were rechecked against upstream
    `CONNECTION_GRAPH::Recalculate()`, `updateItemConnectivity()`, `ResolveDrivers()`, and
    `GetSubgraphForItem()` and now explicitly call out the missing live subgraph and dirty/recache
    lifecycle. The exporter-facing live net-map path now makes driver eligibility, implicit bus
    member classification, unannotated-node filtering, and emitted node iteration from live
    driver/pin owners. Node records are seeded on pin owners from reduced graph input; net-class
    assignments and final map storage still use reduced projections. Live subgraphs now also own
    net code/class (synced back after the reduced assignment passes), net-map identity reads
    them from the live owner, and the finished net map is cached on `SchematicProject` per
    for_board variant alongside the graph cache. Sheet lookups on the project resolve through
    by-instance/by-symbol-path/parent/children indexes built at load (longest ancestor
    symbol-path match probed by segment, last-in-load-order winning ties).

- upstream: CONNECTION_SUBGRAPH::GetNetName / CONNECTION_GRAPH::generateBusAliasMembers
  local: `src/connectivity/connection_graph.rs::reduced_subgraph_net_map_name`
  status: partial
  local_kind: upstream-native
  evidence:
    - `tests/netlist_export.rs::cli_netlist_counts_implicit_bus_member_nets_without_emitting_them`
    - `compare_netlists.py --full kicadsexpr` byte-identical on `bus_junctions`,
      `group_bus_matching`, and `hierarchy_aliases`
  blocker: the reduced graph marks implicit members through the reduced driver kind instead of a
    live `m_driver` pointer
  notes: implicit `generateBusAliasMembers()` subgraphs have no driver item, so upstream
    `GetNetName()` is empty; they must stay in `GetNetMap()` and consume net codes without emitting
    nodes

- upstream: ERC_TESTER top-level runner / CONNECTION_GRAPH::RunERC exercised slice
  local: `src/erc.rs::run`
  status: partial
  local_kind: local-only-transitional
  evidence:
    - inline parity comment present
  blocker: broader unported `ERC_TESTER` surface and missing full graph/marker ownership
  notes: top-level ERC entrypoint is documented, but header coverage below it is uneven

- upstream: SHEETLIST_ERC_ITEMS_PROVIDER::visitMarkers() orderedMarkers CompareMarkers equivalence
  local: `src/erc.rs::apply_marker_equivalence_filter`
  status: partial
  local_kind: upstream-native
  evidence:
    - `tests/erc_lib_symbol_mismatch.rs::cli_erc_bus_pci_standalone_matches_native_lib_issue_count`
      (standalone matches native at 117 after junction-diameter and hier-label integer
      bounds fixes verified against captured native rects; full-video pair flipped by
      remaining marker-set divergence)
    - LLDB CompareMarkers call-pair capture on the ddmin repro (lib marker compared only
      against the dangling marker in the exact-wire variant)
  blocker: insertion order is simulated post-ERC R-tree OfType traversal
    (`screen_rtree.rs::overlapping_upstream`, validated against DFS on a synthetic split
    tree; inserts phase-ordered by upstream RunErc sequence onto a clone of the
    load-time tree). RESOLVED 2026-12-14: an LLDB InsertRect capture on
    complex_hierarchy_shared showed ki2's load insert sequence is identical to
    upstream's (268/268, no extra ERC-time wave inserts before markers), so the
    clone-side ERC-wave churn was removed — it double-churned after the
    occurrence-aware load passes landed. Exact on full video (1656=1656),
    standalone lib/endpoints/footprint, test_multiunit_reannotate base and _5,
    and complex_hierarchy_shared (144=144, both len2 flip pairs now match).
    Remaining: standalone bus_pci pin_not_connected 22 vs native 18 (root-screen
    traversal order for the PTWR/PTBE/PTBURST-/SYSRST- hier-label markers), and
    same-position equivalence needs serialized-string/occurrence identity ki2 lacks.
    TestMultUnitPinConflicts encounter order now simulates the m_nets hash table
    (`erc.rs::simulated_net_map_order`, exact vs captured order; reannotate_5 56=56).
  notes: only diagnostics carrying marker position/identity participate; squared lengths use
    i64 dot product (upstream VECTOR2<int> extended_type is int64_t, vector2d.h
    VECTOR2_TRAITS<int>)

- upstream: CONNECTION_GRAPH::ercCheckMultipleDrivers() secondary selection
  local: `src/connectivity/connection_graph.rs::live_reduced_subgraph_conflict_secondary_driver`,
    `reduced_project_conflict_secondary_driver`
  status: partial
  local_kind: upstream-native
  evidence:
    - `src/connectivity/tests/` (in-tree unit tests
      `*_driver_conflict_uses_first_eligible_secondary_driver`)
    - standalone bus_pci conflict marker positions now match native
      (GND/VSS secondary at the #PWR080 pin (317500,2743200), +5V/VCC at
      #PWR081 pin (215900,2235200); previously ki2 picked a max-ranked
      U11 IC power pin at (2336800,2336800))
  notes: upstream iterates the pointer-ordered strong-driver set
    (`m_drivers`) and reports the first eligible label/global/hier/power
    secondary with a different name; ki2 now takes the first eligible
    driver in list (traversal/allocation-proxy) order instead of the
    max-ranked by absorbed-driver comparison.

- upstream: ERC_TESTER::TestOffGridEndpoints()
  local: `src/erc.rs::check_off_grid_endpoints`
  status: partial
  local_kind: upstream-native
  evidence:
    - `tests/erc.rs::erc_off_grid_reports_once_per_symbol_on_shared_fixture`
      (35 markers on complex_hierarchy_shared, matching native kicad-cli count)
    - `tests/erc.rs::erc_reports_off_grid_endpoints_from_project_grid`
  notes: per line at most one marker (start, else end), per bus-entry point, and per
    symbol at most one (first off-grid non-NC pin, then break) per unique screen.
    Grid test is integer-IU modulo; marker positions/identities are threaded so
    off-grid markers participate in the visitMarkers equivalence filter.

- upstream: CONNECTION_GRAPH::ercCheckFloatingWires() + ercCheckDanglingWireEndpoints()
  local: `src/connectivity/connection_graph.rs::live_reduced_subgraph_floating_wire`,
    `live_reduced_subgraph_dangling_wire_endpoints`
  status: partial
  local_kind: local-only-transitional
  evidence:
    - `tests/erc.rs::erc_noconnects_stub_wire_matches_native_counts`
      (noconnects fixture exact at 23=23: one wire_dangling, one endpoint)
  notes: dangling state is screen-level by item type upstream
    (`SCH_LINE::UpdateDanglingState`): any pin at a wire endpoint owns it,
    including PT_NC pins whose connections do not propagate
    (`live_same_sheet_pin_endpoint_has_owner`). Layered live copies of one
    wire item must not emit duplicate floating/endpoint events per sheet
    occurrence (deduped in the live producers). RESOLVED 2026-12-14:
    complex_hierarchy_shared wire_dangling is now 32=32 and
    different_unit_net 3=3 by removing the clone-side ERC-wave churn
    from the equivalence-filter simulation (see visitMarkers entry).

- upstream: SCH_SYMBOL::UpdatePins() duplicate-number binding, altPinMap, body-style gate
  local: `src/connectivity/sch_connection.rs::projected_symbol_pin_info_with_unit`
  status: partial
  local_kind: local-only-transitional
  evidence:
    - `src/connectivity/::tests::update_pins_alt_map_keeps_last_nonempty_alternate_and_body_style_gate`
      (trailing duplicate with empty alternate does not clear the earlier ALT1; alternate order
      swaps the winner; unspecified placed body style binds body-style-2 units)
    - existing alternate selection coverage in the occurrence/name tests (`NC_ALT2` last-wins)
  blocker: binding still uses serialized child order where upstream uses pointer-ordered
    `std::set<SCH_PIN*>` (allocation order equals serialized order for fresh parses in probed
    fixtures); the altPinDefs shape/type fallback needs placed-pin alternates maps, which the
    local model does not retain
  replaced_by: live SCH_SYMBOL::m_pins with SCH_PIN children
  remove_when: cache pin identity and jumper resolution use live symbol pin pointers

- upstream: ERC_TESTER::TestPinToPin
  local: `src/erc.rs::check_pin_to_pin`
  status: partial
  local_kind: upstream-native
  evidence:
    - inline parity comment present
    - `src/erc.rs::tests::pin_to_pin_distance_ranking_distinguishes_reused_screen_occurrences`
    - `src/erc.rs::tests::pin_to_pin_nearest_conflict_matches_cross_sheet_and_distance_ties`
  blocker: fuller graph-owned pin context, live sheet-path identity, and broader ERC settings surface
  notes: reduced nearest-conflict ordering now matches upstream `SCH_SHEET_PATH::Cmp()` gating,
    nearest same-sheet distance, and cross-sheet replacement/tie behavior under the default
    heuristic metric; net iteration follows the simulated m_nets hash order (same simulation as
    TestMultUnitPinConflicts; video ERC still 1656=1656 against native); current KiCad source
    initializes `SM_HEURISTICS` and has no setter or persistence path for its alternate enum
    branch, so `SM_VIOLATION_COUNT` is tracked as dormant upstream code rather than an active
    config mismatch; marker attachment remains reduced and the pin-context hash fallback
    (pointer-ordered) is not simulated. The equivalence filter's phase-0 subrank order follows
    RunERC's per-subgraph sequence (multiple-drivers, bus-to-net, bus-entry, bus-to-bus,
    floating wires, dangling endpoints, no-connects, labels)

- upstream: CONNECTION_GRAPH::ercCheckLabels
  local: `src/connectivity/connection_graph.rs::reduced_project_label_connectivity_diagnostics` and
    `src/erc.rs::check_label_connectivity`
  status: partial
  local_kind: upstream-native
  evidence:
    - `src/connectivity/::tests::label_connectivity_diagnostics_are_decided_by_live_graph_owner`
    - existing ERC label behavior regressions in `tests/erc.rs`
  blocker: fuller live bus-neighbor ownership and marker attachment remain
    unported (the `SCH_TEXT_T` case in ercCheckBusToBusConflicts is dead
    upstream — SCH_TEXT is not connectable and never enters m_items;
    native probe198 with a free-text bus label fires no conflict on
    either binary). Generation order follows RunERC's per-subgraph sequence via the
    equivalence filter's phase/subrank/creation-rank keys (multiple-drivers subrank 0 before
    labels subrank 7; the colliding third label loses in both binaries, verified natively);
    upstream's first-dangling-label early return is subsumed (a dangling label forms its own
    subgraph). (The former multiple-drivers single-pin
    guard is resolved 2026-12-16: upstream suppresses the dynamic-power
    fixture via the driver-connection IsBus() early return — its
    winning "${param}" driver parses as a bus group — which ki2 now
    mirrors at subgraph level; native variant probes confirm the
    suppression tracks unresolved ${...} driver text, and plain-text
    two-label/one-pin probes fire on both binaries.)
  notes: the graph owner now decides the exercised dangling-label and single-pin-label branches;
    ERC only maps owner events to diagnostic presentation

- upstream: ERC_TESTER::TestSimilarLabels
  local: `src/erc.rs::check_similar_labels`
  status: partial
  local_kind: upstream-native
  evidence:
    - `src/connectivity/::upstream_connectivity_algo_tests::upstream_similar_labels_and_power_pins_warn_by_case_pair`
      (GND/gnd power pins + GnD label: 2x label-and-power + 1x power, markers at label/second
      pin matching native m_nets order; native-verified against kicad-cli 10.0.0)
    - `tests/erc.rs::erc_reports_similar_labels_that_differ_only_by_case`,
      `erc_allows_similar_local_labels_on_different_sheets`
  blocker: within-net order follows subgraph sequence + screen R-tree traversal rank
    (upstream m_items order); subgraph sequence namespaces (live vs reduced) and marker
    sheet-path metadata remain reduced

- upstream: CONNECTION_GRAPH::ercCheckMultipleDrivers
  local: `src/erc.rs::check_driver_conflicts`
  status: partial
  local_kind: upstream-native
  evidence:
    - inline parity comment present
  blocker: fuller bus/power subgraph coverage and exact marker attachment
  notes: documented and aligned with the current graph-owned direction

- upstream: ERC_TESTER::TestSimModelIssues / SIM_LIB_MGR::CreateModel + SIM_MODEL::ReadDataFields
  local: `src/erc.rs::check_sim_model_issues` (`sim_model_issue_messages`, `sim_library_reading_message`)
  status: partial
  local_kind: upstream-native
  evidence:
    - `tests/sim.rs::erc_simulation_model_issues_report_create_model_messages`
      (library resolution + Sim.Pins grammar positions, probe220)
    - `tests/sim.rs::erc_simulation_model_issues_report_library_reading_errors`
      (base-model unknown pin/param + malformed Sim.Params, probe225)
    - `tests/sim.rs::erc_simulation_model_subckt_pin_names_match_before_index_fallback`
    - `tests/sim.rs::erc_simulation_model_reports_unknown_type_definition`
      (ReadTypeFromFields pair table, probe226)
    - `tests/sim.rs::erc_simulation_model_level_selects_bjt_pin_template`
      (.model token+level pin templates: NPN/PNP level 4 = VBIC,
      8 = HICUM2, default/1 GUMMELPOON; probes 229/229b;
      `netlist.rs::spice_ngspice_bjt_pin_template` +
      `sim_model_line_level` shared with the netlist exporter)
    - `src/sim.rs::tests::spice_library_grammar_probe227_and_227b_match_native_reports`,
      `spice_library_grammar_parses_body_units_and_controls`,
      `spice_library_grammar_reports_exact_native_error_shapes`
      (full spiceSourceGrammar via `src/spice_grammar.rs`, probe227/227b + edge cases)
  blocker: IBIS library reporter branches not ported

- upstream: SIM_LIBRARY::Create extension branch + SIM_LIBRARY_IBIS::ReadFile
    (ERC-side IBIS library handling in TestSimModelIssues)
  local: `src/erc.rs::sim_model_issue_messages` (IBIS branch),
    `src/sim.rs::resolve_ibis_model` (component/model resolution)
  status: partial
  local_kind: mixed
  evidence:
    - `tests/sim.rs::erc_simulation_model_ibis_library_valid_component_silent`
      (probe230f, native kicad-cli)
    - `tests/sim.rs::erc_simulation_model_ibis_library_missing_component_reports_base_model`
      (probe230g, native kicad-cli)
  notes: IBIS libraries do not run the SPICE grammar/include walk (SIM_LIBRARY::Create
    branches on the .ibs extension); a Sim.Name matching a component name is
    silent and a missing component reports could-not-find-base with the
    resolved absolute path.
  blocker: invalid-file branch — KIBIS parse reporter messages ("Missing
    keyword.", "Error on line N") plus "Invalid IBIS file '<abs path>'"
    (probe230h) need the IbisParser port (eeschema/sim/kibis/ibis_parser.cpp)
    as a subsystem; ki2's lightweight IBIS scanner covers valid-file
    component/model resolution only.

- upstream: SIM_LIB_MGR::ResolveEmbeddedLibraryPath + ResolveLibraryPath
    (include-side path resolution inside SPICE_LIBRARY_PARSER::parseFile)
  local: `src/erc.rs::resolve_spice_include_path`
    (consumed by `collect_spice_library_reading_messages`)
  status: same
  local_kind: upstream-native
  evidence:
    - `tests/sim.rs::erc_simulation_model_include_resolves_through_env_var`
      (probe230a)
    - `tests/sim.rs::erc_simulation_model_include_resolves_through_spice_lib_dir`
      (probe230b)
    - `tests/sim.rs::erc_simulation_model_include_not_found_reports_expanded_path`
      (probe230c)
    - `tests/sim.rs::erc_simulation_model_include_not_found_keeps_unset_var_form`
      (probe230d)
    - `tests/sim.rs::erc_simulation_model_include_resolves_beside_including_library`
      (probe230e)
  notes: relative includes join against the resolved including library's
    directory first (ResolveEmbeddedLibraryPath), then ResolveLibraryPath
    tries FILENAME_RESOLVER::ResolvePath (env-expanded as-given /
    CWD-relative, then project-dir), the env-expanded absolute path, the
    project-relative path, and SPICE_LIB_DIR before the not-found report;
    the not-found message follows PROJECT::AbsolutePath (unresolved "${"
    prefixes stay raw; the SPICE_LIB_DIR alternative joins them), and the
    SafeReadFile File-does-not-exist report fires for resolved paths that
    are not existing files. kicad_embed URI sources are not reachable from
    the filesystem walk.

- upstream: SPICE_LIBRARY_PARSER::parseFile (+ the resolve-one-name slice of
    SPICE_LIBRARY_PARSER::ReadFile / SIM_LIBRARY::FindModel)
  local: `src/spice_grammar.rs::library_nodes`,
    `src/sim.rs::resolve_spice_model_from_source`
  status: same
  local_kind: upstream-native
  evidence:
    - `src/sim.rs::tests::library_nodes_root_units_in_document_order`
    - `src/sim.rs::tests::library_nodes_skip_subckt_interior_and_keep_comment_prefix`
    - `src/sim.rs::tests::library_nodes_ignore_control_comment_and_unknown_lines`
    - `tests/sim.rs::resolves_symbol_sim_model_in_include_document_order`
    - `tests/sim.rs::resolves_symbol_sim_model_skipping_subckt_interior_models`
  notes: root-level librarySelector node walk in document order replaced the
    former raw-text `.include` scan (`collect_spice_include_paths`, removed);
    nested `.subckt`-interior nodes are parse-tree children and never visited,
    matching upstream. ki2 resolves one wanted name instead of materializing the
    full model queue; per-include IO_ERROR/parse-error reporting is surfaced
    through the ERC sim-model reading-error path
    (`erc.rs::collect_spice_library_reading_messages`, probes 228/228b:
    not-found + File-does-not-exist for failed includes, nested grammar errors
    reported in place; failed includes never stop the outer loop).

- upstream: Phase 1 CLI entrypoints (reachability scope evidence, no local port)
  local: `tools/phase1_reachability.py` over upstream `eeschema/`
  status: same
  local_kind: local-only-permanent
  evidence:
    - `PHASE1_REACHABILITY.md` / `PHASE1_REACHABILITY_TREE.txt` (generated; seeds
      `SCH_IO_KICAD_SEXPR::LoadSchematicFile`, `EESCHEMA_JOBS_HANDLER::JobSchErc`,
      non-SPICE `JobExportNetlist`, `JobExportBom`, `JobExportPythonBom`)
  notes: heuristic static analysis (no compile database for a Clang AST pass);
    tiers exact/virtual/name/external documented in the summary. 1,462 of 7,265
    defined methods reachable; sim/IBIS methods reachable via load-time text-var
    resolution stay gated out by the Phase 1 Scope Gate.

- upstream: assorted exercised `ERC_TESTER` leaf checks
  local: multiple public checks in `src/erc.rs`
  status: partial
  local_kind: mixed
  evidence:
    - sampled checks such as `check_duplicate_sheet_names`, `check_missing_units`, and
      `check_missing_netclasses` already carry inline parity comments
    - 2026-12-13 audit: all 33 public `check_*` functions in `src/erc.rs` and the public
      `src/netlist.rs`/`src/bom.rs` entrypoints carry upstream headers
  blocker: fuller bus/power subgraph coverage and exact marker attachment; header coverage
    is complete for public checks, remaining debt is in private helpers touched case-by-case

- upstream: EESCHEMA_JOBS_HANDLER::JobExportBom / FIELDS_EDITOR_GRID_DATA_MODEL (BOM export)
  local: `src/bom.rs`, `ki2 bom` in `src/main.rs`
  status: partial
  local_kind: upstream-native
  evidence:
    - `tests/bom_export.rs::cli_bom_default_fields_skip_excluded_and_mark_dnp`
    - `tests/bom_export.rs::cli_bom_grouped_by_value_uses_ref_ranges`
    - `tests/bom_export.rs::cli_bom_exclude_dnp_drops_dnp_rows`
    - byte-identical `kicad-cli sch export bom` output on `video` and `bus_connection`
      for default/group-by/format-preset/filter options
  blocker: template visible/url flags are not carried locally (BOM column presence does not read
    them upstream either; global app-settings templates now merge in the loader). Built-in
    `--preset` names intentionally render empty to match upstream 10.0.0's dangling-pointer
    preset lookup. `--sort-field Value` equivalence classes (e.g. `22uF`/`22uH`) are
    RESOLVED 2026-12-14: the libc++ `std::sort` permutation was emulated and verified
    identical to system libc++ and to KiCad's built-in instantiation by disassembly;
    the residual diff traced to screen R-tree input order — the CLI load churns each
    screen's symbols once per sheet-path occurrence via
    `UpdateAllScreenReferences` + `SCH_SCREEN::Update`, now modeled
    occurrence-aware in `build_screen_rtree` (loader stamps
    `Screen::sheet_path_occurrences`). Video `--sort-field Value` output is
    byte-identical to native (regression
    `cli_bom_sort_by_value_matches_native_equivalence_class_order`)

- upstream: EESCHEMA_JOBS_HANDLER::JobExportPythonBom (legacy python-bom XML)
  local: `src/netlist.rs::render_reduced_python_bom_xml_netlist`, `ki2 python-bom` in `src/main.rs`
  status: partial
  local_kind: upstream-native
  evidence:
    - `tests/bom_export.rs::cli_python_bom_excludes_excluded_from_bom_components`
    - `tests/bom_export.rs::cli_python_bom_filters_excluded_stacked_pin_nodes`
    - parsed components/nets match `kicad-cli sch export python-bom` on `bus_connection`,
      `video`, and synthetic excluded/stacked-pin fixtures
  blocker: upstream filters each owning pin/sheet occurrence during subgraph traversal
    before stacked-pin expansion; the local exporter decides exclusion by each expanded
    node's owning base pin before dedup/emission (same outcome and ordering relative to the
    remaining exporter steps, but the reduced net map flattened stacked pins first)

- upstream: NETLIST_EXPORTER_XML::makeDesignHeader / makeNets / makeRoot exercised slice
  local: `src/netlist.rs` exported XML/netlist entrypoints
  status: partial
  local_kind: mixed
  evidence:
    - `collect_xml_design`, `collect_xml_nets`, `render_reduced_xml_netlist`, and
      `render_reduced_kicad_netlist` carry inline parity comments
  blocker: fuller exporter base and schema fidelity remain missing;
    non-XML formats cadstar, pads, and orcadpcb2 ported 2026-12-16
    (byte-identical to kicad-cli modulo date/version on corpus
    fixtures); spice and spicemodel ported 2026-12-16
    (NETLIST_EXPORTER_SPICE/_MODEL over loader-synced SimModel
    snapshots: model-pin sequences (createPins zip + Sim.Pins
    overrides), NGSPICE pin templates, source/ideal/raw item lines,
    .model lines for R_POT/SWITCH/TLINE and required NGSPICE
    overrides; byte-identical on 19 of 20 spice_netlists fixtures
    for both spice and spicemodel (legacy_sources order-only from
    remaining R-tree rect fidelity); allegro
    ported 2026-12-16 (NETLIST_EXPORTER_ALLEGRO: per-sheet
    StrNumCmp symbol queue via the shared ordered walk, grouping
    by raw value/footprint + reference prefix, devices/*.txt per
    group with formatDevice/formatPin, $PACKAGES/$A_PROPERTIES/
    $NETS sections; byte-identical main file + device files on
    the qa corpus except the recorded issue19646 residuals).
    All CLI netlist formats are now ported.
  notes: top export boundaries are documented, but helper coverage is still uneven and should be
    tightened when touched

- upstream: active-subsystem legacy documentation debt
  local: parity-relevant helpers in `src/erc.rs` and `src/netlist.rs` without standardized headers
  status: local-only
  local_kind: local-only-transitional
  evidence:
    - repo-wide search found almost no standardized `upstream:` / `parity_status:` headers in the
      active files
  blocker: legacy functions predate the current header policy
  notes: apply touch-it-document-it policy on every materially touched routine; do not stop to
    retrofit the entire file in one sweep

- upstream: `CONNECTION_GRAPH::updateItemConnectivity()`, `SCH_CONNECTION::Clone()`,
    and `NETLIST_EXPORTER_XML::makeListOfNets()`
  local: sheet component construction, live driver ownership, and XML net projection
  status: partial
  local_kind: mixed
  evidence:
    - `tests/compare_netlists.py` matches all 31 QA projects by XML net name and
      reference/pin membership against KiCad 10
    - individual regressions cover original names and pin membership on reused sheets,
      legacy hidden power, stacked no-connects, and overlapping bus-entry geometry
    - `updateItemConnectivity()` now matches `SCH_SCREEN::GetBus()`'s minimum 1-IU hit-test
      accuracy for bus-entry association; the focused regression exercises the tolerance edge
  blocker: richer placed-item identity and full export metadata parity remain open

## Loader / Hierarchy Audit

- upstream: schematic/project cross-file load boundary
  local: `src/loader.rs::load_schematic_tree`
  status: partial
  local_kind: upstream-native
  evidence:
    - inline parity comment present
    - loader sequence explicitly owns file load, hierarchy expansion, instance refresh, page state,
      intersheet-ref recompute, and current-screen reference refresh
  blocker: still reduced controller/settings model rather than KiCad's full controller object graph
  notes: this is the main loader owner boundary and is already documented at the right level

- upstream: `SCHEMATIC` virtual root / multi-top-level-sheet model
  (`SCHEMATIC::SetTopLevelSheets`, `GetTopLevelSheets`, `RootScreen()`,
  `PROJECT_FILE::LoadFromFile` top_level_sheets migration +
  `PARAM_LIST<TOP_LEVEL_SHEET_INFO>` json, `SCH_SHEET_LIST::BuildSheetList`
  over multiple roots via `BuildSheetListSortedByPageNumbers`)
  local: `src/loader.rs::{load_schematic_trees, TopLevelSheetInfo,
    LoadedTopLevelSheet, apply_top_level_sheets_load_migration,
    build_sheet_list_sorted_by_page_numbers (multi-root seeding),
    parent_loaded_sheet_path root guard}`, `src/core.rs::SchematicProject
    top_level_sheets accessors`
  status: partial
  local_kind: upstream-native
  evidence:
    - `tests/loader_hierarchy.rs::multi_top_level_sheets_build_combined_hierarchy_over_multiple_roots`
      (2 roots + 1 child each = 4 paths, registration order, RootScreen() =
      first root, per-root instance-path encoding, root occurrence keeps its
      own file's root-instance page, combined page sort, contiguous numbering)
    - `tests/loader_hierarchy.rs::multi_top_level_sheets_reorder_and_shrink_rebuild_hierarchy`
      (reorder changes first top-level sheet; shrunk root list rebuilds;
      empty root list errors)
    - `tests/loader_hierarchy.rs::top_level_sheet_info_serialization_matches_project_file_param`
      (struct eq/neq, 3-entry round-trip, missing-uuid-key → None, migration
      default with niluuid, stale-reference filename rewrite)
  blocker: batch CLI path keeps single-root loading exactly like upstream
    `EESCHEMA_HELPERS::LoadSchematic` (`SetTopLevelSheets({rootSheet})`);
    multi-root assembly is editor-only upstream, so `load_schematic_trees` is
    the owning model port exercised by tests, not by a Phase 1 CLI entrypoint
    yet; runtime `AddTopLevelSheet`/`RemoveTopLevelSheet` mutation APIs remain
    editor-only and unported
  notes: mapped against the 13 active cases in test_multi_top_level_sheets.cpp
    and test_flat_hierarchy.cpp in TEST_PARITY.md

- upstream: hierarchy expansion / path construction
  local: `SchematicLoader::{load_hierarchy, load_child_sheet, build_sheet_list_sorted_by_page_numbers, update_sheet_instance_data}`
  status: partial
  local_kind: mixed
  evidence:
    - key owning routines already carry parity comments
    - `tests/bom_export.rs::bom_page_token_uses_sheet_instance_page_tokens`
      (test_sch_sheet_list.cpp::TestSheetListPageProperties port: CLI load
      leaves pages empty without sheet-instance page tokens; `${#}` resolves
      to the token page, native-verified root `"1"` / child `"7"`)
  blocker: reduced `LoadedSheetPath` model still stands in for richer live sheet-path objects
  notes: core hierarchy ownership is comparatively well-documented; remaining drift is more about
    model richness than missing mapping comments

- upstream: occurrence and current-sheet refresh flow
  local: `set_current_sheet_path`, `set_current_variant`, `update_symbol_instance_data`,
    `update_all_screen_references`, `refresh_live_symbol_occurrence_state`,
    `refresh_live_sheet_variant_state`
  status: partial
  local_kind: mixed
  evidence:
    - key current-sheet / variant / instance refresh routines already carry parity comments
  blocker: richer occurrence state and fuller current-sheet display semantics remain missing
  notes: this ownership boundary is critical for future graph/ERC/export correctness and should
    stay loader-owned rather than leaking into downstream consumers

- upstream: `SCH_SYMBOL::ResolveTextVar()` special-token and pin-function branches
  local: `src/loader.rs::resolve_symbol_special_text_var` and
    `resolve_symbol_pin_function_text_var`, wired into
    `src/erc.rs::shown_symbol_property_text_with_state` /
    `shown_lib_draw_text_with_state` and
    `resolved_symbol_text_property_value_with_state`;
    `src/connectivity/connection_graph.rs::resolve_reduced_project_net_connection_name_for_symbol_pin`
    carries the `recacheName` prepend rule for NET_NAME(pin)
  status: partial
  local_kind: upstream-native
  evidence:
    - `tests/erc.rs::erc_symbol_special_text_vars_resolve_like_upstream`
    - `tests/erc.rs::erc_symbol_pin_function_text_vars_resolve_like_upstream`
    - `loader::pin_function_compare_order_tests::pin_function_search_uses_kicad_compare_order`
    - `tests/netlist_export.rs::netlist_net_name_pin_function_distinguishes_local_and_global_power`
    - `tests/netlist_export.rs::netlist_exclude_tokens_resolve_through_containing_rule_area`
    - `tests/netlist_export.rs::netlist_op_tokens_resolve_to_no_data_placeholders`
      (recacheName prepend: local-power `/LGND` + `/A/LGND`, global-power `VCC`)
    - per-token kicad-cli 10.0.0 ERC differential (special tokens resolve in
      both; unknown and lowercase `${unit}` unresolved in both) and netlist
      value differential for pin functions
  blocker: real operating-point data unported (OP branches port the
    no-operating-point-data placeholders only, symbol and label sides);
    rule-area containment measures field boxes at insert-time shown text
    (upstream SCH_FIELD::GetBoundingBox caches EDA_TEXT::GetTextBox when
    the symbol is appended during parsing: own EXCLUDE_FROM_*/DNP flags
    and field-name tokens resolve, pin-connection tokens are empty, and
    schematic-level tokens such as ${TITLE} stay literal because the
    title block is not on the screen yet — native-verified both poles);
    shown value/footprint are the shared
    parser field texts on every occurrence (SCH_SYMBOL_INSTANCE
    m_Value/m_Footprint are legacy do-not-use carriers — native-verified on
    reused screens: per-occurrence instance values do not overlay, last
    instance token wins for all occurrences;
    `netlist_reused_sheet_values_use_shared_last_instance_text`)
  notes: token matching is case-sensitive (IsSameAs) after the
    case-insensitive field loop, matching upstream branch order

- upstream: `SCH_SHEET_PATH::PathHumanReadable`
  local: `src/loader.rs::sheet_path_human_readable`
  status: partial
  local_kind: mixed
  evidence:
    - `src/loader.rs::sheet_path_human_readable_tests::netname_sheet_path_uses_kicad_context_escape_rules`
    - `src/loader.rs::sheet_path_human_readable_tests::sheet_name_shown_text_uses_exporters_current_sheet_context`
    - native KiCad CLI comparison for `Page-${#}`: design header `/Page-2/`, component path and
      sheet property `/Page-/`; local output matches both
    - long root-name form (`aUseShortRootName = false`): root screen file stem prefixes the
      path (`hierarchical/Page-2/`), asserted in
      `sheet_name_shown_text_uses_exporters_current_sheet_context`
  blocker: reduced loaded paths remain in use; complete sheet-field token/variant behavior is
    not ported
  notes: `escape_sheet_names` delegates to shared `EscapeString(..., CTX_NETNAME)`; shown sheet
    names use an explicit caller context and a transitional resolver. This closes only the tested
    token/context slice, not general `SCH_FIELD::GetShownText()` parity.

- upstream: `SCHEMATIC::RecomputeIntersheetRefs()` and
    `SCH_SHEET_PATH::UpdateAllScreenReferences()`
  local: `recompute_intersheet_refs`, `build_intersheet_ref_maps`,
    `refresh_current_sheet_intersheet_refs`
  status: partial
  local_kind: upstream-native
  evidence:
    - inline parity comments present on the main loader-side routines
  blocker: broader settings gate and fuller text-variable / drawing-sheet display semantics
  notes: page-ref map ownership is clearly documented and remains loader-owned; keep future text
    work from re-deriving this state inside ERC/export

- upstream: drawing-sheet source and shown-text path
  local: `current_drawing_sheet_source`, `current_drawing_sheet_text_items`,
    `current_drawing_sheet_shown_text_items`
  status: partial
  local_kind: local-only-transitional
  evidence:
    - inline parity comments present on both `LoadResult` and `SchematicProject` wrappers
  blocker: no full worksheet object model or non-`tbtext` draw-item path yet
  notes: this is the main loader-side transitional carrier risk; it is honest scaffolding today,
    but should not harden into final architecture

- upstream: reduced typed settings ownership
  local: `LoadedProjectSettings`, `ActiveSchematicSettings`, companion project/local loaders
  status: partial
  local_kind: local-only-transitional
  evidence:
    - inline parity comments present on typed settings carriers and load helpers
  blocker: broader KiCad project/settings surface and worksheet/page-layout ownership remain absent
  notes: current typed settings carrier is useful and fairly well-documented, but it should remain
    visibly transitional rather than becoming a silent replacement for fuller settings ownership

- upstream: loader / hierarchy legacy documentation debt
  local: public traversal helpers and smaller wrappers in `src/loader.rs` and `src/core.rs`
  status: local-only
  local_kind: local-only-transitional
  evidence:
    - many ownership-critical routines are documented, but smaller public helpers such as path
      traversal accessors and some wrapper methods still lack standardized parity headers
  blocker: legacy helpers predate the current header policy
  notes: lower risk than ERC/export because the main owning routines are already documented; still
    apply touch-it-document-it as these helpers are touched

## Parser Audit

- upstream: top-level parser entry boundary
  local: `src/parser.rs::parse_schematic_file`
  status: partial
  local_kind: upstream-native
  evidence:
    - lexer-error location helper is documented just below the entrypoint
  blocker: the entrypoint itself and the main parser owner routines still do not use the current
    standardized header shape
  notes: parser work may be functionally exhausted, but documentation format is not yet systematic

- upstream: `ParseSchematic()` / top-level body dispatch
  local: `KiCadSchematicParser::{parse_schematic, parse_schematic_body}`
  status: partial
  local_kind: upstream-native
  evidence:
    - inline parity comments now present on both owner routines
    - sampled against upstream `SCH_IO_KICAD_SEXPR_PARSER::ParseSchematic()`
  blocker: remaining divergence is the missing controller/copyable-only path and narrower
    diagnostic/rendering exactness, not absent owner mapping comments
  notes: top-level parser control-flow ownership is now documented at the right boundary

- upstream: major schematic owner routines
  local: `parse_sch_text`, `parse_schematic_symbol`, `parse_sch_sheet`
  status: partial
  local_kind: mixed
  evidence:
    - inline parity comments now present on all three owner routines
    - `parse_schematic_symbol` comment was tightened after upstream verification to note that
      KiCad still mutates live value/footprint fields while walking nested `instances`
  blocker: parser-time instance mutation timing still diverges in `parse_schematic_symbol`, and
    broader parser helper coverage remains uneven
  notes: major parser owners are now documented; remaining parser debt sits mostly in helper and
    support routines rather than the main parse-time constructors

- upstream: parser primitives / diagnostic helpers
  local: token readers, KIID readers, expectation/unexpected/error helpers, and related parser
    utilities near the bottom of `src/parser.rs`
  status: partial
  local_kind: mixed
  evidence:
    - parser audit search found very few standardized headers in the primitive/helper region
  blocker: legacy helper comments were never normalized after parser parity work moved on
  notes: these helpers are lower immediate risk than the top owners, but they represent most of the
    remaining parser documentation debt

- upstream: parser-only support files
  local: `src/token.rs`, `src/diagnostic.rs`, parser-related support in `src/model.rs`
  status: partial
  local_kind: mixed
  evidence:
    - sparse parity comments exist, for example lexer error rendering and selected model helpers
  blocker: coverage is selective rather than systematic across the parser-only boundary
  notes: this supports the current repo claim that parser behavior is largely done while still
    leaving documentation debt for future touch-it-document-it cleanup

- upstream: parser legacy documentation debt
  local: core parser owners and helpers lacking standardized parity headers
  status: local-only
  local_kind: local-only-transitional
  evidence:
    - repo-wide parser audit found owner coverage is improved, but helper coverage still lags
  blocker: parser parity work predated the current documentation discipline
  notes: do not launch a repo-wide parser comment retrofit now; apply touch-it-document-it when
    parser regressions or unblock work require revisiting these routines

## Worksheet / Drawing-Sheet Audit

- upstream: built-in worksheet load path and worksheet text-item parsing
  local: `src/worksheet.rs::{default_reduced_worksheet_text_items, parse_reduced_worksheet_text_items, ReducedWorksheetParser::parse, ReducedWorksheetParser::parse_tbtext}`
  status: partial
  local_kind: local-only-transitional
  evidence:
    - inline parity comments now present on the reduced worksheet entrypoints
    - sampled against upstream `DRAWING_SHEET_PARSER::Parse()` and `parseText()`
  blocker: local ownership still bypasses the full `DS_DATA_MODEL` / `DS_DRAW_ITEM_LIST` path and
    keeps only the exercised reduced `tbtext` slice
  notes: comments now explicitly record that non-`tbtext` items, richer styling state, and the
    fuller draw-item object flow are still absent

- upstream: `DS_DRAW_ITEM_LIST::BuildDrawItemsList()` feeding `ERC_TESTER::TestTextVars()`
  local: `src/loader.rs::current_drawing_sheet_text_items`
  status: partial
  local_kind: local-only-transitional
  evidence:
    - inline parity comment present on the loader-side worksheet text accessor
    - sampled against upstream drawing-sheet draw-item build and ERC text-var walk
  blocker: no full worksheet draw-item owner exists locally; ERC still consumes reduced text items
    rather than real draw-item objects
  notes: this is honest transitional scaffolding and should remain loader-owned instead of growing
    into a parallel worksheet architecture. CLI ERC walks the built-in default worksheet only
    (the jobs handler never loads the custom worksheet into the DS singleton — verified
    against kicad-cli with page_layout_descr_file fixtures); ki2's ERC branch uses
    `default_drawing_sheet_*_for_erc` accordingly, while loader GUI-lane accessors keep
    custom/embedded source selection

- upstream: `SCH_RULE_AREA::UpdateRuleAreasInScreens` + `RefreshContainedItemsAndDirectives`,
  `SCH_ITEM::GetRuleAreaCache()`, `SCH_DIRECTIVE_LABEL::IsDangling()` rule-area half
  local: `src/rule_area.rs::build_rule_area_cache` (+ integer-IU `SHAPE_POLY_SET` collide subset)
  status: partial
  local_kind: upstream-native
  evidence:
    - `src/rule_area.rs` unit tests (CollideEdge 5 IU, point/segment/rect collision)
    - `connectivity::tests::reduced_dangling_directive_label_links_attach_only_on_rule_area_border`
    - `tests/erc.rs::erc_reports_directive_label_inside_rule_area_as_dangling`,
      `erc_allows_directive_label_on_rule_area_border`
    - native kicad-cli probes: border directive attaches (no violations), interior dangles
  blocker: caches are built fresh per (screen, sheet occurrence) instead of reset/refresh
    in place on screen-owned sets; symbol/sheet collision boxes reuse the reduced mm
    Bounds projection rounded to IU; rect collision uses closed intersection instead of
    TRIANGULATED_POLYGON triangulation (equivalent at clearance 0 for solid outlines)
  notes: directive attachment is border-only via CollideEdge(point, 5); interior
    directives remain dangling, matching upstream `m_connected_rule_areas` semantics

- upstream: `CONNECTION_SUBGRAPH::GetNetclassesForDriver()` +
  `CONNECTION_GRAPH::Recalculate()` netclass sweep (checkNetclassDrivers),
  `SCH_RULE_AREA::GetResolvedNetclasses()`, `SCH_FIELD::GetCanonicalName()`
  local: refresh sweep in `src/connectivity/` over `source_items` + rule-area cache;
    `Property::canonical_name` in `src/model.rs`; all-matching shown-text helpers in
    `src/loader.rs`
  status: partial
  local_kind: upstream-native
  evidence:
    - `tests/netlist_upstream_qa.rs::multi_netclasses_match_upstream_effective_classes`
      (upstream `test_sch_netclass.cpp::TestMultiNetclasses` expectations)
    - `tests/erc.rs::erc_multinetclasses_matches_native_counts`
    - `tests/loader_hierarchy.rs::intersheet_refs_group_global_labels_by_rule_area_net_class`
  blocker: subgraph items are reduced `source_items` indexes, not live
    `CONNECTION_SUBGRAPH::m_items`; symbol pin rule-area caches merge onto the symbol
    owner entry; shown text resolves through without-connectivity label tokens
  notes: every canonical "Netclass" field (label-parent "Net Class" mapped) with
    non-empty shown text is collected — not first-match

- upstream: `CONNECTION_SUBGRAPH::driverName()` `${NET_CLASS}` resolution against the
  just-Reset label connection (cached Name() `"<NO NET>"`) in `ResolveDrivers()`
  local: `src/loader.rs::resolve_label_text_token_without_connectivity` (root-sheet
    branch reading `LoadedSchematicSettings::no_net_effective_netclass`) +
    `src/connectivity/connection_graph.rs::label_uses_connectivity_dependent_text` candidacy gate
  status: partial
  local_kind: upstream-native
  evidence:
    - `tests/netlist_export.rs::netlist_netclass_token_in_driver_label_names_net_before_sweep`
    - `tests/netlist_export.rs::netlist_child_sheet_net_class_label_names_net_no_net`
    - `tests/netlist_export.rs::netlist_child_sheet_net_class_global_merges_over_local_labels`
      (empty child global outranks local/hierarchical labels and merges
      "<NO NET>" subgraphs project-wide; verified against kicad-cli probes)
    - `tests/netlist_export.rs::netlist_cross_reference_net_class_driver_naming`
      (found pin -> default class alone; pin/symbol misses ->
      "<Unresolved: ...>" driver names; native-verified)
    - `tests/netlist_export.rs::netlist_net_name_driver_tokens_resolve_at_driver_time`
      (direct/cross-ref NET_NAME + SHORT_NET_NAME driver-time
      resolution incl. global-power pin names; XML value unescaping)
    - `tests/netlist_export.rs::netlist_sweep_net_class_token_resolves_against_final_net_name`
    - kicad-cli 10.0.0 netlist differential on field/prefixed/local/pattern-* probe
      variants (net name + class all match) and the single-child empty-driver probe
  blocker: sweep-time ${NET_CLASS} reads now run through the sequential
    checkNetclassDrivers port (simulated sweep-map order + effective-class
    cache populated from assignments appended so far; cross-reference reads
    resolve through the referenced pin's net, exact-sheet then any-sheet);
    project-file `netclass_assignments`
    dropping matches the unconditional CLI-load `Recalculate` (native
    probe-verified for `SIG1` and `"<NO NET>"` keys); the merged-net
    sweep-class union itself matches native pin NET_CLASS values. Exporter
    `class` attribute RESOLVED 2026-12-16: `collect_reduced_project_net_map`
    now applies the upstream first-driver rule (driver
    `GetEffectiveNetClass()` through the current/root sheet; child-sheet
    first driver exports only the default class), verified by
    `netlist_export_class_falls_back_to_default_for_child_sheet_driver`
    against kicad-cli (xml + kicadsexpr) with the 31/31 corpus intact
  notes: bus/bus-entry components admit ${NET_CLASS} candidates too
    (RESOLVED 2026-12-16: kicad-cli probes show the wire-side global
    winning over bus-member rename; regression
    `netlist_net_class_global_wins_on_bus_entry_wire_side`); child-sheet
    tokens resolve empty (current-sheet Connection() lookup miss)

- upstream: `SCH_SYMBOL::GetComponentClassNames()`,
  `NETLIST_EXPORTER_XML::getSheetComponentClasses()`,
  `NETLIST_EXPORTER_XML::getComponentClassNamesForAllSymbolUnits()`
  local: `src/netlist.rs::symbol_component_class_names`,
    `collect_sheet_component_classes`,
    `collect_component_class_names_for_all_symbol_units`
  status: partial
  local_kind: upstream-native
  evidence:
    - `tests/netlist_upstream_qa.rs::component_classes_match_kicad_export`
    - `tests/netlist_upstream_qa.rs::hierarchical_component_classes_match_kicad_export`
    - both byte-identical class sets vs kicad-cli 10.0.0 kicadxml on bundled fixtures
  blocker: sheet-class map keys are reduced instance-path strings, not live
    `std::map<SCH_SHEET_PATH, ...>`; `IsContainedWithin` compares path segments
