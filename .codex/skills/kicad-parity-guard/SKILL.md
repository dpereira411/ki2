---
name: kicad-parity-guard
description: Enforce the ki2 upstream-parity workflow for documentation, backlog discipline, and transitional-owner audits. Use when Codex is auditing or updating parser, loader, connectivity, ERC, export, worksheet, or related Rust routines against local upstream KiCad sources; when checking whether local-only transitional helpers are growing instead of being removed; or when updating inline parity comments, PARITY_INDEX.md, or PARITY_BACKLOG.md after upstream comparison.
---

# Kicad Parity Guard

Keep future work aligned with upstream-shaped internals. Use this skill when parity verification or parity documentation is the task, or when a new patch risks building more behavior on top of a transitional local carrier.

## Workflow

1. Read the local operating docs first:
   - `SCOPE.md` (Phase 1 scope and explicit non-goals)
   - `AGENTS.md` (Execution Discipline, Phase 1 Scope Gate, and ownership rules)
   - `determinism.md` (C++ non-determinism ledger and semantic test-oracle strategy)
   - `PARITY_BACKLOG.md`
   - `PARITY_INDEX.md`
   - `ARCHITECTURE_OWNERSHIP.md` when ownership is part of the question
   - `CLI_ROADMAP.md` when a change may drift into Phase 2+ (Agent Lane / PCB) surface area
2. Verify the target routine is **Phase 1 CLI-reachable** (`validate`, `erc`, non-SPICE `netlist`,
   `bom`, `python-bom`; see `tools/phase1_reachability.py`). Do not pick up SPICE/IBIS, Agent Lane,
   PCB, GUI/editor-only, or third-party CAD importer work unless explicitly requested.
3. Check `determinism.md` before chasing order or drop diffs: never port C++ stdlib internals,
   pointer-order artifacts, or UB.
4. Read the owning upstream KiCad routine before editing code or documentation.
5. Compare ownership, branch shape, mutation timing, accepted inputs, and failure behavior.
6. Update only the minimal documentation needed:
   - inline parity header on materially touched **owning routines** (`pub`/`pub(crate)`) or
     **`local-only-transitional`** functions (skip small private helpers and tests)
   - `PARITY_INDEX.md` when audit state or evidence changes
   - `PARITY_BACKLOG.md` only when a real executable blocker or ordering rule changes (keep under ~200 lines)
7. Check whether the local routine is `local-only-transitional`.
   - If yes, do not treat it as a valid long-term dependency target.
   - New work should either shrink that carrier, document its unblock path, or stay above it without increasing its ownership footprint.
8. Prefer documenting the real divergence directly instead of overstating parity.
9. Apply the transition thresholds from `AGENTS.md`:
   - discovery threshold: the reduced carrier already answered the architectural question
   - duplication threshold: the same fact is now maintained in more than one place
   - dependency threshold: a second major consumer or new feature would require the carrier to
     grow again
   - when one threshold is hit, stop extending the reduced carrier and move to the listed
     replacement path

## Transitional Guardrails

- Treat `local-only-transitional` code as tracked debt, not architecture.
- Do not let new agent-native functionality depend on a transitional owner when the missing upstream owner is the real blocker.
- If a helper exists only because the current Rust model is reduced, say what upstream owner should eventually replace it.
- If a transitional carrier has crossed a discovery, duplication, or dependency threshold, treat
  further expansion as the wrong direction unless the work is directly replacing it.
- If a subsystem is still transitional, allow:
  - parity work that makes the owner more upstream-shaped
  - documentation that clarifies the gap
  - narrow compat fixes that remove a parity mismatch
- If a subsystem is still transitional, avoid:
  - adding new callers that deepen the temporary ownership boundary
  - building unrelated agent-native features on top of the temporary carrier
  - copying graph-, hierarchy-, or settings-owned facts into another layer for convenience

Use the review checklist in `references/checklist.md` when deciding whether a local helper is being left behind.

## Documentation Rules

- Keep `AGENTS.md` short and operational.
- Keep `PARITY_BACKLOG.md` as the active queue and blocked-surface, not a narrative archive.
- Keep `PARITY_INDEX.md` as the compact routine ledger.
- Do not create new long-form parity notes when the information belongs in one of the existing docs.
- Apply touch-it-document-it to legacy routines that lack parity headers.

## Improve This Skill

Treat this skill as a maintained workflow, not a frozen artifact.

- If a real parity task exposes a repeated mistake, missing checklist item, weak trigger, or noisy audit step, update this skill as part of finishing the work.
- Prefer small, concrete improvements tied to observed failure modes in real upstream-comparison work.
- Keep the skill aligned with strict 1:1 parity goals:
  - stronger upstream-routine identification
  - better ownership checks
  - clearer transitional-carrier guardrails
  - more accurate documentation update rules
- Do not bloat the skill with general Rust advice or repo-wide prose that belongs in core docs.
- If a script or checklist proves misleading, tighten or remove it instead of preserving stale guidance.
- When improving this skill, also check whether `PARITY_INDEX.md`, `PARITY_BACKLOG.md`, or inline parity comments should be updated to match the improved workflow.

Use this rule of thumb:

- if the agent learned something reusable about doing real upstream 1:1 parity work, capture it here
- if the agent learned something routine-specific or backlog-specific, keep it in the repo docs instead

## Audit Helper

Run `scripts/find_missing_parity_headers.py` on the active files before and after a documentation pass. Arguments may be individual Rust files or directories (scanned recursively for `*.rs`):

```bash
python3 .codex/skills/kicad-parity-guard/scripts/find_missing_parity_headers.py src/parser.rs src/loader.rs
python3 .codex/skills/kicad-parity-guard/scripts/find_missing_parity_headers.py src/connectivity/reduced.rs src
```

Scope follows the tightened Touched Function Rule: only `pub`/`pub(crate)` owning routines, any function in `src/connectivity/reduced.rs`, and functions marked `local-only-transitional` are flagged; `#[cfg(test)]`/`mod tests` code, `#[test]` functions, test files, and small private helpers elsewhere are ignored. Findings are tagged `[pub]`, `[reduced.rs]`, or `[transitional]`, with a `# total:` summary on stderr.

The script is heuristic, not authoritative. Use it to find likely gaps, then verify against real ownership and upstream code before editing comments.

## Output Shape

When this skill is used for a documentation-only pass, report:
- which subsystem or routines were checked
- which upstream files/routines were sampled
- which local documentation files changed
- whether any parity claim had to be tightened
- whether tests were skipped because the work was documentation-only
