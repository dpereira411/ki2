# CLI Roadmap

This file tracks the intended command-surface shape so parity work remains tied to product value.

The repository has two command lanes built on one upstream-shaped engine.

## Compatibility Lane

These commands should stay close to KiCad CLI behavior whenever the underlying owning subsystem is
ready:

- schematic ERC
- schematic netlist export
- BOM-related export paths
- PCB-related commands as the owning internals become available
- machine-readable JSON outputs where parity is an explicit goal

Compatibility-lane commands should not drift just because a richer agent contract would be more
convenient. If a richer contract is needed, put it in the agent lane instead.

## Agent Lane

These commands intentionally go beyond KiCad CLI, but must still read from the same internal
owners.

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
