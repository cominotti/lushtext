#!/usr/bin/env bash
# SPDX-License-Identifier: GPL-3.0-or-later
# Kani, proof-strength, formal-evaluation, cargo-mutants, Criterion benchmarks, and cargo-fuzz lanes.

set -euo pipefail

script_dir=$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")" && pwd)
repo_root=$(cd -- "$script_dir/.." && pwd)
cd "$repo_root"

TEMP_SCOPE=./scripts/with-temp-scope.sh

kani_pin() {
    python3 -I - <<'PY'
import tomllib
from pathlib import Path
print(tomllib.loads(Path("scripts/tooling-pins.toml").read_text(encoding="utf-8"))["rust"]["kani_version"])
PY
}

check_kani_version() {
    local caller=$1 expected installed
    expected=$(kani_pin)
    installed=$(cargo kani --version 2>/dev/null | sed -n 's/^Kani Rust Verifier \([0-9.]*\).*/\1/p' | head -n 1 || true)
    if [[ "$installed" != "$expected" ]]; then
        echo "$caller needs Kani $expected (found: ${installed:-none})." >&2
        echo "Install it with: cargo install --locked kani-verifier --version $expected && cargo kani setup" >&2
        exit 1
    fi
}

mode=${1-}
[[ -n "$mode" ]] || { echo "usage: $0 kani | proof-strength | proof-strength-list | formal-eval | mutants-smoke | mutants-diff | mutants-full | mutants-list | bench | bench-report | bench-report-full | bench-baseline | bench-compare | fuzz-list | fuzz-corpus-replay | fuzz-smoke | fuzz-operation-smoke [flags...]" >&2; exit 2; }
shift

kani_shard=${INVOWK_FLAG_SHARD:-${KANI_SHARD:-all}}
kani_target_dir=${INVOWK_FLAG_TARGET_DIR:-${KANI_TARGET_DIR:-target/kani}}
kani_measure=${INVOWK_FLAG_MEASURE:-${KANI_MEASURE:-}}
kani_mem=${KANI_MEMORY_MAX:-16G}
kani_jobs=${INVOWK_FLAG_BUILD_JOBS:-${KANI_BUILD_JOBS:-4}}
ps_module=${INVOWK_FLAG_MODULE:-${PROOF_STRENGTH_MODULE:-all}}
ps_mem=${PROOF_STRENGTH_MEMORY_MAX:-16G}
ps_tier=${INVOWK_FLAG_TIER:-${PROOF_STRENGTH_TIER:-ci}}
ps_shard=${INVOWK_FLAG_SHARD:-${PROOF_STRENGTH_SHARD:-}}
ps_arm=${INVOWK_FLAG_ARM:-${PROOF_STRENGTH_ARM:-both}}
eval_target=${INVOWK_FLAG_TARGET:-${FORMAL_EVAL_TARGET:-t1}}
bench_out_dir=${INVOWK_FLAG_OUT_DIR:-${BENCH_REPORT_OUT_DIR:-docs/benchmarks}}
base_ref=${INVOWK_FLAG_BASE_REF:-${SMOKE_PROOF_BASE_REF-origin/main}}

