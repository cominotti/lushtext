#!/usr/bin/env bash
# SPDX-License-Identifier: GPL-3.0-or-later
# Surgical, fail-closed Miri undefined-behavior driver for explicit-SIMD and pure Rust scopes.

set -euo pipefail

script_dir=$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")" && pwd)
repo_root=$(cd -- "$script_dir/.." && pwd)
cd "$repo_root"

TEMP_SCOPE=./scripts/with-temp-scope.sh
MEM_CAP=./scripts/with-memory-cap.sh

usage() {
    cat <<'EOF'
Usage: scripts/run-miri.sh [OPTIONS]
       scripts/run-miri.sh --self-test

Options:
  --scope SCOPE         Scope: all | simd | model | services (default: all)
  --borrows MODEL       Borrow model: stacked | tree | both (default: both)
  --target-dir DIR      Isolated Cargo target dir (default: target/miri)
  --toolchain TC        Rust toolchain (default: [rust].miri_toolchain in scripts/tooling-pins.toml)
  --self-test           Run offline self-tests for argument validation, pins, wrapper clearing, and fail-closed guards
  -h, --help            Show this help message

Environment overrides:
  MIRI_SCOPE            Default scope when --scope / INVOWK_FLAG_SCOPE are unset
  MIRI_BORROWS          Default borrow model when --borrows / INVOWK_FLAG_BORROWS are unset
  MIRI_TARGET_DIR       Default target dir when --target-dir / INVOWK_FLAG_TARGET_DIR are unset
  MIRI_TOOLCHAIN        Default toolchain when --toolchain / INVOWK_FLAG_TOOLCHAIN are unset
  MIRI_MEMORY_MAX       Memory cap passed to with-memory-cap.sh (default: 12G)
EOF
}

miri_pin() {
    local pins_file=${LUSHTEXT_TOOLING_PINS:-scripts/tooling-pins.toml}
    python3 -I - "$pins_file" <<'PY'
import sys, tomllib
from pathlib import Path
print(tomllib.loads(Path(sys.argv[1]).read_text(encoding="utf-8"))["rust"]["miri_toolchain"])
PY
}

die_usage() {
    echo "run-miri: $*" >&2
    exit 2
}

check_miri_components() {
    local tc=$1 installed
    command -v rustup >/dev/null 2>&1 || {
        echo "run-miri: rustup is required." >&2
        exit 1
    }
    installed=$(rustup component list --installed --toolchain "$tc" 2>/dev/null || true)
    if ! grep -qE '^miri(-|$)' <<<"$installed" || ! grep -qE '^rust-src(-|$)' <<<"$installed"; then
        echo "run-miri: toolchain $tc is missing required Miri components (miri and rust-src)." >&2
        echo "Install them with: rustup component add miri rust-src --toolchain $tc" >&2
        exit 1
    fi
}

validate_args() {
    case "$scope" in
        all|simd|model|services) ;;
        *) die_usage "invalid --scope '$scope' (expected all, simd, model, or services)" ;;
    esac
    case "$borrows" in
        stacked|tree|both) ;;
        *) die_usage "invalid --borrows '$borrows' (expected stacked, tree, or both)" ;;
    esac
    [[ -n "$target_dir" ]] || die_usage "--target-dir must not be empty"
    [[ -n "$toolchain" ]] || die_usage "--toolchain must not be empty"
}

run_cargo_miri() {
    local label=$1 borrow_model=$2 rustflags_val=$3 miriflags_base=$4
    shift 4

    local miriflags=$miriflags_base
    if [[ "$borrow_model" == "tree" ]]; then
        miriflags="${miriflags:+$miriflags }-Zmiri-tree-borrows"
    fi

    echo "==> Miri [$label] (borrows=$borrow_model, toolchain=$toolchain, target_dir=$target_dir)"
    if [[ -n "$rustflags_val" ]]; then
        RUSTFLAGS="$rustflags_val" MIRIFLAGS="$miriflags" \
            CARGO_TARGET_DIR="$target_dir" CARGO_BUILD_BUILD_DIR="$target_dir/build" \
            cargo "+$toolchain" miri test "$@"
    else
        MIRIFLAGS="$miriflags" \
            CARGO_TARGET_DIR="$target_dir" CARGO_BUILD_BUILD_DIR="$target_dir/build" \
            cargo "+$toolchain" miri test "$@"
    fi
}

