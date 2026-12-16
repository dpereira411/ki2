# Architecture Ownership

This file records the major ownership boundaries that future parity and CLI work must preserve.

The goal is not just "where a fact is currently convenient to compute." The goal is to keep the
same owner, or the closest honest local analogue, that upstream KiCad uses.

## Core Rule

Once a fact has an owning subsystem, consumers should read it from that owner rather than
re-deriving it in parallel.

Do not let CLI projection code, ERC helpers, export helpers, or temporary loaders become shadow
owners of facts that belong to parser, hierarchy, library, or connection-graph layers.

## Current Major Owners

### Parser

Owns:
- token consumption
- accepted grammar
- parse-time validation that upstream performs while constructing objects
- parser-owned IDs and parser-time object construction timing

Must not be reconstructed later by:
- loader
- ERC
- export
- CLI projection code

### Loader / Hierarchy

Owns:
- loaded sheet tree
- occurrence state
- current-sheet state
- selected sheet path
- page-number and page-count propagation
- hierarchy-wide page-ref refresh inputs

Must not be reconstructed later by:
- ERC
- export
- agent snapshot/projection commands

### Library Resolution

Owns:
- library table/source resolution
- external symbol-library lookup
- external footprint-library lookup
- loaded symbol-library identity and provenance
- library-backed metadata needed by downstream symbol, BOM, and validation flows

Must not be reconstructed later by:
- ERC issue checks
- BOM/export helpers
- agent-facing JSON snapshot code

### Connection Graph

Owns:
- electrical connectivity
- subgraph grouping
- driver selection
- resolved full net names
- resolved short net names
- netclass ownership for connected items
- item-to-subgraph or item-to-connection lookup

Must not be reconstructed later by:
- ERC one-off scans
- export-specific net rebuilds
- shown-text helpers once a shared graph owner exists
- agent snapshot code

### ERC

Consumes:
- hierarchy-owned state
- library-owned state
- graph-owned state
- ERC settings owned by project/config carriers

Owns:
- ERC rule execution
- marker/diagnostic production
- report projection

Must not become owner of:
- connectivity
- net naming
- occurrence state
- library resolution

### Export / BOM / Snapshot Projection

Consumes:
- parser-owned facts
- hierarchy-owned facts
- library-owned facts
- graph-owned facts
- ERC-owned diagnostics where relevant

Owns:
- formatting and projection of already-owned state into external contracts

Must not become owner of:
- connectivity
- library lookup
- sheet/current-page state
- net naming

## Product Lanes

There are two command lanes sharing one engine:

- compatibility lane (**Phase 1 — active**):
  - KiCad-compatible CLI behavior (`validate`, `erc`, non-SPICE `netlist`, `bom`, `python-bom`)
- agent lane (**Phase 2+ — out of scope for Phase 1**):
  - richer machine-facing commands that intentionally go beyond KiCad CLI

The engine underneath both lanes should reuse the same owners. When Phase 2+ begins, the agent
lane may expose more data and operations, but it must not create parallel ownership paths.

## Transitional Carriers

Reduced or snapshot carriers are acceptable only when they unblock progress toward the owning
upstream subsystem.

Every transitional carrier should answer:
- what upstream owner it is standing in for
- what still differs
- what removes the need for it

If those answers are unclear, the carrier is likely turning into accidental architecture.
