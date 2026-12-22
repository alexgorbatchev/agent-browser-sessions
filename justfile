mod dashboard 'dashboard/justfile'
mod browser-tests 'tests/dashboard/justfile'

default:
    @just --list

setup:
    cargo fetch --locked
    just dashboard setup
    just browser-tests setup

run:
    docker compose up --build

cli *args:
    cargo run --locked -p agent-browser-sessions -- {{ args }}

fmt:
    cargo fmt --all
    just dashboard fmt

test:
    cargo test --locked --workspace
    just dashboard test
    just browser-tests test

# Select tests against a merge base, including local changes and both sides of renames.
[positional-arguments]
test-affected base="origin/main" scope="all" browser="test":
    #!/usr/bin/env bash
    set -euo pipefail
    case "$2" in all|ui|dashboard|browser-tests) ;; *) echo "Unknown scope: $2" >&2; exit 1 ;; esac
    case "$3" in test|coverage) ;; *) echo "Unknown browser check: $3" >&2; exit 1 ;; esac
    base=$(git merge-base HEAD "$1")
    paths=$(git diff --name-only --no-renames "$base")
    paths+=$'\n'$(git ls-files --others --exclude-standard)
    selected=false
    matches() { grep -Eq "$1" <<< "$paths"; }
    if [[ "$2" == all ]]; then
        packages=()
        if matches '^(Cargo\.(toml|lock)|crates/cli/|skills/)'; then packages+=(-p agent-browser-sessions); fi
        if matches '^(Cargo\.(toml|lock)|crates/server/)'; then packages+=(-p agent-browser-sessions-server); fi
        if ((${#packages[@]})); then
            echo "Rust package inputs changed: ${packages[*]}"
            cargo test --locked "${packages[@]}"
            selected=true
        fi
    fi
    if [[ "$2" != browser-tests ]] && matches '^(dashboard/|justfile$|\.github/workflows/dashboard\.yml$)'; then
        if matches '^(justfile|\.github/workflows/dashboard\.yml|dashboard/(\.storybook/|[^/]+$|src/styles\.css))' || ! git diff --quiet --no-renames --diff-filter=D "$base" -- dashboard; then
            echo 'Dashboard configuration or module graph changed, running all stories'
            just dashboard test
        else
            echo 'Running stories related to changed dashboard modules'
            just dashboard test --changed "$base" --passWithNoTests
        fi
        selected=true
    fi
    if [[ "$2" != dashboard ]] && grep -Ev '^dashboard/src/components/stories/' <<< "$paths" | grep -E '^(web/|tests/dashboard/|dashboard/(src/|scripts/|bun\.lock|package\.json|tsconfig\.json|justfile)|justfile$|\.github/workflows/dashboard\.yml$)' >/dev/null; then
        echo 'Browser bundle or fixture inputs changed, running browser tests'
        just browser-tests "$3"
        selected=true
    fi
    if [[ "$selected" == false ]]; then echo 'No affected tests'; fi

check:
    cargo fmt --all -- --check
    cargo clippy --locked --workspace --all-targets -- -D warnings
    cargo test --locked --workspace
    just dashboard check
    just browser-tests check

build:
    cargo build --locked --workspace --release
    just dashboard build
