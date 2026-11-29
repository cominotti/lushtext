# Proposal: Retire `gtk-lush-proof-spine` (All-or-Nothing Cleanup)

## Why

Auditing `crates/gtk-lush/proof-spine` (485 src LOC + 62 LOC example, 3 trivial `#[test]`s) against the entire workspace shows it is ~88% dead abstraction with zero production trait implementors:

1. **Zero production trait implementors**: None of the 4 provider traits (`ReadinessProvider`, `SnapshotProvider`, `WorkflowEventProvider`, `ArtifactSummaryProvider`, `crates/gtk-lush/proof-spine/src/lib.rs:420-441`) are implemented in `lushtext*` or `cargo-gtk-proof` — only in `examples/fake_provider.rs` and `crates/gtk-lush-adoption-lab/src/proof_pages.rs:86-145`.
2. **LushText UI ignores it completely**: `crates/lushtext-ui/src/ui/automation.rs` (2,650 LOC) never imports `gtk_lush_proof_spine`.
3. **LushText Model conversions are test-only**: `crates/lushtext-model/src/automation/mod.rs` defines 6 public `to_proof_*` conversion methods (`to_proof_event`, `to_proof_status`, `to_proof_result`, `to_proof_snapshot`, `to_proof_rect`, `to_proof_surface` at `:217, 661, 717, 770, 1021, 1053` plus private `fn proof_status` at `:734`) whose **only** callers across the entire repo are 5 `#[cfg(test)]` tests (`:1648-2010`) in the same file.
4. **`cargo-gtk-proof` uses only 2 of 16 public items**: `ArtifactEnvelope` and `ProofStatus` (`lib.rs:17`, `runner.rs:16`, `model.rs:12`), while `model.rs:1284` defines a separate `ArtifactEnvelopeShape` rather than deserializing `gtk_lush_proof_spine::ArtifactEnvelope`. `ProofStatus` (`proof-spine/src/lib.rs:72-101`) is a 14-variant enum tailored to `cargo-gtk-proof` subcommands (`UsageError`, `UnsupportedSchemaVersion`, `PolicyFailure`), and claimed "bounded" envelope guarantees are unenforced at runtime.

Shrinking `proof-spine` halfway while retaining a 100-LOC crate inside `crates/gtk-lush/` still pays full family-policy, README/CHANGELOG, MSRV, doctest, example, and adoption-matrix maintenance overhead. Under `GOVERNANCE.md:114-121` (no silent rot; deliberate deprecation/archiving) and `gtk-lush-stewardship`, full all-or-nothing retirement is the cleanest choice.

## Demand Signal

1. **Policy & surface hygiene**: Removes an unconsumed family crate, 6 dead `lushtext-model` conversion functions, and unnecessary family-crate maintenance (`matrix.toml`, `proof_pages.rs`, `README`/`CHANGELOG`/CI advisory surface) while keeping `ArtifactEnvelope` and `ProofStatus` in their sole real owner (`cargo-gtk-proof`).

## What Changes

- **Inline `ArtifactEnvelope` and `ProofStatus` (~120 LOC) into `crates/cargo-gtk-proof/src/`** (preserving nested `version: VersionInfo` JSON wire shape `{ schema_version, interface_version, tool_version }` and unifying with `model.rs:1284` `ArtifactEnvelopeShape`; updating `runner.rs:38` wording).
- **Delete `crates/gtk-lush/proof-spine/`** completely (485 LOC + `examples/fake_provider.rs` + `README.md`/`CHANGELOG.md`/licenses).
- **Remove dead test-only glue in `lushtext-model`**: delete `gtk-lush-proof-spine` from `crates/lushtext-model/Cargo.toml` and delete all 6 `pub` `to_proof_*` methods (`to_proof_event`, `to_proof_status`, `to_proof_result`, `to_proof_snapshot`, `to_proof_rect`, `to_proof_surface`) + private `fn proof_status` and their 5 `#[cfg(test)]` tests (`:1648-2010`) in `crates/lushtext-model/src/automation/mod.rs` (keeping the Automation1 D-Bus interface and `make check-automation-docs` 100% intact).
- **Clean workspace, lab, gates, thresholds, and docs**: remove `gtk-lush-proof-spine` from root `Cargo.toml`, `crates/cargo-gtk-proof/Cargo.toml`, `crates/gtk-lush-adoption-lab/{Cargo.toml,src/main.rs,src/proof_pages.rs}`, `workspace-hack` (`cargo hakari generate`, checking `make cargo-sources` if `Cargo.lock` changes), `Makefile` (`GTK_LUSH_PACKAGES`, `GTK_LUSH_CRATES`), `scripts/check-gtk-lush-policy.py`, `scripts/check-gtk-lush-adoption.py` (`--self-test` fixtures if needed), `docs/thresholds.md:176-180` (`CURRENT_SCHEMA_VERSION = 1`), `docs/gtk-lush-adoption/{matrix.toml,api-review.md}`, `crates/gtk-lush/{GOVERNANCE.md,README.md}`, `docs/{next/gtk-lush.md,automation.md,automation-reference.md,gtk-proof-schemas.md}`, `AGENTS.md`, `.agents/rules/rust.md:19`, and `.agents/skills/{gtk-lush-stewardship,gtk-testing}/SKILL.md`.

