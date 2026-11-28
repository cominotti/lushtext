# Proposal: Harden GTK Lush Proof Toolchain (`proof-harness` & `cargo-gtk-proof`)

## Why

Auditing `crates/gtk-lush/proof-harness` (4,840 src LOC, 55 tests) and `crates/cargo-gtk-proof` (16,549 src LOC, 148 tests) revealed concrete correctness, hygiene, privacy, resource-cleanup, and diagnostic defects across the verification infrastructure that backs LushText's widget and visual-geometry lanes:

1. **`gtk-lush-proof-harness` (`crates/gtk-lush/proof-harness/src/`)**:
   - `wait_until` (`lib.rs:647-670`) never re-evaluates `predicate()` after the final `flush_events()` when `Instant::now() >= deadline`, and skips evaluation completely when `timeout == Duration::ZERO` (unlike `session/mod.rs:1471-1480`); its docstring (`:651`) also still claims completions arrive on low-priority idles instead of `completion_priority()`.
   - `Plan::decode` (`session/mod.rs:574-580`) filters `.filter(|a| !a.is_empty())`, silently dropping empty `""` arguments passed to the target command, and `Plan::encode` (`:480-515`) does not validate/reject separator characters in paths or args.
   - `apply_profile_environment` (`session/mod.rs:961-1007`) sets `GDK_DEBUG=no-portals` at `:970` when `recommended_environment == true`, and `Portals::On` (`:1003`) checks `caller("GDK_DEBUG")` instead of removing the value `:970` just inserted — leaving `GDK_DEBUG=no-portals` active under `--profile widget --portals on`.
   - `read_monitor` (`session/mod.rs:1735-1759`) holds `Mutex<Collected>` across synchronous `gdbus call` subprocesses, blocking peer monitors and teardown.
   - Teardown (`session/mod.rs:1069-1078`) stops `system-bus` (`daemons[0]`) before stopping `monitors` (contradicting its comment), `write_fragments` (`:1599-1603`) leaves `50-gtk-lush-session-quiet.conf` inside `$XDG_CONFIG_HOME/pipewire/client.conf.d/` without cleanup, and media readiness/teardown (`:1316-1323`) ignores `daemon.child.try_wait()` so a crashed `pipewire`/`wireplumber` masquerades as zero `module_rt` hits.
   - `run_selected_tests` (`lib.rs:463, 491-502`) and `run_under_headless_compositor` (`lib.rs:368`) use raw `current_exe()` instead of `session::own_executable()` (vulnerable to ` (deleted)` across rebuilds); `run_selected_tests` swallows spawn errors, signal exits, `77`, and `93` as generic `FAILED` retries; `TestSelection::from_args` (`lib.rs:577-634`) misparses flags taking separate values (`--test-threads 1`), test names `terse`/`pretty`, and `--exact` skip filters; and `run_selected_tests` / `report_flakes` / `report_result` in `lib.rs` have zero direct unit coverage (`flake_report_text_avoids_warning_terms` at `:840` tests only a local literal, while `session/mod.rs:2006-2362` already has unit tests for session parsers/profiles).
   - Dead public helpers `apply_headless_child_environment` (`lib.rs:309`) and `present_window` (`lib.rs:673`) have zero callers outside `proof-harness` (`crates/lushtext/tests/widget/` imports `crate::common::present_window`, per `gtk-lush-proof-harness/spec.md:143-145`).
