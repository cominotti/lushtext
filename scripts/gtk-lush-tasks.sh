#!/usr/bin/env bash
# SPDX-License-Identifier: GPL-3.0-or-later
# GTK Lush family and GTK axiom verification lanes reading pins from scripts/tooling-pins.toml.

set -euo pipefail

script_dir=$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")" && pwd)
repo_root=$(cd -- "$script_dir/.." && pwd)
cd "$repo_root"

TEMP_SCOPE=./scripts/with-temp-scope.sh

pin_value() {
    local expr=$1
    python3 -I - "$expr" <<'PY'
import sys, tomllib
from pathlib import Path
data = tomllib.loads(Path("scripts/tooling-pins.toml").read_text(encoding="utf-8"))
g = data["gtk_lush"]
key = sys.argv[1]
val = g[key]
if isinstance(val, list):
    print("\n".join(val))
else:
    print(val)
PY
}

read_pkg_flags() {
    mapfile -t _pkgs < <(pin_value packages)
    PKG_FLAGS=()
    for p in "${_pkgs[@]}"; do
        PKG_FLAGS+=(-p "$p")
    done
}

mode=${1-}
[[ -n "$mode" ]] || { echo "usage: $0 matrix | adoption-lab | stock-fixtures | adoption | doctests | examples | msrv | semver-advisory | public-api-advisory | api-advisory | axioms | axiom-sample | axiom-runtimes [flags...]" >&2; exit 2; }
shift

msrv=${INVOWK_FLAG_MSRV:-${GTK_LUSH_MSRV:-$(pin_value msrv)}}
toolchain=${INVOWK_FLAG_TOOLCHAIN:-${GTK_LUSH_PUBLIC_API_TOOLCHAIN:-$(pin_value public_api_toolchain)}}
out_dir=${INVOWK_FLAG_OUT_DIR:-${GTK_LUSH_PUBLIC_API_OUT_DIR:-target/gtk-lush-public-api}}
include_slow=${GTK_LUSH_AXIOMS_INCLUDE_SLOW:-1}
case "${INVOWK_FLAG_INCLUDE_SLOW:-}" in
    true|1) include_slow=1 ;;
    false|0) include_slow=0 ;;
esac
axiom=${INVOWK_FLAG_AXIOM:-${AXIOM:-}}
check_sample=${CHECK:-0}
if [[ "${INVOWK_FLAG_CHECK:-false}" == "true" ]]; then
    check_sample=1
fi
only_list=${INVOWK_FLAG_ONLY:-${GTK_AXIOMS_ONLY:-}}
runtimes_list=${INVOWK_FLAG_RUNTIMES:-${GTK_AXIOMS_RUNTIMES:-}}

