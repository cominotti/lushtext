Kani: none (no proven module touched)
Timing: none (no timed path touched)
Tests: script self-tests (`scripts/install-ci-tool.sh --self-test`, `scripts/test-git-hooks.sh`, `scripts/build-cache.sh --self-test`, `scripts/check-end-user-smoke-workflow.py --self-test`, `invowk validate`, `invowk audit --severity low`, `invowk cmd check policy-scripts`), with failing-first self-test coverage for `check-end-user-smoke-workflow.py` whitespace tolerance before the regex fix.

## 1. Package A — Pins, Hygiene, Least-Privilege, Passthrough, Typing, and Watch

- [x] 1.1 Update `[tools.invowk]` to `0.20.0` in `scripts/tooling-pins.toml`, mock fixtures in `scripts/install-ci-tool.sh`, and hook test fixture in `scripts/test-git-hooks.sh`
- [x] 1.2 Remove unused `KANI_VERSION="${KANI_VERSION}"` prefix from `.github/workflows/kani.yml`
- [x] 1.3 Tighten `invowk audit` in `scripts/check-policy.sh` (`invowkfile` check) to `--severity low`
- [x] 1.4 Set `invowk_version: ">=0.20.0"`, `default_shell: "/bin/bash"`, and split `_env_allow` into `_rt_native`, `_rt_release` (including `COMINOTTI_FLATPAK_GPG_KEY` and `LUSHTEXT_RELEASE_*` overrides), `_rt_cominotti_signing`, `_rt_flathub_domain` (including `LUSHTEXT_FLATHUB_*`), and `_rt_sonar` in `invowkfile.cue`
- [x] 1.5 Migrate `snap verify-identity` to `passthrough: true` in `invowkfile.cue`, strip optional `--` and support `-h`/`--help` in `scripts/flatpak-tasks.sh` and `scripts/verify-snap-identity.sh`, and drop `SC2086` and `ARGS`
- [x] 1.6 Add positive-integer regex `validation` (with `type: "string"` to keep omitted flags defaulting cleanly to script/env fallbacks), closed-enum regex `validation`, and scoped `watch` configs (`_watch_rust`, `_watch_blueprint`) in `invowkfile.cue`
- [x] 1.7 Verify Package A checks (`invowk validate`, `invowk audit --severity info`, `invowk cmd check invowkfile`, dry-run & invalid-flag checks, `install-ci-tool.sh --self-test`, `test-git-hooks.sh`, `build-cache.sh --self-test`), commit cleanly (`git commit -S`), and complete independent Package A review

## 2. Package B — Declarative `depends_on`, CUE Comprehension, Scanner Hardening, and Docs

- [x] 2.1 Add safe declarative `depends_on.tools` (`run`, `dev refresh-icon`, `meson build`, `meson test`, `flatpak *`, `flathub *`, `cominotti-flatpak verify`, `snap build`, `sonar local`, `gtk-lush *-advisory`) and local-desktop `unprivileged` capabilities in `invowkfile.cue`
- [x] 2.2 Refactor the 46 uniform `./scripts/check-policy.sh only <name>` commands into `_policy_only_checks` CUE list comprehension in `invowkfile.cue` preserving exact 161-command parity
- [x] 2.3 Add failing-first self-test case in `scripts/check-end-user-smoke-workflow.py`, harden `check_invowk` regex matching, and verify `--self-test` + Python hygiene pass
- [x] 2.4 Update `.agents/rules/build.md` and `README.md` with Invowk `0.20.0` authoring loop, runtime profiles, `-W` watch mode, and shell completion guidance (`documentation.md`)
- [x] 2.5 Verify Package B (`invowk validate`, `invowk audit --severity info`, 161-command parity diff, `invowk cmd check policy-scripts`), commit cleanly (`git commit -S`), and complete independent Package B review

## 3. Joint Review, Archive, Final Gate, CI Watch, and Merge

- [x] 3.1 Run 3-lens joint independent review over `origin/main...HEAD`, apply all confirmed fixes, and commit cleanly (`git commit -S`)
- [x] 3.2 Sync delta spec into `openspec/specs/invowk-task-runner/spec.md`, archive change, run `openspec validate --all --strict`, and commit archive (`git commit -S`)
- [ ] 3.3 Run single final `invowk cmd verify local --change adopt-invowk-0-20-best-practices` via `scripts/heavy.sh` on exact post-archive `HEAD^{tree}`, verify `gate-trees.sh` records, and release impl slot
- [ ] 3.4 Push branch, open PR, watch all live PR CI checks (`gh run watch`), merge under `$H/MERGE-LOCK`, clean up worktree/branch, and fast-forward local `main`
