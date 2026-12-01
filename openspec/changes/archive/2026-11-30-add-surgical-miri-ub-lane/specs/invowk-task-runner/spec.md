## MODIFIED Requirements

### Requirement: Repository task execution uses Invowk 0.20.0 without GNU Make or Makefile
The repository SHALL define all 164 non-`help` tasks in `invowkfile.cue` (`invowk_version: ">=0.20.0"`, `default_shell: "/bin/bash"`, including `formal miri`, `formal eval`, and `check miri-lane`) using regex `validation` on closed-enum and positive-integer flags, `passthrough: true` on `snap verify-identity`, scoped `watch`, safe `depends_on`, and CUE list comprehension for uniform policy checks, passing `invowk validate` and `invowk audit --severity low` with zero findings.

#### Scenario: Root Makefile is absent and invowk validate + audit pass
- **WHEN** `invowk validate ./invowkfile.cue` and `invowk audit --severity low ./invowkfile.cue` run in the repository root
- **THEN** root `Makefile` does not exist, `invowkfile.cue` validates cleanly with all 164 commands, and `invowk audit --severity low` reports zero findings

#### Scenario: Hierarchical commands validate flag types before running
- **WHEN** a developer runs `invowk cmd verify local --help`, passes an unknown flag, passes `0` or a non-integer to `test prop-deep --cases`, or passes an invalid enum value to `smoke responsiveness --tier`, while omitted optional flags continue falling back to environment variables and script defaults
- **THEN** Invowk rejects invalid invocations before executing any underlying driver script and preserves omitted-flag fallback behavior

#### Scenario: Passthrough and scoped watch operate on leaf commands
- **WHEN** `invowk cmd snap verify-identity` receives `--`, `--help`, or positional arguments, or `invowk cmd --ivk-watch` runs on `check fmt`, `check pkg`, `test pkg`, `test unit`, `test fast`, `build fast`, or `blueprint generate`
- **THEN** `snap verify-identity` strips an optional leading `--`, handles `-h`/`--help`, and forwards artifact arguments verbatim via `"$@"` without unquoted expansion, while `-W` watches only relevant source/template paths and ignores `target/**` and `build/**`

#### Scenario: Declarative depends_on guards strict prerequisites without breaking CI
- **WHEN** a command with strict external tool prerequisites (`run`, `dev refresh-icon`, `meson *`, `flatpak deps|build|install|cargo-sources`, `flathub manifest|verify|verify-domain`, `cominotti-flatpak verify`, `snap build`, `sonar local`, `gtk-lush *-advisory`, `formal miri`) or local desktop commands (`run`, `dev refresh-icon`, `dev clear-xdg`) is invoked
- **THEN** Invowk checks `depends_on.tools` (and `unprivileged` capability on local desktop commands only) before starting the script

#### Scenario: Formal verification and Miri policy commands integrate without duplication
- **WHEN** a developer runs `invowk cmd formal miri`, `invowk cmd formal eval`, `invowk cmd kani formal-eval`, `invowk cmd check invowkfile`, or `invowk cmd check miri-lane`
- **THEN** `formal miri` validates `depends_on` (`rustup`, `cargo`) and invokes `./scripts/run-miri.sh`, `formal eval` and `kani formal-eval` both invoke `./scripts/formal-evaluation.sh` directly (`--target` / `INVOWK_FLAG_TARGET` / `FORMAL_EVAL_TARGET`, defaulting to `t1` only under Invowk while bare invocation prints usage and exits `64`), `check invowkfile` shellchecks `scripts/formal-evaluation.sh` and `scripts/run-miri.sh`, and `check miri-lane` runs through `_policy_only_checks`

### Requirement: Every Invowk runtime isolates host environment inheritance explicitly
Every command implementation in `invowkfile.cue` SHALL configure an explicit `env_inherit_mode: "allow"` profile tailored by least privilege, omitting credentials (`SONAR_TOKEN`, `SSH_AUTH_SOCK`, `GNUPGHOME`, `GPG_TTY`, `COMINOTTI_FLATPAK_GPG_KEY`, `COMINOTTI_FLATPAK_GPG_HOMEDIR`, `FLATHUB_VERIFICATION_TOKEN`) from `_env_allow_base`.

