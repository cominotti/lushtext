## Why

LushText migrated from GNU `make` to Invowk `0.19.0` cleanly (`invowk validate` reports 1 source, 161 commands, and `invowk audit --severity info ./invowkfile.cue` reports 0 findings). However, the local toolchain is now on **Invowk `0.20.0`** (adding `invowk agent guide` and `invowk agent schema`), while the repository still pins `0.19.0` in CI and leaves several `0.20` capabilities unused:

1. **Pin & audit gap:** `scripts/tooling-pins.toml` and `scripts/install-ci-tool.sh` self-tests still pin `0.19.0`, and `scripts/check-policy.sh` (`invowkfile` check) gates at `invowk audit --severity medium` despite `invowkfile.cue` already passing cleanly at `--severity info`.
2. **Silent CI env drop:** `.github/workflows/kani.yml` invokes `KANI_VERSION="${KANI_VERSION}" invowk cmd kani`, which Invowk silently strips because `KANI_VERSION` is omitted from `_env_allow` (the driver reads `scripts/tooling-pins.toml`).
3. **Broad shared allowlist & shell ambiguity:** `_env_allow` grants SSH/GPG/Flathub credentials (`SSH_AUTH_SOCK`, `GNUPGHOME`, `GPG_TTY`, `COMINOTTI_FLATPAK_GPG_*`, `FLATHUB_VERIFICATION_TOKEN`) to all 160 non-Sonar commands, and `default_shell` is omitted at root even though inline scripts use POSIX/bash syntax.
4. **Underused Invowk 0.20 semantics:** `snap verify-identity` emulates Make's `$(ARGS)` via `--args` and unquoted `$snap_args` (`SC2086`) instead of `passthrough: true`; numeric/enum flags lack `type: "int"` or regex `validation`; fast-loop commands lack scoped `watch` configs; strict external binary requirements lack declarative `depends_on`; 46 uniform `./scripts/check-policy.sh only <name>` commands repeat 10-line boilerplate; and `.agents/rules/build.md` does not yet document the `invowk agent guide` / `--ivk-dry-run` authoring loop.

## What Changes

### Package A (Hygiene, Security, Typing & Watch)
- Bump `[tools.invowk]` to `0.20.0` (verified GitHub Release `x86_64` and `aarch64` SHA-256 digests) in `scripts/tooling-pins.toml`, raise `invowk_version: ">=0.20.0"` in `invowkfile.cue`, and update `0.20.0` fixtures in `scripts/install-ci-tool.sh` and `scripts/test-git-hooks.sh`.
- Remove the dead `KANI_VERSION="${KANI_VERSION}"` env prefix in `.github/workflows/kani.yml`.
- Tighten `scripts/check-policy.sh` (`invowkfile` check) from `invowk audit --severity medium` to `invowk audit --severity low`.
- Set `default_shell: "/bin/bash"` at the root of `invowkfile.cue`.
- Split `_env_allow` into least-privilege runtime profiles via `list.Concat`:
  - `_rt_native` (`_env_allow_base`, excluding SSH/GPG/Flathub/Sonar credentials and retired `ARGS`),
  - `_rt_release` (adds `SSH_AUTH_SOCK`, `GNUPGHOME`, `GPG_TTY`, `COMINOTTI_FLATPAK_GPG_KEY`, plus non-secret `LUSHTEXT_RELEASE_DATE`, `LUSHTEXT_RELEASE_SKIP_FLATPAK_BUILD`, `LUSHTEXT_RELEASE_FLATPAK_BUILD_DIR`, `LUSHTEXT_RELEASE_FLATPAK_STATE_DIR` read by `scripts/release.sh` for `release` and `release bump`),
  - `_rt_cominotti_signing` (adds `GNUPGHOME`, `GPG_TTY`, `COMINOTTI_FLATPAK_GPG_KEY`, `COMINOTTI_FLATPAK_GPG_HOMEDIR` for `cominotti-flatpak repo`),
  - `_rt_flathub_domain` (adds `FLATHUB_VERIFICATION_TOKEN`, `LUSHTEXT_FLATHUB_DOMAIN`, `LUSHTEXT_FLATHUB_APP_ID` for `flathub verify-domain`),
  - `_rt_sonar` (adds `SONAR_TOKEN` for `sonar local`).
- Convert `snap verify-identity` to `passthrough: true` in `invowkfile.cue`, strip an optional leading `--` in `scripts/flatpak-tasks.sh` / `scripts/verify-snap-identity.sh`, and support `-h`/`--help` in `scripts/verify-snap-identity.sh` while removing `ARGS` and `# shellcheck disable=SC2086`.
- Add regex `validation` on positive-integer optional flags (`test prop-deep --cases`, `smoke responsiveness-build --jobs`, `kani --build-jobs` kept at `type: "string"` because Invowk `0.20` defaults omitted `type: "int"` flags to `"0"`) and closed-enum flags (`smoke performance --group`, `smoke responsiveness --tier`, `kani proof-strength --tier`, `kani proof-strength-list --tier`, `kani proof-strength --arm`, `release bump --prerelease`, `gtk-axioms sample --axiom`), preserving legacy env-var fallbacks (`PKG`, `VERSION`, `TYPE`, `AXIOM`, `RESPONSIVENESS_TIER`, etc.) and script defaults cleanly.
- Add scoped `watch` definitions (`_watch_rust`, `_watch_blueprint`) on fast local development commands (`check fmt`, `check pkg`, `test pkg`, `test unit`, `test fast`, `build fast`, `blueprint generate`).