2. **`cargo-gtk-proof` (`crates/cargo-gtk-proof/src/`)**:
   - `private_field_name` (`automation.rs:342-355`) omits `.to_ascii_lowercase()`, letting `noteBody`, `documentText`, or `DRAFT_BODY` bypass the privacy check.
   - `host.rs:251` still marks `/usr/bin/python3` (`"python-oracle"`) as `required: true`, causing authoritative Rust runs to fail as `unsupported-host` if `/usr/bin/python3` is absent even without `--oracle python`.
   - `capture_after_rest_snapshot` (`live.rs:588-590`) ignores `!wait.ok` from `wait_for_ready`; `wait_for_pipewire_node` (`capture.rs:309-318`) misses final-drain readiness like `wait_until`.
   - `FrameRecording` (`capture.rs:74`), `MonitorScreenCast` (`capture.rs`), and `LoggedChild` (`process.rs:47`) lack `Drop` guards, leaking `gst-launch-1.0` and Mutter ScreenCast sessions on `?` early returns; stale `#![allow(dead_code, reason = "...lands before live-runner wiring")]` remain in `process.rs:10`, `capture.rs:9`, `automation.rs:11`.
   - `png.rs` skips chunk CRC verification (`:452`, despite importing `crc32fast`), ignores IHDR `compression`/`filter`/`interlace` bytes (`:472-482`), uses unchecked `offset + length` (`:448`), decodes both full PNGs twice in `compare_crops_in_files` (`:813-835`), and runs O(W²) `most_common_pixel` (`:888-899`).
   - `RuntimeLayout::cleanup_runtime_dir` (`host.rs:168-174`) lacks the bounded portal-teardown wait before `remove_dir_all` (`scratch.rs:115-132`); `warnings.rs:104` suppresses any warning containing substring `"portal"` while `live.rs:337-353` creates permanently empty `lushtext.stdout`; `policy.rs:1140-1154` parses `git status --porcelain=v1` without `-z` unquoting; `geometry.rs` has 0 tests; and `safe_display_path` / `bounded` / scratch-sweep / command-lookup helpers are duplicated.

## Demand Signal

1. **Proof-tooling confidence & privacy protection**: closes a live case-sensitivity privacy bypass (`private_field_name`), prevents leaked ScreenCast/`gst-launch` processes on failures, prevents unverified PNG corruption, and fixes `wait_until`, session hygiene teardown, and `/usr/bin/python3` host false-failures.
2. **Evidence & test drift**: covers untested `geometry.rs`, `run_selected_tests` flake reporting, and `proof-harness` CLI parsing/session bugs.

## What Changes

- **`gtk-lush-proof-harness`**:
  - Fix `wait_until` (`Duration::ZERO` and post-final-flush `predicate()` check) and update stale "low-priority idle" docstrings.
  - Fix `Plan::decode` to preserve empty `""` arguments and validate separator safety on `Plan::encode`.
  - Fix `apply_profile_environment` so `Portals::On` clears `GDK_DEBUG=no-portals` injected by `recommended_environment`.
  - Release `Mutex<Collected>` before spawning synchronous `gdbus` in `read_monitor`; stop `monitors` before `system-bus` in teardown; remove the temporary `50-gtk-lush-session-quiet.conf` file on teardown; check `daemon.child.try_wait()` for crashed media daemons.
  - Use `pub(crate) session::own_executable()` in both `run_selected_tests` (`lib.rs:463`) and `run_under_headless_compositor` (`lib.rs:368`), abort retries immediately on spawn error, signal death, `77` (unsupported host), and `93` (session hygiene) with distinct diagnostics, and fix `TestSelection::from_args` flag-value/`--exact` skip-filter handling.
  - Remove dead unused `apply_headless_child_environment` and `proof-harness::present_window` (cleaning unused imports `IsA`/`GtkWindowExt`, updating `crates/gtk-lush/proof-harness/README.md`, `.agents/rules/widget-wiring.md:478`, and `docs/gtk-lush-adoption/matrix.toml:58`), leaving `crates/lushtext/tests/widget/common.rs` as LushText's single documented presentation helper.
  - Expose documented `pub` path-based helpers (`release_session_runtime_path(&Path) -> io::Result<()>`, sweep/path helpers satisfying `#![deny(missing_docs)]`) so `cargo-gtk-proof` reuses them cleanly without `TempDir` ownership mismatch.
  - Add failing-first tests for `wait_until`, `Plan` empty-arg round-trip, `--profile widget --portals on`, `run_selected_tests` flake output and `77`/`93`/spawn/signal diagnostics, and `TestSelection::from_args`.
