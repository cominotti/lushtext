#!/usr/bin/env bash
# SPDX-License-Identifier: GPL-3.0-or-later
# Shared driver for smoke builds and live smoke lanes.

set -euo pipefail

script_dir=$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")" && pwd)
repo_root=$(cd -- "$script_dir/.." && pwd)
cd "$repo_root"

TEMP_SCOPE=./scripts/with-temp-scope.sh
SMOKE_TARGET_DIR=${SMOKE_TARGET_DIR:-target/smoke}
SMOKE_PROFILE_DEBUG=${SMOKE_PROFILE_DEBUG:-0}

build_debug() {
    echo "Building LushText (debug)..."
    cargo build
}

build_read_faults() {
    echo "Building the smoke-read-faults smoke binary..."
    mkdir -p "$(dirname -- "$SMOKE_TARGET_DIR")"
    exec 9>"${SMOKE_TARGET_DIR}.lock"
    flock 9
    CARGO_PROFILE_DEV_DEBUG="$SMOKE_PROFILE_DEBUG" cargo build -p lushtext --features smoke-read-faults,smoke-list-budgets --target-dir "$SMOKE_TARGET_DIR" && \
        install -Dm755 "$SMOKE_TARGET_DIR/debug/lushtext" "target/smoke-read-faults/debug/lushtext"
}

build_composition_hold() {
    echo "Building the composition-hold debug binary..."
    mkdir -p "$(dirname -- "$SMOKE_TARGET_DIR")"
    exec 9>"${SMOKE_TARGET_DIR}.lock"
    flock 9
    CARGO_PROFILE_DEV_DEBUG="$SMOKE_PROFILE_DEBUG" cargo build -p lushtext --features composition-hold --target-dir "$SMOKE_TARGET_DIR" && \
        install -Dm755 "$SMOKE_TARGET_DIR/debug/lushtext" "target/composition-hold/debug/lushtext"
}

build_responsiveness() {
    local jobs=${INVOWK_FLAG_JOBS:-${RESPONSIVENESS_BUILD_JOBS:-}}
    if [[ -z "$jobs" ]]; then
        jobs=$(nproc)
        if [[ "$jobs" -gt 16 ]]; then
            jobs=16
        fi
    fi
    echo "Building the responsiveness-probes measurement binary..."
    CARGO_BUILD_JOBS="$jobs" CARGO_TARGET_DIR=target/responsiveness cargo build --release -p lushtext --features responsiveness-probes
}

lane=${1-}
[[ -n "$lane" ]] || { echo "usage: $0 <lane> [flags...]" >&2; exit 2; }
shift

artifact_dir=${INVOWK_FLAG_ARTIFACT_DIR:-${SMOKE_ARTIFACT_DIR:-build/smoke}}
base_ref=${INVOWK_FLAG_BASE_REF:-${SMOKE_PROOF_BASE_REF-origin/main}}
change_name=${INVOWK_FLAG_CHANGE:-${GATE_TREES_CHANGE:-}}
serial=${INVOWK_FLAG_SERIAL:-}
parallel=${SMOKE_PARALLEL:-1}
if [[ "$serial" == "true" || "$serial" == "1" ]]; then
    parallel=0
fi
query=${INVOWK_FLAG_QUERY:-${COMMAND_PALETTE_NOTES_QUERY:-palette}}
group=${INVOWK_FLAG_GROUP:-${PERFORMANCE_SMOKE_GROUP:-}}
tier=${INVOWK_FLAG_TIER:-${RESPONSIVENESS_TIER:-quick}}
cases=${INVOWK_FLAG_CASES:-${RESPONSIVENESS_CASES:-}}

