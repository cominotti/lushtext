#!/usr/bin/env bash
# SPDX-License-Identifier: GPL-3.0-or-later
#
# Isolated scratch-repo self-tests for .githooks/pre-commit and .githooks/pre-push
# (.agents/rules/testing.md, "Test Isolation From Real App Data").

set -euo pipefail
export LC_ALL=C

SCRIPT_DIR=$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")" && pwd)
REPO_ROOT=$(cd -- "$SCRIPT_DIR/.." && pwd)

# Scrub git hook env vars so running inside a hook never hijacks fixture repos.
while IFS= read -r name; do
    [ -n "$name" ] && unset "$name"
done < <(git rev-parse --local-env-vars 2>/dev/null || true)

TMP_ROOT=$(mktemp -d)
trap 'rm -rf "$TMP_ROOT"' EXIT INT TERM

export GIT_CONFIG_GLOBAL=/dev/null
export GIT_CONFIG_NOSYSTEM=1

fail() {
    echo "test-git-hooks FAILED: $*" >&2
    exit 1
}

mkdir -p "$TMP_ROOT/bin"
cat >"$TMP_ROOT/bin/invowk" <<'EOF'
#!/usr/bin/env bash
set -euo pipefail
log="${INVOWK_TEST_LOG:-.git/invowk-calls.log}"
if [[ "${1-}" != "cmd" ]]; then
    echo "stub invowk: expected 'cmd', got '$*'" >&2
    exit 2
fi
shift
subcmd="$*"
case "$subcmd" in
    "verify pre-commit"|"verify pre-commit-docs"|"verify pre-commit-tooling")
        printf '%s\n' "$subcmd" >> "$log"
        ;;
    "check smoke-proof")
        base_ref="${SMOKE_PROOF_BASE_REF-origin/main}"
        printf 'check smoke-proof %s\n' "$base_ref" >> "$log"
        if [[ -n "$base_ref" ]] && ! git rev-parse --verify --quiet "${base_ref}^{commit}" >/dev/null 2>&1; then
            echo "bad base ref" >&2
            exit 1
        fi
        if [[ -f .git/fail-smoke-proof ]]; then
            echo "smoke proof missing" >&2
            exit 1
        fi
        ;;
    *)
        echo "stub invowk: unexpected subcommand '$subcmd'" >&2
        exit 2
        ;;
esac
EOF
chmod +x "$TMP_ROOT/bin/invowk"
export PATH="$TMP_ROOT/bin:$PATH"

init_fixture() {
    local name=$1
    local repo="$TMP_ROOT/$name"
    local remote="$TMP_ROOT/$name-remote.git"
    git init -q --bare "$remote"
    git init -q -b main "$repo"
    git -C "$repo" config user.name "Test"
    git -C "$repo" config user.email "test@example.invalid"
    git -C "$repo" config commit.gpgsign false
    git -C "$repo" config core.hooksPath "$REPO_ROOT/.githooks"

    mkdir -p "$repo/scripts" "$repo/docs" "$repo/crates/lushtext-ui/src/ui"
    cp "$REPO_ROOT/scripts/precommit-scope.py" "$repo/scripts/precommit-scope.py"
    chmod +x "$repo/scripts/precommit-scope.py"
    printf 'invowk_version: ">=0.20.0"\n' >"$repo/invowkfile.cue"

    git -C "$repo" add -A
    git -C "$repo" -c core.hooksPath=/dev/null commit -q -m "initial"
    git -C "$repo" remote add origin "$remote"
    git -C "$repo" -c core.hooksPath=/dev/null push -q -u origin main
    git -C "$repo" checkout -q -b feature/test
    printf '%s\n' "$repo"
}

REPO=$(init_fixture "hooks")
LOG="$REPO/.git/invowk-calls.log"
export INVOWK_TEST_LOG="$LOG"

# 1. Docs-only commit uses verify pre-commit-docs and skips full verify pre-commit,
# even when unrelated Rust files hold unstaged formatting drift (check-fmt skipped).
: >"$LOG"
echo "updated docs" >>"$REPO/docs/guide.md"
echo "pub fn   poorly_formatted(   ) {}" >"$REPO/crates/lushtext-ui/src/ui/dirty_fmt.rs"
git -C "$REPO" add docs/guide.md
git -C "$REPO" commit -q -m "docs: update guide"
grep -Fxq "verify pre-commit-docs" "$LOG" || fail "docs-only commit did not run verify pre-commit-docs"
if grep -Fxq "verify pre-commit" "$LOG"; then
    fail "docs-only commit unexpectedly ran full verify pre-commit"
fi
rm -f "$REPO/crates/lushtext-ui/src/ui/dirty_fmt.rs"

