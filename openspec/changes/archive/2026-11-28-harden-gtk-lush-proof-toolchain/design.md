# Design: Harden GTK Lush Proof Toolchain (`proof-harness` & `cargo-gtk-proof`)

## Context

`gtk-lush-proof-harness` and `cargo-gtk-proof` form the runtime verification backbone for widget tests, axiom probes, and visual geometry smoke runs. Detailed auditing surfaced race/leak/validation defects across session setup/teardown, subprocess test execution, privacy filtering, PNG decoding, and host capability checks.

## Decisions

### 1. Fix `wait_until`, subprocess selection/diagnostics, and unused exports in `proof-harness`
- **Decision**:
  1. In `wait_until`, check `predicate()` on entry (handles `Duration::ZERO`), loop while `Instant::now() < deadline` (`sleep` + `flush_events()`), and run one final `predicate()` check after the final `flush_events()` before panicking; update the doc comment (`lib.rs:651`) from "low-priority idle" to `completion_priority()`.
  2. Fix `TestSelection::from_args` option-value parsing (`--test-threads`, `--format`, `--skip` with `--exact`), raise `session::own_executable` to `pub(crate)` and use it in both `run_selected_tests` (`lib.rs:463`) and `run_under_headless_compositor` (`lib.rs:368`), and abort retries immediately with distinct diagnostics on spawn error, signal death, `77` (unsupported host), and `93` (session hygiene).
  3. Remove dead `apply_headless_child_environment` (`lib.rs:309`) and `proof-harness::present_window` (`lib.rs:673`, plus unused `IsA`/`GtkWindowExt` imports), updating `README.md:81-85`, `.agents/rules/widget-wiring.md:478`, and `matrix.toml:58`, while keeping `crates/lushtext/tests/widget/common.rs` as LushText's single documented presentation helper.
  4. Expose documented `pub` path-based helpers in `proof-harness` (`release_session_runtime_path(&Path) -> io::Result<()>`, sweep/command-lookup helpers satisfying `#![deny(missing_docs)]`) so `cargo-gtk-proof/src/host.rs` reuses them without `TempDir` ownership mismatch.
- **Rationale**: Eliminates missed post-flush readiness transitions, silent rebuild `(deleted)` failures, and dead public helpers without breaking any consumer.
- **Rejected alternatives**:
  - *Splitting `gtk-lush-session` (`session/` + bin) into a new crate*: **rejected** because `proof-harness/src/lib.rs` calls `session::*` directly, which would violate the family leaf-crate rule in `GOVERNANCE.md:30-31`.

### 2. Harden `session/` lifecycle, argument round-trip, and teardown hygiene
- **Decision**:
  1. Preserve empty string `""` elements in `Plan::encode`/`Plan::decode` (length-prefixed or explicit delimiter escaping instead of `.filter(|a| !a.is_empty())`, rejecting invalid control bytes on encode).
  2. In `apply_profile_environment`, when `Portals::On` applies after `recommended_environment`, explicitly clear `GDK_DEBUG=no-portals` added by the base profile (unless caller explicitly supplied `GDK_DEBUG`).
  3. Collect `connection_pid` via `gdbus` *before* locking `Mutex<Collected>` in `read_monitor`.
  4. Reverse teardown so `monitors` stop and join before `system-bus` stops, delete `50-gtk-lush-session-quiet.conf` written to `$XDG_CONFIG_HOME/pipewire/client.conf.d/`, and check `daemon.child.try_wait()` on media daemons.
- **Rationale**: Eliminates silent arg corruption, `--profile widget --portals on` leaks, monitor mutex stalls, and crashed-daemon false passes while preserving `#![forbid(unsafe_code)]`.
- **Rejected alternatives**:
  - *Adding signal-handler `unsafe` crates for orphan daemons*: **rejected** under `#![forbid(unsafe_code)]`.
  - *Changing `SystemBus::Host { reason: &'static str }`*: **deferred** because zero profiles use `SystemBus::Host`.

