#!/usr/bin/env bash
# SPDX-License-Identifier: GPL-3.0-or-later
#
# The repository's build cache root, and the ONLY place its location is
# computed (design D1 of openspec/changes/archive/2026-11-15-reduce-build-disk-writes; the
# "Build Cache Root" section of .agents/rules/build.md):
#
#   scripts/build-cache.sh root
#   scripts/build-cache.sh status
#   scripts/build-cache.sh checkout [<path>]       # print and create
#   scripts/build-cache.sh checkout-path [<path>]  # print only, create nothing
#   scripts/build-cache.sh prune [--dry-run]
#   scripts/build-cache.sh audit [<repo>]
#   scripts/build-cache.sh --self-test
#
# The root is ${LUSHTEXT_BUILD_CACHE:-${XDG_CACHE_HOME:-$HOME/.cache}/lushtext-build}.
# It is outside the snapshotted checkout, so build trees kept there (mutation
# slots, the proof-strength worktree, flatpak-builder state) are neither
# snapshotted nor copied by cargo-mutants.
#
# Each checkout gets <root>/checkouts/<basename>-<sha256(realpath)[:16]>, which
# `checkout` creates with a CACHEDIR.TAG and a `checkout-path` file holding the
# checkout's real path. <path> defaults to the checkout holding this script.
# `checkout-path` prints the same directory without creating anything, for
# callers that resolve the location before they know they will write there
# (`scripts/tooling-pins.toml`, proof-strength.py's import).
#
# `prune` removes:
#   1. checkout directories whose recorded `checkout-path` is no longer a directory;
#   2. temporary `<checkout>/flatpak-builder/build` unpack trees inside live
#      checkout directories when no `flatpak-builder` process is running
#      (`cache/`, `downloads/`, `checksums/` and `ccache/` are kept).
# Mutation slots (`<root>/mutants`) and live checkouts' remaining directories are kept.
#
# `audit` (in `invowk cmd check build-cache-helpers`) fails when `invowkfile.cue`,
# scripts/ or .githooks/:
#   1. export CARGO_INCREMENTAL=1 anywhere (a lane that keeps incremental
#      leaves the variable unset, design D3);
#   2. set CARGO_INCREMENTAL in the widget, test, Clippy or dev-build targets
#      or the scripts they run: those share the checkout's build dir, where a
#      toggle recompiles every workspace member;
#   3. name a build-cache location under the home directory anywhere but here:
#      the cache root's name, or XDG_CACHE_HOME / ~/.cache on a line that sets
#      a build path. clear-lushtext-xdg.sh's app-data cache is not a build
#      cache and is allowed by name.

set -euo pipefail

here=$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)

usage() {
    echo "usage: $0 root | status | checkout [<path>] | checkout-path [<path>] | prune [--dry-run] | --self-test" >&2
    exit 2
}

cache_root() {
    printf '%s\n' "${LUSHTEXT_BUILD_CACHE:-${XDG_CACHE_HOME:-$HOME/.cache}/lushtext-build}"
}

# The checkout's real path: the git top level of <path> (default: this
# script's checkout), or <path> itself outside git.
checkout_realpath() {
    local path=${1:-$here/..} top
    [ -d "$path" ] || { echo "build-cache: not a directory: $path" >&2; return 1; }
    if top=$(git -C "$path" rev-parse --show-toplevel 2>/dev/null); then
        realpath "$top"
    else
        realpath "$path"
    fi
}

checkout_dir() {
    local real name hash
    real=$(checkout_realpath "${1:-}")
    name=$(basename "$real")
    hash=$(printf '%s' "$real" | sha256sum | cut -c1-16)
    printf '%s/checkouts/%s-%s\n' "$(cache_root)" "$name" "$hash"
}

cachedir_tag() {
    [ -e "$1/CACHEDIR.TAG" ] && return
    printf '%s\n' 'Signature: 8a477f597d28d172789f06886806bc55' \
        '# This directory holds LushText build state (scripts/build-cache.sh).' \
        '# It can be regenerated; backup and snapshot tools may skip it.' >"$1/CACHEDIR.TAG"
}

checkout_create() {
    local dir real
    real=$(checkout_realpath "${1:-}")
    dir=$(checkout_dir "$real")
    mkdir -p "$dir"
    cachedir_tag "$(cache_root)"
    cachedir_tag "$dir"
    if [ "$(cat "$dir/checkout-path" 2>/dev/null)" != "$real" ]; then
        printf '%s\n' "$real" >"$dir/checkout-path"
    fi
    printf '%s\n' "$dir"
}

