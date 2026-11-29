## 1. Specification & Design Approval

- [x] 1.1 Create `proposal.md`, `design.md`, `tasks.md`, new `specs/invowk-task-runner/spec.md`, and delta specs (`change-delivery-flow`, `build-disk-footprint`, `python-sonar-parity`, `desktop-visual-smoke-coverage`, `formal-verification-kani`, `gtk-lush-program-governance`).
- [x] 1.2 Validate OpenSpec change cleanly with `openspec validate replace-make-with-invowk --strict`.
- [x] 1.3 Obtain `APPROVED` verdict from independent spec reviewer against the repository and Change 1 specs.

## 2. Tooling Pins & CI Bootstrap

- [x] 2.1 Expand `scripts/tooling-pins.toml` with `[tools.invowk]` (`version = "0.19.0"`, `binary = "invowk"`, `version_flag = "--version"`, `version_prefix = "invowk version 0.19.0"`, `url_x86_64`/`sha256_x86_64`/`url_aarch64`/`sha256_aarch64`), `[rust]` (`kani_version`, `cargo_nextest_version`, `cargo_deny_version`, `cranelift_toolchain`, cooldown constants), and `[gtk_lush]` (`packages`, `crates`, `adoption_lab_package`, `stock_fixtures`, `msrv`, `public_api_toolchain`).
- [x] 2.2 Extend `scripts/install-ci-tool.sh` to install `invowk` release tarballs cleanly and cover `invowk`, `ruff`, and `ty` in `--self-test`.
- [x] 2.3 Create `.github/actions/setup-tooling/action.yml` composite action to cache and install requested pinned tools via `scripts/install-ci-tool.sh`.

## 3. Driver Scripts & Root Invowkfile

- [x] 3.1 Create executable, `shellcheck`-clean driver scripts under `scripts/` (`check-python-hygiene.sh`, `check-policy.sh`, `smoke-kill-points-build.sh`, `smoke-ui.sh`, `verify-local.sh`, `check-smoke-proof.sh`, `test-tasks.sh`, `gtk-lush-tasks.sh`, `flatpak-tasks.sh`, `mutants-bench-fuzz.sh`, `dev-tasks.sh`) preserving fail-closed guards (`need_tools=0` base-ref check, `--query-required` non-0/1 exit checks, 3-tier scope, `GATE_TREES_CHANGE` canonical `invowk cmd ...` recording).
- [x] 3.2 Author root `invowkfile.cue` (`invowk_version: ">=0.19.0"`, hierarchical subcommands covering all 161 non-`help` former Makefile targets, non-reserved typed flags such as `--release-version`, `env_inherit_mode: "allow"` with exact POSIX identifier allowlists excluding `SONAR_TOKEN` from `_env_allow`).
- [x] 3.3 Verify `invowk validate ./invowkfile.cue`, `invowk audit --severity medium ./invowkfile.cue`, and `shellcheck` across all maintained `.sh` drivers.

## 4. Fail-Closed Migration of Audits, Hooks, Workflows & Removal of Makefile

- [x] 4.1 Migrate `scripts/precommit-scope.py` (move `scripts/tooling-pins.toml` out of `TOOLING_ONLY_CONFIG_EXACT` into `SHARED_BUILD_EXACT` and `STOCK_FIXTURES_EXACT`, keep `invowkfile.cue` in `full`, validate `TOOLING_ONLY_SCRIPT_EXACT` against `scripts/check-policy.sh`) and `scripts/build-cache.sh` (require `invowkfile.cue` fail-closed, audit `invowkfile.cue` via CUE/JSON helper, add all shared-build-dir drivers to `SHARED_BUILD_SCRIPTS`).
- [x] 4.2 Migrate `scripts/check-kill-point-gating.sh` (confining `--features crash-kill-points` to `scripts/smoke-kill-points-build.sh`), `scripts/check-gtk-lush-policy.py`, `scripts/kani-shards.py`, `scripts/check-fast-lane.py`, `scripts/check-end-user-smoke-workflow.py`, `scripts/check-session-hygiene.py`, `scripts/wait-for.sh`, `scripts/compare-blueprint-visuals.sh`, `scripts/agent-topology.py`, `scripts/gate-trees.sh`, `scripts/check-accessibility-policy.py`, `crates/cargo-gtk-proof/src/policy.rs`, `scripts/flatpak-install-origin.sh`, `scripts/test-flatpak-install-origin.sh`, `scripts/test-flatpak-identity-verifier.sh`, `scripts/release.sh`, and remaining diagnostic messages across `scripts/`.
- [x] 4.3 Migrate `.githooks/pre-commit`, `.githooks/pre-push`, and `scripts/test-git-hooks.sh` to invoke `invowk` (`env -C`) fail-closed and verify `./scripts/test-git-hooks.sh`.
- [x] 4.4 Migrate `.claude/workflows/programme-change.js` and `.claude/workflows/programme-change.test.mjs` to canonical `invowk cmd ...` gate strings and verify `node --test .claude/workflows/programme-change.test.mjs`.
- [x] 4.5 Update all 14 `.github/workflows/*.yml` and `.github/actions/flatpak-build/action.yml` to ensure `curl`/`tar`/`gzip`/`python3` container prerequisites, bootstrap `invowk` via `./.github/actions/setup-tooling`, and invoke `invowk cmd ...` instead of `make ...`; update `sonar-project.properties` (`Makefile` -> `invowkfile.cue`).
- [x] 4.6 Sync `AGENTS.md`, `README.md`, `.agents/rules/*`, `.agents/skills/*`, and active docs (`docs/end-user-coverage.md`, `docs/automation*.md`, etc.), then `git rm Makefile`.

## 5. Independent Reviews, Archive, Final Verification, CI & Merge

- [x] 5.1 Run 3-lens individual code review of Change 2 + independent joint cross-change review of Change 1 + Change 2; fix all confirmed findings.
- [x] 5.2 Run local verification (`invowk validate`, `invowk audit --severity medium`, `env -C "$WT2" invowk cmd check python-hygiene`, `env -C "$WT2" invowk cmd check policy-scripts`, `./scripts/test-git-hooks.sh`, `node --test .claude/workflows/programme-change.test.mjs`, `openspec validate --all`).
- [x] 5.3 Check off tasks, sync specs into `openspec/specs/`, archive Change 2 (`Archive-Before-Final-Gate`), run `invowk cmd check`, and create signed commit.
- [x] 5.4 Run final single CI-parity gate `(cd "$WT2" && ./scripts/heavy.sh --envelope 16G -- invowk cmd verify local --change replace-make-with-invowk)`, verify `gate-trees.sh lookup` pass records, release impl slot, push PR, and watch all CI + SonarQube runs to `success`.
- [x] 5.5 Verify `$H/IMPL-SLOTS/` is safe before taking `$H/MERGE-LOCK`, merge PR under `$H/MERGE-LOCK`, clean up `$WT2` and branch, and advance local `main`.
