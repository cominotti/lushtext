## MODIFIED Requirements

### Requirement: Merge-lock gates reuse evidence only for an identical tree
Under `MERGE-LOCK`, a gate SHALL be skipped only when `scripts/gate-trees.sh` finds a pass for the scope-appropriate gates on the post-merge `HEAD^{tree}`, recorded on a clean worktree. An `origin/main` merge that made a commit SHALL rerun the gates owed by the stricter of branch and merged-in scopes, smokes included when either side touches a smoke-relevant file. Before `gh pr merge`, the agent SHALL re-fetch and require `origin/main` to be an ancestor of `HEAD`.

#### Scenario: A no-op merge reuses the recorded runs
- **WHEN** `git merge origin/main` reports "Already up to date" and `gate-trees.log` has passing `make check` and `make test` lines (or `make pre-commit-tooling` for a `tooling-only` tree, or `make pre-commit-docs` for a `docs-only` tree) with `tree=` equal to `HEAD^{tree}`, written on a clean worktree
- **THEN** neither gate is rerun, and the stage names the reused lines

#### Scenario: A merge that changes the tree reruns every gate
- **WHEN** the merge brings in any commit that changes `HEAD^{tree}` so the union diff is `full` (or brings in a `Makefile`/Rust/UI/workflow/runner file onto a `tooling-only` branch)
- **THEN** `make check` and the full `make test` run on the post-merge tree, and so do the owed smoke lane(s) (`accessibility-smoke` + `visual-smoke` when `is_relevant` matches, `visual-geometry-smoke` when `any_visual_sensitive`/`cargo-gtk-proof` matches) when either side touches a smoke-relevant file, each recorded through `gate-trees.sh record`

#### Scenario: A fixed tree without a full record runs the gate
- **WHEN** stage 4 committed a fix and reran only the affected tests, so no full `make test` line names the current tree
- **THEN** the merge step runs `make test`

#### Scenario: A dirty run records nothing
- **WHEN** `gate-trees.sh record` runs a gate that passes while `git status --porcelain` is not empty before or after it
- **THEN** no line is written to `gate-trees.log`, and `gate-trees.sh lookup` for that tree exits 1

#### Scenario: A gate that passed and failed on one tree is not reused
- **WHEN** `gate-trees.log` holds a pass and a fail of `make test` for the current `HEAD^{tree}`, both recorded on a clean worktree
- **THEN** `gate-trees.sh lookup` for that tree exits 1, naming the fail, and the merge step runs the gate

#### Scenario: A gate that never ran is not a result
- **WHEN** the recorded command exits 75, 78, 126 or 127 (busy, off its CPUs, not executable, not found)
- **THEN** `gate-trees.sh record` writes no line and returns that status

#### Scenario: A hang or a kill leaves a trace
- **WHEN** the recorded command times out (124) or is killed by a signal (128 and above) on a clean, unchanged tree
- **THEN** `gate-trees.sh record` appends a `result=interrupted` line and returns that status, and a later `lookup` for that tree neither reuses nor refuses on it but names it on stderr

#### Scenario: Main moves before the PR merge
- **WHEN** `origin/main` gains a commit after the merge step and before `gh pr merge`
- **THEN** the ancestor check fails and the agent repeats the merge step instead of merging

### Requirement: The apply tree's records are checked before the merge stage
Before the merge stage starts, the script SHALL check `scripts/precommit-scope.py verify-scope-range origin/main HEAD`: `docs-only` owes `make pre-commit-docs` (or `make check`), `tooling-only` owes `make pre-commit-tooling` (or `make check`), and `full` owes `make check`, `make test`, and the owed smoke lane(s) (`accessibility-smoke` + `visual-smoke` for `is_relevant`, `visual-geometry-smoke` for `any_visual_sensitive`/`cargo-gtk-proof`).

#### Scenario: An apply tree without a make test record stops before the merge stage
- **WHEN** a `full` apply stage's tree has a `make check` pass on record and no `make test` pass, and `origin/main` has not moved
- **THEN** the script's apply verification stops the run before the merge stage starts, and no merge prompt tells the agent to rerun nothing without a lookup

#### Scenario: A merge that brought smoke-relevant files in owes smoke records
- **WHEN** a merge in the branch brought an `is_relevant` or `any_visual_sensitive` file in
- **THEN** `smokeCheck` outputs the owed lane(s) (`a11y`, `vg`, or `both`), the apply stage records them on its committed tree, and after a no-op merge `post-merge` checks those same lane records

#### Scenario: A non-merge UI commit owes smoke records
- **WHEN** a non-merge branch commit touches a file under `crates/lushtext-ui/src/ui/`
- **THEN** `smokeCheck` prints `both` (never `hook`) and `apply-verify` requires passing `gate-trees.sh` records for all three smokes on the apply tree

