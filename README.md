# ki2

A structural Rust port of KiCad's schematic (Eeschema) pipeline.

- **Phase 1 (active):** `kicad-cli`-compatible `validate`, `erc`, non-SPICE `netlist`, `bom`, and `python-bom`.
- **Phase 2+ (out of scope for Phase 1):** Agent-lane design snapshot/edit commands and PCB flows. SPICE/IBIS simulation is also out of scope for Phase 1 (existing sim code is frozen).

## Commands

```sh
ki2 validate <path> [--tree]
ki2 erc <path> [--output <path>] [--format <report|json>] [--units <in|mm|mils>] \
        [--severity-all] [--severity-error] [--severity-warning] [--severity-exclusions] \
        [--exit-code-violations]
ki2 netlist <path> [--output <path>] \
            [--format <kicad|kicadsexpr|xml|kicadxml|cadstar|pads|orcadpcb2|allegro>] \
            [--variant <name>]
ki2 bom <path> [--output <path>] [--variant <name>]... [--preset <name>] [--format-preset <name>] \
        [--fields <list>] [--labels <list>] [--group-by <list>] [--sort-field <name>] \
        [--sort-asc] [--filter <text>] [--exclude-dnp] [--field-delimiter <s>] \
        [--string-delimiter <s>] [--ref-delimiter <s>] [--ref-range-delimiter <s>] \
        [--keep-tabs] [--keep-line-breaks]
ki2 python-bom <path> [--output <path>]
```

## Development

```sh
cargo build
just test                           # hermetic suite (scrubbed host KiCad/SPICE env)
cargo test                          # hermetic default suite against bundled fixtures
just test-host                      # includes #[ignore] tests requiring installed KiCad libraries
cargo clippy --all-targets --all-features
```

Differential netlist comparison against an installed `kicad-cli`:

```sh
python3 tests/compare_netlists.py --full kicadsexpr
```

## Project Docs

- [SCOPE.md](SCOPE.md) — Phase 1 scope and non-goals
- [AGENTS.md](AGENTS.md) — parity rules, execution discipline, and workflow
- [ARCHITECTURE_OWNERSHIP.md](ARCHITECTURE_OWNERSHIP.md) — subsystem ownership boundaries
- [determinism.md](determinism.md) — C++ non-determinism ledger and semantic test-oracle strategy
- [CLI_ROADMAP.md](CLI_ROADMAP.md) — Phase 1 compatibility lane vs. Phase 2+ roadmap
- [PARITY_BACKLOG.md](PARITY_BACKLOG.md) — active Phase 1 priorities, blockers, and sign-off criteria
- [PARITY_INDEX.md](PARITY_INDEX.md) — routine-level parity ledger
- [TEST_PARITY.md](TEST_PARITY.md) — upstream KiCad test mapping
