#!/usr/bin/env bash
# SPDX-License-Identifier: GPL-3.0-or-later
# Pre-commit, check, verify-local-fast, and verify-local driver.

set -euo pipefail

script_dir=$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")" && pwd)
repo_root=$(cd -- "$script_dir/.." && pwd)
cd "$repo_root"

mode=${1-}
[[ -n "$mode" ]] || { echo "usage: $0 check | pre-commit | pre-commit-docs | pre-commit-tooling | fast | local [flags...]" >&2; exit 2; }
shift

change_name=${INVOWK_FLAG_CHANGE:-${GATE_TREES_CHANGE:-}}
base_ref=${INVOWK_FLAG_BASE_REF:-${SMOKE_PROOF_BASE_REF-origin/main}}
force_full=${VERIFY_FORCE_FULL:-0}
if [[ "${INVOWK_FLAG_FORCE_FULL:-false}" == "true" ]]; then
    force_full=1
fi
run_smokes=${INVOWK_FLAG_RUN_SMOKES:-${VERIFY_RUN_SMOKES:-auto}}
all_gtk_lush=${VERIFY_ALL_GTK_LUSH:-0}
if [[ "${INVOWK_FLAG_ALL_GTK_LUSH:-false}" == "true" ]]; then
    all_gtk_lush=1
fi