### 3. Fix `cargo-gtk-proof` privacy, `python-oracle` requirement, `Drop` guards, PNG validation, and warning precision
- **Decision**:
  1. Normalize keys with `.to_ascii_lowercase()` in `private_field_name` (`automation.rs:343`).
  2. Set `probe_file("/usr/bin/python3", "python-oracle", false)` (`host.rs:251`) unless `--oracle python` is selected.
  3. Check `if !wait.ok` in `capture_after_rest_snapshot` (`live.rs:588`) and check final `node_id.get()` after the last drain in `wait_for_pipewire_node` (`capture.rs:309-318`).
  4. Implement `Drop` on `FrameRecording`, `MonitorScreenCast`, and `LoggedChild`, delete uncalled `action_catalog`/`readiness_predicates`/`capture_node_frames` helpers, and remove stale `#![allow(dead_code)]` attributes.
  5. In `png.rs`: verify chunk CRCs with `crc32fast`, assert `IHDR` bytes `[10..13] == [0, 0, 0]` (`compression`, `filter`, `interlace`), use `checked_add`, parse PNG dimensions/bytes once in `compare_crops_in_files`, and replace O(W²) `most_common_pixel` with a `HashMap`.
  6. Reuse `gtk_lush_proof_harness::scratch`'s `release_session_runtime_path(&Path)` helper in both `cleanup_runtime_dir` and `RuntimeLayout::drop` (`host.rs:169`), reuse `find_in_path`/sweep helpers instead of duplicating them in `host.rs`, deduplicate intra-crate `safe_display_path` and `bounded`, parse `\0`-delimited `git status -z` without `.lines()` in `policy.rs` (keeping `check-visual-proof-policy.py` Wave 1–2 parity), drop empty `lushtext.stdout` file creation and `ProcessReport.logs`, and narrow `"portal"` in `warnings.rs:104` to explicit observed substrings (`"xdg-desktop-portal"`, `"portal helper"`) verified against `make visual-geometry-smoke`.
- **Rationale**: Closes privacy and PNG corruption holes, prevents orphaned ScreenCast/`gst-launch` children on failures, speeds crop comparison, and removes false Python requirements ahead of `retire-legacy-python-visual-oracle`.

## Budget Exceptions & Ledger Axioms

- **Budget exceptions**: none.
- **Ledger axioms**: none (verifies readiness/session hygiene behavior rather than adding new GTK toolkit assumptions).

## Timing

Timing: none (no timed path touched).

## Governance & Constitution Checklist

- **No ownership of GTK control flow / no DSL / no state system**: Harness runs registered test functions on GLib's loop; `cargo-gtk-proof` is a standalone workspace CLI outside `crates/gtk-lush/`.
- **Leaf crates only**: `proof-harness` keeps zero LushText or sibling family dependencies; `cargo-gtk-proof` reuses `proof-harness` helpers (already a workspace dependency).
- **Unsafe code**: `#![forbid(unsafe_code)]` preserved throughout.
- **Proofs**: Failing-first unit tests in `proof-harness` and `cargo-gtk-proof`, plus live `make test-widget-headless` and `make visual-geometry-smoke`.

## Risks / Trade-offs

- **Risk**: Narrowing `"portal"` in `warnings.rs:104` could trip an unexpected benign portal log message in `screencast` sessions. **Mitigation**: Keep exact observed prefixes matching existing `warnings.rs` tests and verify against a full live `make visual-geometry-smoke` run before committing.
- **Risk**: Removing `apply_headless_child_environment` and `present_window` from `proof-harness` is a `0.0.0` public-API removal. **Mitigation**: Verified zero callers outside `proof-harness` (`rg` across workspace), and `gtk-lush-proof-harness` is pre-publication internal `0.0.0` API; update `README.md`, `CHANGELOG.md`, and `matrix.toml` in the same change.