status() {
    local root dir recorded state size fb_build fb_size
    root=$(cache_root)
    if [ ! -d "$root" ]; then
        echo "build-cache root: $root (not created)"
        return 0
    fi
    echo "build-cache root: $root ($(du -sh "$root" | cut -f1))"
    echo "checkouts:"
    local any_checkout=0
    for dir in "$root"/checkouts/*/; do
        dir=${dir%/}
        [ -d "$dir" ] || continue
        any_checkout=1
        size=$(du -sh "$dir" | cut -f1)
        if [ -f "$dir/checkout-path" ]; then
            recorded=$(cat "$dir/checkout-path")
            if [ -n "$recorded" ] && [ -d "$recorded" ]; then
                state="live -> $recorded"
            else
                state="gone -> ${recorded:-<empty>}"
            fi
        else
            state="untracked"
        fi
        fb_build="$dir/flatpak-builder/build"
        if [ -d "$fb_build" ]; then
            fb_size=$(du -sh "$fb_build" | cut -f1)
            echo "  $size  $(basename "$dir")  [$state; flatpak-builder/build=$fb_size]"
        else
            echo "  $size  $(basename "$dir")  [$state]"
        fi
    done
    [ "$any_checkout" = 1 ] || echo "  (none)"
    echo "mutants:"
    local any_mutant=0
    for dir in "$root"/mutants/*/; do
        dir=${dir%/}
        [ -d "$dir" ] || continue
        any_mutant=1
        size=$(du -sh "$dir" | cut -f1)
        echo "  $size  $(basename "$dir")"
    done
    [ "$any_mutant" = 1 ] || echo "  (none)"
}

