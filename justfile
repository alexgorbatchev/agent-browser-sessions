default:
    @just --list

setup:
    cargo fetch --locked

run:
    docker compose up --build

cli *args:
    cargo run --locked -p agent-browser-sessions -- {{args}}

fmt:
    cargo fmt --all

check:
    cargo fmt --all -- --check
    cargo clippy --locked --workspace --all-targets -- -D warnings
    cargo test --locked --workspace

build:
    cargo build --locked --workspace --release