run_simd() {
    local borrow_model=$1
    run_cargo_miri \
        "simd" \
        "$borrow_model" \
        "-C target-feature=+avx2,+popcnt" \
        "" \
        -p lushtext-services --lib -- \
        editor_io::text_scans::health_avx2::tests::kernel_is_selected_on_every_cpu_with_avx2_and_popcnt \
        editor_io::text_scans::health_avx2::tests::kernel_counts_typographic_and_seam_texts \
        editor_io::text_scans::health_avx2::tests::miri_executes_avx2_kernel_without_skipping
}

run_model() {
    local borrow_model=$1
    # Strict Miri isolation remains active on lushtext-model. Forward proptest
    # persistence-disable and case-cap variables explicitly so proptest does
    # not invoke getcwd(3) under strict isolation, and skip tests that call
    # SystemTime::now() or run multi-MB/exhaustive loops incompatible with
    # Miri's 30-minute CI budget.
    PROPTEST_DISABLE_FAILURE_PERSISTENCE=1 \
    PROPTEST_CASES=8 \
    run_cargo_miri \
        "model" \
        "$borrow_model" \
        "" \
        "-Zmiri-env-forward=PROPTEST_DISABLE_FAILURE_PERSISTENCE -Zmiri-env-forward=PROPTEST_CASES" \
        -p lushtext-model --lib -- \
        --skip persistence::bookmark::tests \
        --skip persistence::local_history::tests \
        --skip persistence::note::tests \
        --skip persistence::sidecar_identity::tests \
        --skip workspace::tests \
        --skip document::buffer_replacement::tests::a_dense_document_below_the_byte_threshold_is_sliced \
        --skip document::buffer_replacement::tests::a_short_line_document_with_many_characters_stays_direct \
        --skip document::buffer_replacement::tests::the_byte_budget_alone_is_the_existing_slicer \
        --skip document::editor_memory::tests::live_estimate_covers_untitled_growth_file_floor_and_eviction \
        --skip document::editor_memory::tests::many_pages_evict_lru_until_the_lower_watermark \
        --skip document::paragraph_boundary::tests::break_search_equals_the_byte_loop_on_every_short_string \
        --skip document::paragraph_boundary::tests::converted_profile_thresholds_count_one_over_and_not_at \
        --skip document::paragraph_boundary::tests::push_str_equals_push_char_on_every_short_string_and_cut \
        --skip document::paragraph_boundary::tests::slice_end_equals_the_forward_walk_on_every_short_string \
        --skip document::paragraph_boundary::tests::switched_search_finds_delimiters_across_chunk_boundaries \
        --skip document::paragraph_profile_watch::tests::exhaustive_small_step_keeps_the_invariant \
        --skip document::protected_fold::tests::dense_windows_fold_to_n_dense \
        --skip document::protected_fold::tests::moderately_long_prose_folds_nothing \
        --skip document::protected_fold::tests::running_sum_equals_direct_sum \
        --skip document::protected_install::tests \
        --skip workspace::content_search::tests::diagnostic_sample_keeps_exact_totals_under_count_and_byte_caps
}

run_services() {
    local borrow_model=$1
    # Pure, FFI-free unit modules of lushtext-services under -Zmiri-disable-isolation.
    # Tests requiring openat64/utimensat (palette::index::tests, filesystem::leftovers),
    # 1.1M-char/exhaustive loops (health_byte_table_equals_is_zero_width, utf8::tests),
    # or source-tree reads (no_shell_steps_its_core_outside_protocol_advance) are excluded.
    run_cargo_miri \
        "services" \
        "$borrow_model" \
        "" \
        "-Zmiri-disable-isolation" \
        -p lushtext-services --lib -- \
        coordination::single_flight::tests \
        coordination::notifications::tests \
        coordination::protocol_drive::tests \
        editor_io::text_scans::tests \
        filesystem::temp_name::tests \
        filesystem::write_protocol::disk_model::tests \
        filesystem::write_protocol::tests \
        palette::commands::tests \
        palette::fuzzy::tests \
        persistence::draft_service::cleanup_types::tests \
        persistence::draft_service::journal_core::tests \
        persistence::draft_service::journal_model::tests \
        persistence::draft_service::set_aside_retention::tests \
        search::content_search::replace::admission::tests \
        --skip coordination::protocol_drive::tests::no_shell_steps_its_core_outside_protocol_advance \
        --skip editor_io::text_scans::tests::health_byte_table_equals_is_zero_width \
        --skip search::content_search::replace::admission::tests::ledger_matches_main_over_generated_runs
}