while [[ $# -gt 0 ]]; do
    case "$1" in
        --artifact-dir) [[ $# -ge 2 ]] || { echo "missing value for $1" >&2; exit 2; }; shift; artifact_dir=${1-}; shift ;;
        --base-ref) [[ $# -ge 2 ]] || { echo "missing value for $1" >&2; exit 2; }; shift; base_ref=${1-}; shift ;;
        --change) [[ $# -ge 2 ]] || { echo "missing value for $1" >&2; exit 2; }; shift; change_name=${1-}; shift ;;
        --serial) parallel=0; shift ;;
        --query) [[ $# -ge 2 ]] || { echo "missing value for $1" >&2; exit 2; }; shift; query=${1-}; shift ;;
        --group) [[ $# -ge 2 ]] || { echo "missing value for $1" >&2; exit 2; }; shift; group=${1-}; shift ;;
        --tier) [[ $# -ge 2 ]] || { echo "missing value for $1" >&2; exit 2; }; shift; tier=${1-}; shift ;;
        --cases) [[ $# -ge 2 ]] || { echo "missing value for $1" >&2; exit 2; }; shift; cases=${1-}; shift ;;
        --jobs) [[ $# -ge 2 ]] || { echo "missing value for $1" >&2; exit 2; }; shift; INVOWK_FLAG_JOBS=${1-}; shift ;;
        *) echo "unknown flag '$1' for lane '$lane'" >&2; exit 2 ;;
    esac
done

base_args=()
if [[ -n "$base_ref" ]]; then
    base_args=(--base-ref "$base_ref")
fi

run_vg_direct() {
    "$TEMP_SCOPE" vg -- cargo run -q -p cargo-gtk-proof -- run \
        --artifact-dir "$artifact_dir/visual-geometry" \
        --scenario-dir scripts/visual-geometry-scenarios \
        --binary "$repo_root/target/debug/lushtext" \
        --composition-hold-binary "$repo_root/target/composition-hold/debug/lushtext" \
        "${base_args[@]}"
}

run_vg_recorded() {
    run_recorded 'invowk cmd smoke visual-geometry' "$TEMP_SCOPE" vg -- cargo run -q -p cargo-gtk-proof -- run \
        --artifact-dir "$artifact_dir/visual-geometry" \
        --scenario-dir scripts/visual-geometry-scenarios \
        --binary "$repo_root/target/debug/lushtext" \
        --composition-hold-binary "$repo_root/target/composition-hold/debug/lushtext" \
        "${base_args[@]}"
}

run_recorded() {
    local gate=$1
    shift
    if [[ -n "$change_name" ]]; then
        ./scripts/gate-trees.sh record . --change "$change_name" --gate "$gate" -- "$@"
    else
        "$@"
    fi
}

case "$lane" in
    read-faults-build)
        build_read_faults
        ;;
    composition-hold-build)
        build_composition_hold
        ;;
    responsiveness-build)
        build_responsiveness
        ;;
    accessibility)
        build_debug
        build_read_faults
        echo "Running accessibility smoke lane..."
        "$TEMP_SCOPE" accessibility -- ./scripts/run-accessibility-smoke.sh \
            --artifact-dir "$artifact_dir/accessibility" \
            --read-fault-binary "$repo_root/target/smoke-read-faults/debug/lushtext"
        ;;
    visual)
        build_debug
        build_read_faults
        echo "Running visual smoke lane..."
        "$TEMP_SCOPE" visual -- ./scripts/run-visual-smoke.sh \
            --artifact-dir "$artifact_dir/visual" \
            --read-fault-binary "$repo_root/target/smoke-read-faults/debug/lushtext"
        ;;
    visual-geometry)
        build_debug
        build_composition_hold
        echo "Running same-session visual geometry invariant lane..."
        run_vg_direct
        ;;
    ui)
        build_debug
        build_read_faults
        build_composition_hold
        echo "Building cargo-gtk-proof for smoke-ui..."
        cargo build -q -p cargo-gtk-proof
        if [[ "$parallel" == "1" ]]; then
            echo "Running UI smoke lanes in parallel (accessibility, visual, visual-geometry)..."
            p1="" p2="" p3=""
            trap 'kill -TERM "$p1" "$p2" "$p3" 2>/dev/null || true' INT TERM
            run_recorded 'invowk cmd smoke accessibility' "$TEMP_SCOPE" accessibility -- \
                ./scripts/run-accessibility-smoke.sh --artifact-dir "$artifact_dir/accessibility" \
                --read-fault-binary "$repo_root/target/smoke-read-faults/debug/lushtext" &
            p1=$!
            run_recorded 'invowk cmd smoke visual' "$TEMP_SCOPE" visual -- \
                ./scripts/run-visual-smoke.sh --artifact-dir "$artifact_dir/visual" \
                --read-fault-binary "$repo_root/target/smoke-read-faults/debug/lushtext" &
            p2=$!
            run_vg_recorded &
            p3=$!
            rc=0
            wait "$p1" || { code=$?; if [[ "$rc" -eq 0 ]]; then rc=$code; fi; }
            wait "$p2" || { code=$?; if [[ "$rc" -eq 0 ]]; then rc=$code; fi; }
            wait "$p3" || { code=$?; if [[ "$rc" -eq 0 ]]; then rc=$code; fi; }
            trap - INT TERM
            [[ "$rc" -eq 0 ]] || exit "$rc"
        else
            echo "Running UI smoke lanes sequentially..."
            run_recorded 'invowk cmd smoke accessibility' "$TEMP_SCOPE" accessibility -- \
                ./scripts/run-accessibility-smoke.sh --artifact-dir "$artifact_dir/accessibility" \
                --read-fault-binary "$repo_root/target/smoke-read-faults/debug/lushtext"
            run_recorded 'invowk cmd smoke visual' "$TEMP_SCOPE" visual -- \
                ./scripts/run-visual-smoke.sh --artifact-dir "$artifact_dir/visual" \
                --read-fault-binary "$repo_root/target/smoke-read-faults/debug/lushtext"
            run_vg_recorded
        fi
        ;;
    a11y-pair)
        # Paired accessibility + visual without visual-geometry (called by verify-local).
        build_debug
        build_read_faults
        if [[ "$parallel" == "1" ]]; then
            p1="" p2=""
            trap 'kill -TERM "$p1" "$p2" 2>/dev/null || true' INT TERM
            run_recorded 'invowk cmd smoke accessibility' "$TEMP_SCOPE" accessibility -- \
                ./scripts/run-accessibility-smoke.sh --artifact-dir "$artifact_dir/accessibility" \
                --read-fault-binary "$repo_root/target/smoke-read-faults/debug/lushtext" &
            p1=$!
            run_recorded 'invowk cmd smoke visual' "$TEMP_SCOPE" visual -- \
                ./scripts/run-visual-smoke.sh --artifact-dir "$artifact_dir/visual" \
                --read-fault-binary "$repo_root/target/smoke-read-faults/debug/lushtext" &
            p2=$!
            rc=0
            wait "$p1" || { code=$?; if [[ "$rc" -eq 0 ]]; then rc=$code; fi; }
            wait "$p2" || { code=$?; if [[ "$rc" -eq 0 ]]; then rc=$code; fi; }
            trap - INT TERM
            [[ "$rc" -eq 0 ]] || exit "$rc"
        else
            run_recorded 'invowk cmd smoke accessibility' "$TEMP_SCOPE" accessibility -- \
                ./scripts/run-accessibility-smoke.sh --artifact-dir "$artifact_dir/accessibility" \
                --read-fault-binary "$repo_root/target/smoke-read-faults/debug/lushtext"
            run_recorded 'invowk cmd smoke visual' "$TEMP_SCOPE" visual -- \
                ./scripts/run-visual-smoke.sh --artifact-dir "$artifact_dir/visual" \
                --read-fault-binary "$repo_root/target/smoke-read-faults/debug/lushtext"
        fi
        ;;
    vg-only)
        build_debug
        build_composition_hold
        cargo build -q -p cargo-gtk-proof
        run_vg_recorded
        ;;
    automation)
        build_debug
        echo "Running D-Bus automation smoke lane..."
        ./scripts/run-automation-smoke.sh --artifact-dir "$artifact_dir/automation"
        ;;
    builder-diagnostics)
        build_debug
        echo "Running GtkBuilder diagnostics smoke lane..."
        ./scripts/run-builder-diagnostics.sh --artifact-dir "$artifact_dir/builder-diagnostics"
        ;;
    command-palette-notes)
        build_debug
        echo "Running command palette Notes smoke lane..."
        COMMAND_PALETTE_NOTES_QUERY="$query" ./scripts/run-command-palette-notes-smoke.sh --artifact-dir "$artifact_dir/command-palette-notes"
        ;;
    editor-glyph-live)
        build_debug
        echo "Running editor glyph live typing smoke lane..."
        ./scripts/editor-glyph-live-smoke.py --artifact-dir "$artifact_dir/editor-glyph-live" --binary "$repo_root/target/debug/lushtext"
        ;;
    crash-recovery)
        build_debug
        ./scripts/smoke-kill-points-build.sh
        echo "Running crash recovery smoke lane..."
        "$TEMP_SCOPE" crash-recovery -- ./scripts/run-crash-recovery-smoke.sh \
            --artifact-dir "$artifact_dir/crash-recovery" \
            --kill-point-binary "$repo_root/target/crash-kill-points/debug/lushtext"
        ;;
    portal-sandbox)
        echo "Running portal/sandbox smoke lane..."
        ./scripts/run-portal-sandbox-smoke.sh --artifact-dir "$artifact_dir/portal-sandbox"
        ;;
    performance)
        echo "Running performance smoke lane${group:+ (group $group)}..."
        perf_args=(--artifact-dir "$artifact_dir/performance${group:+-$group}")
        if [[ -n "$group" ]]; then
            perf_args+=(--group "$group")
        fi
        ./scripts/run-performance-smoke.sh "${perf_args[@]}"
        ;;
    responsiveness)
        build_responsiveness
        echo "Running responsiveness smoke lane ($tier)..."
        if [[ -n "$cases" ]]; then
            export RESPONSIVENESS_CASES="$cases"
        fi
        ./scripts/run-responsiveness-smoke.sh --artifact-dir "$artifact_dir/responsiveness" --tier "$tier"
        ;;
    end-user)
        for sub in automation builder-diagnostics visual-geometry visual editor-glyph-live crash-recovery portal-sandbox accessibility performance; do
            "$0" "$sub" --artifact-dir "$artifact_dir" --base-ref "$base_ref"
        done
        ;;
    *)
        echo "unknown smoke lane: $lane" >&2
        exit 2
        ;;
esac