# 1b. Tooling-only commit uses verify pre-commit-tooling and skips full verify pre-commit (no Clippy).
: >"$LOG"
echo "# tooling policy" >"$REPO/scripts/proof-strength.py"
git -C "$REPO" add scripts/proof-strength.py
git -C "$REPO" commit -q -m "chore: update tooling script"
grep -Fxq "verify pre-commit-tooling" "$LOG" || fail "tooling-only commit did not run verify pre-commit-tooling"
if grep -Fxq "verify pre-commit" "$LOG"; then
    fail "tooling-only commit unexpectedly ran full verify pre-commit"
fi

# 1b2. Workflow script / skill-policy commit routes to verify pre-commit-tooling (never docs-only).
: >"$LOG"
mkdir -p "$REPO/.claude/workflows" "$REPO/.agents/skills"
echo "// wf" >"$REPO/.claude/workflows/programme-change.js"
echo "# sp" >"$REPO/.agents/skills/skill-policy.toml"
git -C "$REPO" add .claude/workflows/programme-change.js .agents/skills/skill-policy.toml
git -C "$REPO" commit -q -m "chore: update workflow and skill policy"
grep -Fxq "verify pre-commit-tooling" "$LOG" || fail "workflow/skill-policy commit did not run verify pre-commit-tooling"
if grep -Fxq "verify pre-commit-docs" "$LOG"; then
    fail "workflow/skill-policy commit unexpectedly routed to docs-only"
fi

# 1b3. Skill scripts and executable extensions under docs/ route to full verify pre-commit (never docs-only).
: >"$LOG"
mkdir -p "$REPO/.agents/skills/publish-release/scripts"
echo "print('release')" >"$REPO/.agents/skills/publish-release/scripts/validate-release-notes.py"
git -C "$REPO" add .agents/skills/publish-release/scripts/validate-release-notes.py
git -C "$REPO" commit -q -m "chore: update release skill script"
grep -Fxq "verify pre-commit" "$LOG" || fail "skill script did not fall back to full verify pre-commit"
if grep -Fxq "verify pre-commit-docs" "$LOG" || grep -Fxq "verify pre-commit-tooling" "$LOG"; then
    fail "release skill script bypassed full verify pre-commit"
fi

# 1c. Mixed tooling + Rust commit falls back to full verify pre-commit.
: >"$LOG"
echo "# tooling + rust" >>"$REPO/scripts/proof-strength.py"
echo "pub fn mixed() {}" >"$REPO/crates/lushtext-ui/src/ui/mixed.rs"
git -C "$REPO" add scripts/proof-strength.py crates/lushtext-ui/src/ui/mixed.rs
git -C "$REPO" commit -q -m "feat: mixed commit"
grep -Fxq "verify pre-commit" "$LOG" || fail "mixed tooling + Rust commit did not run full verify pre-commit"

# 2. Unstamped Rust commit runs full verify pre-commit.
: >"$LOG"
echo "pub fn x() {}" >"$REPO/crates/lushtext-ui/src/ui/x.rs"
git -C "$REPO" add crates/lushtext-ui/src/ui/x.rs
git -C "$REPO" commit -q -m "feat: add x"
grep -Fxq "verify pre-commit" "$LOG" || fail "unstamped code commit did not run verify pre-commit"

# 3. Working-tree stamp (edit -> stamp-write -> git add -> commit) skips verify pre-commit.
: >"$LOG"
echo "pub fn y() {}" >"$REPO/crates/lushtext-ui/src/ui/y.rs"
(cd "$REPO" && python3 -B ./scripts/precommit-scope.py stamp-write >/dev/null 2>&1)
git -C "$REPO" add crates/lushtext-ui/src/ui/y.rs
git -C "$REPO" commit -q -m "feat: add y"
if grep -Fxq "verify pre-commit" "$LOG" || grep -Fxq "verify pre-commit-docs" "$LOG"; then
    fail "clean stamped commit unexpectedly ran invowk cmd verify pre-commit"
fi

# 4. Dirty worktree invalidates stamp and forces full verify pre-commit.
: >"$LOG"
echo "pub fn z() {}" >"$REPO/crates/lushtext-ui/src/ui/z.rs"
git -C "$REPO" add crates/lushtext-ui/src/ui/z.rs
(cd "$REPO" && python3 -B ./scripts/precommit-scope.py stamp-write >/dev/null 2>&1)
echo "// unstaged" >>"$REPO/crates/lushtext-ui/src/ui/z.rs"
git -C "$REPO" commit -q -m "feat: add z"
grep -Fxq "verify pre-commit" "$LOG" || fail "dirty worktree bypassed full verify pre-commit"
git -C "$REPO" checkout -- crates/lushtext-ui/src/ui/z.rs

