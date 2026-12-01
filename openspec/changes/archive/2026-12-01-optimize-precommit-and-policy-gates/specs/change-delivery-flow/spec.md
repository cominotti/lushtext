# change-delivery-flow Delta Specification

## MODIFIED Requirements

### Requirement: Pre-commit caches clean checks by tree hash while pre-push enforces smoke proofs
`.githooks/pre-commit` SHALL reuse `stamp-valid` when the clean staged `git write-tree` matches the 1800 s stamp written by `stamp-write`, else run `verify pre-commit-docs` on `docs-only`, `verify pre-commit-tooling` on `tooling-only`, or `verify pre-commit`. Zero-`.rs` `pre-commit-docs` and `pre-commit-tooling` SHALL omit `check-fmt`, `docs-only` SHALL exclude executable scripts, and `.githooks/pre-push` SHALL run `invowk cmd check smoke-proof`.

#### Scenario: Stamped clean tree skips redundant Clippy on commit
- **WHEN** `invowk cmd check` succeeded on the exact `git write-tree` within 1800 seconds, no unstaged or untracked files exist, and `MERGE_HEAD` is absent
- **THEN** `.githooks/pre-commit` exits 0 using the stamp without re-running Clippy

#### Scenario: Dirty worktree refuses both stamp write and stamp reuse
- **WHEN** unstaged edits, untracked files, expired stamp, `MERGE_HEAD`, or `LUSHTEXT_SKIP_PRECOMMIT_STAMP=1` is present
- **THEN** `stamp-write` deletes any stale stamp and `.githooks/pre-commit` runs `invowk cmd verify pre-commit`

#### Scenario: Pre-push blocks unverified UI branch commits
- **WHEN** a branch modifies UI-relevant files relative to `origin/main` and lacks matching smoke summaries
- **THEN** `.githooks/pre-push` fails and points to `invowk cmd smoke ui`

#### Scenario: Tooling-only commit runs zero-Cargo script policy checks
- **WHEN** a non-merge commit modifies only allowlisted `tooling-only` files such as `scripts/proof-strength.py`, `.claude/workflows/programme-change.js`, or `.agents/skills/skill-policy.toml`
- **THEN** `.githooks/pre-commit` runs `invowk cmd verify pre-commit-tooling` without invoking `check-fmt` or Clippy

#### Scenario: Docs-only commit skips check-fmt, excludes executable scripts, and trims non-doc checks
- **WHEN** a commit stages only `docs/thresholds.md` (even alongside unstaged WIP edits to a `.rs` file)
- **THEN** `.githooks/pre-commit` runs `invowk cmd verify pre-commit-docs` without `check-fmt`, `python-hygiene`, or zero-doc-input checks (`precommit-scope`, `invowkfile`, `workflow-timeouts`, `flatpak-ci-builds`, `end-user-smoke-workflow`, `gtk-axioms`), while retaining `workflow-scripts` (for `.agents/rules/*.md` headings), routing `.claude/workflows/**` and `.agents/skills/skill-policy.toml` to `tooling-only`, and routing `.agents/skills/*/scripts/**` (and any `*.py`/`*.sh`/`*.js`/`*.mjs` under `ALLOWED_DIRS`) to `full`

### Requirement: Local CI-parity verification runs in one ordered gate
Unless `--force-full` (`VERIFY_FORCE_FULL=1`), `invowk cmd verify local` SHALL classify via `precommit-scope.py verify-scope-worktree`: `docs-only` runs/records `verify pre-commit-docs` (even dirty without `--change`); `tooling-only` runs/records `verify pre-commit-tooling` + `check smoke-proof`; `full` runs `verify fast`, `cargo deny`, `test`, `test prop`, `fuzz corpus-replay`, GTK Lush/axiom checks, needed smokes, and `check smoke-proof` (`--query-required` fails outside 0/1).

#### Scenario: Non-visual local verification runs zero Cargo smoke checks
- **WHEN** `invowk cmd verify local` runs on a `full` branch with no visual-sensitive or accessibility-relevant diffs
- **THEN** automatic smoke selection skips `smoke ui` and `invowk cmd check smoke-proof` exits 0 in pure Python without spawning Cargo

#### Scenario: Local parity catches rustdoc broken links before push
- **WHEN** a public module doc comment links a private item
- **THEN** `invowk cmd verify fast` and `invowk cmd verify local` fail on `cargo doc --workspace --no-deps`

#### Scenario: Clean docs-only branch skips redundant Rust builds in verify-local
- **WHEN** `invowk cmd verify local` runs (with or without `--change`) on a clean worktree passing `precommit-scope.py docs-only-range`
- **THEN** it runs `invowk cmd verify pre-commit-docs` (recording `'invowk cmd verify pre-commit-docs'` when `--change` / `GATE_TREES_CHANGE` is set) without compiling Rust or launching widget/smoke suites

