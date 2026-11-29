#!/usr/bin/env bash
# SPDX-License-Identifier: GPL-3.0-or-later
# Static Python hygiene gate (zero-dep Sonar rules + pinned ruff and ty when present/required).

set -euo pipefail

script_dir=$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")" && pwd)
repo_root=$(cd -- "$script_dir/.." && pwd)
cd "$repo_root"

base_ref=${INVOWK_FLAG_BASE_REF:-${SMOKE_PROOF_BASE_REF-origin/main}}

while [[ $# -gt 0 ]]; do
    case "$1" in
        --base-ref)
            [[ $# -ge 2 ]] || { echo "missing value for $1" >&2; exit 2; }
            shift
            base_ref=${1-}
            shift
            ;;
        *)
            echo "usage: $0 [--base-ref REF]" >&2
            exit 2
            ;;
    esac
done

echo "Checking Python script hygiene..."
./scripts/check-python-hygiene.py --self-test

need_tools=0
if [[ "${CI:-false}" == "true" || "${LUSHTEXT_REQUIRE_PYTHON_TOOLS:-0}" == "1" ]]; then
    need_tools=1
fi

if [[ "$need_tools" -eq 0 ]]; then
    if [[ -n "$base_ref" ]]; then
        git rev-parse --verify --quiet "${base_ref}^{commit}" >/dev/null 2>&1 \
            || { echo "SMOKE_PROOF_BASE_REF '$base_ref' could not be resolved" >&2; exit 1; }
    fi
    if git rev-parse --is-inside-work-tree >/dev/null 2>&1; then
        st=$(git status --porcelain=v1 --untracked-files=all -- '*.py' 'ruff.toml' 'ty.toml' 'scripts/tooling-pins.toml') \
            || { echo "git status failed in check-python-hygiene" >&2; exit 1; }
        if [[ -n "$st" ]]; then
            need_tools=1
        fi
        if [[ "$need_tools" -eq 0 && -n "$base_ref" ]]; then
            if git merge-base "$base_ref" HEAD >/dev/null 2>&1; then
                df=$(git diff --name-only --no-renames "$base_ref...HEAD" -- '*.py' 'ruff.toml' 'ty.toml' 'scripts/tooling-pins.toml')
            else
                df=$(git diff --name-only --no-renames "$base_ref" HEAD -- '*.py' 'ruff.toml' 'ty.toml' 'scripts/tooling-pins.toml')
            fi
            if [[ -n "$df" ]]; then
                need_tools=1
            fi
        fi
    fi
fi

ruff_prefix=$(python3 -I -c 'import tomllib; f=open("scripts/tooling-pins.toml", "rb"); d=tomllib.load(f); f.close(); print(d["tools"]["ruff"]["version_prefix"])')
ty_prefix=$(python3 -I -c 'import tomllib; f=open("scripts/tooling-pins.toml", "rb"); d=tomllib.load(f); f.close(); print(d["tools"]["ty"]["version_prefix"])')

bad=""
if ! command -v ruff >/dev/null 2>&1; then
    bad="ruff (missing)"
else
    rv=$(ruff --version 2>/dev/null || true)
    case "$rv" in
        "$ruff_prefix"*) ;;
        *) bad="ruff (got '${rv:-unknown}', want '$ruff_prefix*')" ;;
    esac
fi

if ! command -v ty >/dev/null 2>&1; then
    bad="${bad:+$bad, }ty (missing)"
else
    tv=$(ty --version 2>/dev/null || true)
    case "$tv" in
        "$ty_prefix"*) ;;
        *) bad="${bad:+$bad, }ty (got '${tv:-unknown}', want '$ty_prefix*')" ;;
    esac
fi

if [[ -z "$bad" ]]; then
    ruff check scripts build-aux .agents/skills
    ty check scripts build-aux .agents/skills
elif [[ "$need_tools" -eq 1 ]]; then
    echo "Missing/mismatched required Python Sonar-parity tool(s): $bad. Run ./scripts/install-ci-tool.sh ruff ty" >&2
    exit 1
else
    echo "WARNING: skipping ruff/ty checks ($bad; no Python diff). Install via ./scripts/install-ci-tool.sh ruff ty"
fi
