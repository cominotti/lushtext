## Context

`invowk 0.20.0` adds `invowk agent guide` and `invowk agent schema` alongside strict static validation, `passthrough: true`, `depends_on`, scoped `watch`, and security audit rules (`invowk audit`). LushText's existing `invowkfile.cue` already uses `env_inherit_mode: "allow"` and clean driver scripts, so this change upgrades the repository to `0.20.0` and adopts the missing idiomatic features across two staged packages (Package A: pins, audit tightening, `default_shell`, least-privilege profiles, `passthrough`, flag types/validation, `watch`; Package B: `depends_on`, CUE comprehension for policy checks, scanner hardening, docs).

Timing: none (no timed path touched)
Kani: none (no proven module touched)

## Decisions

### D1: Pin `invowk 0.20.0` and tighten `invowk audit` to `--severity low`
- Update `[tools.invowk]` in `scripts/tooling-pins.toml` to `0.20.0` using the official `invowk/invowk` `v0.20.0` release tarballs and SHA-256 checksums for `linux_amd64` and `linux_arm64`.
- Raise `invowk_version: ">=0.20.0"` in `invowkfile.cue` and `scripts/test-git-hooks.sh` fixtures, and update `scripts/install-ci-tool.sh` mock self-test strings to `0.20.0`.
- Tighten `scripts/check-policy.sh` (`invowkfile` check) from `--severity medium` to `--severity low` (matching `invowk audit`'s default threshold).
- **Alternative rejected:** Keeping `0.19.0` locally mismatched with `0.20.0` risks schema/flag drift between local runs and CI.

### D2: Fix `default_shell: "/bin/bash"` and clean dead CI env prefix
- Declare `default_shell: "/bin/bash"` at the root of `invowkfile.cue` so multi-line POSIX/bash scripts (e.g., `cache prune` and `&&` pipelines) remain deterministic even when a developer's login shell is `fish` or `nushell`.
- Remove `KANI_VERSION="${KANI_VERSION}"` from `.github/workflows/kani.yml` when invoking `invowk cmd kani`: `KANI_VERSION` is intentionally excluded from `_env_allow`, so Invowk discarded it silently while `scripts/mutants-bench-fuzz.sh` reads `kani_version` from `scripts/tooling-pins.toml`.
- **Alternative rejected:** Adding `KANI_VERSION` to `_env_allow_base`, which would reintroduce dual-source version drift between workflow YAML and `scripts/tooling-pins.toml`.

### D3: Least-privilege environment inheritance profiles
- Factor `_env_allow` into `_env_allow_base` (excluding `SONAR_TOKEN`, `SSH_AUTH_SOCK`, `GNUPGHOME`, `GPG_TTY`, `COMINOTTI_FLATPAK_GPG_KEY`, `COMINOTTI_FLATPAK_GPG_HOMEDIR`, `FLATHUB_VERIFICATION_TOKEN`, and retired `ARGS`).
- Provide five runtime templates via `list.Concat`:
  - `_rt_native`: `_env_allow_base` (general build, check, test, smoke, dev, meson, snap, flatpak local build, and non-signing `cominotti-flatpak verify|limits|smoke|test`).
  - `_rt_release`: adds `SSH_AUTH_SOCK`, `GNUPGHOME`, `GPG_TTY`, `COMINOTTI_FLATPAK_GPG_KEY`, and non-secret `LUSHTEXT_RELEASE_DATE`, `LUSHTEXT_RELEASE_SKIP_FLATPAK_BUILD`, `LUSHTEXT_RELEASE_FLATPAK_BUILD_DIR`, `LUSHTEXT_RELEASE_FLATPAK_STATE_DIR` (read by `scripts/release.sh`) for `release` and `release bump`.
  - `_rt_cominotti_signing`: adds `GNUPGHOME`, `GPG_TTY`, `COMINOTTI_FLATPAK_GPG_KEY`, `COMINOTTI_FLATPAK_GPG_HOMEDIR` for `cominotti-flatpak repo`.
  - `_rt_flathub_domain`: adds `FLATHUB_VERIFICATION_TOKEN`, `LUSHTEXT_FLATHUB_DOMAIN`, and `LUSHTEXT_FLATHUB_APP_ID` for `flathub verify-domain`.
  - `_rt_sonar`: adds `SONAR_TOKEN` for `sonar local`.
- **Alternative rejected:** Keeping all credentials in a single global `_env_allow` list.

### D4: `passthrough: true` for `snap verify-identity` and regex validation without shadowing defaults
- Convert `snap verify-identity` to `passthrough: true` (removing `--args` and `ARGS`), passing `"$@"` in `invowkfile.cue`, stripping an optional leading `--` in `scripts/flatpak-tasks.sh` before calling `./scripts/verify-snap-identity.sh "$@"`, and adding `-h`/`--help` + `--` handling in `scripts/verify-snap-identity.sh` without `# shellcheck disable=SC2086`.
- Add regex `validation` to positive-integer flags (`test prop-deep --cases`, `smoke responsiveness-build --jobs`, `kani --build-jobs` with `validation: "^[1-9][0-9]*$"` while keeping `type: "string"`, because Invowk `0.20` defaults omitted `type: "int"` flags to `"0"` and breaks `^[1-9][0-9]*$` / `CARGO_BUILD_JOBS` / `PROPTEST_DEEP_CASES` / `KANI_BUILD_JOBS` when omitted) and closed-enum flags:
  - `smoke performance --group`: `"^(search-index|io-recovery)$"`
  - `smoke responsiveness --tier`: `"^(quick|full)$"`
  - `kani proof-strength --tier`, `kani proof-strength-list --tier`: `"^(ci|all)$"`
  - `kani proof-strength --arm`: `"^(tests|kani|both)$"`
  - `release bump --prerelease`: `"^(alpha|beta|rc)$"`
  - `gtk-axioms sample --axiom`: `"^[Aa]?0*[1-9][0-9]*$"` (matches `crates/gtk-axioms/src/sample_args.rs` `parse_axiom_id`, rejecting invalid tokens like `A0` or non-numeric strings without breaking `A9`/`a09`/`9`).
- **Preserved compatibility:** Do NOT add `default_value`, `required: true`, or `type: "int"` where omitted flags fall back to legacy env vars or script/dynamic `nproc` defaults, because Invowk `0.20` exports non-empty `INVOWK_FLAG_*` (`"0"` for `int`, `default_value` for strings) and would shadow the fallback.
- **Alternative rejected:** Forcing `type: "int"` / `required: true` / `default_value` everywhere, which breaks omitted CI (`kani.yml`) and env-var invocations.

### D5: Scoped `watch` configs and safe declarative `depends_on`
- Attach `_watch_rust` (`crates/**/*.rs`, `crates/**/Cargo.toml`, `Cargo.toml`, `Cargo.lock`; ignoring `target/**`, `build/**`; `debounce: "500ms"`) to `check fmt`, `check pkg`, `test pkg`, `test unit`, `test fast`, `build fast`, and `_watch_blueprint` (`resources/ui/**/*.blp`) to `blueprint generate`.
- Add `depends_on.tools` only where external binaries are strictly mandatory with no fallback:
  - `run`: `cargo`, `gtk-launch`
  - `dev refresh-icon`: `rsvg-convert`, `cargo`, `gtk-launch`
  - `meson build`: `meson` (do NOT require `desktop-file-validate`/`appstreamcli` here since `data/meson.build` marks them `required: false`)
  - `meson test`: `meson`, `desktop-file-validate`, `appstreamcli`
  - `flatpak deps`, `flatpak build`, `flatpak install`: `flatpak`, `flatpak-builder`
  - `flatpak cargo-sources`: `flatpak-cargo-generator`
  - `flathub manifest`, `flathub verify`, `cominotti-flatpak verify`: `jq`
  - `flathub verify-domain`: `curl`
  - `snap build`: `snapcraft`
  - `sonar local`: `curl`, `jq`
  - `gtk-lush semver-advisory`: `cargo-semver-checks`
  - `gtk-lush public-api-advisory`: `cargo-public-api`
  - `gtk-lush api-advisory`: `cargo-semver-checks`, `cargo-public-api`
- Add `depends_on.capabilities: [{alternatives: ["unprivileged"]}]` only on local desktop-only commands (`run`, `dev refresh-icon`, `dev clear-xdg`), never on CI/container-capable commands. Do not add `internet` capability checks so offline/sandboxed checks never false-fail.
- **Alternative rejected:** Adding `virtual-sh`/`virtual-lua` or `*.invowkmod` conversion, which `invowk agent guide` warns is not a security sandbox and adds module lockfile overhead with no cross-repo sharing benefit.

### D6: CUE list comprehension and scanner compatibility
- Extract the 46 uniform `./scripts/check-policy.sh only <name>` commands into a `_policy_only_checks` list rendered inside `cmds: [...]` via a CUE `for` comprehension, eliminating ~450 lines of boilerplate while keeping exact 161-command parity.
- Keep `cmds: [` literal at top level (required by `scripts/build-cache.sh`), keep aggregate `check policy`, `check policy-scripts`, `check policy-docs` literal (checked by `scripts/precommit-scope.py`), and keep `smoke visual-geometry`, `smoke editor-glyph-live`, `smoke end-user` literal while hardening `scripts/check-end-user-smoke-workflow.py` to match `name:\s*"..."` whitespace-insensitively.

## Risks / Trade-offs

- **CUE comprehension + static Python/bash scanners:** Mitigated by auditing all `invowkfile.cue` readers (`build-cache.sh`, `precommit-scope.py`, `check-session-hygiene.py`, `check-end-user-smoke-workflow.py`, `check-fast-lane.py`) and verifying exact 161-command parity + `invowk cmd check policy-scripts`.
- **Over-tightening `_env_allow_base`:** Mitigated by auditing every reference in `scripts/` and `.github/workflows/` (notably preserving `COMINOTTI_FLATPAK_GPG_KEY` on `_rt_release` for `release --dry-run`) and verifying with individual + joint reviews.