### Package B (Declarative Dependencies, CUE Comprehension, Scanner Hardening & Guidance)
- Add declarative `depends_on.tools` to commands with strict external binary prerequisites (`run`: `cargo`, `gtk-launch`; `dev refresh-icon`: `rsvg-convert`, `cargo`, `gtk-launch`; `meson build`: `meson`; `meson test`: `meson`, `desktop-file-validate`, `appstreamcli`; `flatpak deps|build|install`: `flatpak`, `flatpak-builder`; `flatpak cargo-sources`: `flatpak-cargo-generator`; `flathub manifest|verify`, `cominotti-flatpak verify`: `jq`; `flathub verify-domain`: `curl`; `snap build`: `snapcraft`; `sonar local`: `curl`, `jq`; `gtk-lush semver-advisory`: `cargo-semver-checks`; `gtk-lush public-api-advisory`: `cargo-public-api`; `gtk-lush api-advisory`: `cargo-semver-checks`, `cargo-public-api`) and `depends_on.capabilities: [{alternatives: ["unprivileged"]}]` only on local desktop-only commands (`run`, `dev refresh-icon`, `dev clear-xdg`).
- Factor the 46 uniform `./scripts/check-policy.sh only <name>` commands in `invowkfile.cue` using a `_policy_only_checks` table and CUE list comprehension inside `cmds: [...]`, preserving exact 161-command parity and keeping literal commands required by policy scanners explicit (`check policy`, `check policy-scripts`, `check policy-docs`, `smoke visual-geometry`, `smoke editor-glyph-live`, `smoke end-user`).
- Harden `scripts/check-end-user-smoke-workflow.py` (`check_invowk`) to match `name:\s*"<cmd>"` whitespace-insensitively instead of requiring fixed 8-space alignment, with self-test coverage.
- Update `.agents/rules/build.md` and `README.md` concisely to document the `invowk agent guide` / `invowk agent schema` / `--ivk-dry-run` / `invowk audit` workflow, runtime privilege profiles, `-W` watch mode, and shell completion wrapper aliases.

### Non-goals
- Do **not** migrate from `native` runtime to `virtual-sh`, `virtual-lua`, or `container`, and do **not** convert root `invowkfile.cue` into `*.invowkmod`: `invowk agent guide` explicitly clarifies that `virtual-*` runtimes are not sandboxes and project-local Linux/Cargo/GTK orchestration belongs in root `invowkfile.cue`.
- Do **not** add `depends_on.capabilities: ["internet"]` or optional-fallback tools (`cargo-nextest`, `cargo-deny`), which would break offline/sandboxed environments.
- Do **not** change Rust runtime or GTK UI code.

### Gate effect: none
- `.agents/rules/build.md` (`declare` path): Adds developer/agent guidance for `invowk 0.20.0` introspection (`invowk agent guide`, `invowk agent schema`, `--ivk-dry-run`), `-W` watch mode, and completion; no gate is narrowed, removed, or re-keyed and no item of the quality floor changes.
- `README.md` (`declare` path): Documents `-W` watch mode and `invowk completion` usage alongside existing `invowk cmd` reference; no gate is narrowed, removed, or re-keyed and no item of the quality floor changes.

## Capabilities

### Modified Capabilities
- `invowk-task-runner`: Upgrade task runner pin and contract from `0.19.0` to `0.20.0`, tighten `invowk audit` severity to `low`, fix `default_shell`, enforce least-privilege env profiles, adopt `passthrough: true`, regex `validation`, `watch`, `depends_on`, and CUE list comprehension while keeping exact 161-command parity and clean policy scanners.

## Impact

- **User-visible impact:** Tighter CLI flag validation (`--cases`, `--jobs`, `--build-jobs`, `--group`, `--tier`, `--arm`, `--prerelease`, `--axiom`), direct verbatim argument forwarding in `invowk cmd snap verify-identity` (with `--` stripping and `--help` support), deterministic `/bin/bash` shell behavior regardless of user login shell, scoped `-W` watch mode, and earlier fail-fast diagnostics when required external tools are absent. Zero loss compared with `main` (all 161 commands and legacy env-var fallbacks preserved).
- **Files touched:** `scripts/tooling-pins.toml`, `scripts/install-ci-tool.sh`, `scripts/test-git-hooks.sh`, `.github/workflows/kani.yml`, `scripts/check-policy.sh`, `scripts/flatpak-tasks.sh`, `scripts/verify-snap-identity.sh`, `scripts/test-release.sh`, `scripts/check-end-user-smoke-workflow.py`, `invowkfile.cue`, `.agents/rules/build.md`, `README.md`, `openspec/specs/invowk-task-runner/spec.md`.