#### Scenario: A visual-only branch commit owes only visual-geometry-smoke
- **WHEN** a branch commit touches only `crates/lushtext-model/src/automation/mod.rs`
- **THEN** `smokeCheck` prints `vg` and `apply-verify` verifies only `make visual-geometry-smoke` without requiring unrelated accessibility smokes

#### Scenario: A tooling-only apply tree verifies with pre-commit-tooling
- **WHEN** `origin/main...HEAD` touches only allowlisted `tooling-only` files and `gate-trees.log` holds a clean `make pre-commit-tooling` pass on `HEAD^{tree}`
- **THEN** `apply-verify` passes without requiring a fabricated `make test` record

### Requirement: Gate records are append-only and checked after the merge
`gate-trees.log` SHALL be append-only. A fail SHALL be set aside only by a void line the coordinator appends, naming that one fail line and the log that shows the gate never ran. After a merged verdict, the tree that reached `main` SHALL be checked against the scope-appropriate records for the stricter of branch and merged-in scopes.

#### Scenario: The coordinator voids a fail that never ran
- **WHEN** a `make test` fail line's log shows a wrapper's usage refusal, and the coordinator runs `gate-trees.sh void` naming that line's timestamp and gate, that log and a reason
- **THEN** a `result=void` line is appended, the fail line stays in the log, and `lookup` ignores that fail line only, so a later fail of the same gate on that tree still refuses the reuse

#### Scenario: A void that does not name exactly one fail line is refused
- **WHEN** `gate-trees.sh void` names a timestamp and gate that match no fail line, two fail lines, a pass line or a fail already voided, or gives a missing or empty log or no reason
- **THEN** it exits 2 and writes no line

#### Scenario: The tree on main is checked against the records
- **WHEN** the merge stage returns a merged verdict
- **THEN** it also returns the merged tree, and a read-only agent checks that GitHub's merge commit is on `origin/main` with that tree and that `gate-trees.sh lookup --tree` finds passes for the gates owed by the stricter of `MC^1..MC^2` and (when `AH != MC^2`) `AH..MC^2` (`make pre-commit-docs`, `make pre-commit-tooling`, or `make check` + `make test` + owed smoke lane(s)); a missing helper, failed classifier, or missing record stops the run with a report that the change is already on `main`

### Requirement: Pre-commit caches clean checks by tree hash while pre-push enforces smoke proofs
`.githooks/pre-commit` SHALL reuse `scripts/precommit-scope.py stamp-valid` when the clean staged `git write-tree` matches the 1800 s working-tree stamp written by `stamp-write`, else run `make pre-commit-docs` on `docs-only` diffs, `make pre-commit-tooling` on `tooling-only` diffs, or `make pre-commit`. `.githooks/pre-push` SHALL run `make check-smoke-proof`.

#### Scenario: Stamped clean tree skips redundant Clippy on commit
- **WHEN** `make check` succeeded on the exact `git write-tree` within 1800 seconds, no unstaged or untracked files exist, and `MERGE_HEAD` is absent
- **THEN** `.githooks/pre-commit` exits 0 using the stamp without re-running Clippy

#### Scenario: Dirty worktree refuses both stamp write and stamp reuse
- **WHEN** unstaged edits, untracked files, expired stamp, `MERGE_HEAD`, or `LUSHTEXT_SKIP_PRECOMMIT_STAMP=1` is present
- **THEN** `stamp-write` deletes any stale stamp and `.githooks/pre-commit` runs `make pre-commit`

#### Scenario: Pre-push blocks unverified UI branch commits
- **WHEN** a branch modifies UI-relevant files relative to `origin/main` and lacks matching smoke summaries
- **THEN** `.githooks/pre-push` fails and points to `make smoke-ui`

#### Scenario: Tooling-only commit runs zero-Cargo script policy checks
- **WHEN** a non-merge commit modifies only allowlisted `tooling-only` files such as `scripts/proof-strength.py`
- **THEN** `.githooks/pre-commit` runs `make pre-commit-tooling` without invoking Clippy

### Requirement: Local CI-parity verification runs in one ordered gate
Unless `VERIFY_FORCE_FULL=1`, `make verify-local` SHALL classify diffs via `precommit-scope.py verify-scope-worktree`: clean `docs-only` runs/records `make pre-commit-docs`; `tooling-only` runs/records `make pre-commit-tooling` plus `make check-smoke-proof`; `full` runs `verify-local-fast`, `cargo deny`, `make test`, `make test-prop`, `make fuzz-corpus-replay`, conditional GTK Lush/axiom checks, needed smoke lane(s), and `make check-smoke-proof`.

#### Scenario: Non-visual local verification runs zero Cargo smoke checks
- **WHEN** `make verify-local` runs on a `full` branch with no visual-sensitive or accessibility-relevant diffs
- **THEN** `VERIFY_RUN_SMOKES=auto` skips `smoke-ui` and `make check-smoke-proof` exits 0 in pure Python without spawning Cargo