execute_scopes() {
    local -a models=()
    case "$borrows" in
        stacked) models=(stacked) ;;
        tree) models=(tree) ;;
        both) models=(stacked tree) ;;
    esac

    local -a scopes=()
    case "$scope" in
        all) scopes=(simd model services) ;;
        simd|model|services) scopes=("$scope") ;;
    esac

    local borrow_model s
    for borrow_model in "${models[@]}"; do
        for s in "${scopes[@]}"; do
            case "$s" in
                simd) run_simd "$borrow_model" ;;
                model) run_model "$borrow_model" ;;
                services) run_services "$borrow_model" ;;
            esac
        done
    done
}

self_test() {
    local failed=0
    local pin
    pin=$(miri_pin)
    if [[ "$pin" != "nightly-2026-08-21" ]]; then
        echo "self-test: expected miri_toolchain=nightly-2026-08-21, got '$pin'" >&2
        failed=1
    fi

    local tmp
    tmp=$(mktemp -d "${TMPDIR:-/tmp}/lt-miri-selftest-$$-XXXXXX")
    # shellcheck disable=SC2064
    trap "rm -rf -- '$tmp'" RETURN

    # Invalid flag/value rejections (offline, fail-closed).
    local bad_args
    for bad_args in "--scope invalid" "--borrows invalid" "--unknown-flag" "--scope" "--target-dir"; do
        # shellcheck disable=SC2086
        if "$0" $bad_args >/dev/null 2>&1; then
            echo "self-test: expected invalid invocation '$bad_args' to fail" >&2
            failed=1
        fi
    done

    # Missing miri/rust-src component check fails closed before invoking cargo.
    local mock_missing="$tmp/mock-missing"
    mkdir -p "$mock_missing"
    cat >"$mock_missing/rustup" <<'EOF'
#!/usr/bin/env bash
echo "rust-std-x86_64-unknown-linux-gnu"
EOF
    cat >"$mock_missing/cargo" <<EOF
#!/usr/bin/env bash
echo "CALLED" >"$tmp/cargo-called-on-missing"
EOF
    chmod +x "$mock_missing/rustup" "$mock_missing/cargo"

    local err_out
    if err_out=$(PATH="$mock_missing:$PATH" MIRI_MEMORY_MAX=none "$0" --scope simd --borrows stacked 2>&1); then
        echo "self-test: expected missing miri/rust-src components to fail closed" >&2
        failed=1
    fi
    if [[ "$err_out" != *"rustup component add miri rust-src --toolchain $pin"* ]]; then
        echo "self-test: missing component error did not print remediation command: $err_out" >&2
        failed=1
    fi
    if [[ -e "$tmp/cargo-called-on-missing" ]]; then
        echo "self-test: cargo was invoked despite missing Miri components" >&2
        failed=1
    fi

    # Wrapper clearing, target-dir isolation, and scope/borrow flags under mock rustup/cargo.
    local mock_ok="$tmp/mock-ok"
    local log_file="$tmp/cargo-invocations.log"
    mkdir -p "$mock_ok"
    cat >"$mock_ok/rustup" <<'EOF'
#!/usr/bin/env bash
printf 'miri-x86_64-unknown-linux-gnu\nrust-src\n'
EOF
    cat >"$mock_ok/cargo" <<EOF
#!/usr/bin/env bash
printf 'WRAPPER=%s|BUILD_WRAPPER=%s|TARGET=%s|BUILD_DIR=%s|RUSTFLAGS=%s|MIRIFLAGS=%s|ARGS=%s\n' \
    "\${RUSTC_WRAPPER-UNSET}" "\${CARGO_BUILD_RUSTC_WRAPPER-UNSET}" \
    "\${CARGO_TARGET_DIR-}" "\${CARGO_BUILD_BUILD_DIR-}" \
    "\${RUSTFLAGS-}" "\${MIRIFLAGS-}" "\$*" >>"$log_file"
EOF
    chmod +x "$mock_ok/rustup" "$mock_ok/cargo"

    if ! PATH="$mock_ok:$PATH" \
        RUSTC_WRAPPER="sccache" \
        CARGO_BUILD_RUSTC_WRAPPER="sccache" \
        MIRI_MEMORY_MAX=none \
        "$0" --scope all --borrows both --target-dir "$tmp/custom-miri-target" >/dev/null; then
        echo "self-test: mock --scope all --borrows both run failed" >&2
        failed=1
    fi

    local line_count
    line_count=$(wc -l <"$log_file" | tr -d ' ')
    if [[ "$line_count" != "6" ]]; then
        echo "self-test: expected 6 cargo invocations (3 scopes x 2 borrow models), got $line_count" >&2
        failed=1
    fi
    if grep -q "sccache" "$log_file"; then
        echo "self-test: RUSTC_WRAPPER or CARGO_BUILD_RUSTC_WRAPPER leaked into cargo invocation" >&2
        failed=1
    fi
    if ! grep -q "TARGET=$tmp/custom-miri-target|BUILD_DIR=$tmp/custom-miri-target/build|" "$log_file"; then
        echo "self-test: CARGO_TARGET_DIR / CARGO_BUILD_BUILD_DIR isolation missing" >&2
        failed=1
    fi
    if ! grep -q "RUSTFLAGS=-C target-feature=+avx2,+popcnt|" "$log_file"; then
        echo "self-test: simd invocation missing +avx2,+popcnt RUSTFLAGS" >&2
        failed=1
    fi
    if ! grep -q "MIRIFLAGS=-Zmiri-tree-borrows|" "$log_file"; then
        echo "self-test: tree borrows invocation missing -Zmiri-tree-borrows" >&2
        failed=1
    fi
    if ! grep -q "MIRIFLAGS=-Zmiri-disable-isolation|" "$log_file"; then
        echo "self-test: services invocation missing -Zmiri-disable-isolation" >&2
        failed=1
    fi

    # --preflight compatibility check.
    if ! "$MEM_CAP" --preflight 12G; then
        echo "self-test: with-memory-cap.sh --preflight 12G failed" >&2
        failed=1
    fi

    if (( failed != 0 )); then
        return 1
    fi
    echo "run-miri self-test passed (pin=$pin)."
}

