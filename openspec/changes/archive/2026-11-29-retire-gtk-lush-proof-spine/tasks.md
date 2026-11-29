# Tasks: Retire `gtk-lush-proof-spine` (All-or-Nothing Cleanup)

- **Tests**: none (no behaviour change; wire-compatibility verified via existing `cargo-gtk-proof` schema/corpus and `lushtext-model` tests)
- **Kani**: none (no proven module touched)
- **Timing**: none (zero-cost structural refactor: removes unused workspace crate and inlines two envelope types into `cargo-gtk-proof`)

## 1. Inline Envelope Types into `cargo-gtk-proof`

- [x] 1.1 Inline `ArtifactEnvelope` and `ProofStatus` (preserving nested `version: VersionInfo` JSON wire shape and aligning `ArtifactEnvelopeShape` in `model.rs:1284`, updating `runner.rs:38` doc comment) into `crates/cargo-gtk-proof/src/`, remove `gtk-lush-proof-spine` from `crates/cargo-gtk-proof/Cargo.toml`, and update imports in `lib.rs`, `runner.rs`, and `model.rs`. Verify `cargo test -p cargo-gtk-proof` passes with identical corpus/schema outputs.

## 2. Remove Dead Conversions & Delete `crates/gtk-lush/proof-spine/`

- [x] 2.1 Remove all 6 `pub` `to_proof_*` methods (`to_proof_event`, `to_proof_status`, `to_proof_result`, `to_proof_snapshot`, `to_proof_rect`, `to_proof_surface`), private `fn proof_status`, and their 5 `#[cfg(test)]` tests (`:1648-2010`) in `crates/lushtext-model/src/automation/mod.rs`, and remove `gtk-lush-proof-spine` from `crates/lushtext-model/Cargo.toml`. Verify `cargo test -p lushtext-model` and `make check-automation-docs` pass.
- [x] 2.2 Remove `gtk-lush-proof-spine` usage from `crates/gtk-lush-adoption-lab/{Cargo.toml,src/main.rs,src/proof_pages.rs}`, delete `crates/gtk-lush/proof-spine/`, remove `gtk-lush-proof-spine` from root `Cargo.toml`, `workspace-hack` (`cargo hakari generate`, checking `make cargo-sources` if `Cargo.lock` changes), `Makefile`, `scripts/check-gtk-lush-policy.py`, and `scripts/check-gtk-lush-adoption.py` (`--self-test` fixtures if needed), and update `docs/thresholds.md:176-180` (`CURRENT_SCHEMA_VERSION = 1`). Verify `cargo check --workspace --all-targets` and `make check-thresholds` pass.

## 3. Update Docs, Review, Archive & Final Verification

- [x] 3.1 Remove `gtk-lush-proof-spine` from `docs/gtk-lush-adoption/{matrix.toml,api-review.md}`, `crates/gtk-lush/{GOVERNANCE.md,README.md}` (recording the retirement decision in `GOVERNANCE.md`), `docs/{next/gtk-lush.md,automation.md,automation-reference.md,gtk-proof-schemas.md}`, `AGENTS.md`, `.agents/rules/rust.md:19`, and `.agents/skills/{gtk-lush-stewardship,gtk-testing}/SKILL.md`.
- [x] 3.2 Run 3-lens code review (automation/proof wire compatibility, policy/workspace hygiene, documentation/governance) and fix any findings.
- [ ] 3.3 Archive-Before-Final-Gate: sync delta specs into `openspec/specs/` and archive `retire-gtk-lush-proof-spine` on the branch.
- [ ] 3.4 Run `scripts/heavy.sh --envelope 16G -- make verify-local GATE_TREES_CHANGE=retire-gtk-lush-proof-spine`.
- [ ] 3.5 Sign commits with `git commit -S -F <msgfile>` and push once `.githooks/pre-push` passes.
