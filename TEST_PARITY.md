# Upstream test parity

The upstream schematic test sources, fixtures, and expected outputs are bundled under
`tests/upstream/kicad/`. See its `PROVENANCE.md` for the upstream revision. Paths in
this inventory are relative to that snapshot. Rust equivalents run against the bundled
fixtures. The copied C++ and Python cases retain the original upstream assertions.

Record the KiCad revision, upstream file and case, local test, and assertion coverage.
Mark cases as equivalent, partial, missing, blocked, or out of scope. Use pending review
until the assertions have been compared. A shared fixture establishes input provenance.
An equivalent case checks the same relevant behavior and expected result.

## Gate 1 starting inventory

Upstream revision `0feeca2a80`, under `qa/tests/eeschema/`. Assertion review completed
2026-12-13 against the local tests named below.

| Upstream file and case | Status | Local coverage / next check |
| --- | --- | --- |
| `test_update_items_connectivity.cpp::SymbolConnectivityLinksPins` | equivalent | Direct local equivalent: `connectivity::tests::upstream_symbol_connectivity_links_pins` (global-power capture + "VCC" name, duplicate/jumper mutual adjacency, point-map and item-order containment). Also: Duplicate-number and jumper-group adjacency: `connectivity::tests::collect_connection_components_links_duplicate_jumper_pin_numbers`, `collect_connection_components_links_jumper_pin_groups`, cache assertions in `collect_connection_points_keeps_stacked_symbol_pins_distinct`, plus native LLDB AddConnectionTo capture on the jumper fixture (exactly one first-by-number pin-pin pair). Global-power capture and connection name: cache assertions in `collect_connection_points_keeps_stacked_symbol_pins_distinct` (`global_power_pins` + `connection_names`) and `reduced_initialized_symbol_pin_connection_only_seeds_global_power_names`. Pin containment: cache `item_order` pin counts and point-snapshot distinctness tests. Assertions are membership-based upstream (no order checks), matching the local equivalents. |
| `test_update_items_connectivity.cpp::GenericItemConnectivity` | partial | Direct local equivalent: `connectivity::tests::upstream_generic_item_connectivity_branches` (wire NET + endpoints, bus BUS + endpoints, bus-wire-entry NET, pin NET + global-power capture, point-map containment). Also `connection_propagation_matches_kicad_item_type_branches`. Missing: bus-bus-entry connected-item clearing sub-assertion — SCH_BUS_BUS_ENTRY is internal-only (never produced by the sexpr parser; bus entries load as SCH_BUS_WIRE_ENTRY), so it is out of scope for file-loaded schematics. |
| `test_issue23058_jumper_pin_groups.cpp::JumperPinGroupOutOfBounds` | equivalent | `connectivity::tests::upstream_jumper_pin_group_invalid_numbers_do_not_link_or_crash` (group `["1","3"]` with pin 3 absent: no panic, no link) plus the cross-unit section of `collect_connection_points_keeps_stacked_symbol_pins_distinct` (`["1","404"]` with valid link asserted). |
| `test_issue23058_jumper_pin_groups.cpp::JumperPinGroupAllInvalid` | equivalent | `connectivity::tests::upstream_jumper_pin_group_invalid_numbers_do_not_link_or_crash` (group `["5","6"]`, neither exists: no panic, no links) plus the `["998","999"]` cross-unit section. |
| `test_issue23058_jumper_pin_groups.cpp::JumperPinGroupValidPins` | equivalent | `collect_connection_components_links_jumper_pin_groups`, cache jumper adjacency assertions, and `netlist_explicit_jumper_selects_first_pin_by_number` (first-by-number selection vs upstream netlist). Native LLDB capture confirms the single first-by-number pin-pin pair. |
| `test_issue23058_jumper_pin_groups.cpp::Issue23058FileLoad` | equivalent | `tests::validate::upstream_issue23058_file_loads_and_recalculates` loads the bundled `issue23058/issue23058.kicad_sch` via `support::upstream_fixture` and runs ERC without crashing; violation codes identical to upstream (2× pin_not_connected, 1× lib_symbol_mismatch). |
| (local regression, no upstream case) `LIB_SYMBOL::GetBodyBoundingBox()` via `SCH_SHAPE::GetBoundingBox()` for library rectangles | partial | `screen_rtree::rtree_type_axis_tests::library_rectangle_bounds_include_parser_end_corner`: the parser stores only the rectangle start in `points` and the end in `LibDrawItem.end`; local bounds now union both corners before the half-stroke inflation. Verified against the 31-project `kicadsexpr` corpus (29/31 → 30/31; `test_multiunit_reannotate_5` byte-identical) and native LLDB `EE_RTREE` rectangles on `complex_hierarchy_shared`. Remaining screen-rectangle fidelity is tracked as a parked blocker in `PARITY_BACKLOG.md`. |
| (local regression, no upstream case) `CONNECTION_GRAPH::updateItemConnectivity()` bus pre-scan (`SCH_SCREEN::GetBus(point)`, zero accuracy) and bus-entry connected-bus assignment | partial | `connectivity::tests::update_item_connectivity_bus_prescan_uses_getbus_zero_accuracy`: a bus entry/junction exactly one IU outside the `pen/2` bus threshold no longer gains a connected bus item / bus-junction marking, while one exactly on the threshold does. The regression fails with the previous +1 IU accuracy. Gate 1 as a whole remains partial (live connection-object lifecycle and native pointer identity/order open). |