while [[ $# -gt 0 ]]; do
    case "$1" in
        --shard) [[ $# -ge 2 ]] || { echo "missing value for $1" >&2; exit 2; }; shift; kani_shard=${1-}; ps_shard=${1-}; shift ;;
        --target-dir) [[ $# -ge 2 ]] || { echo "missing value for $1" >&2; exit 2; }; shift; kani_target_dir=${1-}; shift ;;
        --measure) [[ $# -ge 2 ]] || { echo "missing value for $1" >&2; exit 2; }; shift; kani_measure=${1-}; shift ;;
        --build-jobs) [[ $# -ge 2 ]] || { echo "missing value for $1" >&2; exit 2; }; shift; kani_jobs=${1-}; shift ;;
        --module) [[ $# -ge 2 ]] || { echo "missing value for $1" >&2; exit 2; }; shift; ps_module=${1-}; shift ;;
        --tier) [[ $# -ge 2 ]] || { echo "missing value for $1" >&2; exit 2; }; shift; ps_tier=${1-}; shift ;;
        --arm) [[ $# -ge 2 ]] || { echo "missing value for $1" >&2; exit 2; }; shift; ps_arm=${1-}; shift ;;
        --target) [[ $# -ge 2 ]] || { echo "missing value for $1" >&2; exit 2; }; shift; eval_target=${1-}; shift ;;
        --out-dir) [[ $# -ge 2 ]] || { echo "missing value for $1" >&2; exit 2; }; shift; bench_out_dir=${1-}; shift ;;
        --base-ref) [[ $# -ge 2 ]] || { echo "missing value for $1" >&2; exit 2; }; shift; base_ref=${1-}; shift ;;
        *) echo "unknown flag '$1' for mutants-bench-fuzz.sh $mode" >&2; exit 2 ;;
    esac
done

mutants_jobs=${MUTANTS_LOCAL_JOBS:-3}
mutants_threads=${MUTANTS_LOCAL_TEST_THREADS:-4}
mutants_build_jobs=${MUTANTS_LOCAL_BUILD_JOBS:-4}
mutants_mem=${MUTANTS_MEMORY_MAX:-36G}
mutants_debug=${MUTANTS_PROFILE_DEBUG:-0}
export LUSHTEXT_TEST_ADDRESS_SPACE=${LUSHTEXT_TEST_ADDRESS_SPACE:-4G}

run_mutants_mirror() {
    local subcmd=$1
    shift || true
    ./scripts/with-memory-cap.sh --preflight "$mutants_mem"
    MUTANTS_MIRROR=1 \
        MUTANTS_LOCAL_JOBS="$mutants_jobs" \
        MUTANTS_TEST_THREADS="$mutants_threads" \
        MUTANTS_BUILD_JOBS="$mutants_build_jobs" \
        CARGO_PROFILE_DEV_DEBUG="$mutants_debug" \
        ./scripts/with-memory-cap.sh "$mutants_mem" ./scripts/run-mutants.sh "$subcmd" "$@"
}

cargo_fuzz=${CARGO_FUZZ:-cargo +nightly fuzz}
fuzz_targets=${FUZZ_TARGETS:-editor_bytes markdown_preprocess operation_script}
fuzz_op_target=${FUZZ_OPERATION_TARGET:-operation_script}
fuzz_runs=${FUZZ_SMOKE_RUNS:-64}
fuzz_seconds=${FUZZ_SMOKE_SECONDS:-5}
fuzz_max_len=${FUZZ_SMOKE_MAX_LEN:-4096}

case "$mode" in
    kani)
        ./scripts/with-memory-cap.sh --preflight "$kani_mem"
        check_kani_version "invowk cmd kani"
        kani_args=(run "$kani_shard" --target-dir "$kani_target_dir")
        if [[ -n "$kani_measure" ]]; then
            kani_args+=(--measure "$kani_measure")
        fi
        CARGO_INCREMENTAL=0 CARGO_BUILD_JOBS="$kani_jobs" \
            ./scripts/with-memory-cap.sh --address-space "$kani_mem" ./scripts/kani-shards.py "${kani_args[@]}"
        ;;
    proof-strength)
        ./scripts/with-memory-cap.sh --preflight "$ps_mem"
        check_kani_version "invowk cmd kani proof-strength"
        ps_args=(measure --module "$ps_module" --tier "$ps_tier" --arm "$ps_arm")
        if [[ -n "$ps_shard" ]]; then
            ps_args+=(--shard "$ps_shard")
        fi
        ./scripts/with-memory-cap.sh "$ps_mem" ./scripts/proof-strength.py "${ps_args[@]}"
        ;;
    proof-strength-list)
        ./scripts/proof-strength.py list --module "$ps_module" --tier "$ps_tier"
        ;;
    formal-eval)
        ./scripts/formal-evaluation.sh "$eval_target"
        ;;
    mutants-smoke)
        echo "Running cargo-mutants smoke scope (slots=$mutants_jobs, build-jobs=$mutants_build_jobs, test-threads=$mutants_threads)..."
        run_mutants_mirror smoke
        ;;
    mutants-diff)
        echo "Running cargo-mutants against changed code (slots=$mutants_jobs, build-jobs=$mutants_build_jobs, test-threads=$mutants_threads)..."
        if [[ -n "$base_ref" && "$base_ref" != "origin/main" ]]; then
            run_mutants_mirror diff --base-ref "$base_ref"
        else
            run_mutants_mirror diff
        fi
        ;;
    mutants-full)
        echo "Running configured cargo-mutants scope (slots=$mutants_jobs, build-jobs=$mutants_build_jobs, test-threads=$mutants_threads)..."
        run_mutants_mirror full
        ;;
    mutants-list)
        echo "Listing configured cargo-mutants scope..."
        ./scripts/run-mutants.sh list
        ;;
    bench)
        echo "Running benchmarks..."
        LUSHTEXT_BENCH_SCALE=1 cargo bench -p lushtext-model -p lushtext-services -p lushtext-ui --features test-utils
        ;;
    bench-report)
        echo "Running benchmarks and generating report..."
        ./scripts/bench-report.sh --mode short --scope release --out-dir "$bench_out_dir"
        ;;
    bench-report-full)
        echo "Running full benchmarks and generating report..."
        ./scripts/bench-report.sh --mode full --scope diagnostic --out-dir "$bench_out_dir"
        ;;
    bench-baseline)
        echo "Saving benchmark baseline..."
        cargo bench -p lushtext-model -p lushtext-services -p lushtext-ui --features test-utils --bench benchmarks -- --save-baseline main
        ;;
    bench-compare)
        echo "Comparing against baseline..."
        cargo bench -p lushtext-model -p lushtext-services -p lushtext-ui --features test-utils --bench benchmarks -- --baseline-lenient main
        ;;
    fuzz-list)
        echo "Listing cargo-fuzz targets..."
        # shellcheck disable=SC2086 # CARGO_FUZZ expands command + toolchain/subcommand tokens
        $cargo_fuzz list
        ;;
    fuzz-corpus-replay)
        echo "Replaying committed fuzz corpus seeds on stable Rust..."
        "$TEMP_SCOPE" fuzz-replay -- cargo test -p lushtext-ui --features fuzzing --test fuzz_corpus_replay
        ;;
    fuzz-smoke)
        echo "Running fuzz smoke ($fuzz_runs runs, max_len=$fuzz_max_len, max_total_time=${fuzz_seconds}s per target)..."
        tmp=$(mktemp -d)
        trap 'rm -rf -- "$tmp"' EXIT
        for target in $fuzz_targets; do
            corpus="$tmp/$target"
            mkdir -p "$corpus"
            if [[ -d "fuzz/corpus/$target" ]]; then
                cp -R "fuzz/corpus/$target/." "$corpus/"
            fi
            echo "Running fuzz smoke target $target..."
            # shellcheck disable=SC2086
            $cargo_fuzz run "$target" "$corpus" -- -runs="$fuzz_runs" -max_len="$fuzz_max_len" -max_total_time="$fuzz_seconds"
        done
        ;;
    fuzz-operation-smoke)
        echo "Running structured operation fuzz smoke ($fuzz_runs runs, max_len=$fuzz_max_len, max_total_time=${fuzz_seconds}s)..."
        tmp=$(mktemp -d)
        trap 'rm -rf -- "$tmp"' EXIT
        corpus="$tmp/$fuzz_op_target"
        mkdir -p "$corpus"
        if [[ -d "fuzz/corpus/$fuzz_op_target" ]]; then
            cp -R "fuzz/corpus/$fuzz_op_target/." "$corpus/"
        fi
        # shellcheck disable=SC2086
        $cargo_fuzz run "$fuzz_op_target" "$corpus" -- -runs="$fuzz_runs" -max_len="$fuzz_max_len" -max_total_time="$fuzz_seconds"
        ;;
    *)
        echo "unknown mode '$mode'" >&2
        exit 2
        ;;
esac