scope=${INVOWK_FLAG_SCOPE:-${MIRI_SCOPE:-all}}
borrows=${INVOWK_FLAG_BORROWS:-${MIRI_BORROWS:-both}}
target_dir=${INVOWK_FLAG_TARGET_DIR:-${MIRI_TARGET_DIR:-target/miri}}
toolchain=${INVOWK_FLAG_TOOLCHAIN:-${MIRI_TOOLCHAIN:-}}
miri_mem=${MIRI_MEMORY_MAX:-12G}
do_self_test=0
inner_scoped=0

while [[ $# -gt 0 ]]; do
    case "$1" in
        --scope)
            [[ $# -ge 2 ]] || die_usage "missing value for $1"
            scope=$2
            shift 2
            ;;
        --borrows)
            [[ $# -ge 2 ]] || die_usage "missing value for $1"
            borrows=$2
            shift 2
            ;;
        --target-dir)
            [[ $# -ge 2 ]] || die_usage "missing value for $1"
            target_dir=$2
            shift 2
            ;;
        --toolchain)
            [[ $# -ge 2 ]] || die_usage "missing value for $1"
            toolchain=$2
            shift 2
            ;;
        --self-test)
            do_self_test=1
            shift
            ;;
        --exec-scoped)
            inner_scoped=1
            shift
            ;;
        -h|--help)
            usage
            exit 0
            ;;
        *)
            die_usage "unknown flag '$1'"
            ;;
    esac
done

if (( do_self_test == 1 )); then
    self_test
    exit 0
fi

if [[ -z "$toolchain" ]]; then
    toolchain=$(miri_pin)
fi

validate_args

unset RUSTC_WRAPPER CARGO_BUILD_RUSTC_WRAPPER

if (( inner_scoped == 1 )); then
    execute_scopes
    exit 0
fi

"$MEM_CAP" --preflight "$miri_mem"
check_miri_components "$toolchain"

exec "$MEM_CAP" "$miri_mem" "$TEMP_SCOPE" miri -- \
    "$0" --exec-scoped \
    --scope "$scope" \
    --borrows "$borrows" \
    --target-dir "$target_dir" \
    --toolchain "$toolchain"