#### Scenario: Tooling-only branch skips 1,823 widget tests and Cargo builds in verify-local
- **WHEN** `invowk cmd verify local` runs on a branch touching only allowlisted `tooling-only` paths such as `scripts/proof-strength.py` or `scripts/check-python-hygiene.py`
- **THEN** it runs `invowk cmd verify pre-commit-tooling` (recording `'invowk cmd verify pre-commit-tooling'` when `--change` / `GATE_TREES_CHANGE` is set) and `invowk cmd check smoke-proof` without compiling Rust or running `invowk cmd test` or `invowk cmd smoke ui`

#### Scenario: Visual-geometry-only smoke does not force accessibility and visual smokes
- **WHEN** `invowk cmd verify local --change <C>` runs on a branch touching only `scripts/check-visual-proof-policy.py`
- **THEN** automatic smoke selection runs and records `invowk cmd smoke visual-geometry` without forcing `invowk cmd smoke accessibility` or `invowk cmd smoke visual`

#### Scenario: Dirty docs-only worktree short-circuits without --change and records nothing
- **WHEN** `invowk cmd verify local` runs on a dirty `docs-only` worktree without `--change` vs. with `--change`
- **THEN** without `--change` it short-circuits to `invowk cmd verify pre-commit-docs`, while with `--change` it invokes `gate-trees.sh record ... -- ./scripts/verify-local.sh pre-commit-docs` and fails closed on dirty status like `tooling-only`

### Requirement: CI workflows short-circuit docs-only pull requests without dropping required checks
PR CI SHALL classify `base...head` via `precommit-scope.py` (`docs-only` -> `Lint (Docs-only)`, `tooling-only` -> `Lint (Tooling-only)` with Rust `1.98.0` for `cargo metadata`/`cargo tree` without `rustfmt`, `full` `Lint` installing `nodejs` and adding `invowk cmd check policy-repo --ci`, and `run-widget-tests.sh --self-test` running once in `Widget Shard Table`) while keeping `sonarqube.yml` on `tooling-only` and all 5 Ruleset `23911547` checks `Success`.

#### Scenario: Docs-only PR keeps required ruleset checks green
- **WHEN** a pull request touches only `docs/`, `openspec/`, `.claude/` non-workflow docs, `.agents/` non-script/non-policy-manifest docs, or root `*.md`
- **THEN** `GTK Axioms`, `GTK Axioms (GNOME 50 floor)`, and the PR `Kani Proof Harnesses` jobs skip heavy containers via step conditions and exit 0, while non-required heavy jobs skip

#### Scenario: Non-gtk-lush PR skips GTK Lush checks cleanly
- **WHEN** a pull request modifies application or tooling files outside `crates/gtk-lush/`, `crates/gtk-lush-adoption-lab/`, `fixtures/gtk-lush-adoption/`, `.cargo/`, `workspace-hack/`, manifests, `invowkfile.cue`, `scripts/tooling-pins.toml`, `ci.yml`, and GTK axiom scripts
- **THEN** `GTK Lush MSRV` (also skipped whenever `GTK_LUSH_MSRV == rust-toolchain.toml`) and the `gtk-lush-*` steps (`gtk-lush doctests`, `gtk-lush examples`, and `gtk-lush stock-fixtures` via `stock_fixtures_changed`) in `Non-widget Tests` skip, `GTK Lush API Advisory` runs on `schedule`/`workflow_dispatch` rather than PRs, and `GTK Axioms` / `GTK Axioms (GNOME 50 floor)` run their skip-stub step and report `Success`

#### Scenario: Tooling-only PR runs fast ubuntu Lint (Tooling-only) and preserves required checks
- **WHEN** a pull request modifies only allowlisted `tooling-only` files such as `scripts/proof-strength.py` or `.githooks/pre-commit`
- **THEN** `Lint (Tooling-only)` runs `invowk cmd verify pre-commit-tooling` with `invowk`, Rust `1.98.0` (without `components: rustfmt`), and pinned `ruff`/`ty` on `ubuntu-latest`, `sonarqube.yml` still scans the PR, heavy Rust/widget/Flatpak/Snap jobs skip, and all 5 Ruleset `23911547` required checks report `Success`

#### Scenario: Full PR lint covers all repo audits and widget self-test runs once
- **WHEN** a `full` pull request runs CI
- **THEN** `Lint` installs `nodejs` and executes `invowk cmd check policy-repo --ci` alongside its existing explicit steps, and `Widget Shard Table` executes `./scripts/run-widget-tests.sh --self-test` once without repeating it inside each `Widget Tests` matrix shard

### Requirement: Python policy and smoke scripts pass static hygiene checks
`invowk cmd check python-hygiene` SHALL run in `invowk cmd check policy-repo`, `invowk cmd check policy-scripts`, and CI `Lint` / `Lint (Tooling-only)` jobs (omitted from `policy-docs` once `*.py` and script paths leave `docs-only`), failing on Python syntax errors, bare `except:`, duplicate dict keys, `S1871`, `S5850`, `S5855`, `S5864`, `S8786`, and `S9154` unless annotated with `# python-hygiene-ok:`.

#### Scenario: Redundant regex alternation fails locally
- **WHEN** a Python script under `scripts/` contains `re.compile(r"foo|foo")` without an exemption comment
- **THEN** `invowk cmd check python-hygiene` fails naming the file and line
