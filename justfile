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