- **`cargo-gtk-proof`**:
  - Make `private_field_name` case-insensitive (`.to_ascii_lowercase()`).
  - Make `/usr/bin/python3` optional (`required: false`) unless `--oracle python` is explicitly requested.
  - Check `if !wait.ok` in `capture_after_rest_snapshot` and perform final check in `wait_for_pipewire_node`.
  - Implement `Drop` guards on `FrameRecording`, `MonitorScreenCast`, and `LoggedChild`, remove stale `dead_code` allows (`process.rs`, `capture.rs`, `automation.rs`), and delete genuinely uncalled dead functions (`automation::action_catalog`, `automation::readiness_predicates`, `capture::capture_node_frames`).
  - Verify PNG chunk CRCs and reject non-zero IHDR `compression`/`filter`/`interlace`, eliminate double PNG decompression in `compare_crops_in_files`, replace O(W²) `most_common_pixel` with a `HashMap`, and use checked integer addition (`offset.checked_add(length)`).
  - Reuse `proof-harness` `release_session_runtime_path(&Path)` (in both `cleanup_runtime_dir` and `RuntimeLayout::drop`) and sweep/command-lookup helpers instead of duplicating them; deduplicate intra-crate `safe_display_path` and `bounded`.
  - Parse `\0`-delimited `git status --porcelain=v1 --untracked-files=all -z` without `.lines()` in `policy.rs` (and mirror `-z` in `scripts/check-visual-proof-policy.py:222-240` for Wave 1–2 parity), drop unused `lushtext.stdout` file creation (`live.rs:337, 380`), and narrow `"portal"` in `warnings.rs:104` to explicit observed substrings (`"xdg-desktop-portal"`, `"portal helper"`) verified against live `make visual-geometry-smoke`.
  - Add failing-first unit tests for mixed-case privacy fields, `geometry.rs`, PNG CRC/interlace validation, `Drop` cleanup, and `capture_after_rest_snapshot` readiness failure.

## Capabilities

### New Capabilities

### Modified Capabilities
- `gtk-lush-proof-harness`: Fix `wait_until` boundary semantics, subprocess diagnostics/argument parsing, session hygiene teardown, and clean unused public helpers.
- `headless-session-hygiene`: Preserve empty command args in `Plan`, clear `GDK_DEBUG=no-portals` under `--portals on`, release monitor lock before `gdbus`, fix teardown ordering and PipeWire config cleanup, and fail on crashed media daemons.
- `cargo-gtk-proof`: Fix case-sensitive privacy checks, optional `python-oracle` probing, `Drop` cleanup, readiness checks, PNG CRC/header validation and performance, warning allowlist precision, and helper deduplication.

## Impact

- **Code**: `crates/gtk-lush/proof-harness/src/{lib.rs,scratch.rs,session/mod.rs}`, `crates/cargo-gtk-proof/src/{automation.rs,host.rs,live.rs,capture.rs,process.rs,png.rs,warnings.rs,policy.rs,geometry.rs,artifacts.rs,lib.rs}`, `scripts/check-visual-proof-policy.py` (`git status -z` parity).
- **Evidence & Docs**: `crates/gtk-lush/proof-harness/{README.md,CHANGELOG.md}`, `crates/cargo-gtk-proof/README.md`, `docs/gtk-lush-adoption/matrix.toml` (documenting `session/` and `scratch.rs`, fixing `examples/proof_harness_basic.rs`), and `.agents/rules/widget-wiring.md`.

## User-Visible Impact

None for normal editor use; improves reliability of `make test-widget*`, `make gtk-axioms`, `make visual-geometry-smoke`, and `make smoke-ui` and removes false unsupported-host failures when `/usr/bin/python3` is absent. No user-facing features on `main` are removed.

## Non-goals

- Splitting `gtk-lush-session` (`session/` + bin) out into a separate `gtk-lush-*` crate (violates the leaf-crate constitution because `proof-harness/src/lib.rs` calls `session::*`; if GTK-free builds are ever needed, `gtk4`/`glib` can become optional default-on Cargo features inside `proof-harness`).
- Adding `unsafe` or third-party signal-handler crates for orphan daemon teardown (`#![forbid(unsafe_code)]` remains strict).
- Changing `SystemBus::Host { reason: &'static str }` round-tripping (`profiles.rs` uses `Private` in all profiles).
- Adding `cargo-gtk-proof` to `.cargo/mutants.toml` (dev/CI tooling, not shipped editor code).
- Retiring the legacy Python visual runner or `--oracle python` (scoped separately in `retire-legacy-python-visual-oracle`).

## Coordination & Ordering

- **Wave 1 (independent)**; parallelizable with `harden-gtk-lush-runtime-primitives` and `harden-gtk-lush-widgets-geometry`.
- Lands **before** `retire-legacy-python-visual-oracle` (which later removes `--oracle python` from `cargo-gtk-proof` cleanly after `host.rs:251` stops requiring Python by default) and **before** `retire-gtk-lush-proof-spine`.
