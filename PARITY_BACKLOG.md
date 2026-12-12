# Parity Backlog

This file is the authoritative execution backlog for parity work in this repository.

## Resume here

- [x] Make the historical hierarchy ERC check runnable against the upstream QA
  checkout, with a missing fixture reported explicitly.
- [x] Reproduce the intermittent hierarchy ERC worker stack overflow and capture its stack.
- [x] Defer sheets linked in both directions to the forced pass and verify the hierarchy overflow regression.
- [x] Match KiCad's net names and pin membership on `bus_connection`.
- [x] Resolve the remaining extra multiple-net-names ERC finding on `bus_connection`.
- [x] Match KiCad's per-sheet net names on the dynamic power fixture.
- [x] Run external QA tests from one KiCad checkout using `KI2_QA_DIR`.
- [x] Match KiCad's library warning defaults and missing project library URI diagnostic.
- [x] Match the dynamic-power fixture's five ERC findings by rule, severity, and message.
- [x] Match default unit and pad suffixes in unnamed pin nets.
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
- [ ] Resolve remaining ERC differences on the QA corpus.
- [x] Format the `kicadsexpr`/`kicad` netlist through ported `XNODE::Format` and
  `KICAD_FORMAT::Prettify` (`src/kicad_format.rs`).
- [x] Fill the export-tree content KiCad emits on `bus_entries` (shared by XML and
  S-expression): `Sheetname`/`Sheetfile` component properties, `libsource` description,
  unit names (`A` not `R_1_1`), the `libraries` section, net class `Default`, and net
  `code` numbering (including implicit bus-member records and unannotated pin nets).
- [x] Preserve implicit bus-member subgraphs in the reduced net map with upstream
  `CONNECTION_SUBGRAPH::GetNetName()` empty names, so they consume net codes exactly like
  `generateBusAliasMembers()` and no longer shift later nets.
- [ ] Resolve the remaining 11/31 full `kicadsexpr` netlist diffs (`compare_netlists.py --full kicadsexpr`):
  sheet path ordering / sheet inclusion (`complex_hierarchy`, `test_global_promotion*`, `video`,
  `weak_vector_bus_disambiguation`), multi-unit `tstamps` UUID order (`complex_hierarchy_shared`,
  `test_multiunit_reannotate*`), and `hierarchical_component_classes`.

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
text brought all 486 nets into agreement with KiCad. Custom subpart
separator and numbering settings remain outside the unnamed-pin fix.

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

Work from top to bottom unless direct upstream comparison reveals a real prerequisite.

1. Connection-graph parity
   - move from reduced snapshot helpers toward fuller live graph ownership
   - the owner must cover exercised connection points, connected subgraphs, driver selection,
     item-to-subgraph lookup, resolved net names, and exporter-visible net ownership
   - once a shared graph owner exists for an exercised fact, move callers onto it instead of
     adding one-off scans
   - transition trigger:
     - reduced graph work has already clarified the needed exercised identity, driver, and
       exporter-visible facts
     - stop extending reduced carriers when those facts start getting duplicated across graph,
       ERC, export, or loader helpers
     - stop extending reduced carriers when a second major consumer would require their ownership
       footprint to grow again
   - freeze after:
     - no new callers to reduced whole-net rebuild helpers
     - no new duplicated resolved-name, driver, or pin-context carriers outside the shared graph
       owner
   - first replacement steps:
     1. introduce the first live `SCH_CONNECTION` analogue for exercised pin/label/sheet-pin
        ownership
     2. introduce the first `CONNECTION_SUBGRAPH` analogue for exercised connected-component
        ownership
     3. migrate one ERC query path to the live owner
     4. migrate one export/net-map query path to the live owner
     5. deprecate or delete the replaced reduced helper once the live owner serves that fact
   - current narrowed miss:
     - the exercised dynamic/local-power hierarchy chain is now covered by dedicated live-graph
       regressions and no longer leads the queue
     - the next concrete lower-layer gain is replacing reduced same-name/subgraph snapshot queries
       with live-owner reads on the shared graph boundary
     - the highest-value consumers are still label/no-connect/pin-not-connected ERC queries and
       exporter-visible net-map reads that project back through reduced subgraph snapshots

2. Remaining connection-backed shown-text exactness
   - keep this tied to graph/settings ownership, not ad hoc text-variable helpers

3. Loader / hierarchy 1:1 sign-off gaps
   - finish only the remaining ownership-visible gaps
   - do not expand loader convenience that re-derives graph-owned facts

4. Netlist / export connectivity parity
   - keep export consuming graph-owned net state
   - remaining CLI/report work is schema/config fidelity, not local connectivity rebuilds

5. Final parser diagnostic wording polish

6. Simulation-model parity last

## Blockers

Drawing-sheet text-vars:
- blocker:
  - no local equivalent of KiCad's full drawing-sheet item/view path
- unblock path:
  1. expand beyond reduced `tbtext`-only carrier
  2. model non-`tbtext` worksheet items
  3. port fuller drawing-sheet shown-text / painter semantics only as needed by the owning ERC path

Library-symbol ERC issues:
- blocker:
  - project table rows and filesystem URIs feed both library checks
  - full global library tables, plugins, and cache ownership remain unported
- unblock path:
  1. extend the project source layer to global table lookup and KiCad environment defaults
  2. route library reads through the adapter and cache as their exercised paths are ported

Footprint-link ERC issues:
- blocker:
  - no footprint-library / CvPcb-side subsystem exists yet
- unblock path:
  1. add reduced footprint-library table / project source layer
  2. add reduced footprint-link resolution for symbols with assigned footprints
  3. only then port the CvPcb-facing mismatch checks

Fuller pin-to-pin exactness:
- blocker:
  - reduced ERC settings support exists, but fuller marker ranking/selection exactness and the
    fuller live graph owner do not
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
