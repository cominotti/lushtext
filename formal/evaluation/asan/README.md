# ASan/LSan C/FFI evaluation notes (Track B3)

**Status: disposable evaluation artifact, not a maintained property.** It
exists only as evidence for `evaluate-complementary-verification-lanes` (Track
B3), whose report is
[`docs/next/formal-verification-complementary-lanes.md`](../../../docs/next/formal-verification-complementary-lanes.md).

This directory intentionally contains no Cargo package (`Cargo.toml` / Rust
crate) inside the workspace. Track B3 is driven by `scripts/formal-evaluation.sh`
(`asan-probe`), resolving the pinned nightly toolchain from
`scripts/tooling-pins.toml` with `RUSTFLAGS="-Z sanitizer=address"`, using
`build/formal-evaluation/target-asan`, and running under `scripts/heavy.sh --mem 16G`
(never `--address-space` / `RLIMIT_AS`, because ASan reserves ~20 TiB of virtual
shadow memory).

`lsan.supp` holds the minimal GLib/GTK/Mesa suppression list used for LSan runs.
