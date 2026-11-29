# Change: Scope Local Verification and CI for Pure Tooling Diffs and Add Local Python Sonar Parity

## Why

1. **Unscoped `make verify-local` and CI run full Cargo builds and 1,823 widget tests on non-Rust/non-UI diffs:**
   - In `Makefile` (`verify-local`), setting `GATE_TREES_CHANGE=<change>` disables the `docs-only-range` short-circuit (`[ -z "$(GATE_TREES_CHANGE)" ]`), forcing `cargo clippy --workspace --all-targets --all-features -- -D warnings`, `cargo doc --workspace --no-deps`, `cargo bench --no-run`, `cargo deny`, `make test` (all 1,823 widget tests under headless Mutter), `make test-prop`, and `make fuzz-corpus-replay` even on pure `docs/**` or `openspec/**` archive trees.
   - Non-Rust/non-UI tooling diffs (such as pure policy/audit Python scripts under `scripts/check-*.py`, `scripts/validate-agent-skills.py`, `scripts/proof-strength.py`, `.githooks/**`, or `sonar-project.properties`) have no intermediate tier between `docs-only` and `full`, so both `make verify-local` and PR CI (`ci.yml` `Widget Tests`, capped at 30-minute shard jobs) execute the full Rust and widget-test pipeline.
   - `verify-local` also runs all three `make smoke-ui` lanes whenever `GATE_TREES_CHANGE` is set even if only one smoke predicate (`accessibility_source_fingerprint.py` or `check-visual-proof-policy.py`) matches, and `scripts/precommit-scope.py`'s `GTK_LUSH_EXACT` triggers GTK Lush crate/fixture runs when pure static checkers (`check-gtk-lush-policy.py`, `check-gtk-lush-adoption.py`) change.

2. **Missing local parity for SonarQube Cloud Python rules:**
   - `scripts/check-python-hygiene.py` currently checks only syntax errors, bare `except:` (`S5754`), duplicate dict keys, and literal duplicate regex alternations (`S5855`), and scans only top-level `scripts/*.py`.
   - Rules that repeatedly broke SonarQube Cloud only after push + full `verify-local` — `python:S1871` (identical `if`/`elif`/`else` branches, commit `75315e5d`), `python:S5864` (non-callable call / `# type: ignore` on calls, commit `e75f333b`), `python:S8786` (super-linear regex backtracking, commits `402cecb0`, `e75f333b`, `6114f49d`, `d3a129a3`), `python:S5850` (ungrouped anchor alternation), and `python:S9154` (nested `with`, commit `e15c0795`) — have no local check.

## What Changes

1. **New capability `python-sonar-parity`:**
   - *Purpose:* Enforce zero-dependency AST/regex SonarQube parity plus pinned `ruff` and `ty` checks across maintained Python scripts before push.
   - Expand `scripts/check-python-hygiene.py` with calibrated local checks for `S1871`, `S5864` (annotated non-callables and `# type: ignore` on call lines), `S8786` (ASCII character-set intersection over `re._parser`), `S5850`, and `S9154`, scanning recursively over `scripts/`, `build-aux/`, and `.agents/skills/*/scripts/`.
   - Add `scripts/tooling-pins.toml` and `scripts/install-ci-tool.sh` (SHA-256 verified, offline `--self-test`) pinning `ruff` `0.17.6` and `ty` `0.0.112`, with repo configs `ruff.toml` and `ty.toml`.
   - Fix all genuine pre-existing hygiene, `ruff`, and `ty` findings uncovered across existing Python scripts.

2. **Updated `change-delivery-flow` (`tooling-only` local & CI scope + honest `gate-trees.sh` accounting):**
   - Add fail-closed 3-tier `verify-scope-range`, `verify-scope-worktree`, and `tooling-only` classifiers in `scripts/precommit-scope.py` using an exact `frozenset` allowlist for pure tooling/policy paths (keeping `Makefile`, `.github/workflows/**`, `.github/actions/**`, `scripts/kani-shards.py`, `scripts/precommit-scope.py`, Rust crates, resources, smoke-relevant paths, GTK axiom runners, and test/build/packaging runners in `full`), backed by mechanical invariants in `check-includes`.
   - Add `make check-policy-scripts` (zero Cargo compilation, using pure-Python `check-ui-template-contract` in place of `check-blueprint`) and `make pre-commit-tooling`, and include `check-agent-docs` in `check-policy`.
   - Update `make verify-local` and `.githooks/pre-commit` to run and honestly record `'make pre-commit-docs'` (`docs-only`) or `'make pre-commit-tooling'` (`tooling-only`), decouple single-lane smoke runs from `smoke-ui`, and update `.claude/workflows/programme-change.js`, `programme-change.test.mjs`, and `.agents/rules/parallel-agent-work.md`.
   - Add `tooling_only` scoping to `.github/workflows/ci.yml` (`Lint (Tooling-only)` on `ubuntu-latest` with Rust `1.98.0` + cached `ruff`/`ty`), `kani.yml`, `flatpak.yml`, and `snap.yml`, keeping all 5 Ruleset `23911547` required checks reporting `Success` via step-level skip stubs and keeping `sonarqube.yml` active on `tooling_only`.

## Non-Goals

- Removing or replacing `Makefile` / `make` with `invowk` (handled in the follow-up change `replace-make-with-invowk`).
- Weakening or skipping any Cargo, Clippy, nextest, widget, Kani, or UI smoke gate when a diff touches Rust crates, `Makefile`, `.github/workflows/**`, `.github/actions/**`, `scripts/kani-shards.py`, `scripts/precommit-scope.py`, manifests, resources, or test/smoke/packaging runners.
- Installing Python packages via host `pip`.

## User-Visible Impact

- Pure `docs/**` / `openspec/**` changes run and record `make pre-commit-docs` even when `GATE_TREES_CHANGE` is set, skipping all Cargo builds and 1,823 widget tests.
- Pure allowlisted tooling/policy script changes (such as `scripts/check-*.py` or `scripts/proof-strength.py`) run `make pre-commit-tooling` + `make check-smoke-proof` locally and `Lint (Tooling-only)` in CI without compiling Rust or running widget tests, while preserving all 5 Ruleset required checks and SonarQube scanning.
- Python changes violating `S1871`, `S5864`, `S8786`, `S5850`, `S9154`, unused bindings, or type safety fail locally during `make check-python-hygiene` before push.
