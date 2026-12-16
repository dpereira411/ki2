# ki2

A structural Rust port of KiCad's schematic (Eeschema) pipeline, designed to power:

1. **Compatibility lane** — `kicad-cli`-compatible schematic validation, ERC, netlist export, and BOM export.
2. **Agent lane** (planned) — deterministic machine-facing design snapshot and edit commands sharing the same internal owners.

## Commands

```sh
ki2 validate <path> [--tree]
ki2 erc <path> [--output <path>] [--format <report|json>] [--units <in|mm|mils>] \
        [--severity-all] [--severity-error] [--severity-warning] [--severity-exclusions] \
        [--exit-code-violations]
ki2 netlist <path> [--output <path>] \
            [--format <kicad|kicadsexpr|xml|kicadxml|cadstar|pads|orcadpcb2|spice|spicemodel|allegro>] \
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
cargo test                          # hermetic suite against bundled fixtures
cargo test -- --include-ignored     # includes tests requiring installed KiCad libraries
cargo clippy --all-targets --all-features
```

Differential netlist comparison against an installed `kicad-cli`:

```sh
python3 tests/compare_netlists.py --full kicadsexpr
```

## Project Docs

- [SCOPE.md](SCOPE.md) — project goal and non-goals
- [ARCHITECTURE_OWNERSHIP.md](ARCHITECTURE_OWNERSHIP.md) — subsystem ownership boundaries
- [CLI_ROADMAP.md](CLI_ROADMAP.md) — compatibility lane vs. agent lane roadmap
- [PARITY_BACKLOG.md](PARITY_BACKLOG.md) — active priorities, blockers, and sign-off criteria
- [PARITY_INDEX.md](PARITY_INDEX.md) — routine-level parity ledger
- [TEST_PARITY.md](TEST_PARITY.md) — upstream KiCad test mapping
