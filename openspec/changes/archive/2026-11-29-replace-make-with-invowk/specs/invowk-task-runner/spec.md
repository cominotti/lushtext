# invowk-task-runner Specification

## Purpose

Replace GNU `make` and root `Makefile` completely with Invowk `0.19.0` (`invowkfile.cue` + shellcheck-clean `scripts/*.sh` drivers + single-source `scripts/tooling-pins.toml` + CI bootstrap composite action), providing typed hierarchical subcommands, explicit `env_inherit_mode: "allow"` host environment isolation, and fail-closed static audits.

## ADDED Requirements

### Requirement: Repository task execution uses Invowk 0.19.0 without GNU Make or Makefile
The repository SHALL define all 161 non-`help` development, check, test, smoke, verification, packaging, and release tasks in root `invowkfile.cue` (`invowk_version: ">=0.19.0"`) with hierarchical subcommands and typed flags instead of root `Makefile` or GNU `make`. Non-reserved flag names such as `--release-version` SHALL be used (avoiding Invowk's reserved `--version` flag), and both `invowk validate` and `invowk audit --severity medium` SHALL pass with zero findings.

#### Scenario: Root Makefile is absent and invowk validate + audit pass
- **WHEN** `invowk validate ./invowkfile.cue` and `invowk audit --severity medium ./invowkfile.cue` run in the repository root
- **THEN** root `Makefile` does not exist, `invowkfile.cue` validates cleanly, and `invowk audit --severity medium` reports zero findings

#### Scenario: Hierarchical commands validate flag types before running
- **WHEN** a developer runs `invowk cmd verify local --help` or passes an unknown flag or invalid boolean value
- **THEN** Invowk rejects the invalid invocation before executing any underlying driver script

### Requirement: Every Invowk runtime isolates host environment inheritance explicitly
Every command implementation in `invowkfile.cue` SHALL configure an explicit `env_inherit_mode` (`"allow"` with an exact POSIX-identifier `env_inherit_allow` list, or `"none"`) rather than inheriting all host environment variables by omission or `"all"`. Secret credentials such as `SONAR_TOKEN` SHALL be omitted from the shared `_env_allow` list and granted only to `sonar local`.

#### Scenario: Audit rejects default or unrestricted host environment inheritance
- **WHEN** `invowk audit --severity medium ./invowkfile.cue` inspects all commands in `invowkfile.cue`
- **THEN** zero `env-exfiltration-command-*` findings are emitted because every runtime explicitly declares `env_inherit_mode: "allow"` (or `"none"`)

#### Scenario: Shared allowlist excludes Sonar credentials
- **WHEN** general check, test, or smoke commands execute under `_env_allow`
- **THEN** `SONAR_TOKEN` is not in the shared `env_inherit_allow` list

### Requirement: Tool versions, checksums, and GTK Lush crate lists live in scripts/tooling-pins.toml
`scripts/tooling-pins.toml` SHALL centralize external release archive URLs and SHA-256 digests (`[tools.invowk]`, `[tools.ruff]`, `[tools.ty]`), shared Rust/Kani/Cargo pins (`[rust]`), and GTK Lush package/crate pins (`[gtk_lush]`). `scripts/install-ci-tool.sh` SHALL verify digests and install tools, and `.github/actions/setup-tooling/action.yml` SHALL cache and invoke it across workflows.

#### Scenario: CI tool installer self-tests cover invowk alongside ruff and ty
- **WHEN** `./scripts/install-ci-tool.sh --self-test` reads `[tools.invowk]` (`binary = "invowk"`, `version_flag = "--version"`, `version_prefix = "invowk version 0.19.0"`, `url_x86_64`, `sha256_x86_64`, `url_aarch64`, `sha256_aarch64`)
- **THEN** it verifies tarball extraction, SHA-256 mismatch rejection, and `version_prefix` verification for `invowk`, `ruff`, and `ty` offline

#### Scenario: Reusable GitHub composite action bootstraps invowk cleanly
- **WHEN** a workflow job needs `invowk` (or `ruff`, `ty`), installs any missing container prerequisites (`curl`, `tar`, `gzip`, `python3`), and invokes `./.github/actions/setup-tooling`
- **THEN** the action restores or populates `~/.local/bin` via `./scripts/install-ci-tool.sh` using a `scripts/tooling-pins.toml` cache key and exports `$HOME/.local/bin` to `GITHUB_PATH`

### Requirement: Non-trivial orchestration lives in shellcheck-clean driver scripts
Multi-line workflow orchestration SHALL live in dedicated, `shellcheck`-clean bash driver scripts under `scripts/` rather than complex inline CUE scripts. `scripts/smoke-kill-points-build.sh` SHALL be the sole command-line site enabling `--features crash-kill-points`, and `scripts/check-kill-point-gating.sh` SHALL fail closed on any other site.

#### Scenario: Crash-kill-points feature gating stays confined to one script
- **WHEN** `scripts/check-kill-point-gating.sh --self-test` and `scripts/check-kill-point-gating.sh` run
- **THEN** only `scripts/smoke-kill-points-build.sh` matches the exact smoke build invocation, and any duplicate or modified site fails the check

### Requirement: Policy audits, git hooks, CI workflows, and workflow automation fail closed without Makefile
All policy checkers, operational scripts, git hooks, workflow scripts, all 14 GitHub Actions workflows, and `sonar-project.properties` SHALL operate strictly against `invowkfile.cue`, `scripts/tooling-pins.toml`, and `invowk cmd ...`, failing closed when `invowk` or `invowkfile.cue` is absent. `scripts/test-git-hooks.sh` SHALL exercise hooks via `invowk`.

#### Scenario: Pre-commit scope policy classifies tooling-pins.toml and validates check-policy script coverage
- **WHEN** `scripts/precommit-scope.py --self-test` or `scripts/precommit-scope.py check-includes` runs
- **THEN** `scripts/tooling-pins.toml` is outside `TOOLING_ONLY_CONFIG_EXACT` and inside `SHARED_BUILD_EXACT` and `STOCK_FIXTURES_EXACT`, every `TOOLING_ONLY_SCRIPT_EXACT` script runs inside `scripts/check-policy.sh`, and missing `invowkfile.cue` or `scripts/check-policy.sh` fails closed

#### Scenario: Session-hygiene, wait-for, topology, and blueprint visual helpers migrate off Makefile
- **WHEN** `scripts/check-session-hygiene.py`, `scripts/wait-for.sh`, `scripts/agent-topology.py`, `scripts/compare-blueprint-visuals.sh`, `scripts/check-accessibility-policy.py`, `crates/cargo-gtk-proof/src/policy.rs`, `scripts/release.sh`, and Flatpak origin helpers run
- **THEN** they inspect or invoke `invowkfile.cue` and `invowk cmd ...` fail-closed without silent `Makefile` skips or stale `make` error hints