## Capabilities

### New Capabilities

### Modified Capabilities
- `gtk-lush-proof-spine`: Retire all requirements (`REMOVED Requirements`) as the unused family crate is removed cleanly per `GOVERNANCE.md` archiving policy.
- `gtk-lush-workspace`: Remove `gtk-lush-proof-spine` from curated family crate lists and README/policy checks.
- `gtk-lush-adoption-validation`: Remove `gtk-lush-proof-spine` from `gtk-lush-adoption-lab` and `matrix.toml` while preserving `streamline-gtk-axioms-and-relocate`'s `gtk-lush-axioms` exclusion.
- `cargo-gtk-proof`: Host `ArtifactEnvelope` and `ProofStatus` directly in `cargo-gtk-proof` without an unused family crate dependency.
- `dbus-automation-spine`: Remove `gtk-lush-proof-spine` backing claims while preserving the `Automation1` D-Bus contract, bounded snapshot projection, and `make check-automation-docs` enforcement.
- `gtk-lush-program-governance`: Record the `retire-gtk-lush-proof-spine` retirement decision alongside Phase 4 governance conformance.

## Impact

- **Code**: Delete `crates/gtk-lush/proof-spine/**`; edit `crates/cargo-gtk-proof/{Cargo.toml,src/*}`, `crates/lushtext-model/{Cargo.toml,src/automation/mod.rs}`, `crates/gtk-lush-adoption-lab/{Cargo.toml,src/main.rs,src/proof_pages.rs}`, `Cargo.toml`, `Cargo.lock` / `build-aux/cargo-sources.json` (if updated), `Makefile`, `scripts/check-gtk-lush-{policy,adoption}.py`.
- **Docs & Evidence**: `docs/thresholds.md:176-180`, `docs/gtk-lush-adoption/{matrix.toml,api-review.md}`, `crates/gtk-lush/{GOVERNANCE.md,README.md}`, `docs/{next/gtk-lush.md,automation.md,automation-reference.md,gtk-proof-schemas.md}`, `AGENTS.md`, `.agents/rules/rust.md`, `.agents/skills/{gtk-lush-stewardship,gtk-testing}/SKILL.md`.

## User-Visible Impact

None. `Automation1` D-Bus interface, `scripts/lushtext-automation.py`, and `cargo gtk-proof` JSON envelopes remain wire-identical.

## Non-goals

- Shrinking `gtk-lush-proof-spine` halfway while keeping a family crate.
- Modifying `Automation1` D-Bus introspection, action catalog, or `crates/lushtext-ui/src/ui/automation.rs`.

## Coordination & Ordering

- **Wave 3 (optional standalone cleanup)**: Lands **after** `harden-gtk-lush-proof-toolchain` (`#3`), `streamline-gtk-axioms-and-relocate` (`#4`), and `optimize-gtk-lush-gates-and-ci` (`#5`, preserving `#4`'s `gtk-lush-axioms` relocation delta in `gtk-lush-adoption-validation` and keeping `matrix.toml` / `check-gtk-lush-policy.py` synchronized with the 6 remaining family crates). Independent of `retire-legacy-python-visual-oracle` (`#6`).