while [[ $# -gt 0 ]]; do
    case "$1" in
        --msrv) [[ $# -ge 2 ]] || { echo "missing value for $1" >&2; exit 2; }; shift; msrv=${1-}; shift ;;
        --toolchain) [[ $# -ge 2 ]] || { echo "missing value for $1" >&2; exit 2; }; shift; toolchain=${1-}; shift ;;
        --out-dir) [[ $# -ge 2 ]] || { echo "missing value for $1" >&2; exit 2; }; shift; out_dir=${1-}; shift ;;
        --include-slow)
            if [[ $# -ge 2 && "${2-}" != --* ]]; then
                shift
                case "${1-}" in
                    true|1) include_slow=1 ;;
                    false|0) include_slow=0 ;;
                    *) echo "invalid --include-slow value '${1-}'" >&2; exit 2 ;;
                esac
                shift
            else
                include_slow=1
                shift
            fi
            ;;
        --no-slow) include_slow=0; shift ;;
        --axiom) [[ $# -ge 2 ]] || { echo "missing value for $1" >&2; exit 2; }; shift; axiom=${1-}; shift ;;
        --check) check_sample=1; shift ;;
        --only) [[ $# -ge 2 ]] || { echo "missing value for $1" >&2; exit 2; }; shift; only_list=${1-}; shift ;;
        --runtimes) [[ $# -ge 2 ]] || { echo "missing value for $1" >&2; exit 2; }; shift; runtimes_list=${1-}; shift ;;
        *) echo "unknown flag '$1' for gtk-lush-tasks.sh $mode" >&2; exit 2 ;;
    esac
done

case "$mode" in
    matrix)
        echo "Checking GTK Lush adoption matrix and evidence..."
        ./scripts/check-gtk-lush-adoption.py --self-test
        ./scripts/check-gtk-lush-adoption.py
        ;;
    adoption-lab)
        echo "Testing GTK Lush adoption lab..."
        adoption_pkg=$(pin_value adoption_lab_package)
        "$TEMP_SCOPE" adoption-lab -- cargo test -p "$adoption_pkg" --bins
        ;;
    stock-fixtures)
        echo "Checking stock GTK Lush adoption fixtures..."
        mapfile -t fixtures < <(pin_value stock_fixtures)
        for fixture in "${fixtures[@]}"; do
            echo "Checking $fixture..."
            CARGO_TARGET_DIR="$repo_root/target" cargo check --manifest-path "$fixture/Cargo.toml" --locked
        done
        ;;
    adoption)
        "$0" matrix
        "$0" adoption-lab
        "$0" stock-fixtures
        ;;
    doctests)
        echo "Running GTK Lush doctests..."
        read_pkg_flags
        "$TEMP_SCOPE" gtk-lush-doctests -- cargo test "${PKG_FLAGS[@]}" --doc
        ;;
    examples)
        echo "Compiling GTK Lush standalone examples..."
        read_pkg_flags
        cargo check "${PKG_FLAGS[@]}" --examples
        ;;
    msrv)
        echo "Checking GTK Lush family MSRV ($msrv)..."
        read_pkg_flags
        cargo "+$msrv" check "${PKG_FLAGS[@]}" --all-targets
        ;;
    semver-advisory)
        echo "Running advisory GTK Lush semver checks..."
        command -v cargo-semver-checks >/dev/null || {
            echo "cargo-semver-checks is required for GTK Lush advisory checks."
            exit 1
        }
        mapfile -t crates < <(pin_value crates)
        status=0
        for crate in "${crates[@]}"; do
            echo "Checking semver for $crate..."
            (cd "$crate" && cargo semver-checks) || status=1
        done
        if [[ "$status" -ne 0 ]]; then
            echo "Advisory only: cargo-semver-checks reported issues or missing baselines."
        fi
        ;;
    public-api-advisory)
        echo "Generating advisory GTK Lush public API snapshots..."
        command -v cargo-public-api >/dev/null || {
            echo "cargo-public-api is required for GTK Lush public API snapshots."
            exit 1
        }
        mapfile -t crates < <(pin_value crates)
        mkdir -p "$out_dir"
        for crate in "${crates[@]}"; do
            package=$(basename "$crate")
            output="$out_dir/$package.txt"
            echo "Generating public API for $crate..."
            cargo "+$toolchain" public-api --manifest-path "$crate/Cargo.toml" >"$output"
            test -s "$output" || {
                echo "GTK Lush public API snapshot is missing or empty: $output"
                exit 1
            }
        done
        ;;
    api-advisory)
        "$0" semver-advisory
        "$0" public-api-advisory --toolchain "$toolchain" --out-dir "$out_dir"
        ;;
    axioms)
        echo "Running GTK axiom probes and sample checks headless..."
        GTK_LUSH_AXIOMS_INCLUDE_SLOW="$include_slow" ./scripts/run-gtk-axioms.sh all
        ;;
    axiom-sample)
        test -n "$axiom" || { echo "usage: invowk cmd gtk-axioms sample --axiom <id> [--check]" >&2; exit 2; }
        local_args=()
        if [[ "$check_sample" == "1" ]]; then
            local_args=(--check)
        fi
        GTK_LUSH_AXIOMS_INCLUDE_SLOW="$include_slow" ./scripts/run-gtk-axioms.sh sample "$axiom" "${local_args[@]}"
        ;;
    axiom-runtimes)
        only_args=()
        if [[ -n "$only_list" ]]; then
            only_args=(--only "$only_list")
        fi
        # shellcheck disable=SC2086 # runtimes_list intentionally splits space-separated SDK refs
        ./scripts/run-gtk-axioms.sh runtimes "${only_args[@]}" $runtimes_list
        ;;
    *)
        echo "unknown gtk-lush mode '$mode'" >&2
        exit 2
        ;;
esac