# 4b. Fail-closed when invowkfile.cue is absent.
git -C "$REPO" rm -q invowkfile.cue
if git -C "$REPO" commit -q -m "chore: missing invowkfile" 2>/dev/null; then
    fail "pre-commit allowed commit without invowkfile.cue"
fi
git -C "$REPO" reset -q HEAD invowkfile.cue
git -C "$REPO" checkout -q -- invowkfile.cue

# 5. pre-push blocks push when check smoke-proof fails.
: >"$LOG"
touch "$REPO/.git/fail-smoke-proof"
if git -C "$REPO" push -q -u origin feature/test 2>/dev/null; then
    fail "pre-push allowed push while check smoke-proof failed"
fi
grep -Fq "check smoke-proof origin/main" "$LOG" || fail "pre-push did not invoke check smoke-proof with origin/main"

# 6. pre-push succeeds once check smoke-proof passes.
rm -f "$REPO/.git/fail-smoke-proof"
: >"$LOG"
git -C "$REPO" push -q -u origin feature/test
grep -Fq "check smoke-proof origin/main" "$LOG" || fail "pre-push skipped check smoke-proof on pass path"

# 6b. pre-push fails closed when SMOKE_PROOF_BASE_REF does not resolve.
git -C "$REPO" -c core.hooksPath=/dev/null commit -q --allow-empty -m "chore: trigger push"
if SMOKE_PROOF_BASE_REF="refs/heads/does-not-exist" git -C "$REPO" push -q origin feature/test 2>/dev/null; then
    fail "pre-push failed open on an unresolvable SMOKE_PROOF_BASE_REF"
fi

# 6c. pre-push propagates explicit empty SMOKE_PROOF_BASE_REF="" for worktree mode.
: >"$LOG"
SMOKE_PROOF_BASE_REF="" git -C "$REPO" push -q origin feature/test
grep -Fxq "check smoke-proof " "$LOG" || fail "pre-push did not preserve empty SMOKE_PROOF_BASE_REF"

# 6d. pre-push fails closed when invowkfile.cue is absent.
git -C "$REPO" rm -q invowkfile.cue
git -C "$REPO" -c core.hooksPath=/dev/null commit -q -m "chore: remove invowkfile"
if git -C "$REPO" push -q origin feature/test 2>/dev/null; then
    fail "pre-push allowed push without invowkfile.cue"
fi
git -C "$REPO" -c core.hooksPath=/dev/null reset -q --hard HEAD~1

# 6e. Both hooks fail closed when invowk is absent from PATH.
git -C "$REPO" -c core.hooksPath=/dev/null commit -q --allow-empty -m "chore: trigger pre-push missing invowk"
saved_path=$PATH
export PATH="/usr/bin:/bin"
if command -v invowk >/dev/null 2>&1; then
    : # System invowk in /usr/bin: test via empty PATH minus invowk bin
else
    echo "no invowk doc" >>"$REPO/docs/guide.md"
    git -C "$REPO" add docs/guide.md
    if git -C "$REPO" commit -q -m "docs: missing invowk" 2>/dev/null; then
        fail "pre-commit allowed commit without invowk on PATH"
    fi
    git -C "$REPO" reset -q HEAD docs/guide.md
    git -C "$REPO" checkout -q -- docs/guide.md
    if git -C "$REPO" push -q origin feature/test 2>/dev/null; then
        fail "pre-push allowed push without invowk on PATH"
    fi
fi
export PATH="$saved_path"
git -C "$REPO" push -q origin feature/test

# 7. pre-push skips check smoke-proof on ref deletion and tag pushes.
touch "$REPO/.git/fail-smoke-proof"
: >"$LOG"
git -C "$REPO" tag -a v0.0.1-test -m "test tag"
git -C "$REPO" push -q origin v0.0.1-test
if grep -Fq "check smoke-proof" "$LOG"; then
    fail "pre-push ran check smoke-proof on a tag push"
fi
git -C "$REPO" push -q origin --delete feature/test
if grep -Fq "check smoke-proof" "$LOG"; then
    fail "pre-push ran check smoke-proof on a branch deletion"
fi
rm -f "$REPO/.git/fail-smoke-proof"

# 8. Decoy GIT_DIR/GIT_INDEX_FILE/GIT_WORK_TREE must not break precommit-scope commands.
DECOY="$TMP_ROOT/decoy"
git init -q "$DECOY"
if ! GIT_DIR="$DECOY/.git" GIT_WORK_TREE="$DECOY" GIT_INDEX_FILE="$DECOY/.git/index" \
    python3 -B "$REPO_ROOT/scripts/precommit-scope.py" --self-test >/dev/null 2>&1; then
    fail "precommit-scope --self-test failed under decoy GIT_DIR"
