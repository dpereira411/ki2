# AGENTS

## Purpose

This repository is building a structural Rust port of KiCad behavior, not a merely
"KiCad-inspired" tool.

Short term:
- upstream-shaped internals for strict schematic parity

Long term:
- a KiCad-compatible CLI for agents across schematic, PCB, ERC, netlist, and BOM flows
- agent-native CLI commands layered on the same owning internals

Strategic rule:
- short-term parity work must strengthen the long-term agent CLI foundation

## Core Rules

1. Prefer literal upstream structure over cleaner local abstractions.
2. Port routine-by-routine in upstream order inside the active subsystem.
3. Every nontrivial behavior should map to a specific upstream routine or branch.
4. Do not silently accept unknown tokens or states that upstream would reject.
5. Do not introduce a neutral AST / later semantic-pass architecture where upstream validates while
   constructing domain objects.
6. When the local model is too reduced for upstream semantics, expand it instead of normalizing the
   difference away.
7. Treat current local code as transitional unless it clearly mirrors an upstream routine.
8. Judge compatibility by code flow, accepted grammar, error cases, version gates, ownership, and
   mutation timing, not only by plausible output.
9. A feature is done only when its local owning code flow intentionally aligns with upstream, or
   the remaining gap is explicitly blocked in `PARITY_BACKLOG.md`.
10. Ownership must match upstream: do not let ERC, export, or loaders re-derive facts that belong
    to parser, hierarchy, libraries, or the connection graph.
11. `local-only-transitional` routines are not valid long-term dependency targets for new
    agent-native features. New work may use them only to remove a parity gap, shrink the
    transitional carrier, or stay above it without increasing its ownership footprint.
12. Move off a reduced/transitional carrier once it stops buying down uncertainty and starts
    duplicating owned facts, accumulating major downstream consumers, or requiring expanded
    ownership for new work.

## Strict Mode

1. Do not stop while meaningful executable parity work remains in `PARITY_BACKLOG.md`.
2. Stay in execution mode, not reporting mode.
3. Prefer whole routines or tightly related routine clusters over micro-patches.
4. Do not treat passing tests, a clean tree, or a successful commit as completion.
5. After a completed work unit, continue directly into the next backlog item unless the backlog is
   exhausted or a real blocker exists.
6. If a blocker is real, record the concrete unblock path in `PARITY_BACKLOG.md`. When the
   active goal includes resolving that blocker, execute the next authorized unblock step.
7. When strict ERC/net naming/export parity is the active goal, connection-graph parity is a
   primary workstream, not a side task.
8. If the current direction is becoming transitional churn, change course toward the cleaner
   upstream-shaped path.
9. After a successful work-unit commit, push that commit upstream before continuing unless a real
   blocker prevents pushing.
10. Use the upstream test baseline (`TEST_PARITY.md`, `test_port_inventory/*.tsv`) to sequence
    work: prefer code-areas that flip a `baseline-fail` case or unblock `blocked` cases over
    cosmetic or unmeasured performance work. Do not retune test expectations or add production
    structure only to satisfy a test; port the owning upstream routine from source.

## Native Evidence

Keep porting source-defined behavior while verification is open. If a case blocks
production migration, record it in `PARITY_BACKLOG.md` and continue with routines
that can be verified using explicit inputs.

For each work unit, name the upstream routine and port it from source. Use LLDB or a
scoped native diagnostic only when you can name a runtime fact that source review and
local tests leave unresolved and explain what that fact would change in the port or
its acceptance. If you cannot name both, keep porting the next source-defined routine.
For a justified probe, identify the upstream branch, fixture, and observation to
capture. Reuse existing captures and bound new attempts by time and breakpoint hits.

## Touched Function Rule

Every materially touched nontrivial function should carry a short comment covering:
- upstream routine or branch, or `none`
- `parity_status`: `same`, `partial`, `blocked`, or `local-only`
- if `local-only`, whether it is transitional or permanent
- concrete remaining divergence
- why the helper exists if it is not a 1:1 upstream routine
- what removes it if it is transitional

Legacy rule:
- older parity-relevant functions without this header are undocumented debt
- if a patch materially touches such a function, adding the header is part of completing the work
- if the function cannot yet be mapped confidently, mark it `local-only` or `blocked` instead of
  inventing a weak upstream mapping

Suggested template:

```rust
// upstream: SCH_IO_KICAD_SEXPR_PARSER::ParseFoo or none
// parity_status: same | partial | blocked | local-only
// local_kind: upstream-native | local-only-transitional | local-only-permanent
// divergence: none, or a short concrete mismatch
// local_only_reason: none, or why the helper exists
// replaced_by: none, or the upstream-shaped owner that should replace this helper
// remove_when: none, or the concrete condition that removes the transitional helper
```

## Workflow

1. Identify the exact upstream routine(s) being ported.
2. Read the upstream routine and its callers. Choose the next routine or branch in upstream
   execution order. Use fixture mismatches to locate gaps in the source port.
3. Port the owning routine and review the local branches and state transitions against upstream.
4. Verify the port with focused regressions and applicable upstream tests. Copy any missing
   upstream test sources, fixtures, and expected outputs into the revisioned snapshot under
   `tests/upstream/kicad/` and use repository-relative paths. Map each applicable case in
   `TEST_PARITY.md` / `test_port_inventory/*.tsv`, port missing assertions, and record partial
   or blocked cases with the exact missing assertion and the next step. Treat the baseline's
   `baseline-fail` and `blocked` rows as prioritization evidence, not as a TDD design driver.
5. Run `cargo test`.
6. Commit substantial parity work.
7. Push the commit upstream before continuing to the next work unit unless a real blocker prevents
   pushing.

When work touches command surfaces:
1. confirm the owning internal subsystem first
2. keep compatibility-lane behavior separate from agent-lane projections
3. do not let CLI convenience paths become new owners of connectivity, library, occurrence, or
   export facts

Transition triggers for `local-only-transitional` code:
1. discovery threshold:
   - the reduced carrier has already clarified the required identity, ownership, or branch shape
2. duplication threshold:
   - the same fact is now being maintained in more than one subsystem or helper path
3. dependency threshold:
   - a second major consumer or a new feature would need the transitional carrier to grow again

When one of those thresholds is reached, stop extending the reduced carrier and move to the
upstream-shaped owner path recorded in `PARITY_BACKLOG.md`.

## Source Of Truth

- upstream KiCad code is the authority on parser, loader, connectivity, ERC, and export behavior
- local upstream KiCad working tree for direct routine comparison: `/Users/Daniel/Desktop/kicad`
- `PARITY_BACKLOG.md`: active backlog, blockers, sign-off criteria
- `PARITY_INDEX.md`: routine ledger
- `ARCHITECTURE_OWNERSHIP.md`: ownership boundaries
- `CLI_ROADMAP.md`: compatibility-lane vs agent-lane command planning

## Avoid

- "Rustier" redesigns that obscure upstream control flow
- generic catch-all helpers where upstream has specialized routines
- silent skips for unsupported nested constructs
- local command convenience that creates parallel ownership paths
- detailed parity trivia in `AGENTS.md` instead of the purpose-built docs above
