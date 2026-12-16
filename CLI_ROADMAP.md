# CLI Roadmap

This file tracks the intended command-surface shape so parity work remains tied to product value.

The repository has two command lanes built on one upstream-shaped engine.

## Phase 1 (Active): Compatibility Lane

These commands are the active Phase 1 scope and should stay close to KiCad CLI behavior whenever
the underlying owning subsystem is ready:

- schematic validation (`validate`)
- schematic ERC (`erc`)
- non-SPICE schematic netlist export (`netlist`: `kicadsexpr`, `kicadxml`, `cadstar`, `pads`, `orcadpcb2`, `allegro`)
- BOM export (`bom`, `python-bom`)
- machine-readable JSON/report outputs where semantic parity is an explicit goal

Out of scope for Phase 1: SPICE/IBIS simulation, PCB commands, and Agent Lane commands.

Compatibility-lane commands should not drift just because a richer agent contract would be more
convenient. If a richer contract is needed, defer it to Phase 2+ (Agent Lane).

## Phase 2+ (Out of Scope for Phase 1): Agent Lane & PCB

These commands are **not part of Phase 1** and should not be started until Phase 1 is signed off
or explicitly requested by the user. When built, they will read from the same internal owners.

### First Planned Agent-Native Read Command

Single design snapshot JSON command:
- one command that emits a deterministic JSON view of the full design state available to the
  engine
- intended contents:
  - schematic structure
  - resolved libraries and provenance
  - symbol and pin information
  - connectivity and resolved net naming
  - BOM-relevant data
  - validation-facing detail useful to agents

Important rule:
- this snapshot is an external projection, not a new owner of any fact

### Later Planned Agent-Native Write / Edit Commands

Examples:
- place symbol
- place wire
- connect wire
- rotate item
- change symbol properties
- other actions that are currently UI-only in KiCad

These commands should mutate the same owning state and trigger the same recompute/update flow that
the engine relies on for parity-sensitive read/export/ERC paths.

## Contract Priorities

For both lanes, especially the agent lane:
- deterministic ordering
- stable exit-code behavior
- stable machine-readable error/diagnostic identity
- versioned schemas for richer JSON contracts

## Testing Implications

The command roadmap requires:
- focused fixture tests for parity-relevant branches
- subsystem integration tests
- real-project regression packs
- differential comparisons against upstream KiCad where practical
