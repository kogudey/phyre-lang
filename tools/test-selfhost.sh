#!/bin/bash
# Runs the tests of the `pplc` command with the compiler written in PPL.
#
# Usage: tools/test-selfhost.sh [--debug]
#   --debug  build the compiler in Rust without optimization
#
# It builds the compiler in Rust, builds `selfhost/` with it, and then runs
# the tests listed in TESTS with the result, through PPLC_TEST_BIN.
# Exit code: 0 when every test passed, 1 when one failed, 2 when something
# could not be built or the usage is wrong.
set -u

readonly TESTS=(cli projects c_library dsl examples fmt lsp programs html net http restricted translate site ocak ui profile spec_examples)

WORK=""

clean_up() {
    if [[ -n "$WORK" ]]; then
        command rm -f -- "$WORK/pplc-ppl"
        rmdir -- "$WORK"
    fi
}

main() {
    local root build profile="release" flags=(--release) pplc failed=() t
    case "${1:-}" in
        "") ;;
        --debug)
            profile="debug"
            flags=()
            ;;
        *)
            echo "usage: tools/test-selfhost.sh [--debug]" >&2
            return 2
            ;;
    esac
    root=$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd) || return 2
    cd "$root" || return 2
    if ! command -v cargo >/dev/null; then
        echo "test-selfhost: cargo is not installed" >&2
        return 2
    fi

    cargo build --offline --locked "${flags[@]}" -p pplc || return 2
    # Where cargo builds: `target-dir` of .cargo/config.toml, or CARGO_TARGET_DIR.
    build=$(cargo metadata --offline --locked --no-deps --format-version 1 |
        sed -n 's/.*"target_directory":"\([^"]*\)".*/\1/p')
    if [[ -z "$build" ]]; then
        echo "test-selfhost: cargo did not say where it builds" >&2
        return 2
    fi
    pplc="$build/$profile/pplc"
    WORK=$(mktemp -d) || return 2
    trap clean_up EXIT
    (cd selfhost && "$pplc" -c . -o "$WORK/pplc-ppl") || return 2

    for t in "${TESTS[@]}"; do
        echo "== $t"
        if ! PPLC_TEST_BIN="$WORK/pplc-ppl" cargo test --offline --locked "${flags[@]}" -p pplc --test "$t"; then
            failed+=("$t")
        fi
    done

    if [[ ${#failed[@]} -gt 0 ]]; then
        echo "FAILED with the compiler written in PPL: ${failed[*]}"
        return 1
    fi
    echo "OK: all ${#TESTS[@]} test files pass with the compiler written in PPL"
}

main "$@"