while [[ $# -gt 0 ]]; do
    case "$1" in
        --change) [[ $# -ge 2 ]] || { echo "missing value for $1" >&2; exit 2; }; shift; change_name=${1-}; shift ;;
        --base-ref) [[ $# -ge 2 ]] || { echo "missing value for $1" >&2; exit 2; }; shift; base_ref=${1-}; shift ;;
        --force-full) force_full=1; shift ;;
        --run-smokes) [[ $# -ge 2 ]] || { echo "missing value for $1" >&2; exit 2; }; shift; run_smokes=${1-}; shift ;;
        --all-gtk-lush) all_gtk_lush=1; shift ;;
        *) echo "unknown option '$1' for verify-local.sh $mode" >&2; exit 2 ;;
    esac
done

# Export base_ref so child check-policy.sh -> check-python-hygiene.sh uses the same ref.
export SMOKE_PROOF_BASE_REF="$base_ref"

run_pre_commit() {
    ./scripts/dev-tasks.sh check-fmt
    echo "Running clippy..."
    cargo clippy --workspace --all-targets --all-features -- -D warnings
    ./scripts/check-policy.sh full
}

run_pre_commit_docs() {
    ./scripts/dev-tasks.sh check-fmt
    ./scripts/check-policy.sh docs
}

run_pre_commit_tooling() {
    ./scripts/dev-tasks.sh check-fmt
    ./scripts/check-policy.sh scripts
}

run_check() {
    run_pre_commit
    if [[ -x ./scripts/precommit-scope.py ]]; then
        ./scripts/precommit-scope.py stamp-write
    fi
}

run_fast() {
    if [[ -n "$change_name" ]]; then
        ./scripts/gate-trees.sh record . --change "$change_name" --gate 'invowk cmd check' -- ./scripts/verify-local.sh check
    else
        run_check
    fi
    echo "Running fast local CI parity checks (bins, rustdoc, bench compile)..."
    cargo check -p lushtext --bins --locked
    RUSTDOCFLAGS="-D rustdoc::broken_intra_doc_links -D rustdoc::private_intra_doc_links -D rustdoc::bare_urls" cargo doc --workspace --no-deps
    cargo bench -p lushtext-model -p lushtext-services -p lushtext-ui --features test-utils --no-run
}

run_local() {
    if [[ -n "$base_ref" ]]; then
        git rev-parse --verify --quiet "${base_ref}^{commit}" >/dev/null 2>&1 \
            || { echo "SMOKE_PROOF_BASE_REF '$base_ref' could not be resolved" >&2; exit 1; }
    fi

    if [[ "$force_full" != "1" ]]; then
        local scope
        scope=$(./scripts/precommit-scope.py verify-scope-worktree "$base_ref")
        case "$scope" in
            docs-only)
                if [[ -z "$(git status --porcelain=v1 --untracked-files=all)" ]]; then
                    echo "Docs-only branch relative to $base_ref; running zero-Cargo verify-local docs gate..."
                    if [[ -n "$change_name" ]]; then
                        ./scripts/gate-trees.sh record . --change "$change_name" --gate 'invowk cmd verify pre-commit-docs' -- ./scripts/verify-local.sh pre-commit-docs
                    else
                        run_pre_commit_docs
                    fi
                    exit 0
                fi
                ;;
            tooling-only)
                echo "Tooling-only scope relative to ${base_ref:-worktree}; running zero-compile verify-local tooling gate..."
                if [[ -n "$change_name" ]]; then
                    ./scripts/gate-trees.sh record . --change "$change_name" --gate 'invowk cmd verify pre-commit-tooling' -- ./scripts/verify-local.sh pre-commit-tooling
                else
                    run_pre_commit_tooling
                fi
                SMOKE_PROOF_BASE_REF="$base_ref" ./scripts/check-smoke-proof.sh
                exit 0
                ;;
            full) ;;
            *)
                echo "unexpected verify-scope output '$scope'" >&2
                exit 1
                ;;
        esac
    fi

    run_fast
    echo "Running full local CI parity checks..."
    if command -v cargo-deny >/dev/null 2>&1; then
        cargo deny check advisories bans sources licenses
    elif git status --porcelain -- Cargo.toml Cargo.lock deny.toml | grep -q . || \
         { [[ -n "$base_ref" ]] && git diff --name-only "$base_ref...HEAD" -- Cargo.toml Cargo.lock deny.toml | grep -q .; }; then
        echo "cargo-deny is required because dependency manifests changed" >&2
        exit 1
    else
        echo "cargo-deny not installed; skipping dependency policy (no Cargo/deny manifest diff)"
    fi

    if [[ -n "$change_name" ]]; then
        ./scripts/gate-trees.sh record . --change "$change_name" --gate 'invowk cmd test' -- ./scripts/test-tasks.sh all
    else
        ./scripts/test-tasks.sh all
    fi

    ./scripts/test-tasks.sh prop
    ./scripts/mutants-bench-fuzz.sh fuzz-corpus-replay

    if [[ "$all_gtk_lush" == "1" ]] || ./scripts/precommit-scope.py gtk-lush-changed-worktree "$base_ref"; then
        ./scripts/gtk-lush-tasks.sh doctests
        ./scripts/gtk-lush-tasks.sh examples
        ./scripts/gtk-lush-tasks.sh adoption-lab
    fi
    if [[ "$all_gtk_lush" == "1" ]] || ./scripts/precommit-scope.py stock-fixtures-changed-worktree "$base_ref"; then
        ./scripts/gtk-lush-tasks.sh stock-fixtures
    fi
    if [[ "$all_gtk_lush" == "1" ]] || ./scripts/precommit-scope.py axioms-changed-worktree "$base_ref"; then
        GTK_LUSH_AXIOMS_INCLUDE_SLOW=0 ./scripts/gtk-lush-tasks.sh axioms
    fi

    local base_args=()
    if [[ -n "$base_ref" ]]; then
        base_args=(--base-ref "$base_ref")
    fi

    local run_a11y=0 run_vg=0 rc=0
    case "$run_smokes" in
        all|1)
            run_a11y=1
            run_vg=1
            ;;
        none|0) ;;
        auto)
            if python3 ./scripts/accessibility_source_fingerprint.py --query-required "${base_args[@]}" >/dev/null; then
                run_a11y=1
            else
                rc=$?
                [[ "$rc" -eq 1 ]] || exit "$rc"
            fi
            if ./scripts/check-visual-proof-policy.py --query-required "${base_args[@]}" >/dev/null; then
                run_vg=1
            else
                rc=$?
                [[ "$rc" -eq 1 ]] || exit "$rc"
            fi
            ;;
        *)
            echo "invalid run-smokes='$run_smokes' (expected auto, all, none, 1, or 0)" >&2
            exit 2
            ;;
    esac

    local smoke_args=()
    if [[ -n "$change_name" ]]; then
        smoke_args+=(--change "$change_name")
    fi
    if [[ -n "$base_ref" ]]; then
        smoke_args+=(--base-ref "$base_ref")
    fi

    if [[ "$run_a11y" -eq 1 && "$run_vg" -eq 1 ]]; then
        ./scripts/smoke-ui.sh ui "${smoke_args[@]}"
    elif [[ "$run_vg" -eq 1 ]]; then
        ./scripts/smoke-ui.sh vg-only "${smoke_args[@]}"
    elif [[ "$run_a11y" -eq 1 ]]; then
        ./scripts/smoke-ui.sh a11y-pair "${smoke_args[@]}"
    else
        echo "No smoke-relevant changes detected; skipping UI smoke lanes."
    fi

    SMOKE_PROOF_BASE_REF="$base_ref" ./scripts/check-smoke-proof.sh
}

case "$mode" in
    check) run_check ;;
    pre-commit) run_pre_commit ;;
    pre-commit-docs) run_pre_commit_docs ;;
    pre-commit-tooling) run_pre_commit_tooling ;;
    fast) run_fast ;;
    local) run_local ;;
    *) echo "unknown mode '$mode'" >&2; exit 2 ;;
esac
