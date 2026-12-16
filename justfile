set positional-arguments

default:
    just --list

run:
    cargo run

build:
    cargo build

check:
    cargo check

test:
    env -u SPICE_LIB_DIR -u KICAD10_SYMBOL_DIR -u KICAD10_FOOTPRINT_DIR -u KICAD10_3DMODEL_DIR -u KICAD10_3RD_PARTY KICAD_CONFIG_HOME=/nonexistent-ki2-config KICAD_DOCUMENTS_HOME=/nonexistent-ki2-docs cargo test

test-host:
    cargo test -- --include-ignored

fmt:
    cargo fmt

clippy:
    cargo clippy --all-targets --all-features -- -D warnings

# ci: hermetic gate — backlog-size guard, warnings-denied check, and the
# full test suite under a poisoned host environment (populated temp dirs
# for every KiCad host-config/library variable the loader consults), so
# host state can never silently leak into test outcomes.
ci:
    #!/bin/sh
    set -eu
    echo "==> backlog guard: PARITY_BACKLOG.md <= 250 lines"
    lines=$(wc -l < PARITY_BACKLOG.md | tr -d ' ')
    if [ "$lines" -gt 250 ]; then
        echo "PARITY_BACKLOG.md has $lines lines (limit 250); move resolved history to PARITY_BACKLOG_ARCHIVE.md" >&2
        exit 1
    fi
    echo "    ok ($lines lines)"
    poison=$(mktemp -d "${TMPDIR:-/tmp}/ki2-ci-poison.XXXXXX")
    trap 'rm -rf "$poison"' EXIT INT TERM
    mkdir -p "$poison/config" "$poison/documents" "$poison/spice" "$poison/symbols"
    for d in config documents spice symbols; do
        echo "ki2 ci poison: host environment must not leak into tests" > "$poison/$d/ki2-poison-marker.txt"
    done
    echo ".model poison R(r=1)" > "$poison/spice/poison.spice"
    export KICAD_CONFIG_HOME="$poison/config"
    export KICAD_DOCUMENTS_HOME="$poison/documents"
    export SPICE_LIB_DIR="$poison/spice"
    export KICAD10_SYMBOL_DIR="$poison/symbols"
    unset KICAD10_FOOTPRINT_DIR KICAD10_3DMODEL_DIR KICAD10_3RD_PARTY
    export RUSTFLAGS="-D warnings"
    echo "==> cargo fetch --locked (populates cache for offline steps)"
    cargo fetch --locked
    echo "==> cargo check --all-targets (-D warnings)"
    cargo check --all-targets --offline --locked
    echo "==> cargo test --offline --locked (poisoned host environment)"
    cargo test --offline --locked
    echo "==> ci: all gates passed"