fi
if GIT_DIR="$DECOY/.git" GIT_WORK_TREE="$DECOY" \
    python3 -B "$REPO_ROOT/scripts/precommit-scope.py" docs-only-range HEAD HEAD >/dev/null 2>&1; then
    fail "docs-only-range accepted empty/invalid range under decoy GIT_DIR"
fi
(cd "$REPO" && GIT_DIR="$DECOY/.git" GIT_WORK_TREE="$DECOY" \
    python3 -B "$REPO_ROOT/scripts/precommit-scope.py" stamp-write >/dev/null 2>&1) \
    || fail "precommit-scope stamp-write failed under decoy GIT_DIR"
if ! GIT_DIR="$DECOY/.git" GIT_WORK_TREE="$DECOY" GIT_INDEX_FILE="$DECOY/.git/index" \
    python3 -B "$REPO_ROOT/scripts/check-accessibility-policy.py" --self-test --static-only >/dev/null 2>&1; then
    fail "check-accessibility-policy --self-test failed under decoy GIT_DIR"
fi
if ! GIT_DIR="$DECOY/.git" GIT_WORK_TREE="$DECOY" GIT_INDEX_FILE="$DECOY/.git/index" \
    python3 -B -c 'import importlib.util, sys; spec = importlib.util.spec_from_file_location("vpp", sys.argv[1]); mod = importlib.util.module_from_spec(spec); spec.loader.exec_module(mod); mod.run_self_tests()' "$REPO_ROOT/scripts/check-visual-proof-policy.py" >/dev/null 2>&1; then
    fail "check-visual-proof-policy run_self_tests failed under decoy GIT_DIR"
fi
if grep -Eq "bare = true|name = t" "$DECOY/.git/config"; then
    fail "self-tests leaked git config into decoy GIT_DIR"
fi

# 9. verify-local dirty docs-only behavior (short-circuits without --change; records nothing with --change).
VL_REPO=$(init_fixture "verify-local-docs")
cp "$REPO_ROOT/scripts/verify-local.sh" "$VL_REPO/scripts/verify-local.sh"
cp "$REPO_ROOT/scripts/gate-trees.sh" "$VL_REPO/scripts/gate-trees.sh"
cat >"$VL_REPO/scripts/check-policy.sh" <<'EOF'
#!/usr/bin/env bash
printf 'check-policy %s\n' "$*" >> .git/vl-calls.log
EOF
chmod +x "$VL_REPO/scripts/verify-local.sh" "$VL_REPO/scripts/gate-trees.sh" "$VL_REPO/scripts/check-policy.sh"
git -C "$VL_REPO" add scripts/
git -C "$VL_REPO" -c core.hooksPath=/dev/null commit -q -m "chore: wire verify-local fixture"
git -C "$VL_REPO" -c core.hooksPath=/dev/null push -q origin feature/test:main
git -C "$VL_REPO" fetch -q origin
echo "dirty docs line" >>"$VL_REPO/docs/guide.md"
(cd "$VL_REPO" && ./scripts/verify-local.sh local --base-ref origin/main >/dev/null 2>&1) \
    || fail "dirty docs-only verify-local without --change failed"
grep -Fxq "check-policy docs" "$VL_REPO/.git/vl-calls.log" || fail "dirty docs-only verify-local did not run check-policy docs"
(cd "$VL_REPO" && LUSHTEXT_HANDOFF_DIR="$VL_REPO/.git/handoffs" ./scripts/verify-local.sh local --base-ref origin/main --change dirty-test >/dev/null 2>&1) \
    || fail "dirty docs-only verify-local with --change failed unexpectedly"
if (cd "$VL_REPO" && LUSHTEXT_HANDOFF_DIR="$VL_REPO/.git/handoffs" ./scripts/gate-trees.sh lookup . --change dirty-test --gate 'invowk cmd verify pre-commit-docs' >/dev/null 2>&1); then
    fail "dirty docs-only verify-local with --change recorded a gate-trees pass on a dirty tree"
fi

# 10. check-agent-docs.sh --no-nested-audits succeeds cleanly.
"$REPO_ROOT/scripts/check-agent-docs.sh" --no-nested-audits >/dev/null 2>&1 \
    || fail "check-agent-docs.sh --no-nested-audits failed"

echo "test-git-hooks: ok (docs-only, clean stamp hit, dirty stamp miss, pre-push block/pass, tag/delete skip, decoy GIT_DIR ignored, verify-local dirty docs)"
