# Parity Review Checklist

Use this checklist before accepting a parity documentation patch or before building new work on a local helper.

## Routine Check

- Which exact upstream KiCad routine owns this behavior?
- Is the local routine upstream-native, local-only-transitional, or local-only-permanent?
- Does the inline comment state the real divergence, not just broad similarity?
- If the routine is local-only, does the comment say why it exists?

## Ownership Check

- Which subsystem owns the fact in upstream?
- Is the same fact owned locally by the same subsystem?
- Is any downstream code re-deriving that fact for convenience?
- Would a new caller deepen a temporary local carrier instead of moving toward the upstream owner?

## Transitional Check

- Is the routine or module still marked `local-only-transitional`?
- If yes, what upstream owner should replace it?
- What condition removes it?
- Does the new work shrink or replace it, or does it make it harder to remove?

If the answer is “it makes it harder to remove,” stop and redirect the work.

## Ledger Check

- Does `PARITY_INDEX.md` need updated evidence or notes?
- Does `PARITY_BACKLOG.md` need a new blocker or ordering rule?
- Does the touched file now need a missing parity header?

## Scope & Determinism Check

- Is the routine reachable from a Phase 1 CLI entrypoint (`validate`, `erc`, non-SPICE `netlist`, `bom`, `python-bom`)?
- Does it avoid out-of-scope Phase 1 areas (SPICE/IBIS, Agent Lane, PCB, GUI-only, third-party CAD importers)?
- Does any mismatch trace to C++ non-determinism, stdlib tie-breaking, or UB (`determinism.md`)? If so, record it and handle it in the test oracle instead of emulating it.
- Is this documentation-only work? If yes, avoid source behavior changes; if no, keep the implementation tied to the same upstream owner described in the comment.
