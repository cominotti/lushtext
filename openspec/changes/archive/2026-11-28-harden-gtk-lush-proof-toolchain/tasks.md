# Tasks: Harden GTK Lush Proof Toolchain (`proof-harness` & `cargo-gtk-proof`)

- **Kani**: none (no proven module touched)
- **Timing**: none (no timed path touched)

## 1. Harden `gtk-lush-proof-harness`

- [x] 1.1 Write failing-first unit tests in `crates/gtk-lush/proof-harness/src/` for: `wait_until` with `Duration::ZERO` and predicate turning true only on the final `flush_events()`, `Plan::encode`/`Plan::decode` preserving empty `""` arguments, `--profile widget --portals on` clearing `GDK_DEBUG=no-portals`, `TestSelection::from_args` with `--test-threads 1`/`terse`/`--exact` + `--skip`, and `run_selected_tests` flake reporting and immediate non-retry on spawn error / signal / `77` / `93` (replacing the hardcoded literal check). Verify new tests fail on `main`.
- [x] 1.2 Fix `wait_until` (initial check, final post-flush check, updated docstring), `TestSelection::from_args`, `run_selected_tests` + `run_under_headless_compositor` (`pub(crate) session::own_executable()`, distinct non-retry diagnostics on spawn/signal/`77`/`93`), remove unused `apply_headless_child_environment` and `present_window` (and unused `IsA`/`GtkWindowExt` imports), and expose documented `pub` `release_session_runtime_path(&Path)` / sweep / path helpers in `crates/gtk-lush/proof-harness/src/{lib.rs,scratch.rs}`. Verify `cargo test -p gtk-lush-proof-harness` passes.
- [x] 1.3 Fix `Plan::encode`/`decode` empty args, `apply_profile_environment` `GDK_DEBUG` clearing, `read_monitor` lock release around `gdbus`, `monitors`-before-`system-bus` teardown order, `50-gtk-lush-session-quiet.conf` cleanup, and `daemon.child.try_wait()` checks in `crates/gtk-lush/proof-harness/src/session/mod.rs`. Verify `make check-session-hygiene` and `proof-harness` tests pass.
- [x] 1.4 Update `crates/gtk-lush/proof-harness/{README.md,CHANGELOG.md}` (removing `apply_headless_child_environment`), `.agents/rules/widget-wiring.md:478`, `examples/proof_harness_basic.rs`, and `docs/gtk-lush-adoption/matrix.toml:58` (documenting `session/`, `scratch.rs`, `gtk-lush-session`, and `proof_harness_basic.rs`).

## 2. Harden `cargo-gtk-proof`

- [x] 2.1 Write failing-first unit tests in `crates/cargo-gtk-proof/src/` for: mixed-case `private_field_name` rejection (`noteBody`, `documentText`, `DRAFT_BODY`), `geometry.rs` coordinate/bounds helpers, `png.rs` corrupt CRC and interlaced/non-zero filter rejection, `Drop` cleanup on `LoggedChild`/`FrameRecording`/`MonitorScreenCast`, `capture_after_rest_snapshot` failing when `!wait.ok`, and `policy.rs` quoted/spaced git paths. Verify failures on `main`.
- [x] 2.2 Fix `private_field_name` (`.to_ascii_lowercase()`), set `/usr/bin/python3` to `required: false` unless `--oracle python` (`host.rs:251`), check `if !wait.ok` in `live.rs:588`, perform final check in `wait_for_pipewire_node`, add `Drop` guards, remove stale `#![allow(dead_code)]`, and delete uncalled dead functions (`automation::action_catalog`, `automation::readiness_predicates`, `capture::capture_node_frames`) in `capture.rs`/`process.rs`/`automation.rs`. Verify `cargo test -p cargo-gtk-proof` passes.
- [x] 2.3 Fix `png.rs` (CRC checks, IHDR `[10..13] == [0, 0, 0]`, checked addition, single-pass `compare_crops_in_files`, O(W) `most_common_pixel` via `HashMap`), reuse `proof-harness` `release_session_runtime_path(&Path)` (in `cleanup_runtime_dir` and `RuntimeLayout::drop`) and sweep/command-lookup helpers in `host.rs`, deduplicate `safe_display_path` and `bounded`, parse `\0`-delimited `git status --porcelain=v1 --untracked-files=all -z` without `.lines()` in `policy.rs` (and `scripts/check-visual-proof-policy.py:222-240`), drop unused `lushtext.stdout` creation and `ProcessReport.logs` entry (`live.rs:337,380`), and narrow `"portal"` in `warnings.rs:104` to explicit observed substrings (`"xdg-desktop-portal"`, `"portal helper"`). Verify `cargo test -p cargo-gtk-proof` and `crates/cargo-gtk-proof/README.md` pass.

## 3. Review-Before-Smoke, Archive, Final Verification & Commit

- [x] 3.1 Run 3-lens code review (data-safety/privacy, headless/live GTK runtime, architecture/comments) across all modified harness and proof-tool code and resolve any findings before running live smokes.
- [x] 3.2 Archive-Before-Final-Gate: sync delta specs into `openspec/specs/` and archive `harden-gtk-lush-proof-toolchain` on the branch.
- [ ] 3.3 Run `scripts/heavy.sh --envelope 16G -- make verify-local GATE_TREES_CHANGE=harden-gtk-lush-proof-toolchain` (including `make test-widget-headless` and `make visual-geometry-smoke`).
- [ ] 3.4 Sign commits with `git commit -S -F <msgfile>` and push once `.githooks/pre-push` (`make check-smoke-proof`) passes.
