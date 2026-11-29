#!/usr/bin/env bash
# SPDX-License-Identifier: GPL-3.0-or-later
# Branch-level smoke proof gate enforced at pre-push and verify-local (closes S7(b)).

set -euo pipefail

script_dir=$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")" && pwd)
repo_root=$(cd -- "$script_dir/.." && pwd)
cd "$repo_root"

artifact_dir=${INVOWK_FLAG_ARTIFACT_DIR:-${SMOKE_ARTIFACT_DIR:-build/smoke}}
base_ref=${INVOWK_FLAG_BASE_REF:-${SMOKE_PROOF_BASE_REF-origin/main}}

while [[ $# -gt 0 ]]; do
    case "$1" in
        --artifact-dir)
            [[ $# -ge 2 ]] || { echo "missing value for $1" >&2; exit 2; }
            shift
            artifact_dir=${1-}
            shift
            ;;
        --base-ref)
            [[ $# -ge 2 ]] || { echo "missing value for $1" >&2; exit 2; }
            shift
            base_ref=${1-}
            shift
            ;;
        *)
            echo "usage: $0 [--artifact-dir DIR] [--base-ref REF]" >&2
            exit 2
            ;;
    esac
done

echo "Checking accessibility and visual smoke proof against ${base_ref:-<worktree>}..."
base_args=()
if [[ -n "$base_ref" ]]; then
    base_args=(--base-ref "$base_ref")
fi

./scripts/check-accessibility-policy.py --strict-current-tree "${base_args[@]}"

scope=$(./scripts/precommit-scope.py verify-scope-worktree "$base_ref")
case "$scope" in
    docs-only|tooling-only)
        echo "Scope '$scope' cannot alter visual-sensitive paths; skipping Cargo visual-proof shim check."
        ;;
    *)
        ./scripts/check-visual-proof-policy.py --artifact-dir "$artifact_dir/visual-geometry" "${base_args[@]}"
        ;;
esac
