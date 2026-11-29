#!/usr/bin/env bash
# SPDX-License-Identifier: GPL-3.0-or-later
# Unit, integration, property, and widget test lanes (shared-build-dir safe).

set -euo pipefail

script_dir=$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")" && pwd)
repo_root=$(cd -- "$script_dir/.." && pwd)
cd "$repo_root"

TEMP_SCOPE=./scripts/with-temp-scope.sh

mode=${1-}
[[ -n "$mode" ]] || { echo "usage: $0 all | unit | int | pkg | prop | prop-deep | widget | widget-headless | widget-shard | search-retirement-release | workspace-row-states [flags...]" >&2; exit 2; }
shift

pkg=${INVOWK_FLAG_PKG:-${PKG:-lushtext-ui}}
filter=${INVOWK_FLAG_FILTER:-${FILTER:-}}
cases=${INVOWK_FLAG_CASES:-${PROPTEST_DEEP_CASES:-512}}
shard=${INVOWK_FLAG_SHARD:-${WIDGET_SHARD:-all}}
measure=${INVOWK_FLAG_MEASURE:-${WIDGET_MEASURE:-}}
serial=${INVOWK_FLAG_SERIAL:-}
widget_parallel=${WIDGET_PARALLEL:-1}
if [[ "$serial" == "true" || "$serial" == "1" ]]; then
    widget_parallel=0
fi

while [[ $# -gt 0 ]]; do
    case "$1" in
        --pkg) [[ $# -ge 2 ]] || { echo "missing value for $1" >&2; exit 2; }; shift; pkg=${1-}; shift ;;
        --filter) [[ $# -ge 2 ]] || { echo "missing value for $1" >&2; exit 2; }; shift; filter=${1-}; shift ;;
        --cases) [[ $# -ge 2 ]] || { echo "missing value for $1" >&2; exit 2; }; shift; cases=${1-}; shift ;;
        --shard) [[ $# -ge 2 ]] || { echo "missing value for $1" >&2; exit 2; }; shift; shard=${1-}; shift ;;
        --measure) [[ $# -ge 2 ]] || { echo "missing value for $1" >&2; exit 2; }; shift; measure=${1-}; shift ;;
        --serial) widget_parallel=0; shift ;;
        *) echo "unknown flag '$1' for test-tasks.sh $mode" >&2; exit 2 ;;
    esac
done

has_nextest=0
if command -v cargo-nextest >/dev/null 2>&1; then
    has_nextest=1
fi

run_non_widget() {
    local -a extra=()
    if [[ -n "$filter" ]]; then
        extra=(-- "$filter")
    fi
    if [[ "$has_nextest" -eq 1 ]]; then
        "$TEMP_SCOPE" nextest -- cargo nextest run --workspace "${extra[@]}"
    else
        "$TEMP_SCOPE" cargo-test -- cargo test --workspace --lib --bins --test integration "${extra[@]}"
    fi
}

run_unit() {
    local -a extra=()
    if [[ -n "$filter" ]]; then
        extra=(-- "$filter")
    fi
    if [[ "$has_nextest" -eq 1 ]]; then
        "$TEMP_SCOPE" nextest -- cargo nextest run --workspace --lib "${extra[@]}"
    else
        "$TEMP_SCOPE" cargo-test -- cargo test --workspace --lib "${extra[@]}"
    fi
}

run_int() {
    local -a extra=()
    if [[ -n "$filter" ]]; then
        extra=(-- "$filter")
    fi
    if [[ "$has_nextest" -eq 1 ]]; then
        "$TEMP_SCOPE" nextest -- cargo nextest run --workspace --test integration "${extra[@]}"
    else
        "$TEMP_SCOPE" cargo-test -- cargo test --workspace --test integration "${extra[@]}"
    fi
}

run_pkg() {
    local -a extra=()
    if [[ -n "$filter" ]]; then
        extra=(-- "$filter")
    fi
    echo "Running unit tests on package ${pkg}${filter:+ matching [$filter]}..."
    if [[ "$has_nextest" -eq 1 ]]; then
        "$TEMP_SCOPE" nextest-pkg -- cargo nextest run -p "$pkg" --lib "${extra[@]}"
    else
        "$TEMP_SCOPE" cargo-test-pkg -- cargo test -p "$pkg" --lib "${extra[@]}"
    fi
}

run_prop() {
    "$TEMP_SCOPE" property -- cargo nextest run -p lushtext-model -p lushtext-services -p lushtext-ui -p gtk-lush-widgets --features property-tests --test properties --profile property
    "$TEMP_SCOPE" property-widgets-lib -- cargo nextest run -p gtk-lush-widgets --features property-tests --lib --profile property
    "$TEMP_SCOPE" property-settle -- cargo nextest run -p gtk-lush-settle --features property-tests --lib --profile property
}

widget_preflight() {
    if [[ "$widget_parallel" != "0" ]]; then
        ./scripts/with-memory-cap.sh --preflight "${WIDGET_BUILD_MEMORY_MAX:-16G}"
        ./scripts/with-memory-cap.sh --preflight "${WIDGET_SHARD_MEMORY_MAX:-2G}"
    fi
}

run_widget() {
    local retries=${1:-0}
    local -a filter_args=()
    if [[ -n "$filter" ]]; then
        filter_args=(-- "$filter")
    fi
    if [[ "$widget_parallel" == "0" ]]; then
        if [[ "$retries" -eq 1 ]]; then
            ./scripts/run-widget-tests.sh --headless --retries 1 "${filter_args[@]}"
        else
            ./scripts/run-widget-tests.sh --headless "${filter_args[@]}"
        fi
    else
        if [[ "$retries" -eq 1 ]]; then
            ./scripts/widget-shards.py parallel --retries 1
        else
            ./scripts/widget-shards.py parallel
        fi
    fi
}

case "$mode" in
    all)
        echo "Running all tests..."
        widget_preflight
        run_non_widget
        run_widget 1
        ;;
    unit)
        echo "Running unit tests..."
        run_unit
        ;;
    int)
        echo "Running integration tests..."
        run_int
        ;;
    pkg)
        run_pkg
        ;;
    prop)
        echo "Running bounded property tests..."
        run_prop
        ;;
    prop-deep)
        echo "Running deep property tests with $cases generated cases per property..."
        export LUSHTEXT_PROPTEST_CASES="$cases"
        run_prop
        ;;
    widget)
        echo "Running widget tests..."
        widget_preflight
        run_widget 0
        ;;
    widget-headless)
        echo "Running widget tests under mutter --headless..."
        widget_preflight
        run_widget 1
        ;;
    widget-shard)
        if [[ -n "$measure" ]]; then
            ./scripts/widget-shards.py run "$shard" --measure "$measure"
        else
            ./scripts/widget-shards.py run "$shard"
        fi
        ;;
    search-retirement-release)
        echo "Running search-retirement proof with debug assertions disabled..."
        CARGO_PROFILE_TEST_DEBUG_ASSERTIONS=false ./scripts/run-widget-tests.sh --headless -- --exact search_panel::test_search_retirement_categories_release_actual_ownership_over_bounded_turns
        ;;
    workspace-row-states)
        echo "Running focused workspace file-row state widget tests..."
        ./scripts/run-widget-tests.sh --headless --retries 1 -- workspace_row_state
        ;;
    *)
        echo "unknown test mode '$mode'" >&2
        exit 2
        ;;
esac
