# ESBMC evaluation notes (Track B1)

**Status: disposable evaluation artifact, not a maintained property.** It
exists only as evidence for `evaluate-complementary-verification-lanes` (Track
B1), whose report is
[`docs/next/formal-verification-complementary-lanes.md`](../../../docs/next/formal-verification-complementary-lanes.md).

This directory intentionally contains no Cargo package (`Cargo.toml` / Rust
crate). Track B1 is driven directly by `scripts/formal-evaluation.sh`
(`esbmc-install`, `esbmc-versions`, `esbmc-check`), which downloads an official
SHA-256-verified ESBMC Linux archive into gitignored
`build/formal-evaluation/tools/esbmc/`, emits Kani `0.68.0` `--only-codegen`
GOTO binaries into gitignored `build/formal-evaluation/esbmc-goto/`, and runs
`esbmc --binary` under `scripts/heavy.sh --mem 16G`.

Kani remains LushText's single maintained formal verification tool
(`openspec/specs/formal-verification-kani/spec.md`).