prune() {
    local dry=0 dir recorded removed=0 fb_build fb_running=0 removed_checkouts=0
    case "${1:-}" in
        "") ;;
        --dry-run) dry=1 ;;
        *) usage ;;
    esac
    if command -v pgrep >/dev/null 2>&1 && pgrep -x flatpak-builder >/dev/null 2>&1; then
        fb_running=1
    fi
    for dir in "$(cache_root)"/checkouts/*/; do
        dir=${dir%/}
        [ -f "$dir/checkout-path" ] || continue
        recorded=$(cat "$dir/checkout-path")
        if [ -z "$recorded" ] || [ ! -d "$recorded" ]; then
            if [ "$dry" = 1 ]; then
                echo "would remove $dir (checkout ${recorded:-<empty>} is gone)"
            else
                echo "removing $dir (checkout ${recorded:-<empty>} is gone)"
                rm -rf -- "$dir"
            fi
            removed=$((removed + 1))
            removed_checkouts=$((removed_checkouts + 1))
            continue
        fi
        fb_build="$dir/flatpak-builder/build"
        if [ -d "$fb_build" ]; then
            if [ "$fb_running" = 1 ]; then
                echo "skipping $fb_build (flatpak-builder is running)"
            elif [ "$dry" = 1 ]; then
                echo "would remove $fb_build (temporary flatpak-builder build tree)"
                removed=$((removed + 1))
            else
                echo "removing $fb_build (temporary flatpak-builder build tree)"
                rm -rf -- "$fb_build"
                removed=$((removed + 1))
            fi
        fi
    done
    if [ "$removed_checkouts" -gt 0 ] && [ "$dry" = 0 ]; then
        echo "A proof-strength worktree inside a removed directory stays listed by 'git worktree list'; 'git worktree prune' (or the next proof-strength run) drops it."
    fi
    [ "$removed" -gt 0 ] || echo "nothing to prune under $(cache_root)/checkouts"
}


# Invowk commands that build in the checkout's shared build dir (audit 2),
# and the scripts they run.
SHARED_BUILD_COMMANDS='build|build debug|run|test|test unit|test pkg|test int|test prop|test prop-deep|test widget|test widget-headless|test widget-shard|test search-retirement-release|test workspace-row-states|check clippy|check clippy-pkg|check pkg|check|verify pre-commit|verify pre-commit-docs|verify pre-commit-tooling|verify fast|verify local'
SHARED_BUILD_SCRIPTS='scripts/run-widget-tests.sh scripts/widget-shards.py scripts/verify-local.sh scripts/check-policy.sh scripts/smoke-ui.sh scripts/test-tasks.sh scripts/dev-tasks.sh'
BUILD_PATH_WORDS='CARGO_TARGET_DIR|CARGO_BUILD_BUILD_DIR|build-dir|target-dir|--state-dir|state-dir|flatpak-builder|mutants|proof-strength'

check_invowk_shared_build_incremental() {
    local invowkfile=$1
    python3 -I - "$invowkfile" "$SHARED_BUILD_COMMANDS" <<'PY'
import re
import sys
from pathlib import Path

invowkfile = Path(sys.argv[1])
shared = set(sys.argv[2].split("|"))
text = invowkfile.read_text(encoding="utf-8")

# Locate `cmds: [` outside strings/comments and split top-level `{ ... }` command blocks.
n = len(text)
i = 0
in_str = None
in_comment = False
cmds_start = None
while i < n:
    ch = text[i]
    if in_comment:
        if ch == "\n":
            in_comment = False
        i += 1
        continue
    if in_str is not None:
        if ch == "\\" and i + 1 < n:
            i += 2
            continue
        if in_str == '"""' and text.startswith('"""', i):
            in_str = None
            i += 3
            continue
        if in_str == '"' and ch == '"':
            in_str = None
        i += 1
        continue
    if text.startswith("//", i):
        in_comment = True
        i += 2
        continue
    if text.startswith('"""', i):
        in_str = '"""'
        i += 3
        continue
    if ch == '"':
        in_str = '"'
        i += 1
        continue
    if text.startswith("cmds:", i):
        j = i + 5
        while j < n and text[j] in " \t\r\n":
            j += 1
        if j < n and text[j] == "[":
            cmds_start = j + 1
            break
    i += 1

if cmds_start is None:
    print(f"build-cache audit: {invowkfile} is missing 'cmds: ['", file=sys.stderr)
    sys.exit(1)

blocks = []
i = cmds_start
depth = 0
block_start = None
in_str = None
in_comment = False
bracket_depth = 1
while i < n and bracket_depth > 0:
    ch = text[i]
    if in_comment:
        if ch == "\n":
            in_comment = False
        i += 1
        continue
    if in_str is not None:
        if ch == "\\" and i + 1 < n:
            i += 2
            continue
        if in_str == '"""' and text.startswith('"""', i):
            in_str = None
            i += 3
            continue
        if in_str == '"' and ch == '"':
            in_str = None
        i += 1
        continue
    if text.startswith("//", i):
        in_comment = True
        i += 2
        continue
    if text.startswith('"""', i):
        in_str = '"""'
        i += 3
        continue
    if ch == '"':
        in_str = '"'
        i += 1
        continue
    if ch == "[":
        if depth == 0:
            bracket_depth += 1
    elif ch == "]":
        if depth == 0:
            bracket_depth -= 1
            if bracket_depth == 0:
                break
    elif ch == "{":
        if depth == 0:
            block_start = i
        depth += 1
    elif ch == "}":
        depth -= 1
        if depth == 0 and block_start is not None:
            blocks.append(text[block_start : i + 1])
            block_start = None
    i += 1

def top_level_name(block: str) -> str | None:
    """Return the command object's own top-level `name:` string, ignoring nested fields."""
    depth = 0
    in_s = None
    in_c = False
    idx = 0
    m_len = len(block)
    while idx < m_len:
        ch = block[idx]
        if in_c:
            if ch == "\n":
                in_c = False
            idx += 1
            continue
        if in_s is not None:
            if ch == "\\" and idx + 1 < m_len:
                idx += 2
                continue
            if in_s == '"""' and block.startswith('"""', idx):
                in_s = None
                idx += 3
                continue
            if in_s == '"' and ch == '"':
                in_s = None
            idx += 1
            continue
        if block.startswith("//", idx):
            in_c = True
            idx += 2
            continue
        if block.startswith('"""', idx):
            in_s = '"""'
            idx += 3
            continue
        if ch == '"':
            in_s = '"'
            idx += 1
            continue
        if ch in "{[":
            depth += 1
        elif ch in "}]":
            depth -= 1
        elif depth == 1 and block.startswith("name:", idx) and (idx == 0 or block[idx - 1] in " \t\r\n{,"):
            rest = block[idx + 5 :].lstrip()
            m_q = re.match(r'"([^"]+)"', rest)
            if m_q:
                return m_q.group(1)
        idx += 1
    return None


defined_names = set()
hits = []
for block in blocks:
    cmd_name = top_level_name(block)
    if not cmd_name:
        continue
    defined_names.add(cmd_name)
    if cmd_name in shared and "CARGO_INCREMENTAL" in block:
        hits.append(cmd_name)

# Fail closed against misspelled SHARED_BUILD_COMMANDS when checking a full invowkfile.
if "verify local" in defined_names or len(defined_names) > 10:
    missing_shared = sorted(shared - defined_names)
    if missing_shared:
        print(
            f"build-cache audit: SHARED_BUILD_COMMANDS missing in {invowkfile}: {', '.join(missing_shared)}",
            file=sys.stderr,
        )
        sys.exit(1)

if hits:
    print(
        f"build-cache audit: shared-build-dir invowk command(s) set CARGO_INCREMENTAL: {', '.join(hits)}",
        file=sys.stderr,
    )
    sys.exit(1)
PY
}

audit() {
    local repo=${1:-$here/..} found=0 files f inc1 cache_name
    repo=$(cd "$repo" && pwd)
    if [ ! -f "$repo/invowkfile.cue" ]; then
        echo "build-cache audit: missing $repo/invowkfile.cue" >&2
        return 1
    fi
    files=$(cd "$repo" && { echo invowkfile.cue; find scripts .githooks -type f 2>/dev/null; } | grep -v -e '^scripts/build-cache\.sh$' -e '__pycache__' | sort)
    inc1='CARGO_INCREMENTAL''=1'
    cache_name='lushtext''-build'
    for f in $files; do
        if grep -n -F "$inc1" "$repo/$f" | sed "s|^|$f:|" | grep .; then
            echo "build-cache audit: $f exports $inc1; a lane that keeps incremental leaves it unset" >&2
            found=1
        fi
        case $f in scripts/clear-lushtext-xdg.sh) continue ;; esac
        # The root's own name, not a longer one (lushtext-build-support).
        if grep -n -E "${cache_name}([^-[:alnum:]_]|\$)" "$repo/$f" | sed "s|^|$f:|" | grep .; then
            echo "build-cache audit: $f names the build cache root; resolve it with scripts/build-cache.sh" >&2
            found=1
        fi
        if grep -n -E '(XDG_CACHE_HOME|HOME/\.cache|~/\.cache)' "$repo/$f" | grep -E "$BUILD_PATH_WORDS" | sed "s|^|$f:|" | grep .; then
            echo "build-cache audit: $f puts a build path under the home cache; use scripts/build-cache.sh" >&2
            found=1
        fi
    done
    if ! check_invowk_shared_build_incremental "$repo/invowkfile.cue"; then
        found=1
    fi
    for f in $SHARED_BUILD_SCRIPTS; do
        if [ -f "$repo/$f" ] && grep -n 'CARGO_INCREMENTAL' "$repo/$f" | sed "s|^|$f:|" | grep .; then
            echo "build-cache audit: $f (a shared-build-dir lane) sets CARGO_INCREMENTAL" >&2
            found=1
        fi
    done
    [ "$found" = 0 ] || return 1
    echo "build-cache audit: ok"
}

fail() {
    echo "build-cache self-test: $*" >&2
    return 1
}

self_test() {
    local me=$here/build-cache.sh dir out a b da db
    dir=$(mktemp -d "${TMPDIR:-/tmp}/build-cache-self-test.XXXXXX")
    # shellcheck disable=SC2064 # expand now: the trap must remove this dir
    trap "rm -rf '$dir'" EXIT
    # A hook-run self-test inherits the commit's git environment; the fixture
    # repositories below must not read it.
    unset GIT_DIR GIT_INDEX_FILE GIT_WORK_TREE GIT_PREFIX GIT_OBJECT_DIRECTORY GIT_COMMON_DIR

    # Root precedence: LUSHTEXT_BUILD_CACHE, then XDG_CACHE_HOME, then HOME.
    out=$(env -u LUSHTEXT_BUILD_CACHE -u XDG_CACHE_HOME HOME="$dir/home" "$me" root)
    [ "$out" = "$dir/home/.cache/lushtext-build" ] || fail "HOME root was '$out'" || return
    out=$(env -u LUSHTEXT_BUILD_CACHE XDG_CACHE_HOME="$dir/xdg" "$me" root)
    [ "$out" = "$dir/xdg/lushtext-build" ] || fail "XDG root was '$out'" || return
    out=$(LUSHTEXT_BUILD_CACHE="$dir/explicit" XDG_CACHE_HOME="$dir/xdg" "$me" root)
    [ "$out" = "$dir/explicit" ] || fail "explicit root was '$out'" || return

    export LUSHTEXT_BUILD_CACHE=$dir/root
    git init -q "$dir/repo"
    git -C "$dir/repo" -c user.name=t -c user.email=t@example.invalid -c commit.gpgsign=false \
        commit -q --allow-empty -m fixture
    git -C "$dir/repo" worktree add -q --detach "$dir/wt-a"
    git -C "$dir/repo" worktree add -q --detach "$dir/wt-b"

    # checkout-path prints the directory and creates nothing under the root.
    a=$("$me" checkout-path "$dir/wt-a")
    [ ! -e "$LUSHTEXT_BUILD_CACHE" ] || fail "checkout-path created $LUSHTEXT_BUILD_CACHE" || return
    case $a in
        "$LUSHTEXT_BUILD_CACHE"/checkouts/wt-a-????????????????) ;;
        *) fail "checkout-path printed '$a'" || return ;;
    esac

    # checkout prints the same directory, creating it with its records.
    da=$("$me" checkout "$dir/wt-a")
    [ "$da" = "$a" ] || fail "checkout printed '$da', checkout-path '$a'" || return
    [ "$(cat "$da/checkout-path")" = "$(realpath "$dir/wt-a")" ] || fail "checkout-path file is wrong" || return
    grep -q '^Signature: 8a477f597d28d172789f06886806bc55' "$da/CACHEDIR.TAG" || fail "no CACHEDIR.TAG in $da" || return
    [ -f "$LUSHTEXT_BUILD_CACHE/CACHEDIR.TAG" ] || fail "no CACHEDIR.TAG at the root" || return
    # A subdirectory resolves to its checkout.
    mkdir -p "$dir/wt-a/sub"
    [ "$("$me" checkout-path "$dir/wt-a/sub")" = "$da" ] || fail "a subdirectory got another directory" || return

    # Two worktrees get distinct directories, each recording its own path.
    db=$("$me" checkout "$dir/wt-b")
    [ "$db" != "$da" ] || fail "two worktrees share $da" || return
    [ "$(cat "$db/checkout-path")" = "$(realpath "$dir/wt-b")" ] || fail "wt-b records the wrong path" || return

    # Prune removes only the directory whose checkout is gone, plus temporary
    # flatpak-builder/build trees on live checkouts while preserving cache/downloads.
    mkdir -p "$LUSHTEXT_BUILD_CACHE/mutants/slot-1/build"
    mkdir -p "$da/flatpak-builder/build/tmp" "$da/flatpak-builder/cache/ostree" "$da/flatpak-builder/downloads/src"
    touch "$da/flatpak-builder/build/tmp/obj" "$da/flatpak-builder/cache/ostree/ref" "$da/flatpak-builder/downloads/src/crate"
    out=$("$me" status)
    case $out in *"flatpak-builder/build="*);; *) fail "status omitted flatpak-builder/build: $out" || return ;; esac
    git -C "$dir/repo" worktree remove --force "$dir/wt-b"
    out=$("$me" prune --dry-run)
    [ -d "$db" ] || fail "prune --dry-run removed $db" || return
    [ -d "$da/flatpak-builder/build" ] || fail "prune --dry-run removed flatpak-builder/build" || return
    case $out in *"would remove $db"*) ;; *) fail "dry run did not name $db: $out" || return ;; esac
    case $out in *"would remove $da/flatpak-builder/build"*) ;; *) fail "dry run did not name flatpak-builder/build: $out" || return ;; esac
    "$me" prune >/dev/null
    [ ! -e "$db" ] || fail "prune kept the removed worktree's $db" || return
    [ -d "$da" ] || fail "prune removed the live checkout's $da" || return
    [ ! -e "$da/flatpak-builder/build" ] || fail "prune kept live flatpak-builder/build" || return
    [ -f "$da/flatpak-builder/cache/ostree/ref" ] || fail "prune removed flatpak-builder/cache" || return
    [ -f "$da/flatpak-builder/downloads/src/crate" ] || fail "prune removed flatpak-builder/downloads" || return
    [ -d "$LUSHTEXT_BUILD_CACHE/mutants/slot-1/build" ] || fail "prune removed a mutation slot" || return
    b=$("$me" checkout-path "$dir/repo")
    [ "$b" != "$da" ] || fail "the main checkout shares wt-a's directory" || return

    # The audit: each rule fails on its fixture, a clean tree and this one pass.
    local fx=$dir/audit
    mkdir -p "$fx/scripts" "$fx/.githooks"
    ! "$me" audit "$fx" >/dev/null 2>&1 || fail "missing invowkfile.cue passed the audit" || return
    cat >"$fx/invowkfile.cue" <<'EOF'
_env_allow: ["CARGO_INCREMENTAL"]
cmds: [
	{name: "test", implementations: [{script: {content: "cargo test"}}]},
	{name: "kani", implementations: [{script: {content: "CARGO_INCREMENTAL=0 cargo kani"}}]},
]
EOF
    # shellcheck disable=SC2016 # the fixtures are literal script text
    printf '#!/bin/sh\nXDG_CACHE_HOME=$dir/cache ./app\n' >"$fx/scripts/smoke.sh"
    "$me" audit "$fx" >/dev/null 2>&1 || fail "the clean audit fixture failed" || return
    printf 'cmds: [{name: "mutants", implementations: [{script: {content: "CARGO_INCREMENTAL=%s cargo mutants"}}]}]\n' 1 >"$fx/invowkfile.cue"
    ! "$me" audit "$fx" >/dev/null 2>&1 || fail "an exported incremental=1 passed the audit" || return
    cat >"$fx/invowkfile.cue" <<'EOF'
cmds: [
	{name: "test", implementations: [{script: {content: "cargo test"}}]},
	{name: "test widget-headless", flags: [{name: "serial", type: "bool"}], implementations: [{script: {content: "CARGO_INCREMENTAL=0 cargo test --test widget"}}]},
]
EOF
    ! "$me" audit "$fx" >/dev/null 2>&1 || fail "CARGO_INCREMENTAL in test widget-headless passed the audit" || return
    cat >"$fx/invowkfile.cue" <<'EOF'
cmds: [
	{name: "test", implementations: [{script: {content: "cargo test"}}]},
	{name: "check clippy", flags: [{name: "name", type: "string"}], implementations: [{script: {content: "CARGO_INCREMENTAL=0 cargo clippy"}}]},
]
EOF
    ! "$me" audit "$fx" >/dev/null 2>&1 || fail "CARGO_INCREMENTAL in check clippy passed the audit" || return
    printf 'cmds: [{name: "test", implementations: [{script: {content: "cargo test"}}]}]\n' >"$fx/invowkfile.cue"
    printf 'export CARGO_INCREMENTAL=0\n' >"$fx/scripts/run-widget-tests.sh"
    ! "$me" audit "$fx" >/dev/null 2>&1 || fail "CARGO_INCREMENTAL in run-widget-tests.sh passed the audit" || return
    rm "$fx/scripts/run-widget-tests.sh"
    printf 'export CARGO_INCREMENTAL=0\n' >"$fx/scripts/verify-local.sh"
    ! "$me" audit "$fx" >/dev/null 2>&1 || fail "CARGO_INCREMENTAL in verify-local.sh passed the audit" || return
    rm "$fx/scripts/verify-local.sh"
    # shellcheck disable=SC2016
    printf 'CARGO_BUILD_BUILD_DIR=${XDG_CACHE_HOME:-$HOME/.cache}/x cargo build\n' >"$fx/scripts/b.sh"
    ! "$me" audit "$fx" >/dev/null 2>&1 || fail "a build dir under XDG_CACHE_HOME passed the audit" || return
    # shellcheck disable=SC2016
    printf 'root=$HOME/.cache/%s\n' "lushtext""-build" >"$fx/scripts/b.sh"
    ! "$me" audit "$fx" >/dev/null 2>&1 || fail "the cache root's name outside build-cache.sh passed the audit" || return
    rm "$fx/scripts/b.sh"
    "$me" audit >/dev/null || fail "this checkout fails the audit" || return

    echo "build-cache self-test: ok"
}

case "${1:-}" in
    root) [ $# -eq 1 ] || usage; cache_root ;;
    status) [ $# -eq 1 ] || usage; status ;;
    checkout) [ $# -le 2 ] || usage; checkout_create "${2:-}" ;;
    checkout-path) [ $# -le 2 ] || usage; checkout_dir "${2:-}" ;;
    prune) [ $# -le 2 ] || usage; prune "${2:-}" ;;
    audit) [ $# -le 2 ] || usage; audit "${2:-}" ;;
    --self-test) self_test ;;
    *) usage ;;
esac
