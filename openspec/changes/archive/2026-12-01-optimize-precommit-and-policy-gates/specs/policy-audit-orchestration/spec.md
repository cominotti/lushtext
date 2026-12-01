# policy-audit-orchestration Specification

## Purpose

Orchestrate repository invariant audits and tooling script self-tests in `scripts/check-policy.sh` with zero duplication, fail-closed self-test scoping, bounded read-only parallelism, and symmetric parity across local hooks, `verify local`, and CI `lint`.

## ADDED Requirements

### Requirement: Repository invariant audits run separately from pure tooling self-tests

`scripts/check-policy.sh` SHALL separate live repo/code/doc/toolchain-sync audits (`repo`) from pure script self-tests (`self-tests`), extracting embedded repo checks (`wait-for.sh --audit-repo`, `responsiveness-smoke-driver.py check-policy-sync`, `check-fast-lane.py --audit-repo`, `build-cache.sh audit`, `precommit-scope.py check-includes`) into `repo`. `scripts/check-policy.sh full` SHALL always run `repo` and run `self-tests` via fail-closed trigger.

#### Scenario: Pure Rust diff runs repo audits and skips pure script self-tests
- **WHEN** `scripts/check-policy.sh full` runs on a branch and worktree touching only `crates/lushtext-ui/src/` with `origin/main` resolvable and `LUSHTEXT_FORCE_SELF_TESTS` unset
- **THEN** `repo` audits run and pure `self-tests` (including `agent-helpers` live cgroup probes) are skipped

#### Scenario: Extracted repo audits catch live invariants without running self-tests
- **WHEN** `invowk cmd check policy-repo` runs against a checkout containing a banned `pgrep -f` in `scripts/`, an out-of-sync `ATTACH_DEADLINE_US`, or a `kani_proofs*.rs` entry on the fast-lane allowlist
- **THEN** the extracted audit in `policy-repo` fails even when `self-tests` did not execute

#### Scenario: Local agent-helpers live systemd probes block tooling changes
- **WHEN** `scripts/` or `.githooks/` is modified locally on a host with `systemd-run --user`
- **THEN** `scripts/check-policy.sh full` runs `self-tests` including `agent-helpers` live cgroup/envelope probes locally

### Requirement: Tooling self-tests trigger fail-closed on tooling, CI, or toolchain diffs

`scripts/precommit-scope.py self-tests-needed-worktree [BASE]` SHALL exit 0 whenever `BASE...HEAD` or the working tree touches `scripts/**`, `.githooks/**`, `.github/**`, `.agents/skills/*/scripts/**`, `.claude/workflows/**`, `build-aux/**`, `invowkfile.cue`, `rust-toolchain.toml`, `ruff.toml`, `ty.toml`, or `sonar-project.properties`, or when `VERIFY_FORCE_FULL=1`, `LUSHTEXT_FORCE_SELF_TESTS=1`, or git/base-ref resolution fails.

#### Scenario: Tooling or CI or toolchain diff triggers self-tests
- **WHEN** a branch modifies `rust-toolchain.toml`, `.github/workflows/ci.yml`, `.agents/skills/publish-release/scripts/validate-release-notes.py`, or any file under `scripts/`
- **THEN** `precommit-scope.py self-tests-needed-worktree` exits 0 and `scripts/check-policy.sh full` runs `self-tests`

#### Scenario: Unresolvable base ref or force flag fails closed
- **WHEN** `origin/main` cannot be resolved in a shallow checkout or `LUSHTEXT_FORCE_SELF_TESTS=1` is set
- **THEN** `precommit-scope.py self-tests-needed-worktree` exits 0 and `self-tests` execute

### Requirement: Policy suites eliminate duplicate runs, orphan checks, and CI parity gaps

Within any aggregate suite, `agent-docs` and `agent-skills` SHALL execute `validate-agent-skills.py` and `check-filesystem-boundary.sh` at most once each; `full` SHALL include `agent-skills`; `self-tests` SHALL include `flatpak-identity-verifier` and `release-helper`; and CI `Lint` SHALL invoke `invowk cmd check policy-repo --ci` to enforce all non-Cargo, non-systemd repo audits missing from its dedicated steps.

#### Scenario: Duplicate agent-skill and filesystem-boundary scans do not repeat
- **WHEN** `scripts/check-policy.sh docs`, `scripts`, or `repo` runs `agent-docs` and `agent-skills`
- **THEN** `test-agent-topology.py`, `test-gtk-debug-config.py`, `test-validate-agent-skills.py`, `validate-agent-skills.py`, and `check-filesystem-boundary.sh` each execute once per suite while standalone `invowk cmd check agent-docs` remains complete

#### Scenario: Broken agent-topology fails full policy
- **WHEN** `agent-topology.py validate` fails in a `full` checkout
- **THEN** `scripts/check-policy.sh full` fails because `agent-skills` is part of `repo`

#### Scenario: CI full-PR lint closes the non-Cargo repo-audit parity gap
- **WHEN** CI runs the `Lint` job (with `nodejs` installed) on a `full` pull request
- **THEN** `invowk cmd check policy-repo --ci` executes all 17 non-Cargo, non-systemd checks missing from dedicated CI `Lint` steps (`settings-writes`, `font-zoom-registration`, `signal-connections`, `thresholds`, `kill-point-gating`, `terminology`, `accessibility-policy`, `automation-docs`, `flatpak-permissions`, `end-user-smoke-workflow`, `agent-docs --no-nested-audits`, `workflow-scripts`, `precommit-scope` `check-includes`, `build-cache-audit`, `wait-for-audit`, `fast-lane-audit`, `responsiveness-policy-sync`) without duplicating existing CI steps

### Requirement: Pure read-only static repo audits run with bounded parallelism

`scripts/check-policy.sh` SHALL execute independent pure read-only static repo audits with a default cap of `LUSHTEXT_POLICY_JOBS=4` (never `nproc`), replaying captured logs deterministically from a trap-cleaned temporary directory, while keeping Cargo/Blueprint checks (`rust-ast-policy`, `hakari`, `visual-proof-policy`, `hexagonal-boundaries`, `explicit-simd`, `agent-skills`, `blueprint`) and `self-tests` serialized.

#### Scenario: Bounded worker pool fails cleanly with ordered logs and zero temp leaks
- **WHEN** `LUSHTEXT_POLICY_JOBS=4` runs `repo` and one background static audit exits non-zero
- **THEN** `scripts/check-policy.sh` prints the complete captured output of every check in deterministic order, exits non-zero, and removes its temporary log directory on `EXIT`/`INT`/`TERM`

#### Scenario: Explicit serial override and Cargo isolation hold
- **WHEN** `LUSHTEXT_POLICY_JOBS=1` is set or `repo` includes Cargo/Blueprint checks and `self-tests`
- **THEN** all checks run one at a time under `LUSHTEXT_POLICY_JOBS=1`, and Cargo-invoking checks (including `agent-skills` `cargo metadata`) plus `self-tests` never run concurrently against `target/` or host cgroup scopes