#### Scenario: Audit rejects default or unrestricted host environment inheritance
- **WHEN** `invowk audit --severity low ./invowkfile.cue` inspects all commands in `invowkfile.cue`
- **THEN** zero `env-exfiltration-command-*` findings are emitted because every runtime explicitly declares `env_inherit_mode: "allow"`

#### Scenario: Shared allowlist excludes Sonar credentials
- **WHEN** general check, test, build, or smoke commands execute under `_rt_native`
- **THEN** `SONAR_TOKEN`, `SSH_AUTH_SOCK`, `GNUPGHOME`, `GPG_TTY`, `COMINOTTI_FLATPAK_GPG_KEY`, `COMINOTTI_FLATPAK_GPG_HOMEDIR`, and `FLATHUB_VERIFICATION_TOKEN` are not inherited

#### Scenario: Specialized runtime profiles grant only required credentials
- **WHEN** `release`/`release bump` (`_rt_release`), `cominotti-flatpak repo` (`_rt_cominotti_signing`), `flathub verify-domain` (`_rt_flathub_domain`), or `sonar local` (`_rt_sonar`) execute
- **THEN** each command inherits only the credentials and operator overrides required by its workflow (`SSH_AUTH_SOCK`/`GNUPGHOME`/`GPG_TTY`/`COMINOTTI_FLATPAK_GPG_KEY` plus `LUSHTEXT_RELEASE_*` overrides for release; GPG vars for `cominotti-flatpak repo`; `FLATHUB_VERIFICATION_TOKEN` and `LUSHTEXT_FLATHUB_*` for `flathub verify-domain`; `SONAR_TOKEN` for Sonar)

#### Scenario: Shared allowlist permits non-secret Miri operator overrides
- **WHEN** `invowk cmd formal miri` runs under `_rt_native` with `MIRI_SCOPE`, `MIRI_BORROWS`, `MIRI_TARGET_DIR`, `MIRI_TOOLCHAIN`, or `MIRI_MEMORY_MAX` set
- **THEN** `_env_allow_base` forwards those non-secret overrides while continuing to block all signing, SSH, Flathub, and Sonar credentials

### Requirement: Tool versions, checksums, and GTK Lush crate lists live in scripts/tooling-pins.toml
`scripts/tooling-pins.toml` SHALL centralize external archive URLs and SHA-256 digests (`[tools.invowk]` `0.20.0`, `[tools.ruff]`, `[tools.ty]`), Rust/Kani/Miri pins (`[rust]`, reusing `nightly-2026-08-21` for `cranelift_toolchain` and `miri_toolchain`), and GTK Lush pins (`[gtk_lush]`), bootstrapped by `scripts/install-ci-tool.sh` and `.github/actions/setup-tooling/action.yml` without passing dead `KANI_VERSION` env vars in `kani.yml`.

#### Scenario: CI tool installer self-tests cover invowk alongside ruff and ty
- **WHEN** `./scripts/install-ci-tool.sh --self-test` reads `[tools.invowk]` (`binary = "invowk"`, `version_flag = "--version"`, `version_prefix = "invowk version 0.20.0"`, `url_x86_64`, `sha256_x86_64`, `url_aarch64`, `sha256_aarch64`)
- **THEN** it verifies tarball extraction, SHA-256 mismatch rejection, and `version_prefix` verification for `invowk`, `ruff`, and `ty` offline

#### Scenario: Reusable GitHub composite action bootstraps invowk cleanly
- **WHEN** a workflow job needs `invowk` (or `ruff`, `ty`), installs any missing container prerequisites (`curl`, `tar`, `gzip`, `python3`), and invokes `./.github/actions/setup-tooling`
- **THEN** the action restores or populates `~/.local/bin` via `./scripts/install-ci-tool.sh` using a `scripts/tooling-pins.toml` cache key and exports `$HOME/.local/bin` to `GITHUB_PATH`

#### Scenario: Miri toolchain pin reuses the pinned Cranelift nightly
- **WHEN** `scripts/run-miri.sh` or `.github/workflows/miri.yml` reads `[rust].miri_toolchain` from `scripts/tooling-pins.toml`
- **THEN** it resolves `nightly-2026-08-21` (identical to `[rust].cranelift_toolchain`) without introducing a second nightly toolchain pin
