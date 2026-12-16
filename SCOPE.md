# Scope

**Phase 1 Goal:** Build a KiCad-compatible schematic CLI on a structural Rust port of KiCad's Eeschema behavior for:
- `validate`
- `erc`
- `netlist` (non-SPICE formats: `kicad`/`kicadsexpr`, `xml`/`kicadxml`, `cadstar`, `pads`, `orcadpcb2`, `allegro`)
- `bom` and `python-bom`

**Inputs and outputs:** KiCad schematic/project files; parity diagnostics and supported Phase 1 schematic, ERC, netlist, and BOM outputs. See `AGENTS.md` for ownership and execution rules, and `determinism.md` for handling C++ non-determinism.

**Out of scope for Phase 1:**
- SPICE / IBIS simulation and simulation netlist export (existing `src/sim.rs` / `src/spice_grammar.rs` / `tests/sim.rs` are frozen)
- Agent Lane commands (Phase 2+; see `CLI_ROADMAP.md`)
- PCB commands and PCB-side subsystems (Phase 2+)
- GUI / editor-only flows (save-as, undo/redo, interactive placement, annotation UI)
- Third-party non-KiCad CAD importers (Altium, EasyEDA, EAGLE, gEDA, CADSTAR importers)
- Component sourcing
- Reproducing C++ non-determinism, stdlib-specific tie-breaking, or undefined behavior (see `determinism.md`)
