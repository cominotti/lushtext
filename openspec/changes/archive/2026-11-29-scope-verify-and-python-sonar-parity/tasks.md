# Tasks: `scope-verify-and-python-sonar-parity`

- Kani: none (no proven module touched)
- Timing: none (no timed path touched)

## Phase 1: Tooling Pins, Verified Installer, and Python Sonar Parity (Option B)

- [x] 1.1 Create `scripts/tooling-pins.toml` with exact `0.17.6` (`ruff`) and `0.0.112` (`ty`) versions, URL templates, and Linux `x86_64`/`aarch64` SHA-256 checksums (`KANI_VERSION` remains exclusively in `Makefile` until `replace-make-with-invowk`).
- [x] 1.2 Write failing-first offline `--self-test` in `scripts/install-ci-tool.sh` (verifying checksum mismatch rejection, missing tool error, and verified extraction), then implement `scripts/install-ci-tool.sh` (`shellcheck`-clean).
- [x] 1.3 Install pinned `ruff` and `ty` locally via `./scripts/install-ci-tool.sh ruff ty` and audit all Python scripts across `scripts/`, `build-aux/`, and `.agents/skills/*/scripts/`.
- [x] 1.4 Add failing-first self-tests to `scripts/check-python-hygiene.py` covering historical SonarQube defects (`S1871`, `S5864` non-callable + `# type: ignore` calls, `S8786` regex backtracking, `S5850` ungrouped anchor precedence, `S9154` nested `with`) and negative controls (linear `[a-z0-9]+(?:-[a-z0-9]+)*`, `(^|\s)`, 1-line `elif ...: continue`), then implement the AST + `re._parser` rules and recursive discovery.
- [x] 1.5 Add `ruff.toml` and `ty.toml`, resolve all genuine findings in existing Python scripts, wire `ruff` and `ty` into `make check-python-hygiene` (fail-closed in CI or when `.py` diffs exist), and add `scripts/tooling-pins.toml`, `ruff.toml`, and `ty.toml` to `sonar.sources` in `sonar-project.properties`.

## Phase 2: Fail-Closed 3-Tier `verify-scope` and Local/CI Scoping

- [x] 2.1 Add failing-first `--self-test` cases in `scripts/precommit-scope.py` for `verify-scope-range`, `verify-scope-worktree`, `tooling-only` (exact `frozenset` allowlist), fail-closed `MERGE_HEAD` / empty-diff / unlisted-path handling, and the 4 `check-includes` invariants (no Rust build/test input in `tooling-only`, no `is_relevant`/`is_visual_sensitive` overlap, every `tooling-only` script exercised by `check-policy-scripts`, and `Makefile` `check-policy` parity against `check-policy-scripts`), then implement them and remove pure static checkers from `GTK_LUSH_EXACT`.
- [x] 2.2 Add `check-policy-scripts` (pure-script targets including `check-ui-template-contract`, `check-agent-docs`, `check-agent-skills`, `LUSHTEXT_PRECOMMIT=1 ./scripts/check-visual-proof-policy.py --self-test`, and `./scripts/install-ci-tool.sh --self-test`), add `check-agent-docs` to `check-policy`, add `pre-commit-tooling`, update `verify-local` to scope `docs-only` / `tooling-only` / `full` (recording `'make pre-commit-docs'` or `'make pre-commit-tooling'` when `GATE_TREES_CHANGE` is set), and decouple single-lane smoke runs from `smoke-ui`.
- [x] 2.3 Add failing-first scratch-repo cases in `scripts/test-git-hooks.sh` (pure `tooling-only` commit skipping Clippy and mixed `tooling + .rs` commit running full `pre-commit`), then update `.githooks/pre-commit` to dispatch `make pre-commit-tooling`.
- [x] 2.4 Update `.github/workflows/ci.yml` (`tooling_only` default `'false'` on `push`, `Lint (Tooling-only)` on `ubuntu-latest` with Rust `1.98.0` + `rustfmt` + cached `ruff`/`ty`, cached `ruff`/`ty` + `LUSHTEXT_REQUIRE_PYTHON_TOOLS=1` in `Lint` and `Lint (Docs-only)`, and step-level skip stubs on `GTK Axioms` and `GTK Axioms (GNOME 50 floor)`), `kani.yml` (step-level skip stubs on required Kani shards), `flatpak.yml`, and `snap.yml` while keeping `sonarqube.yml` running on `tooling_only`.
- [x] 2.5 Update `.claude/workflows/programme-change.js` (classifying `MC^1..MC^2` and, only when `AH != MC^2`, `AH..MC^2`, taking the stricter tier), `.claude/workflows/programme-change.test.mjs`, `AGENTS.md`, `.agents/rules/{parallel-agent-work,build,testing}.md`, `.agents/skills/change-delivery/SKILL.md`, and `docs/end-user-coverage.md`.

## Phase 3: Review, Archive-Before-Final-Gate, CI Watch, and Merge

- [x] 3.1 Run 3-lens independent code review (`invoke_subagent`) and fix all confirmed findings.
- [x] 3.2 Sync delta specs to `openspec/specs/change-delivery-flow/spec.md` and `openspec/specs/python-sonar-parity/spec.md`, archive `scope-verify-and-python-sonar-parity`, run `openspec validate --all --strict`, and commit (`git commit -S`).
- [x] 3.3 Run full local CI-parity gate on clean final tree (`./scripts/heavy.sh --envelope 16G -- make verify-local GATE_TREES_CHANGE=scope-verify-and-python-sonar-parity`), push, watch all PR CI + SonarQube runs to green (`gh run watch`), and merge under `$H/MERGE-LOCK`.