#### Scenario: Local parity catches rustdoc broken links before push
- **WHEN** a public module doc comment links a private item
- **THEN** `make verify-local-fast` and `make verify-local` fail on `cargo doc --workspace --no-deps`

#### Scenario: Clean docs-only branch skips redundant Rust builds in verify-local
- **WHEN** `make verify-local` runs (with or without `GATE_TREES_CHANGE`) on a clean worktree passing `precommit-scope.py docs-only-range`
- **THEN** it runs `make pre-commit-docs` (recording `'make pre-commit-docs'` when `GATE_TREES_CHANGE` is set) without compiling Rust or launching widget/smoke suites

#### Scenario: Tooling-only branch skips 1,823 widget tests and Cargo builds in verify-local
- **WHEN** `make verify-local` runs on a branch touching only allowlisted `tooling-only` paths such as `scripts/proof-strength.py` or `scripts/check-python-hygiene.py`
- **THEN** it runs `make pre-commit-tooling` (recording `'make pre-commit-tooling'` when `GATE_TREES_CHANGE` is set) and `make check-smoke-proof` without compiling Rust or running `make test` or `make smoke-ui`

#### Scenario: Visual-geometry-only smoke does not force accessibility and visual smokes
- **WHEN** `make verify-local GATE_TREES_CHANGE=<C>` runs on a branch touching only `scripts/check-visual-proof-policy.py`
- **THEN** `VERIFY_RUN_SMOKES=auto` runs and records `make visual-geometry-smoke` without forcing `make accessibility-smoke` or `make visual-smoke`

### Requirement: CI workflows short-circuit docs-only pull requests without dropping required checks
Pull-request CI workflows SHALL classify `base...head` via `scripts/precommit-scope.py` (`verify-scope-range`, `gtk-lush-changed-range`, `axioms-changed-range`, `stock-fixtures-changed-range`), routing `docs-only` PRs to `Lint (Docs-only)` and `tooling-only` PRs to `Lint (Tooling-only)` while keeping `sonarqube.yml` active on `tooling-only` and keeping all 5 Ruleset `23911547` required checks reporting `Success`.

#### Scenario: Docs-only PR keeps required ruleset checks green
- **WHEN** a pull request touches only `docs/`, `openspec/`, `.claude/`, `.agents/`, or root `*.md`
- **THEN** `GTK Axioms`, `GTK Axioms (GNOME 50 floor)`, and the PR `Kani Proof Harnesses` jobs skip heavy containers via step conditions and exit 0, while non-required heavy jobs skip

#### Scenario: Non-gtk-lush PR skips GTK Lush checks cleanly
- **WHEN** a pull request modifies application or tooling files outside `crates/gtk-lush/`, `crates/gtk-lush-adoption-lab/`, `fixtures/gtk-lush-adoption/`, `.cargo/`, `workspace-hack/`, manifests, `Makefile`, `ci.yml`, and GTK axiom scripts
- **THEN** `GTK Lush MSRV` (also skipped whenever `GTK_LUSH_MSRV == rust-toolchain.toml`) and the `gtk-lush-*` steps (`gtk-lush-doctests`, `gtk-lush-examples`, and `gtk-lush-stock-fixtures` via `stock_fixtures_changed`) in `Non-widget Tests` skip, `GTK Lush API Advisory` runs on `schedule`/`workflow_dispatch` rather than PRs, and `GTK Axioms` / `GTK Axioms (GNOME 50 floor)` run their skip-stub step and report `Success`

#### Scenario: Tooling-only PR runs fast ubuntu Lint (Tooling-only) and preserves required checks
- **WHEN** a pull request modifies only allowlisted `tooling-only` files such as `scripts/proof-strength.py` or `.githooks/pre-commit`
- **THEN** `Lint (Tooling-only)` runs `make pre-commit-tooling` with Rust `1.98.0` and pinned `ruff`/`ty` on `ubuntu-latest`, `sonarqube.yml` still scans the PR, heavy Rust/widget/Flatpak/Snap jobs skip, and all 5 Ruleset `23911547` required checks report `Success`

### Requirement: Python policy and smoke scripts pass static hygiene checks
`make check-python-hygiene` SHALL run in `make check-policy`, `make check-policy-scripts`, `make check-policy-docs`, and CI lint jobs, failing on Python syntax errors, bare `except:`, duplicate dict keys, `S1871`, `S5850`, `S5855`, `S5864`, `S8786`, and `S9154` unless annotated with `# python-hygiene-ok:`.

#### Scenario: Redundant regex alternation fails locally
- **WHEN** a Python script under `scripts/` contains `re.compile(r"foo|foo")` without an exemption comment
- **THEN** `make check-python-hygiene` fails naming the file and line
