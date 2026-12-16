# Determinism & C++ Non-Determinism Ledger

## Principle

`ki2` targets **strict semantic parity** with KiCad's Phase 1 schematic CLI (`validate`, `erc`, non-SPICE `netlist`, `bom` / `python-bom`) — **not** reproduction of C++ undefined behavior, standard-library implementation quirks, or ASLR heap-pointer layouts.

Whenever native `kicad-cli` output depends on:
- C++ standard-library internals (`libc++` vs `libstdc++` vs MSVC STL),
- raw pointer addresses / ASLR heap layouts,
- non-strict-weak-ordering comparators (C++ UB), or
- thread-pool scheduling order,

that aspect of the output is **non-deterministic upstream** (even if it appears stable on one developer's macOS machine). `ki2` must choose a **clean, deterministic ordering** and our tests must verify **semantic equivalence** rather than asserting brittle macOS-`libc++`-specific byte layouts.

**Hard rule:** Do not add any *new* C++ stdlib, UB, or pointer-order emulation to `ki2`.

---

## Inventory of Existing C++ Non-Determinism Emulations in `ki2`

The table below catalogs every location where `ki2` currently emulates upstream C++ non-determinism, stdlib internals, or UB.

### 1. `libc++` `std::unordered_map` (`std::__1::__hash_table` + `CityHash64`) — **RETIRED 2026-12-16**
- **Local code:** removed. `src/erc.rs` (`cityhash64`, `LibcxxHashTableSim`, `simulate_m_nets_*`) and
  `src/connectivity/connection_subgraph.rs` (`refresh_reduced_project_subgraph_classes_from_inputs`
  sweep table) were deleted; the `m_nets` / sweep iterations now walk deterministic sorted
  driver-name (`BTreeMap`) order in `TestPinToPin`, `TestMultUnitPinConflicts`, `TestSimilarLabels`,
  and the netclass sweep.
- **Upstream cause:** KiCad iterates `std::unordered_map<wxString, ...>` (`CONNECTION_GRAPH::m_nets`, `m_net_name_to_subgraphs_map`). Iteration order is unspecified by the C++ standard.
- **Why it was non-portable:** Locked to macOS arm64 `libc++` bucket growth and `std::hash<std::wstring>` over UTF-32LE (`sizeof(wchar_t) == 4`). It already differs from Linux KiCad (`libstdc++`) and Windows KiCad (MSVC STL, `sizeof(wchar_t) == 2`).
- **Resolution:** Deterministic sorted-name iteration everywhere the map order was consumed.
  Order-dependent marker sides (similar-label direction) and sweep-cache netclass variants
  (cross-reference `NET_CLASS` reads) are upstream hash-order equivalence classes; tests assert
  the deterministic-order outcome and keep the finding multisets strict. Full QA corpus stays
  31/31 under `tests/compare_netlists.py --semantic` and `--full kicadsexpr`.
- **Affected tests (migrated):** `tests/netlist_export.rs` (`netlist_sweep_cross_reference_net_class_other_net_populates_cache`),
  `src/connectivity/upstream_connectivity_algo_tests.rs` (similar-label marker direction tests).

### 2. `libc++` `__introsort` (`std::sort` Instability on Equal Keys) — **RETIRED 2026-12-16**
- **Local code:** removed. `src/bom.rs` (`libcpp_sort`, ~380 lines matching macOS `libc++`
  `__algorithm/sort.h`) and its callers are deleted; `--sort-field` row sorting uses
  `sort_by` with the upstream comparator plus an explicit deterministic tie-breaker (first
  reference, natural str-num order) inside equal-sort-key classes, and
  `LIB_SYMBOL::unit_pin_info` breaks equal-position (stacked) pin ties by pin number.
- **Upstream cause:** KiCad calls unstable `std::sort` with comparators that do not distinguish equal-key records (e.g., `22uF` vs `22uH` in BOM numeric value sort, or stacked pins at identical `(x, y)` in `GetUnitPinInfo`).
- **Why it was non-portable:** Relative order of equal elements under `std::sort` is implementation-defined across C++ standard libraries and sensitive to input permutation.
- **Resolution:** Semantic oracles own the contract: `assert_bom_equivalence_class_order` in
  `tests/support/integration.rs` asserts strict order between distinct sort keys and multiset
  membership within equal-sort-key classes; the test1243 unit-pin test asserts strict position
  order, deterministic pin-number tie order, and multiset preservation. Full QA corpus stays
  31/31 byte-identical under `--full kicadsexpr`.
- **Affected tests (migrated):** `tests/bom_export.rs` (`cli_bom_sort_by_value_asserts_semantic_equivalence_classes`),
  `tests/netlist_export.rs` (`netlist_component_unit_pins_follow_deterministic_position_sort`).

### 3. `CompareMarkers` UB (Non-Strict-Weak-Ordering `std::set` Squared-Length Drops)
- **Local code:**
  - `src/erc.rs:69`, `src/erc.rs:549-715` (`apply_marker_equivalence_filter`)
- **Upstream cause:** `SHEETLIST_ERC_ITEMS_PROVIDER::visitMarkers()` inserts screen markers into a `std::set` ordered by `VECTOR2<int>::operator<`, which compares `x*x + y*y` (squared distance from origin).
  - Unrelated markers at distinct positions with equal `x² + y²` (e.g., `(195.58, 194.31)` and `(38.10, 273.05)`) compare equivalent, silently dropping whichever marker is inserted later.
  - Worse, when two markers occupy the exact same position (distinguished by serialized text) *and* share a squared-length class with a third marker, `CompareMarkers` violates **strict weak ordering (C++ UB)** — causing native `kicad-cli` to drop markers layout-dependently (observed natively on standalone `bus_pci`: `SYSRST-` dropped 12/12 runs, `PTBE/PTWR/PTBURST-` present in 2/12 runs and absent in 10/12 runs).
- **Affected tests:** `tests/erc_lib_symbol_mismatch.rs:166-203` (`cli_erc_bus_pci_standalone_matches_native_lib_issue_count`), `tests/erc.rs:3979` (`erc_multinetclasses_matches_native_counts`), `src/connectivity/upstream_connectivity_algo_tests.rs:1459, 1570`.
- **Oracle support (in place):** `assert_erc_semantic_multiset` in `tests/support/integration.rs`
  compares the canonical `(code, severity, sheet, position_iu)` multiset and takes explicit
  `len2_collision_classes` annotations for documented `CompareMarkers` squared-length collisions.
- **Retirement path:** Never expand `apply_marker_equivalence_filter` further. Once tests are
  migrated onto the annotated multiset comparator, evaluate whether compatibility-lane ERC
  should drop this UB emulation or gate it behind an explicit compat flag (separate decision;
  the filter itself is intentionally **not** retired yet).

### 4. Raw Heap-Pointer Ordering (`std::set<T*>`, `std::vector<T*>`)
- **Local code:**
  - `src/connectivity/connection_graph.rs:2246, 2266, 2310, 2356, 2584` (`wire_items`, `bus_items`, `label_links`, `no_connect_points` kept in screen/file allocation order to approximate `std::set<SCH_ITEM*>` pointer order)
  - `src/connectivity/connection_graph.rs:5607-5618, 5885-5895` (`ercCheckMultipleDrivers` secondary driver picked in `m_drivers` pointer order)
  - `src/connectivity/reduced.rs:2515, 2727` (`ConnectedItems` pointer-sorted/deduped vector placeholder)
  - `src/connectivity/sch_connection.rs:1556, 1572` & `src/parser.rs:10582-10591` (`SCH_SYMBOL::UpdatePins()` duplicate-number `std::set<SCH_PIN*>` binding)
  - `src/connectivity/mod.rs:1639-1650`
- **Upstream cause:** KiCad stores `SCH_ITEM*` / `SCH_PIN*` in pointer-ordered `std::set` / `std::vector` containers. On fresh parses, bump/arena allocation often tracks file order, but ASLR and heap reuse make this run-variant (observed natively on `bus_pci`: stub-wire floating markers flip between `[west, south, east]` and `[south, east]` across normal runs).
- **Retirement path:** Keep deterministic source/file-index order in `ki2`. Never attempt to simulate C++ allocator addresses; treat pointer-order differences as equivalence-class variants in tests.

### 5. `EE_RTREE` Relink Pass-Churn Replay
- **Local code:**
  - `src/screen_rtree.rs:609-715, 2002` (`build_screen_rtree` replaying `[linked, linked] + [applied × occurrences]`, +1 extra pass for non-root screens)
  - `src/loader.rs:1555` (`Screen::sheet_path_occurrences` churn counter)
- **Upstream cause:** KiCad's `SCH_SCREEN::Items()` iterates an `EE_RTREE` whose node-split order depends on the exact history of remove/re-insert passes (`UpdateLocalLibSymbolLinks`, `UpdateAllScreenReferences`). While deterministic for identical bounding boxes and pass counts, it is an internal spatial-index artifact rather than a semantic ordering guarantee.
- **Affected tests:** `tests/bom_export.rs:176`, `tests/compare_netlists.py --full kicadsexpr` (`tstamps` ordering).
- **Retirement path:** Keep quarantined for now while `kicadsexpr` byte-diff is used, but never add new box-approximation hacks (like searching bitmap/text rect variants for `legacy_sources`) purely to match R-tree traversal order.

---

## Strategy 1: Identifying C++ Non-Determinism

Before investigating or porting any upstream mismatch, apply this two-step filter:

### A. Static Red-Flag Audit (in `/Users/Daniel/Desktop/kicad`)
When inspecting the owning upstream C++ routine, immediately flag it as **non-deterministic** if the mismatch depends on any of:
1. Iterating a `std::unordered_map` / `std::unordered_set` (e.g., `m_nets`, `m_net_name_to_subgraphs_map`).
2. Calling unstable `std::sort` when the comparator can return false in both directions for distinct items.
3. Iterating or sorting containers of raw pointers (`std::set<SCH_ITEM*>`, `std::set<SCH_PIN*>`, `SCH_ITEM_VEC` with `std::sort`/`std::unique`).
4. A custom comparator that violates strict weak ordering (check irreflexivity, asymmetry, transitivity, and transitivity of equivalence — e.g., `VECTOR2<T>::operator<`).
5. Multi-threaded / thread-pool side effects (`BS::thread_pool` in `ResolveDrivers` or `AsyncLoad`).
6. Spatial-index (`EE_RTREE`) iteration order as an accidental tie-breaker.

### B. Dynamic Variance Probe (Multi-Run / Cross-Platform Native Check)
Whenever a local vs. native `kicad-cli` diff looks order- or drop-related:
1. Run native `kicad-cli` **5–10 times** on a temporary copy of the fixture (optionally also inside a Linux `kicad/kicad` container if available).
2. Normalize volatile metadata (timestamps, tool version, absolute paths, regenerated marker UUIDs) and diff native runs against *each other*.
3. **Decision rule:**
   - If native runs differ from each other → **confirmed non-deterministic**. Record in this file, do not emulate, and handle in the test oracle.
   - If native runs are stable locally on macOS *but* static audit hits any Red Flag A.1–A.6 → **platform-specific non-determinism** (e.g., macOS `libc++` hash/sort). Record in this file, do not emulate, and handle in the test oracle.
   - Only if the behavior is both statically deterministic and semantically required by KiCad → port the owning upstream routine.

---

## Strategy 2: Making Tests Understand Non-Determinism

Raw byte-diffing treats every incidental order or UB drop as a bug and pressures agents into porting `libc++` internals. Instead, differential and regression tests should verify **canonical semantic equivalence**:

| Output Surface | Must Match Strictly (Deterministic) | Tolerated Non-Deterministic Equivalence Class |
| --- | --- | --- |
| **Netlists (`kicadsexpr`, `kicadxml`, `cadstar`, `pads`, `orcadpcb2`, `allegro`)** | Set of components (ref, value, footprint, sheet path, libsource, fields, component classes); set of nets (net name, netclass set, exact sorted `(ref, pin)` node set); libpart definitions. | Relative order of components/nets/tstamps driven by `EE_RTREE` traversal; tie order of stacked/same-coordinate pins under `std::sort`; net-code integer assignment where driven by hash/insertion order (assert bijection/isomorphism of net codes instead of raw numbers when order-dependent). |
| **BOM (`csv`, `python-bom`)** | Grouped component membership, counts, fields, DNP/in-BOM filtering, and **strict ordering between rows with distinct sort keys**. | Relative ordering of rows **within an equal-sort-key equivalence class** (e.g., `22uF` vs `22uH` under numeric value sort). |
| **ERC (`report`, `json`)** | Diagnostic `(code, severity, sheet_path, position_iu)` multiset for all deterministic checks; message templates for semantic errors. | Markers dropped by upstream's `CompareMarkers` squared-length collision (`x₁² + y₁² == x₂² + y₂²` on the same sheet); pointer-order choice of which equivalent wire/secondary-driver position is reported in multi-item markers; similar-label marker side chosen by `unordered_map` order. |

### Concrete Test-Oracle Implementation Guidelines
1. **`tests/compare_netlists.py --semantic`** (done 2026-12-16; the parity gate for differential netlist checks) alongside `--full` (diagnostic only):
   - Parses `kicadsexpr` / `kicadxml` into canonical structs (components map keyed by
     (ref, sheet path), libparts map, nets map with sorted pins + netclass sets) and diffs
     semantically; net codes are checked only for name-to-code bijection.
   - `--full` remains available to *explain* a semantic mismatch, but a `--full` mismatch that
     reduces to a documented non-deterministic ordering is not by itself a parity failure.
2. **BOM equivalence comparator** in `tests/support/integration.rs` (done 2026-12-16):
   `assert_bom_equivalence_class_order` groups rows by sort-key equivalence, asserts the strict
   comparator order between distinct keys, and compares rows inside each class as sorted multisets.
3. **ERC equivalence helper** in `tests/support/integration.rs` (done 2026-12-16):
   `assert_erc_semantic_multiset` compares `(code, severity, sheet, position_iu)` multisets
   directly, with explicit `len2_collision_classes` annotations for fixtures with known upstream
   `CompareMarkers` collisions so the test verifies deterministic findings strictly and explicitly
   allows the documented upstream-UB drop envelope.
4. **Never write new tests that lock in `libc++` `CityHash64`, `libcpp_sort`, or `CompareMarkers` UB behavior** — test the deterministic semantic contract instead.
