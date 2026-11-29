# SPDX-License-Identifier: GPL-3.0-or-later
#
# Makefile for LushText development builds.
#
# Targets:
#   make build       - Release build
#   make build-debug - Debug build
#   make build-fast  - Opt-in local fast dev build via nightly Cranelift (isolated cache dir)
#   make run         - Debug build + force a fresh dev run with GNOME desktop staging
#   make run-format-upgrade-newer-manual-test - Launch with isolated future-version app data
#   make run-format-upgrade-older-manual-test - Launch with isolated upgradeable old-version app data
#   make run-command-palette-notes-manual-test - Launch with isolated Notes palette fixtures
#   make refresh-dock-icon - Regenerate app icon assets and restart dev run so GNOME Shell reloads the app icon
#   make clear-lushtext-xdg - Remove LushText-owned XDG data/config/cache/state and reset app settings
#   make test        - Run all tests (unit + integration + widget)
#   make test-unit   - Unit tests only (fast)
#   make test-pkg    - Scoped unit tests for PKG (default: lushtext-ui) and optional FILTER
#   make test-fast   - Opt-in local fast unit tests via nightly Cranelift for PKG / FILTER
#   make test-int    - Integration tests only
#   make test-prop   - Bounded property tests for pure deterministic logic
#   make test-prop-deep - Opt-in deeper property run with more generated cases
#   make fuzz-list   - List configured cargo-fuzz targets
#   make fuzz-corpus-replay - Replay committed fuzz corpus seeds on stable Rust
#   make fuzz-smoke  - Run bounded fuzz smoke against temporary corpus copies
#   make fuzz-operation-smoke - Run bounded structured operation fuzz smoke
#   make kani        - Run every Kani proof harness (requires the pinned Kani; capped at KANI_MEMORY_MAX)
#   make proof-strength - Kani mutation oracle vs the tests arm (local, resumable)
#   make formal-evaluation - LOCAL ONLY: rerun the Quint vs TLA+ and Verus evaluation models (FORMAL_EVAL_TARGET=install|versions|t1|t2|t3|all|report-data|verus-install|verus-versions|verus-v1|verus-v2|verus-v3|verus-drift|verus-classify|verus-all)
#   make test-widget - Widget tests under the private headless runner
#   make test-widget-headless - Widget tests under mutter --headless
#   make test-widget-shard WIDGET_SHARD=<shard> - One CI widget shard, exactly as CI runs it
#   make test-search-retirement-release - Focused retirement proof with debug assertions disabled
#   make test-workspace-row-states - Focused idempotent workspace file-row state widget tests
#   make automation-smoke - Real-process D-Bus automation smoke under headless Mutter
#   make builder-diagnostics-smoke - GtkBuilder diagnostics under debug-enabled GTK
#   make command-palette-notes-smoke - Focused Notes command-palette smoke with all note kinds
#   make visual-smoke - Real-session screenshot smoke under headless Mutter
#   make visual-geometry-smoke - Rust same-session visual invariant proof
#   make editor-glyph-live-smoke - Live typing smoke for active-line editor glyph clipping
#   make crash-recovery-smoke - Real-process crash/restart recovery smoke with artifacts
#   make portal-sandbox-smoke - Confined runtime smoke for available Flatpak/Snap paths
#   make accessibility-smoke - AT-SPI-enabled accessibility smoke
#   make performance-smoke - Lightweight Criterion performance smoke
#   make end-user-smoke - Run all host-supported end-user smoke lanes
#   make responsiveness-smoke - Long-line responsiveness lane (nightly/manual; not in end-user-smoke)
#   make responsiveness-build - Build the responsiveness-probes measurement binary into target/responsiveness
#   Smoke and full benchmark report lanes are artifact-rich scheduled/manual/release checks, not default PR gates.
#   make mutants-smoke - Small cargo-mutants smoke run
#   make mutants-diff  - Mutation test current changes against origin/main
#   make mutants-full  - Mutation test the configured deterministic scope
#   make build-cache-prune - Remove build-cache directories of missing checkouts and temporary flatpak-builder/build trees
#   make build-cache-status - Show disk usage breakdown under the build cache root
#   make fmt         - apply rustfmt everywhere, including the widget tests cargo fmt cannot reach
#   make check       - fmt + all-feature clippy + fast policy audits
#   make clippy-pkg  - Scoped clippy on PKG (default: lushtext-ui)
#   make check-pkg   - fmt + clippy-pkg fast daily check loop
#   make blueprint-generate - Regenerate generated GtkBuilder .ui files from Blueprint .blp sources
#   make check-blueprint - Validate Blueprint drift and generated UI template contract
#   make lint-blueprint - Advisory grouped lint triage for Blueprint templates
#   make check-flatpak-permissions - Ensure Flatpak keeps full filesystem access
#   make check-end-user-smoke-workflow - Ensure scheduled smoke lanes match docs
#   make check-workflow-timeouts - Enforce the 30-minute GitHub Actions job budget
#   make check-flatpak-ci-builds - Keep every CI Flatpak build on the shared composite action
#   make check-workflow-boundaries - Enforce workflow policy purity, mutation reach, and matrix roles
#   make check-accessibility-policy - Enforce accessibility helper, matrix, and current-tree guardrails
#   make check-visual-proof-policy - Require visual geometry proof for local visual-sensitive changes
#   make check-gtk-lush-policy - Verify GTK Lush family scaffolding and constitution rails
#   make check-terminology - Enforce workspace folder-set terminology in code, resources, and docs
#   make check-kill-point-gating - crash-kill-points gates only services::kill_point::reach
#   make check-gtk-lush-adoption - Run GTK Lush adoption lab, stock fixture, and matrix checks
#   make gtk-lush-adoption-lab - Build/test the maintained GTK Lush adoption lab
#   make gtk-lush-stock-fixtures - Check stock one-crate GTK Lush adoption fixtures
#   make gtk-lush-adoption-matrix - Validate GTK Lush adoption matrix and evidence locations
#   make gtk-lush-doctests - Run doctests for GTK Lush family crates
#   make gtk-lush-examples - Compile standalone GTK Lush adoption examples
#   make gtk-lush-msrv - Check GTK Lush family crates with the declared MSRV
#   make gtk-lush-api-advisory - Run advisory semver/public-API checks for GTK Lush crates
#   make gtk-axioms - Run every gtk-lush-axioms probe plus representative unified sample CLI smokes under private headless Mutter (GTK_LUSH_AXIOMS_INCLUDE_SLOW=0 skips slow probes)
#   make gtk-axiom-sample AXIOM=<id> [CHECK=1] - Open one axiom sample (CHECK=1: headless verdict)
#   make gtk-axioms-runtimes - LOCAL ONLY: rerun sample checks inside installed GNOME SDKs (50, 51, nightly; GTK_AXIOMS_ONLY=A28,A79 for a subset)
#   make check-gtk-axioms - Keep the GTK axiom ledger, catalogue, probes, and samples in agreement
#   make automation-client-self-test - Validate the reusable D-Bus automation CLI helper
#   make check-agent-skills - validate maintained skill contracts and metadata
#   make check-agent-docs - validate agent rules/skills guidance plus filesystem policy
#   make lint-advisory - grouped advisory lint discovery for Rust policy reviews
#   make sonar-local - Fail on SonarQube Cloud quality gate or unresolved issues (API-only)
#   make pre-commit  - repo pre-commit gate (fmt + all-feature clippy + policy audits)
#   make flatpak-deps - Install Flatpak runtime/SDK deps into the user installation
#   make flatpak-install - Build and install Flatpak into the user installation
#   make verify-flatpak-identity - Verify Flatpak desktop identity and MIME registration
#   make test-flatpak-install-origin - Test the Flatpak install-origin guard against real flatpak in a private installation
#   make check-flatpak-source-tree - Shellcheck and self-test the git-visible source staging of flatpak/flatpak-install
#   make cominotti-flatpak-repo - Build signed Cominotti Flatpak repository artifacts
#   make verify-cominotti-pages-limits - Verify generated artifacts fit Cloudflare Pages
#   make verify-flathub-domain - Verify cominotti.dev is ready for Flathub app verification
#   make release     - Prepare, validate, commit, tag, and push an explicit release version
#   make release-bump - Compute the next release version, then release it
#   make snap-store-readiness - Check Snap Store/platform gates without mutating them
#   make dev-tools   - Prepare local dev tooling (Flatpak deps + GTK debug helpers)
#   make install-git-hooks - configure this repo to use .githooks/
#   make clean       - Clean build artifacts
#   make help        - Show available targets

.PHONY: fmt build build-debug build-fast run run-format-upgrade-manual-test run-format-upgrade-newer-manual-test run-format-upgrade-older-manual-test run-command-palette-notes-manual-test refresh-dock-icon clear-lushtext-xdg test test-unit test-pkg test-fast test-int test-prop test-prop-deep fuzz-list fuzz-corpus-replay fuzz-smoke fuzz-operation-smoke kani proof-strength proof-strength-list check-kani-shards check-settings-writes check-font-zoom-registration check-signal-connections check-thresholds formal-evaluation check-widget-shards check-temp-scope test-widget test-widget-headless test-widget-shard test-search-retirement-release test-workspace-row-states build-cache-prune build-cache-status check-build-cache-helpers check-rustc-frontend-threads check-precommit-scope check-policy-docs pre-commit-docs automation-smoke builder-diagnostics-smoke command-palette-notes-smoke visual-smoke smoke-read-faults-build visual-geometry-smoke editor-glyph-live-smoke crash-recovery-smoke portal-sandbox-smoke accessibility-smoke smoke-ui check-smoke-proof verify-local verify-local-fast performance-smoke end-user-smoke responsiveness-build responsiveness-smoke check-responsiveness-lane check-agent-helpers check-workflow-scripts mutants-smoke mutants-diff mutants-full mutants-list composition-hold-build \
       check-fmt check-clippy clippy-pkg check-pkg check-filesystem-boundary check-blueprint check-ui-template-contract lint-blueprint check-flatpak-permissions check-end-user-smoke-workflow check-workflow-timeouts check-flatpak-ci-builds check-explicit-simd check-session-hygiene check-workflow-boundaries check-accessibility-policy check-visual-proof-policy check-python-hygiene check-hakari check-gtk-lush-policy check-cargo-public-api-install check-terminology check-kill-point-gating check-gtk-lush-adoption gtk-lush-adoption-lab gtk-lush-stock-fixtures gtk-lush-adoption-matrix gtk-lush-doctests gtk-lush-examples gtk-lush-msrv gtk-lush-api-advisory gtk-lush-semver-advisory gtk-lush-public-api-advisory gtk-axioms gtk-axiom-sample gtk-axioms-runtimes check-gtk-axioms automation-client-self-test check-policy check-policy-scripts lint-advisory sonar-local check check-agent-skills check-agent-docs check-automation-docs pre-commit pre-commit-tooling dev-tools install-git-hooks clean help \
       blueprint-generate \
       meson-build meson-test flatpak-deps flatpak flatpak-install cargo-sources update-deps-cooldown verify-flatpak-identity test-flatpak-identity-verifier test-flatpak-install-origin check-flatpak-source-tree test-dev-desktop-staging \
       flathub-manifest verify-flathub-manifest verify-flathub-domain \
       cominotti-flatpak-repo verify-cominotti-flatpak-repo verify-cominotti-pages-limits cominotti-flatpak-smoke test-cominotti-flatpak-repo \
       test-release-helper test-flathub-manifest release release-bump \
       snap snap-smoke verify-snap-identity snap-store-readiness \
       bench bench-report bench-report-full bench-baseline bench-compare

.DEFAULT_GOAL := help

# Test runner: prefer cargo-nextest for non-widget tests. Widget tests always
# go through the shared runner so native and headless execution stay aligned.
# Every test lane runs under TEMP_SCOPE: a private TMPDIR that is removed
# afterwards and fails the lane if a test left a temporary entry behind in it
# (see the temporary-file rule in .agents/rules/testing.md).
TEMP_SCOPE := ./scripts/with-temp-scope.sh
HAS_NEXTEST := $(shell command -v cargo-nextest 2>/dev/null && echo 1)
ifdef HAS_NEXTEST
CARGO_TEST_NON_WIDGET = $(TEMP_SCOPE) nextest -- cargo nextest run --workspace
CARGO_TEST_UNIT       = $(TEMP_SCOPE) nextest -- cargo nextest run --workspace --lib
CARGO_TEST_INT        = $(TEMP_SCOPE) nextest -- cargo nextest run --workspace --test integration
else
CARGO_TEST_NON_WIDGET = $(TEMP_SCOPE) cargo-test -- cargo test --workspace --lib --bins --test integration
CARGO_TEST_UNIT       = $(TEMP_SCOPE) cargo-test -- cargo test --workspace --lib
CARGO_TEST_INT        = $(TEMP_SCOPE) cargo-test -- cargo test --workspace --test integration
endif
# Full widget runs (`test`, `test-widget`, `test-widget-headless`) run the
# shards of scripts/widget-shards.py in parallel by default, each in its own
# memory scope, temp scope, D-Bus session, and headless Mutter, after one shared
# build (`widget-shards.py parallel`). Agents start them as
# `scripts/heavy.sh --envelope 16G -- make test` (also test-widget,
# test-widget-headless): the driver admits one scripts/with-memory-cap.sh
# scope for the build and one per shard, which inside the envelope are
# admitted against its 16G alone, while an outer `--mem` cap would make every
# shard share it and `--mem none` is refused (the WIDGET_PREFLIGHT below).
# WIDGET_PARALLEL=0 runs today's single serial session, which admits nothing.
#   WIDGET_PARALLEL_JOBS     at most this many shards at once (default: all)
#   WIDGET_SHARD_MEMORY_MAX  per-shard scope cap (default 2G in widget-shards.py:
#                            largest measured shard peak, 864 MiB, x 1.5)
#   WIDGET_BUILD_MEMORY_MAX  shared pre-build scope cap (default 16G)
#   WIDGET_BUILD_JOBS        cargo -j for the shared pre-build (default 4)
# `make test-widget-shard` ignores all of these: it runs one shard as CI does.
WIDGET_PARALLEL ?= 1
ifeq ($(WIDGET_PARALLEL),0)
CARGO_TEST_WIDGET          = ./scripts/run-widget-tests.sh --headless
CARGO_TEST_WIDGET_HEADLESS = ./scripts/run-widget-tests.sh --headless --retries 1
WIDGET_PREFLIGHT =
else
# widget-shards.py reads the other WIDGET_* knobs from the environment.
CARGO_TEST_WIDGET          = ./scripts/widget-shards.py parallel
CARGO_TEST_WIDGET_HEADLESS = ./scripts/widget-shards.py parallel --retries 1
# Refuse a run under a shared LOCK that is not an envelope before the first
# phase, rather than at the widget build after the whole non-widget phase.
WIDGET_PREFLIGHT = ./scripts/with-memory-cap.sh --preflight "$${WIDGET_BUILD_MEMORY_MAX:-16G}" && ./scripts/with-memory-cap.sh --preflight "$${WIDGET_SHARD_MEMORY_MAX:-2G}"
endif
CARGO_TEST_SEARCH_RETIREMENT_RELEASE = CARGO_PROFILE_TEST_DEBUG_ASSERTIONS=false ./scripts/run-widget-tests.sh --headless -- --exact search_panel::test_search_retirement_categories_release_actual_ownership_over_bounded_turns
CARGO_TEST_WORKSPACE_ROW_STATES = ./scripts/run-widget-tests.sh --headless --retries 1 -- workspace_row_state
CARGO_TEST_PROP           = $(TEMP_SCOPE) property -- cargo nextest run -p lushtext-model -p lushtext-services -p lushtext-ui -p gtk-lush-widgets --features property-tests --test properties --profile property && $(TEMP_SCOPE) property-widgets-lib -- cargo nextest run -p gtk-lush-widgets --features property-tests --lib --profile property
CARGO_TEST_PROP_SETTLE    = $(TEMP_SCOPE) property-settle -- cargo nextest run -p gtk-lush-settle --features property-tests --lib --profile property
CARGO_TEST_FUZZ_CORPUS_REPLAY = $(TEMP_SCOPE) fuzz-replay -- cargo test -p lushtext-ui --features fuzzing --test fuzz_corpus_replay
PROPTEST_DEEP_CASES ?= 512
FORMAT_UPGRADE_TEST_HOME ?=
FORMAT_UPGRADE_TEST_VERSION ?= 999
COMMAND_PALETTE_NOTES_MANUAL_HOME ?=
COMMAND_PALETTE_NOTES_QUERY ?= palette

GTK_LUSH_PACKAGES := -p gtk-lush-signals -p gtk-lush-settle -p gtk-lush-tasks -p gtk-lush-viewport -p gtk-lush-widgets -p gtk-lush-proof-harness
GTK_LUSH_CRATES := crates/gtk-lush/signals crates/gtk-lush/settle crates/gtk-lush/tasks crates/gtk-lush/viewport crates/gtk-lush/widgets crates/gtk-lush/proof-harness
GTK_LUSH_ADOPTION_LAB_PACKAGE := -p gtk-lush-adoption-lab
GTK_LUSH_STOCK_FIXTURES := fixtures/gtk-lush-adoption/stock-settle
GTK_LUSH_MSRV ?= 1.98.0
GTK_LUSH_PUBLIC_API_TOOLCHAIN ?= nightly-2026-06-01
GTK_LUSH_PUBLIC_API_OUT_DIR ?= target/gtk-lush-public-api

CARGO_FUZZ ?= cargo +nightly fuzz
FUZZ_TARGETS ?= editor_bytes markdown_preprocess operation_script
FUZZ_OPERATION_TARGET ?= operation_script
FUZZ_SMOKE_RUNS ?= 64
FUZZ_SMOKE_SECONDS ?= 5
FUZZ_SMOKE_MAX_LEN ?= 4096

# Kani formal verification lane. The version is pinned here and only here:
# `.github/workflows/kani.yml` reads it through `scripts/kani-shards.py
# github-outputs`. Kani pins its own nightly, so the stable workspace toolchain is untouched. Proof
# builds use their own target directory so they never churn `target/`.
KANI_VERSION ?= 0.68.0
# `all`, or one shard of scripts/kani-shards.py (`scripts/kani-shards.py list`).
KANI_SHARD ?= all
KANI_TARGET_DIR ?= target/kani
# Measurement mode: a JSON path makes `make kani` record each shard's wall time,
# peak memory, and per-harness verification time (`kani-shards.py run --measure`).
KANI_MEASURE ?=
# Memory cap for the whole `make kani` run (cargo plus every CBMC), enforced by
# scripts/with-memory-cap.sh as a systemd user scope with MemoryMax and no swap:
# an exploding harness is stopped alone instead of pushing the workstation into
# swap. Each process is also held to 7/8 of the cap in address space, so CBMC
# fails its own allocation before the OOM killer fires (an OOM kill in a user
# scope makes GNOME notify that memory is nearly full). 16G stays above the 12 GiB per-shard CI budget
# `make check-kani-shards` enforces. `none` opts out; on CI without a systemd
# user manager the run is uncapped. Agents run it as
# `scripts/heavy.sh --envelope 16G -- make kani`, which gives Kani this 16G;
# `heavy.sh -- make kani` runs it in place in heavy.sh's default 12G scope,
# and `heavy.sh --mem none -- make kani` is refused by the preflight.
KANI_MEMORY_MAX ?= 16G
# Kani's compile phase keeps the 4 jobs its memory cap was sized for:
# heavy.sh gives a command alone on the machine up to 16 (build.md,
# "Compiler parallelism"), and every job is a kani-compiler process.
KANI_BUILD_JOBS ?= 4
# Proof-strength lane (scripts/proof-strength.py): Kani harnesses as a mutation
# oracle, beside cargo-mutants' tests arm. LOCAL by default; see
# docs/mutation-testing.md. MODULE is an ORACLES path of scripts/kani-shards.py
# or `all`; TIER `ci` (default) runs only the cheap harnesses; `all` opts into
# slow `local`-tier harnesses and requires sharding (or
# `PROOF_STRENGTH_ALLOW_UNSHARDED_LOCAL=1`); SHARD is k/n; ARM is tests, kani,
# or both.
PROOF_STRENGTH_MODULE ?= all
# The whole run (Kani arm, each CBMC held to 12 GiB of address space, and the
# cargo-mutants tests arm) executes inside one capped scope. Agents run it as
# `scripts/heavy.sh --envelope 16G -- make proof-strength ...`.
PROOF_STRENGTH_MEMORY_MAX ?= 16G
PROOF_STRENGTH_TIER ?= ci
PROOF_STRENGTH_SHARD ?=
PROOF_STRENGTH_ARM ?= both

# Quint vs TLA+ evaluation (docs/next/formal-verification-quint-vs-tlaplus.md)
# and Verus evaluation (docs/next/formal-verification-verus.md).
# LOCAL ONLY and disposable: not a prerequisite of check, check-policy, test,
# kani, or end-user-smoke, and no CI workflow calls it. Kani stays the single
# maintained formal tool.
FORMAL_EVAL_TARGET ?= t1

# CI widget shard: one shard of scripts/widget-shards.py
# (`scripts/widget-shards.py list`), or `all` to run every shard in turn.
# `make test-widget` runs every shard at once instead (WIDGET_PARALLEL above).
WIDGET_SHARD ?= all
# Measurement mode: a JSON path records each shard's wall time and per-test
# durations (`widget-shards.py run --measure`).
WIDGET_MEASURE ?=

# The repository's build cache root (scripts/build-cache.sh, the only place it
# is computed): this checkout's directory there, resolved without creating it.
# Recursively expanded, so only the recipes that use it run the helper; those
# that write there call `./scripts/build-cache.sh checkout` first.
BUILD_CACHE_CHECKOUT = $(shell ./scripts/build-cache.sh checkout-path)

# Local cargo-mutants runs (design D2 of reduce-build-disk-writes): mirror mode.
# The checkout's files are synced into MUTANTS_LOCAL_JOBS slots of a host-wide
# pool (`scripts/build-cache.sh root`/mutants, MUTANTS_POOL_SIZE, default 3),
# and each slot runs `cargo mutants --in-place --shard i/N` with its own fixed
# target and build dirs (incremental kept: design D3) and workspace crates
# kept out of sccache. Warm slots rebuild only what changed and leave nothing behind;
# copy mode cold-built one tree per job (5.2 GB written each, measured) and
# leaked every one into ~/.cache/cargo-build. A run that finds no free slot
# exits 75 and names the holders instead of waiting. Memory, not cores, bounds
# the slot count: every slot is a full cargo build plus nextest processes, and
# the whole run executes inside one MUTANTS_MEMORY_MAX scope
# (scripts/with-memory-cap.sh, no swap; agents run the target as
# `scripts/heavy.sh --envelope <MUTANTS_MEMORY_MAX> -- make mutants-...`),
# admitted into the host-wide user-lushtext-heavy.slice (nested under the user manager's user.slice, so it
# inherits the toolboxes' CPU policy). Three slots of four build jobs and four test threads
# fit a 36G scope and keep slots x build-jobs near the 16-core affinity; on
# 2026-10-20 copy-mode runs at 6-8 build jobs and 8-12 test threads inside a
# 12G cap were OOM-killed. A runaway TEST is stopped alone by the per-test
# address-space limit below. CI lanes call scripts/run-mutants.sh directly in
# copy mode (ci-pr, ci-full), so the sharded small runners are unchanged.
MUTANTS_LOCAL_JOBS ?= 3
MUTANTS_LOCAL_TEST_THREADS ?= 4
MUTANTS_LOCAL_BUILD_JOBS ?= 4
MUTANTS_MEMORY_MAX ?= 36G
# Per-test address-space limit (scripts/test-address-space-runner.sh, design
# D5), for the mirror slots and the proof-strength tests arm: twice the
# smallest power-of-two GiB at which the unmutated baselines pass, at least
# 4 GiB. Measured 2026-11-15 in a slot: `cargo nextest run --workspace` (2462
# tests) and the same with lushtext-ui/property-tests (2557) both pass at
# 2 GiB, the first size tried, so the default is 4G; a 64M limit fails the
# listing pass, proving the runner is applied. It stops the recorded 15 GB
# list_budget runaway. Details: evidence/address-space.md of
# reduce-build-disk-writes. `none` disables it.
LUSHTEXT_TEST_ADDRESS_SPACE ?= 4G
export LUSHTEXT_TEST_ADDRESS_SPACE
# Mutation mirror slots omit DWARF debuginfo by default to shrink slot storage
# (~32 GiB -> less than half) and speed up mutant links without touching the
# checkout's shared target/ fingerprints.
MUTANTS_PROFILE_DEBUG ?= 0
MUTANTS_LOCAL_PARALLELISM = MUTANTS_MIRROR=1 MUTANTS_LOCAL_JOBS=$(MUTANTS_LOCAL_JOBS) MUTANTS_TEST_THREADS=$(MUTANTS_LOCAL_TEST_THREADS) MUTANTS_BUILD_JOBS=$(MUTANTS_LOCAL_BUILD_JOBS) CARGO_PROFILE_DEV_DEBUG=$(MUTANTS_PROFILE_DEBUG)

FLATPAK_REMOTE ?= flathub
FLATPAK_REMOTE_URL ?= https://dl.flathub.org/repo/flathub.flatpakrepo
# flatpak-builder's state dir holds the whole release Cargo build (it once
# reached 97 GB in the checkout's .flatpak-builder/, snapshotted and copied by
# cargo-mutants), so it and the app dir live in this checkout's build-cache
# directory, on one mount: flatpak-builder hardlinks between them (design D7).
FLATPAK_STATE_DIR ?= $(BUILD_CACHE_CHECKOUT)/flatpak-builder
FLATPAK_BUILD_DIR ?= $(BUILD_CACHE_CHECKOUT)/flatpak-app
FLATPAK_MANIFEST := build-aux/dev.cominotti.lushtext.Flatpak.json
# `make flatpak` and `make flatpak-install` build a staged copy of the
# checkout's git-visible tree (tracked files as on disk plus untracked,
# non-ignored ones), never the checkout itself: the manifest's `dir` source
# copies everything under `..`, ignored files included, so `target/`,
# mutation output or an unreadable `.claude/handoffs/` directory became build
# input (scripts/flatpak-source-tree.sh). The staged manifest is the same file.
FLATPAK_SOURCE_DIR ?= $(BUILD_CACHE_CHECKOUT)/flatpak-source
FLATPAK_STAGED_MANIFEST = $(FLATPAK_SOURCE_DIR)/tree/$(FLATPAK_MANIFEST)
FLATPAK_STAGE_SOURCE = ./scripts/flatpak-source-tree.sh stage . "$(FLATPAK_SOURCE_DIR)" >/dev/null
FLATPAK_BUILDER_FLAGS = --disable-rofiles-fuse --force-clean --delete-build-dirs --user --state-dir="$(FLATPAK_STATE_DIR)"
FLATPAK_BUILDER_DEPS_FLAGS := --assumeyes --install-deps-from=$(FLATPAK_REMOTE)
FLATHUB_MANIFEST_OUT_DIR ?= build-aux/flathub
FLATHUB_MANIFEST_COMMIT ?= $(shell git rev-parse HEAD 2>/dev/null || echo unknown)
COMINOTTI_FLATPAK_OUT_DIR ?= build-aux/cominotti-flatpak
COMINOTTI_FLATPAK_COMMIT ?= $(shell git rev-parse HEAD 2>/dev/null || echo unknown)

# Build the project (release, optimized)
build:
	@echo "Building LushText (release)..."
	cargo build --release

# Build the project (debug)
build-debug:
	@echo "Building LushText (debug)..."
	cargo build

# Debug build and force a fresh dev run
run: build-debug
	@echo "Running LushText..."
	LUSHTEXT_DEV_RUN_FORCE_RESTART=1 ./scripts/run-dev-app.sh

# Package / filter defaults for scoped daily-loop and Cranelift targets.
PKG ?= lushtext-ui
FILTER ?=

# Opt-in fast local dev loop using nightly Cranelift in this checkout's isolated
# build-cache directory (`make check`, `pre-commit`, CI, benchmarks and releases
# stay on the pinned 1.98.0 LLVM toolchain).
CRANELIFT_TOOLCHAIN ?= nightly-2026-08-21
CRANELIFT_TARGET_DIR = $(BUILD_CACHE_CHECKOUT)/cranelift
CRANELIFT_GUARD = rustup component list --installed --toolchain "$(CRANELIFT_TOOLCHAIN)" 2>/dev/null | grep -q '^rustc-codegen-cranelift' || { \
	echo "$@ needs Cranelift on $(CRANELIFT_TOOLCHAIN). Install with:" >&2; \
	echo "  rustup component add rustc-codegen-cranelift-preview --toolchain $(CRANELIFT_TOOLCHAIN)" >&2; \
	exit 1; \
}

# Build the debug app with Cranelift (isolated cache dir, zero target/ churn).
build-fast:
	@set -eu; $(CRANELIFT_GUARD); \
	./scripts/build-cache.sh checkout >/dev/null; \
	echo "Building lushtext with Cranelift ($(CRANELIFT_TOOLCHAIN))..."; \
	CARGO_TARGET_DIR="$(CRANELIFT_TARGET_DIR)" CARGO_BUILD_BUILD_DIR="$(CRANELIFT_TARGET_DIR)/build" \
		RUSTC_WRAPPER="" RUSTFLAGS="-Zcodegen-backend=cranelift" \
		cargo "+$(CRANELIFT_TOOLCHAIN)" build -p lushtext

# Run scoped unit tests with Cranelift (isolated cache dir).
test-fast:
	@set -eu; $(CRANELIFT_GUARD); \
	./scripts/build-cache.sh checkout >/dev/null; \
	echo "Running $(PKG) unit tests with Cranelift ($(CRANELIFT_TOOLCHAIN))$(if $(FILTER), matching '$(FILTER)',)..."; \
	CARGO_TARGET_DIR="$(CRANELIFT_TARGET_DIR)" CARGO_BUILD_BUILD_DIR="$(CRANELIFT_TARGET_DIR)/build" \
		RUSTC_WRAPPER="" RUSTFLAGS="-Zcodegen-backend=cranelift" \
		$(TEMP_SCOPE) fast-test -- cargo "+$(CRANELIFT_TOOLCHAIN)" $(if $(HAS_NEXTEST),nextest run,test) -p "$(PKG)" --lib $(if $(FILTER),-- "$(FILTER)",)

# Scoped daily-loop clippy on a single workspace package (matches `check-clippy`
# feature/lint posture without checking every crate in the workspace).
clippy-pkg:
	@echo "Running clippy on package $(PKG)..."
	cargo clippy -p "$(PKG)" --all-targets --all-features -- -D warnings

# Scoped daily-loop unit tests on a single workspace package.
test-pkg:
	@echo "Running unit tests on package $(PKG)$(if $(FILTER), matching '$(FILTER)',)..."
ifdef HAS_NEXTEST
	$(TEMP_SCOPE) nextest-pkg -- cargo nextest run -p "$(PKG)" --lib $(if $(FILTER),-- "$(FILTER)",)
else
	$(TEMP_SCOPE) cargo-test-pkg -- cargo test -p "$(PKG)" --lib $(if $(FILTER),-- "$(FILTER)",)
endif

# Scoped fast check (formatting + single-package clippy).
check-pkg: check-fmt clippy-pkg

# Preserve the original manual-test command name; it now means the newer-data drill.
run-format-upgrade-manual-test: run-format-upgrade-newer-manual-test

# Prepare isolated app data that looks like it came from a newer LushText and
# launch the normal dev app against that XDG_DATA_HOME.
run-format-upgrade-newer-manual-test: build-debug
	@FORMAT_UPGRADE_TEST_HOME="$(FORMAT_UPGRADE_TEST_HOME)" FORMAT_UPGRADE_TEST_VERSION="$(FORMAT_UPGRADE_TEST_VERSION)" bash ./scripts/run-format-upgrade-manual-test.sh newer

# Prepare isolated app data that can be upgraded through a test-only legacy
# converter and launch a debug build with that manual fixture enabled.
run-format-upgrade-older-manual-test:
	@echo "Building LushText with manual format-upgrade fixtures..."
	cargo build -p lushtext --features manual-format-upgrade-fixtures
	@FORMAT_UPGRADE_TEST_HOME="$(FORMAT_UPGRADE_TEST_HOME)" FORMAT_UPGRADE_TEST_VERSION=0 bash ./scripts/run-format-upgrade-manual-test.sh older

# Prepare isolated bookmark, folder-note, document-note, and open-tab note data,
# then launch the normal dev app with the command palette open in Notes mode.
run-command-palette-notes-manual-test: build-debug
	@COMMAND_PALETTE_NOTES_MANUAL_HOME="$(COMMAND_PALETTE_NOTES_MANUAL_HOME)" COMMAND_PALETTE_NOTES_QUERY="$(COMMAND_PALETTE_NOTES_QUERY)" bash ./scripts/run-command-palette-notes-manual-test.sh

# Force a fresh dev relaunch so GNOME Shell reloads the dock icon
refresh-dock-icon:
	@echo "Regenerating LushText app icon assets..."
	rsvg-convert -w 32 -h 32 data/icons/dev.cominotti.lushtext.svg -o data/icons/hicolor/32x32/apps/dev.cominotti.lushtext.png
	rsvg-convert -w 64 -h 64 data/icons/dev.cominotti.lushtext.svg -o data/icons/hicolor/64x64/apps/dev.cominotti.lushtext.png
	rsvg-convert -w 128 -h 128 data/icons/dev.cominotti.lushtext.svg -o data/icons/hicolor/128x128/apps/dev.cominotti.lushtext.png
	@$(MAKE) build-debug
	@echo "Refreshing the LushText GNOME Shell dock icon..."
	LUSHTEXT_DEV_RUN_FORCE_RESTART=1 LUSHTEXT_DEV_RUN_TERMINATE_STALE=1 ./scripts/run-dev-app.sh

# Remove only LushText-owned user XDG/config state. Use DRY_RUN=1 to preview.
# Prompts for confirmation; pass ASSUME_YES=1 for non-interactive use.
clear-lushtext-xdg:
	@DRY_RUN="$(DRY_RUN)" INCLUDE_FLATPAK="$(INCLUDE_FLATPAK)" RESET_GSETTINGS="$(RESET_GSETTINGS)" ALLOW_RUNNING="$(ALLOW_RUNNING)" ASSUME_YES="$(ASSUME_YES)" ./scripts/clear-lushtext-xdg.sh

# Run all tests
test:
	@echo "Running all tests..."
	$(WIDGET_PREFLIGHT)
	$(CARGO_TEST_NON_WIDGET)
	$(CARGO_TEST_WIDGET_HEADLESS)

# Unit tests only (fast, no I/O)
test-unit:
	@echo "Running unit tests..."
	$(CARGO_TEST_UNIT)

# Integration tests only
test-int:
	@echo "Running integration tests..."
	$(CARGO_TEST_INT)

# Property tests for pure deterministic logic. The feature-gated target stays
# outside default nextest and mutation runs so generated cases do not multiply
# ordinary feedback time.
test-prop:
	@echo "Running bounded property tests..."
	$(CARGO_TEST_PROP)
	$(CARGO_TEST_PROP_SETTLE)

# Deeper opt-in property pass for local investigation or scheduled checks.
test-prop-deep:
	@echo "Running deep property tests with $(PROPTEST_DEEP_CASES) generated cases per property..."
	export LUSHTEXT_PROPTEST_CASES=$(PROPTEST_DEEP_CASES); $(CARGO_TEST_PROP)
	LUSHTEXT_PROPTEST_CASES=$(PROPTEST_DEEP_CASES) $(CARGO_TEST_PROP_SETTLE)

# List configured cargo-fuzz targets without running them.
fuzz-list:
	@echo "Listing cargo-fuzz targets..."
	$(CARGO_FUZZ) list

# Replay committed corpus seeds through stable Rust tests. This intentionally
# avoids cargo-fuzz, libFuzzer, sanitizer flags, nightly, and C++ toolchain setup.
fuzz-corpus-replay:
	@echo "Replaying committed fuzz corpus seeds on stable Rust..."
	$(CARGO_TEST_FUZZ_CORPUS_REPLAY)

# Bounded fuzz smoke for configured targets. Each run uses a temporary copy of
# the seed corpus so libFuzzer can grow inputs without dirtying the checkout.
fuzz-smoke:
	@echo "Running fuzz smoke ($(FUZZ_SMOKE_RUNS) runs, max_len=$(FUZZ_SMOKE_MAX_LEN), max_total_time=$(FUZZ_SMOKE_SECONDS)s per target)..."
	@set -eu; \
	tmp=$$(mktemp -d); \
	trap 'rm -rf "$$tmp"' EXIT; \
	for target in $(FUZZ_TARGETS); do \
		corpus="$$tmp/$$target"; \
		mkdir -p "$$corpus"; \
		if [ -d "fuzz/corpus/$$target" ]; then \
			cp -R "fuzz/corpus/$$target/." "$$corpus/"; \
		fi; \
		echo "Running fuzz smoke target $$target..."; \
		$(CARGO_FUZZ) run "$$target" "$$corpus" -- -runs=$(FUZZ_SMOKE_RUNS) -max_len=$(FUZZ_SMOKE_MAX_LEN) -max_total_time=$(FUZZ_SMOKE_SECONDS); \
	done

# Every `#[kani::proof]` harness in the crates that own checked code. Fails when
# the installed Kani is not the pinned version or when any harness fails;
# `should_panic` harnesses count as passing only when Kani finds their
# documented counterexample. Kani's units live in the build dir's own
# target-triple tree, which no other build uses, so incremental compilation is
# off for them (design D3 of reduce-build-disk-writes: 22 MB of incremental
# cache per gtk-lush-widgets compile, 355 MB per lushtext-ui one, for a
# 12% faster rebuild).
kani:
	@set -eu; ./scripts/with-memory-cap.sh --preflight "$(KANI_MEMORY_MAX)"; $(KANI_VERSION_GUARD); \
	CARGO_INCREMENTAL=0 CARGO_BUILD_JOBS=$(KANI_BUILD_JOBS) ./scripts/with-memory-cap.sh --address-space "$(KANI_MEMORY_MAX)" ./scripts/kani-shards.py run "$(KANI_SHARD)" --target-dir "$(KANI_TARGET_DIR)" $(if $(KANI_MEASURE),--measure "$(KANI_MEASURE)")

# The pinned-Kani guard shared by the Kani and proof-strength lanes.
KANI_VERSION_GUARD = installed=$$(cargo kani --version 2>/dev/null | sed -n 's/^Kani Rust Verifier \([0-9.]*\).*/\1/p' | head -n 1 || true); \
	if [ "$$installed" != "$(KANI_VERSION)" ]; then \
		echo "$@ needs Kani $(KANI_VERSION) (found: $${installed:-none})." >&2; \
		echo "Install it with: cargo install --locked kani-verifier --version $(KANI_VERSION) && cargo kani setup" >&2; \
		exit 1; \
	fi

# Proof strength: apply each mutant of a Kani-checked module in a disposable
# worktree, run its oracle harnesses cheapest first, run cargo-mutants over the
# same module, and report the kill rates of both arms joined on mutant name.
# Resumable; one Kani run at a time.
proof-strength:
	@set -eu; ./scripts/with-memory-cap.sh --preflight "$(PROOF_STRENGTH_MEMORY_MAX)"; $(KANI_VERSION_GUARD); \
	./scripts/with-memory-cap.sh "$(PROOF_STRENGTH_MEMORY_MAX)" ./scripts/proof-strength.py measure --module "$(PROOF_STRENGTH_MODULE)" --tier "$(PROOF_STRENGTH_TIER)" \
		--arm "$(PROOF_STRENGTH_ARM)" $(if $(PROOF_STRENGTH_SHARD),--shard "$(PROOF_STRENGTH_SHARD)")

# The proof-strength population (mutants, floor, oracle scope, harness order),
# without verifying anything.
proof-strength-list:
	./scripts/proof-strength.py list --module "$(PROOF_STRENGTH_MODULE)" --tier "$(PROOF_STRENGTH_TIER)"

# LOCAL ONLY: rerun the disposable Quint vs TLA+ and Verus evaluation models
# under formal/evaluation/ with the tool versions the reports record. Tools
# install into the gitignored build/formal-evaluation/tools/
# (FORMAL_EVAL_TARGET=install, or verus-install for the verus-* targets). Run
# the verus-* targets directly, never inside one heavy.sh call: the script
# wraps each of their checks and builds in its own heavy.sh call.
formal-evaluation:
	./scripts/formal-evaluation.sh $(FORMAL_EVAL_TARGET)

# Every Kani harness belongs to exactly one shard of the table the lane runs;
# no Kani install needed.
check-kani-shards:
	@echo "Checking the Kani shard table..."
	./scripts/kani-shards.py check --self-test
	./scripts/proof-strength.py --self-test

# Every widget test belongs to exactly one CI shard of scripts/widget-shards.py,
# each shard measured within its budget; static discovery, no build needed.
# The temporary-file scope every test lane runs under (leak detection, scope
# removal, session runtime release, the stale-root sweep) and the bounded
# warning scan beside the runners' live stream (bound-widget-log-capture).
# run-widget-tests.sh --self-test runs both self-tests once each, plus the
# widget runner's classification, memory-report and capture cases.
check-temp-scope:
	@echo "Checking the temporary-file scope and the bounded warning scan..."
	@if command -v shellcheck >/dev/null 2>&1; then \
		shellcheck -x scripts/bounded-log-scan.sh scripts/run-widget-tests.sh; \
	else \
		echo "shellcheck not installed; skipping the lint half"; \
	fi
	./scripts/run-widget-tests.sh --self-test

# Only the gtk-lush-proof-harness session helper starts a private headless
# session (quiet-headless-session-services): no other tracked shell, Makefile,
# workflow, container-build, Python or Rust code may name dbus-run-session,
# dbus-daemon, dbus-launch, mutter, pipewire, pipewire-pulse or wireplumber
# outside the benign contexts, copy the shared session-warning family, or let
# the helper's quiet configuration drift. Self-tested failing-first, then the
# real scan of the tracked tree, which fails on any finding.
check-session-hygiene:
	@echo "Checking that headless sessions start only through the session helper..."
	./scripts/check-session-hygiene.py --self-test
	./scripts/check-session-hygiene.py
	python3 -I ./scripts/smoke_runtime_dir.py --self-test

# Every LushText GSettings write and the one application settings instance
# live in ui/settings_writes.rs (bound-window-construction-dispatch).
check-settings-writes:
	@echo "Checking that GSettings writes go through the settings writer..."
	./scripts/check-settings-writes.py --self-test
	./scripts/check-settings-writes.py

# Every application `.monospace` widget registers with ui/font_zoom.rs, so it
# follows the editor zoom and custom font (scope-font-zoom-restyle).
# Every integer constant of the production crates is classified in
# docs/thresholds.md, and every threshold is a power of two or a recorded
# exception (`power-of-two-thresholds`, .agents/rules/rust.md).
check-thresholds:
	@echo "Checking the threshold inventory..."
	./scripts/check-threshold-kinds.py --self-test
	./scripts/check-threshold-kinds.py

check-font-zoom-registration:
	@echo "Checking that monospace widgets follow the editor font..."
	./scripts/check-font-zoom-registration.py --self-test
	./scripts/check-font-zoom-registration.py

# Every string-named signal connect or emit in lushtext-ui goes through
# ui/signal_connect.rs, which checks the declared return type when the
# handler is connected (`fix-extend-selection-abort`). Tests and GTK axiom
# probes are outside its scope.
check-signal-connections:
	@echo "Checking that string-named signal connections check their return type..."
	./scripts/check-signal-connections.py --self-test
	./scripts/check-signal-connections.py

# The shared-machine agent helpers (scripts/heavy.sh, measure.sh, wait-for.sh):
# lock protocol, writer preference, exit-status and signal propagation,
# timeouts, and no `pgrep -f` anywhere agents run. Temporary locks only.
# measure.sh and wait-for.sh run with the markers an enclosing helper exports
# (`heavy.sh -- git commit` runs this target from its hook), which the
# self-tests must shed; heavy.sh's self-test also runs measure.sh's inside a
# real heavy.sh, the documented commit path. heavy.sh's self-test is handed an
# unusable measurement reference CPU set (one past the last possible CPU), as
# a commit hook during a game or a host without CPUs 8-23 would: its
# measurements must run on its own affinity instead, or every commit fails
# for the host's CPU state. with-memory-cap.sh's runs on per-run private
# slices and checks afterwards that none is left behind. The change-flow
# helpers (parallel-agent-work.md: implementation slots, gate records,
# the drain-first quiet gate, fast-lane eligibility) self-test against
# temporary handoff directories, fixture counters and fixture repositories.
check-agent-helpers:
	@echo "Checking the shared-machine agent helpers..."
	@if command -v shellcheck >/dev/null 2>&1; then \
		shellcheck -x scripts/agent-locks.sh scripts/cpu-lists.sh scripts/heavy.sh scripts/measure.sh scripts/wait-for.sh scripts/with-memory-cap.sh scripts/ci-image-widget-test.sh scripts/impl-slots.sh scripts/gate-trees.sh; \
	else \
		echo "shellcheck not installed; skipping the lint half"; \
	fi
	./scripts/with-memory-cap.sh --self-test
	LUSHTEXT_REFERENCE_CPUS=$$(( $$(sed 's/.*[-,]//' /sys/devices/system/cpu/possible) + 1 )) ./scripts/heavy.sh --self-test
	LUSHTEXT_AGENT_LOCK_HELD=shared:$$$$ LUSHTEXT_MEMORY_CAP_KIB=1 LUSHTEXT_ADMISSION_NOWAIT=1 ./scripts/measure.sh --self-test
	LUSHTEXT_AGENT_LOCK_HELD=exclusive:$$$$ ./scripts/wait-for.sh --self-test
	./scripts/ci-image-widget-test.sh --self-test
	./scripts/impl-slots.sh --self-test
	./scripts/gate-trees.sh --self-test
	PYTHONDONTWRITEBYTECODE=1 python3 -I ./scripts/quiet-gate.py --self-test
	PYTHONDONTWRITEBYTECODE=1 python3 -I ./scripts/check-fast-lane.py --self-test

# The versioned workflow scripts under .claude/workflows/ (parallel-agent-work.md,
# "Running a change"): syntax through a wrapper that lets top-level await and
# return parse, phase titles, no personal data or push credentials, no copied
# rule text, and every cited rule section exists. Needs node.
check-workflow-scripts:
	@echo "Checking the versioned workflow scripts..."
	@if command -v shellcheck >/dev/null 2>&1; then \
		shellcheck -x scripts/check-workflow-scripts.sh; \
	else \
		echo "shellcheck not installed; skipping the lint half"; \
	fi
	./scripts/check-workflow-scripts.sh --self-test
	./scripts/check-workflow-scripts.sh

# The build-cache helpers of reduce-build-disk-writes: the cache root
# (scripts/build-cache.sh, with its three text audits), the mutation slots'
# sync and merge, the per-test address-space runner, the docs-only pre-commit
# scope, and run-mutants.sh's mirror mode (against a stub cargo). Note that
# proof-strength.py --self-test runs under check-kani-shards. No cargo, temporary caches only.
# The parallel front-end rustc-wrapper heavy.sh installs: shellcheck, its
# fake-compiler self-test (only the checkout's own unoptimized units, scoped
# RUSTC_BOOTSTRAP, the chain to the next wrapper, every passthrough case) and
# the next-wrapper resolver's self-test.
check-rustc-frontend-threads:
	@echo "Checking the rustc front-end threads wrapper..."
	@if command -v shellcheck >/dev/null 2>&1; then \
		shellcheck -x scripts/rustc-frontend-threads.sh scripts/test-rustc-frontend-threads.sh; \
	else \
		echo "shellcheck not installed; skipping the lint half"; \
	fi
	$(TEMP_SCOPE) rustc-frontend-threads -- ./scripts/test-rustc-frontend-threads.sh
	python3 -I ./scripts/next-rustc-wrapper.py --self-test

check-build-cache-helpers:
	@echo "Checking the build-cache helpers..."
	@if command -v shellcheck >/dev/null 2>&1; then \
		shellcheck -x scripts/build-cache.sh scripts/test-address-space-runner.sh scripts/rustc-passthrough.sh scripts/run-mutants.sh scripts/test-git-hooks.sh .githooks/pre-commit .githooks/pre-push; \
	else \
		echo "shellcheck not installed; skipping the lint half"; \
	fi
	./scripts/build-cache.sh --self-test
	./scripts/build-cache.sh audit
	PYTHONDONTWRITEBYTECODE=1 python3 -B ./scripts/mutants-mirror.py --self-test
	./scripts/test-address-space-runner.sh --self-test
	PYTHONDONTWRITEBYTECODE=1 python3 -B ./scripts/precommit-scope.py --self-test
	./scripts/run-mutants.sh --self-test

# No Rust build input is on the docs-only commit allowlist (.githooks/pre-commit),
# and both git hooks (.githooks/pre-commit and .githooks/pre-push) pass isolated scratch-repo tests.
check-precommit-scope:
	@echo "Checking the docs-only pre-commit allowlist and git hooks..."
	PYTHONDONTWRITEBYTECODE=1 python3 -B ./scripts/precommit-scope.py check-includes
	./scripts/test-git-hooks.sh

# Remove build-cache directories of missing checkouts and temporary flatpak-builder/build trees.
build-cache-prune:
	./scripts/build-cache.sh prune

# Show disk usage breakdown under the build cache root.
build-cache-status:
	./scripts/build-cache.sh status

# The GTK Lush API advisory's cargo-public-api install (restore-main-ci D3):
# checksum, the one reviewed lockfile override, and the override's retirement.
# Offline, against a fake crate and a fake cargo.
check-cargo-public-api-install:
	@echo "Checking the cargo-public-api install script..."
	@if command -v shellcheck >/dev/null 2>&1; then \
		shellcheck -x scripts/install-cargo-public-api.sh; \
	else \
		echo "shellcheck not installed; skipping the lint half"; \
	fi
	$(TEMP_SCOPE) install-api -- ./scripts/install-cargo-public-api.sh --self-test

check-widget-shards:
	@echo "Checking the widget shard table..."
	./scripts/widget-shards.py check --self-test

# Focused smoke for the structured operation target when byte-ingestion targets
# are not part of the question being investigated.
fuzz-operation-smoke:
	@echo "Running structured operation fuzz smoke ($(FUZZ_SMOKE_RUNS) runs, max_len=$(FUZZ_SMOKE_MAX_LEN), max_total_time=$(FUZZ_SMOKE_SECONDS)s)..."
	@set -eu; \
	tmp=$$(mktemp -d); \
	trap 'rm -rf "$$tmp"' EXIT; \
	corpus="$$tmp/$(FUZZ_OPERATION_TARGET)"; \
	mkdir -p "$$corpus"; \
	if [ -d "fuzz/corpus/$(FUZZ_OPERATION_TARGET)" ]; then \
		cp -R "fuzz/corpus/$(FUZZ_OPERATION_TARGET)/." "$$corpus/"; \
	fi; \
	$(CARGO_FUZZ) run "$(FUZZ_OPERATION_TARGET)" "$$corpus" -- -runs=$(FUZZ_SMOKE_RUNS) -max_len=$(FUZZ_SMOKE_MAX_LEN) -max_total_time=$(FUZZ_SMOKE_SECONDS)

# Widget tests under the private headless runner.
test-widget:
	@echo "Running widget tests..."
	$(WIDGET_PREFLIGHT)
	$(CARGO_TEST_WIDGET)

# Widget tests with the same headless setup used in CI
test-widget-headless:
	@echo "Running widget tests under mutter --headless..."
	$(WIDGET_PREFLIGHT)
	$(CARGO_TEST_WIDGET_HEADLESS)

# One CI widget shard, run exactly as the `Widget Tests (<shard>)` job runs it:
# `--list` cross-check, exact shard selection, count assertion, --retries 1.
test-widget-shard:
	./scripts/widget-shards.py run "$(WIDGET_SHARD)" $(if $(WIDGET_MEASURE),--measure "$(WIDGET_MEASURE)")

# The release-safety regression keeps test instrumentation but disables debug
# assertions so ownership progress cannot accidentally depend on assertion code.
test-search-retirement-release:
	@echo "Running search-retirement proof with debug assertions disabled..."
	$(CARGO_TEST_SEARCH_RETIREMENT_RELEASE)

# Focused workspace-sidebar file-row state tests. The filter is a shared test
# name substring, so this stays narrow while still exercising section and window
# coverage through the normal isolated widget harness.
test-workspace-row-states:
	@echo "Running focused workspace file-row state widget tests..."
	$(CARGO_TEST_WORKSPACE_ROW_STATES)

# Real-process D-Bus smoke under isolated headless Mutter. This proves the
# app-owned automation object, snapshots, waits, and a parameterized action.
automation-smoke: build-debug
	@echo "Running D-Bus automation smoke lane..."
	./scripts/run-automation-smoke.sh --artifact-dir "$(SMOKE_ARTIFACT_DIR)/automation"

# Runtime GtkBuilder diagnostics under a debug-enabled GTK runtime. The script
# owns provider selection: host if debug channels are available, otherwise the
# configured reusable container image when a container runner exists.
builder-diagnostics-smoke: build-debug
	@echo "Running GtkBuilder diagnostics smoke lane..."
	./scripts/run-builder-diagnostics.sh --artifact-dir "$(SMOKE_ARTIFACT_DIR)/builder-diagnostics"

# Focused visual smoke for the command palette Notes category. The fixture covers
# Bookmarks, Folder Notes, Document Notes, and Open Tabs in one isolated session.
command-palette-notes-smoke: build-debug
	@echo "Running command palette Notes smoke lane..."
	COMMAND_PALETTE_NOTES_QUERY="$(COMMAND_PALETTE_NOTES_QUERY)" ./scripts/run-command-palette-notes-smoke.sh --artifact-dir "$(SMOKE_ARTIFACT_DIR)/command-palette-notes"

# Real-session screenshot smoke under isolated headless Mutter. This is an
# artifact-producing lane for rendered-pixel and compositor behavior; it skips
# cleanly when host desktop-capture dependencies are unavailable.
visual-smoke: build-debug smoke-read-faults-build
	@echo "Running visual smoke lane..."
	$(TEMP_SCOPE) visual -- ./scripts/run-visual-smoke.sh --artifact-dir "$(SMOKE_ARTIFACT_DIR)/visual" \
		--read-fault-binary "$(CURDIR)/target/smoke-read-faults/debug/lushtext"

# Smoke debug binaries share one isolated target directory and omit DWARF
# debuginfo by default (SMOKE_PROFILE_DEBUG=0) so GTK dependencies compile once
# across smoke lanes without churning target/debug/ fingerprints; each binary is
# staged at the legacy lane path expected by CI and smoke drivers. Never enabled
# in release, Meson, Flatpak, or Snap builds.
SMOKE_TARGET_DIR ?= target/smoke
SMOKE_PROFILE_DEBUG ?= 0

# The smoke-only `composition-hold` build the visual-geometry lane's
# first-frame-shell scenario launches (`first-frame-window-shell`): it can hold
# window composition after the first frame (`LUSHTEXT_COMPOSITION_HOLD_MS`).
# Its own target directory keeps the ordinary debug binary feature-free; never
# enabled in release, Meson, Flatpak, or Snap builds.
composition-hold-build:
	@echo "Building the composition-hold debug binary..."
	@set -eu; \
	mkdir -p "$(dir $(SMOKE_TARGET_DIR))"; \
	exec 9>"$(SMOKE_TARGET_DIR).lock"; \
	flock 9; \
	CARGO_PROFILE_DEV_DEBUG=$(SMOKE_PROFILE_DEBUG) cargo build -p lushtext --features composition-hold --target-dir "$(SMOKE_TARGET_DIR)" && \
	install -Dm755 "$(SMOKE_TARGET_DIR)/debug/lushtext" "target/composition-hold/debug/lushtext"

visual-geometry-smoke: build-debug composition-hold-build
	@echo "Running same-session visual geometry invariant lane..."
	@base_flag=""; \
	if [ -n "$(SMOKE_PROOF_BASE_REF)" ]; then \
		base_flag="--base-ref $(SMOKE_PROOF_BASE_REF)"; \
	fi; \
	$(TEMP_SCOPE) vg -- cargo run -q -p cargo-gtk-proof -- run --artifact-dir "$(SMOKE_ARTIFACT_DIR)/visual-geometry" --scenario-dir scripts/visual-geometry-scenarios --binary "$(CURDIR)/target/debug/lushtext" --composition-hold-binary "$(CURDIR)/target/composition-hold/debug/lushtext" $$base_flag

# Exact live-typing repro for active-line bracket clipping. This uses Xvfb and
# key events so it catches the bug before Enter/focus changes can repair pixels.
editor-glyph-live-smoke: build-debug
	@echo "Running editor glyph live typing smoke lane..."
	./scripts/editor-glyph-live-smoke.py --artifact-dir "$(SMOKE_ARTIFACT_DIR)/editor-glyph-live" --binary "$(CURDIR)/target/debug/lushtext"

# Real-process crash/restart smoke under isolated headless Mutter. This lane
# creates draft/session recovery state through the app, SIGKILLs the process,
# relaunches with the same app data, and preserves recovery artifacts.
# The kill-point scenarios need a second debug binary with the
# crash-kill-points feature, in its own target directory so the ordinary debug
# binary (and every release, Meson, Flatpak, and Snap build) never carries it.
crash-recovery-smoke: build-debug
	@echo "Building the crash-kill-points smoke binary..."
	@set -eu; \
	mkdir -p "$(dir $(SMOKE_TARGET_DIR))"; \
	exec 9>"$(SMOKE_TARGET_DIR).lock"; \
	flock 9; \
	CARGO_PROFILE_DEV_DEBUG=$(SMOKE_PROFILE_DEBUG) cargo build -p lushtext --features crash-kill-points --target-dir "$(SMOKE_TARGET_DIR)" && \
	install -Dm755 "$(SMOKE_TARGET_DIR)/debug/lushtext" "target/crash-kill-points/debug/lushtext"
	@echo "Running crash recovery smoke lane..."
	$(TEMP_SCOPE) crash-recovery -- ./scripts/run-crash-recovery-smoke.sh --artifact-dir "$(SMOKE_ARTIFACT_DIR)/crash-recovery" \
		--kill-point-binary "$(CURDIR)/target/crash-kill-points/debug/lushtext"

# Confined runtime smoke for available Flatpak/Snap paths. This records runtime
# identity and skips clearly when neither confined runtime is installed.
portal-sandbox-smoke:
	@echo "Running portal/sandbox smoke lane..."
	./scripts/run-portal-sandbox-smoke.sh --artifact-dir "$(SMOKE_ARTIFACT_DIR)/portal-sandbox"

# AT-SPI-enabled smoke lane. Unlike widget tests, this keeps the accessibility
# bridge enabled so accessible-name and focus automation can be verified.
accessibility-smoke: build-debug smoke-read-faults-build
	@echo "Running accessibility smoke lane..."
	$(TEMP_SCOPE) accessibility -- ./scripts/run-accessibility-smoke.sh --artifact-dir "$(SMOKE_ARTIFACT_DIR)/accessibility" \
		--read-fault-binary "$(CURDIR)/target/smoke-read-faults/debug/lushtext"

# The failed-load captures of the visual and accessibility lanes need a second
# debug binary with the smoke-read-faults feature (services::read_fault), so a
# document load fails with "Permission denied" even when the lane runs as root,
# where a mode-000 fixture stays readable. It has its own target directory so
# the ordinary debug binary (and every release, Meson, Flatpak, and Snap build)
# never carries it. The same smoke binary carries the smoke-only
# smoke-list-budgets feature (services::smoke_list_budgets), whose
# LUSHTEXT_SEARCH_RETAINED_BYTES / LUSHTEXT_SIDEBAR_DIRECTORY_RETAINED_BYTES
# overrides let the limited-search and limited-directory captures reach their
# budgets with small fixtures (bound-lists-by-budget-not-count task 6.2).
smoke-read-faults-build:
	@echo "Building the smoke-read-faults smoke binary..."
	@set -eu; \
	mkdir -p "$(dir $(SMOKE_TARGET_DIR))"; \
	exec 9>"$(SMOKE_TARGET_DIR).lock"; \
	flock 9; \
	CARGO_PROFILE_DEV_DEBUG=$(SMOKE_PROFILE_DEBUG) cargo build -p lushtext --features smoke-read-faults,smoke-list-budgets --target-dir "$(SMOKE_TARGET_DIR)" && \
	install -Dm755 "$(SMOKE_TARGET_DIR)/debug/lushtext" "target/smoke-read-faults/debug/lushtext"

BENCH_REPORT_OUT_DIR ?= docs/benchmarks
SMOKE_ARTIFACT_DIR ?= build/smoke
SMOKE_PROOF_BASE_REF ?= origin/main
SMOKE_PARALLEL ?= 1
GATE_TREES_CHANGE ?=
VERIFY_RUN_SMOKES ?= auto
VERIFY_FORCE_FULL ?= 0
VERIFY_ALL_GTK_LUSH ?= 0

# Run all three UI smoke lanes (accessibility, visual, visual-geometry) after one
# shared binary build, in parallel by default (SMOKE_PARALLEL=0 runs serially).
# When GATE_TREES_CHANGE is set, record each lane under its canonical gate string.
smoke-ui: build-debug smoke-read-faults-build composition-hold-build
	@echo "Building cargo-gtk-proof for smoke-ui..."
	cargo build -q -p cargo-gtk-proof
	@set -eu; \
	base_flag=""; \
	if [ -n "$(SMOKE_PROOF_BASE_REF)" ]; then \
		base_flag="--base-ref $(SMOKE_PROOF_BASE_REF)"; \
	fi; \
	run_lane() { \
		gate="$$1"; shift; \
		if [ -n "$(GATE_TREES_CHANGE)" ]; then \
			./scripts/gate-trees.sh record . --change "$(GATE_TREES_CHANGE)" --gate "$$gate" -- "$$@"; \
		else \
			"$$@"; \
		fi; \
	}; \
	if [ "$(SMOKE_PARALLEL)" = "1" ]; then \
		echo "Running UI smoke lanes in parallel (accessibility, visual, visual-geometry)..."; \
		p1=""; p2=""; p3=""; \
		trap 'kill -TERM "$$p1" "$$p2" "$$p3" 2>/dev/null || true' INT TERM; \
		run_lane 'make accessibility-smoke' $(TEMP_SCOPE) accessibility -- ./scripts/run-accessibility-smoke.sh --artifact-dir "$(SMOKE_ARTIFACT_DIR)/accessibility" --read-fault-binary "$(CURDIR)/target/smoke-read-faults/debug/lushtext" & p1=$$!; \
		run_lane 'make visual-smoke' $(TEMP_SCOPE) visual -- ./scripts/run-visual-smoke.sh --artifact-dir "$(SMOKE_ARTIFACT_DIR)/visual" --read-fault-binary "$(CURDIR)/target/smoke-read-faults/debug/lushtext" & p2=$$!; \
		run_lane 'make visual-geometry-smoke' $(TEMP_SCOPE) vg -- cargo run -q -p cargo-gtk-proof -- run --artifact-dir "$(SMOKE_ARTIFACT_DIR)/visual-geometry" --scenario-dir scripts/visual-geometry-scenarios --binary "$(CURDIR)/target/debug/lushtext" --composition-hold-binary "$(CURDIR)/target/composition-hold/debug/lushtext" $$base_flag & p3=$$!; \
		rc=0; \
		wait "$$p1" || { code=$$?; if [ "$$rc" -eq 0 ]; then rc=$$code; fi; }; \
		wait "$$p2" || { code=$$?; if [ "$$rc" -eq 0 ]; then rc=$$code; fi; }; \
		wait "$$p3" || { code=$$?; if [ "$$rc" -eq 0 ]; then rc=$$code; fi; }; \
		exit "$$rc"; \
	else \
		echo "Running UI smoke lanes sequentially..."; \
		run_lane 'make accessibility-smoke' $(TEMP_SCOPE) accessibility -- ./scripts/run-accessibility-smoke.sh --artifact-dir "$(SMOKE_ARTIFACT_DIR)/accessibility" --read-fault-binary "$(CURDIR)/target/smoke-read-faults/debug/lushtext"; \
		run_lane 'make visual-smoke' $(TEMP_SCOPE) visual -- ./scripts/run-visual-smoke.sh --artifact-dir "$(SMOKE_ARTIFACT_DIR)/visual" --read-fault-binary "$(CURDIR)/target/smoke-read-faults/debug/lushtext"; \
		run_lane 'make visual-geometry-smoke' $(TEMP_SCOPE) vg -- cargo run -q -p cargo-gtk-proof -- run --artifact-dir "$(SMOKE_ARTIFACT_DIR)/visual-geometry" --scenario-dir scripts/visual-geometry-scenarios --binary "$(CURDIR)/target/debug/lushtext" --composition-hold-binary "$(CURDIR)/target/composition-hold/debug/lushtext" $$base_flag; \
	fi

# Lightweight performance smoke distinct from full Criterion reports.
# PERFORMANCE_SMOKE_GROUP=search-index|io-recovery runs one half of the filter
# set into its own artifact directory; the scheduled workflow runs each half as
# a job, because the whole lane outran the 30-minute job ceiling.
PERFORMANCE_SMOKE_GROUP ?=
performance-smoke:
	@echo "Running performance smoke lane$(if $(PERFORMANCE_SMOKE_GROUP), (group $(PERFORMANCE_SMOKE_GROUP)))..."
	./scripts/run-performance-smoke.sh --artifact-dir "$(SMOKE_ARTIFACT_DIR)/performance$(if $(PERFORMANCE_SMOKE_GROUP),-$(PERFORMANCE_SMOKE_GROUP))" \
		$(if $(PERFORMANCE_SMOKE_GROUP),--group "$(PERFORMANCE_SMOKE_GROUP)")

# Long-line responsiveness measurement build: the smoke-only
# `responsiveness-probes` feature, release profile, in its own target directory
# so target/debug/lushtext and every release, Meson, Flatpak, and Snap build
# never carry it. Build jobs are capped at 16.
RESPONSIVENESS_BUILD_JOBS ?= $(shell n=$$(nproc); [ $$n -gt 16 ] && n=16; echo $$n)
RESPONSIVENESS_TIER ?= quick
responsiveness-build:
	@echo "Building the responsiveness-probes measurement binary..."
	CARGO_BUILD_JOBS=$(RESPONSIVENESS_BUILD_JOBS) CARGO_TARGET_DIR=target/responsiveness cargo build --release -p lushtext --features responsiveness-probes

# Long-line responsiveness lane: synthetic fixtures, the measurement binary
# under a private headless Mutter, and report.json/report.md with the derived
# thresholds and budget verdict. Nightly/manual only; deliberately not part of
# end-user-smoke because of its length. RESPONSIVENESS_TIER=quick|full.
responsiveness-smoke: responsiveness-build
	@echo "Running responsiveness smoke lane ($(RESPONSIVENESS_TIER))..."
	./scripts/run-responsiveness-smoke.sh --artifact-dir "$(SMOKE_ARTIFACT_DIR)/responsiveness" --tier "$(RESPONSIVENESS_TIER)"

# Fast self-tests of the responsiveness lane's fixture generator and driver
# (no GTK, no compositor).
check-responsiveness-lane:
	@echo "Checking responsiveness lane fixtures and derivation..."
	./scripts/run-responsiveness-smoke.sh --self-test
	python3 ./scripts/generate-workspace-index-fixture.py --self-test

# Run all host-supported end-user smoke lanes. Individual scripts own their
# dependency checks, artifact paths, and skip messages.
end-user-smoke: automation-smoke builder-diagnostics-smoke visual-geometry-smoke visual-smoke editor-glyph-live-smoke crash-recovery-smoke portal-sandbox-smoke accessibility-smoke performance-smoke

# Small mutation pass for checking cargo-mutants tooling and timeout behavior.
mutants-smoke:
	@echo "Running cargo-mutants smoke scope (slots=$(MUTANTS_LOCAL_JOBS), build-jobs=$(MUTANTS_LOCAL_BUILD_JOBS), test-threads=$(MUTANTS_LOCAL_TEST_THREADS))..."
	./scripts/with-memory-cap.sh --preflight "$(MUTANTS_MEMORY_MAX)"
	$(MUTANTS_LOCAL_PARALLELISM) ./scripts/with-memory-cap.sh "$(MUTANTS_MEMORY_MAX)" ./scripts/run-mutants.sh smoke

# Mutation-test the current diff against origin/main.
mutants-diff:
	@echo "Running cargo-mutants against changed code (slots=$(MUTANTS_LOCAL_JOBS), build-jobs=$(MUTANTS_LOCAL_BUILD_JOBS), test-threads=$(MUTANTS_LOCAL_TEST_THREADS))..."
	./scripts/with-memory-cap.sh --preflight "$(MUTANTS_MEMORY_MAX)"
	$(MUTANTS_LOCAL_PARALLELISM) ./scripts/with-memory-cap.sh "$(MUTANTS_MEMORY_MAX)" ./scripts/run-mutants.sh diff

# Mutation-test the configured deterministic scope.
mutants-full:
	@echo "Running configured cargo-mutants scope (slots=$(MUTANTS_LOCAL_JOBS), build-jobs=$(MUTANTS_LOCAL_BUILD_JOBS), test-threads=$(MUTANTS_LOCAL_TEST_THREADS))..."
	./scripts/with-memory-cap.sh --preflight "$(MUTANTS_MEMORY_MAX)"
	$(MUTANTS_LOCAL_PARALLELISM) ./scripts/with-memory-cap.sh "$(MUTANTS_MEMORY_MAX)" ./scripts/run-mutants.sh full

# List configured mutants without running tests.
mutants-list:
	@echo "Listing configured cargo-mutants scope..."
	./scripts/run-mutants.sh list

# Run benchmarks (quick, default Criterion sample size), the 2^20-file groups
# included (LUSHTEXT_BENCH_SCALE=1)
bench:
	@echo "Running benchmarks..."
	LUSHTEXT_BENCH_SCALE=1 cargo bench -p lushtext-model -p lushtext-services -p lushtext-ui --features test-utils

# Run benchmarks and generate markdown report (short sampling)
bench-report:
	@echo "Running benchmarks and generating report..."
	./scripts/bench-report.sh --mode short --scope release --out-dir $(BENCH_REPORT_OUT_DIR)

# Run benchmarks with full sampling and generate report
bench-report-full:
	@echo "Running full benchmarks and generating report..."
	./scripts/bench-report.sh --mode full --scope diagnostic --out-dir $(BENCH_REPORT_OUT_DIR)

# Save current benchmarks as baseline for comparison
bench-baseline:
	@echo "Saving benchmark baseline..."
	cargo bench -p lushtext-model -p lushtext-services -p lushtext-ui --features test-utils --bench benchmarks -- --save-baseline main

# Compare current performance against saved baseline while admitting new benchmark IDs
bench-compare:
	@echo "Comparing against baseline..."
	cargo bench -p lushtext-model -p lushtext-services -p lushtext-ui --features test-utils --bench benchmarks -- --baseline-lenient main

# Formatting check
#
# `cargo fmt --all` cannot reach the widget test modules. They are pulled into
# `crates/lushtext/tests/widget.rs` through
# `include!(concat!(env!("OUT_DIR"), "/widget_test_registry.rs"))`, a registry
# `build.rs` generates by scanning the directory, so rustfmt's module walk never
# sees them and `cargo fmt --all --check` passed while formatting **nothing**
# under `tests/widget/`. That is a gate-coverage hole, not a style preference:
# 18 files had accumulated unformatted code behind a green gate.
#
# The reach mechanism is an explicit rustfmt invocation over the directory.
# There is no conflict with the registry generation to record as a gating
# condition — the registry keys on file *names*, which formatting does not
# change — so the hole is closed rather than deferred.
WIDGET_TEST_SOURCES := $(wildcard crates/lushtext/tests/widget/*.rs)
# An empty wildcard would make both recipes below fail **open**: `rustfmt` with no
# file arguments reads stdin and exits 0, so a moved or renamed directory would
# turn the reach this target exists to provide back into a silent no-op — the
# same class of hole the target was added to close.
$(if $(WIDGET_TEST_SOURCES),,$(error WIDGET_TEST_SOURCES is empty: crates/lushtext/tests/widget/*.rs matched nothing, so the widget-test formatting reach would silently do nothing))

check-fmt:
	@echo "Checking formatting..."
	cargo fmt --all -- --check
	@echo "Checking widget-test formatting (outside cargo fmt's module walk)..."
	rustfmt --edition 2024 --check $(WIDGET_TEST_SOURCES)

# Apply formatting everywhere, including the widget tests cargo fmt cannot reach.
fmt:
	cargo fmt --all
	rustfmt --edition 2024 $(WIDGET_TEST_SOURCES)

# Clippy gate matching CI
check-clippy:
	@echo "Running clippy..."
	cargo clippy --workspace --all-targets --all-features -- -D warnings

# Fast path-aware policy audit for lint-adjacent architecture drift.
check-filesystem-boundary:
	@echo "Checking filesystem boundary policy..."
	./scripts/check-filesystem-boundary.sh --self-test

# Regenerate generated GtkBuilder resources from Blueprint sources.
blueprint-generate:
	@echo "Generating GtkBuilder templates from Blueprint sources..."
	./scripts/blueprint-templates.sh generate

# Drift and contract check for Blueprint-authored UI templates.
check-blueprint:
	@echo "Checking Blueprint template drift and generated UI contract..."
	./scripts/blueprint-templates.sh check

# Structural contract audit without running the compiler drift check.
check-ui-template-contract:
	@echo "Checking generated UI template contract..."
	./scripts/blueprint-templates.sh audit
	python3 ./scripts/check-ui-template-contract.py

# Advisory lint triage for Blueprint templates. This groups current diagnostics
# and fails only when a rule is unclassified or escalates to an error.
lint-blueprint:
	@echo "Running advisory Blueprint lint triage..."
	./scripts/blueprint-templates.sh lint

# Guard the intentional Flatpak permission posture. Portal/sandbox automation
# may record diagnostics, but this change must not narrow filesystem access.
check-flatpak-permissions:
	@echo "Checking Flatpak filesystem permission policy..."
	./scripts/check-flatpak-permissions.py --self-test --manifest "$(FLATPAK_MANIFEST)"

# Guard the scheduled/manual smoke workflow matrix. This keeps the artifact-rich
# lanes documented in `docs/end-user-coverage.md` from drifting away from CI.
check-end-user-smoke-workflow:
	@echo "Checking end-user smoke workflow matrix..."
	./scripts/check-end-user-smoke-workflow.py
	python3 scripts/smoke_warning_classifiers.py --self-test

# Enforce the repository-wide CI job budget. Missing job timeouts are violations
# because GitHub's implicit default is much higher than LushText's hard limit.
check-workflow-timeouts:
	@echo "Checking GitHub Actions job timeouts..."
	./scripts/check-workflow-timeouts.py --self-test

# Every CI Flatpak build in a flatpak-github-actions container goes through
# .github/actions/flatpak-build, which moves the image's system installation
# off overlayfs before flatpak-builder updates it (design of
# harden-flatpak-sdk-update-ci). The self-tests run first.
check-flatpak-ci-builds:
	@echo "Checking CI Flatpak builds use the shared composite action..."
	./scripts/ci-flatpak-installation.py --self-test
	./scripts/check-flatpak-ci-builds.py --self-test

# Enforce the explicit-SIMD policy (.agents/rules/rust.md, "Explicit SIMD"):
# no target_feature / std::arch / feature detection outside the allowlist, no
# build-time CPU flags, no unlisted SIMD-dispatch crate, memchr keeps `std`.
check-explicit-simd:
	@echo "Checking the explicit-SIMD policy..."
	./scripts/check-explicit-simd.py --self-test

# Guard the workflow readability convention: workflow `policy.rs` modules stay
# free of GTK-family imports, every one of them is reachable by the cargo-mutants
# examine_globs convention, and each row marked `migrated` in
# docs/workflow-readability-matrix.md names complete roles whose evidence exists.
check-workflow-boundaries:
	@echo "Checking workflow readability boundaries..."
	./scripts/check-workflow-boundaries.py --self-test

# Guard new UI-sensitive lines against bypassing static accessibility helper and matrix conventions.
# Live smoke freshness is enforced by `make check-smoke-proof` (pre-push, verify-local, gate-trees).
check-accessibility-policy:
	@echo "Checking accessibility static policy..."
	./scripts/check-accessibility-policy.py --self-test --strict-current-tree --static-only

# Guard Rust visual proof policy self-tests and the Python compatibility shim.
# Live visual geometry proof freshness is enforced by `make check-smoke-proof`.
check-visual-proof-policy:
	@echo "Checking visual geometry proof policy..."
	# --self-test runs the shim's pre-commit checks and delegates the Rust
	# path-keyed predicate and negative self-tests to `cargo-gtk-proof policy`.
	./scripts/check-visual-proof-policy.py --self-test

# Branch-level smoke proof gate enforced at pre-push and verify-local (closes S7(b)).
check-smoke-proof:
	@echo "Checking accessibility and visual smoke proof against $(SMOKE_PROOF_BASE_REF)..."
	@set -eu; \
	base_flag=""; \
	if [ -n "$(SMOKE_PROOF_BASE_REF)" ]; then \
		base_flag="--base-ref $(SMOKE_PROOF_BASE_REF)"; \
	fi; \
	./scripts/check-accessibility-policy.py --strict-current-tree $$base_flag; \
	scope=$$(./scripts/precommit-scope.py verify-scope-worktree "$(SMOKE_PROOF_BASE_REF)"); \
	case "$$scope" in \
		docs-only|tooling-only) \
			echo "Scope '$$scope' cannot alter visual-sensitive paths; skipping Cargo visual-proof shim check." ;; \
		*) \
			./scripts/check-visual-proof-policy.py --artifact-dir "$(SMOKE_ARTIFACT_DIR)/visual-geometry" $$base_flag ;; \
	esac

# Static Python hygiene gate (zero-dep Sonar rules + pinned ruff and ty when present/required).
check-python-hygiene:
	@echo "Checking Python script hygiene..."
	./scripts/check-python-hygiene.py --self-test
	@set -eu; \
	need_tools=0; \
	if [ "$${CI:-false}" = "true" ] || [ "$${LUSHTEXT_REQUIRE_PYTHON_TOOLS:-0}" = "1" ]; then \
		need_tools=1; \
	fi; \
	if [ "$$need_tools" -eq 0 ]; then \
		base_ref="$(SMOKE_PROOF_BASE_REF)"; \
		if [ -n "$$base_ref" ]; then \
			git rev-parse --verify --quiet "$$base_ref^{commit}" >/dev/null 2>&1 || { echo "SMOKE_PROOF_BASE_REF '$$base_ref' could not be resolved" >&2; exit 1; }; \
		fi; \
		if git rev-parse --is-inside-work-tree >/dev/null 2>&1; then \
			st=$$(git status --porcelain=v1 --untracked-files=all -- '*.py' 'ruff.toml' 'ty.toml' 'scripts/tooling-pins.toml') || { echo "git status failed in check-python-hygiene" >&2; exit 1; }; \
			if [ -n "$$st" ]; then need_tools=1; fi; \
			if [ "$$need_tools" -eq 0 ] && [ -n "$$base_ref" ]; then \
				if git merge-base "$$base_ref" HEAD >/dev/null 2>&1; then \
					df=$$(git diff --name-only --no-renames "$$base_ref...HEAD" -- '*.py' 'ruff.toml' 'ty.toml' 'scripts/tooling-pins.toml'); \
				else \
					df=$$(git diff --name-only --no-renames "$$base_ref" HEAD -- '*.py' 'ruff.toml' 'ty.toml' 'scripts/tooling-pins.toml'); \
				fi; \
				if [ -n "$$df" ]; then need_tools=1; fi; \
			fi; \
		fi; \
	fi; \
	ruff_prefix=$$(python3 -c 'import tomllib; f=open("scripts/tooling-pins.toml", "rb"); data=tomllib.load(f); f.close(); print(data["tools"]["ruff"]["version_prefix"])'); \
	ty_prefix=$$(python3 -c 'import tomllib; f=open("scripts/tooling-pins.toml", "rb"); data=tomllib.load(f); f.close(); print(data["tools"]["ty"]["version_prefix"])'); \
	bad=""; \
	if ! command -v ruff >/dev/null 2>&1; then \
		bad="ruff (missing)"; \
	else \
		rv=$$(ruff --version 2>/dev/null || true); \
		case "$$rv" in "$$ruff_prefix"*) ;; *) bad="ruff (got '$${rv:-unknown}', want '$$ruff_prefix*')" ;; esac; \
	fi; \
	if ! command -v ty >/dev/null 2>&1; then \
		bad="$${bad:+$${bad}, }ty (missing)"; \
	else \
		tv=$$(ty --version 2>/dev/null || true); \
		case "$$tv" in "$$ty_prefix"*) ;; *) bad="$${bad:+$${bad}, }ty (got '$${tv:-unknown}', want '$$ty_prefix*')" ;; esac; \
	fi; \
	if [ -z "$$bad" ]; then \
		ruff check scripts build-aux .agents/skills; \
		ty check scripts build-aux .agents/skills; \
	elif [ "$$need_tools" -eq 1 ]; then \
		echo "Missing/mismatched required Python Sonar-parity tool(s): $$bad. Run ./scripts/install-ci-tool.sh ruff ty" >&2; \
		exit 1; \
	else \
		echo "WARNING: skipping ruff/ty checks ($$bad; no Python diff). Install via ./scripts/install-ci-tool.sh ruff ty"; \
	fi

# Validate the reusable agent/developer client without needing a live D-Bus app.
automation-client-self-test:
	@echo "Checking automation CLI helper..."
	./scripts/lushtext-automation.py self-test

check-gtk-lush-policy:
	@echo "Checking GTK Lush family policy..."
	./scripts/check-gtk-lush-policy.py --self-test
	./scripts/check-gtk-lush-policy.py

gtk-lush-adoption-matrix:
	@echo "Checking GTK Lush adoption matrix and evidence..."
	./scripts/check-gtk-lush-adoption.py --self-test
	./scripts/check-gtk-lush-adoption.py

# Build and test the adoption lab's consumer library and binary directly.
gtk-lush-adoption-lab:
	@echo "Testing GTK Lush adoption lab..."
	$(TEMP_SCOPE) adoption-lab -- cargo test $(GTK_LUSH_ADOPTION_LAB_PACKAGE) --bins

# Probes marked slow in the catalogue run here by default; the pull-request
# `GTK Axioms` job passes GTK_LUSH_AXIOMS_INCLUDE_SLOW=0 and reports each as
# `skipped (slow): <id>`, and the nightly responsiveness workflow runs them.
GTK_LUSH_AXIOMS_INCLUDE_SLOW ?= 1

# The gtk-lush-axioms probe binary (one isolated test per probed axiom) plus
# representative unified `sample` CLI smoke checks, all under a private
# `mutter --headless` session; never the live desktop.
gtk-axioms:
	@echo "Running GTK axiom probes and sample checks headless..."
	GTK_LUSH_AXIOMS_INCLUDE_SLOW=$(GTK_LUSH_AXIOMS_INCLUDE_SLOW) ./scripts/run-gtk-axioms.sh all

# One sample: interactive on the current desktop session by default (for a
# person to watch), or its headless verdict with CHECK=1.
gtk-axiom-sample:
	@test -n "$(AXIOM)" || { echo "usage: make gtk-axiom-sample AXIOM=<id> [CHECK=1]" >&2; exit 2; }
	GTK_LUSH_AXIOMS_INCLUDE_SLOW=$(GTK_LUSH_AXIOMS_INCLUDE_SLOW) ./scripts/run-gtk-axioms.sh sample "$(AXIOM)" $(if $(filter 1,$(CHECK)),--check,)

# LOCAL ONLY: rerun every sample --check against the toolkit of each installed
# GNOME SDK (default 50 = the source floor, 51 = the shipped runtime, and
# nightly, before that toolkit ships), with a per-SDK summary.
# GTK_AXIOMS_ONLY=A28,A79 checks only those samples (an unknown id fails);
# GTK_AXIOMS_RUNTIMES picks the SDK refs. Inside the SDK sandbox the five
# RemoteDesktop samples (A59-A61, A64, A97) report a skip, never on the host.
# Never a prerequisite of check, test, or any CI job; installs nothing.
gtk-axioms-runtimes:
	./scripts/run-gtk-axioms.sh runtimes $(if $(GTK_AXIOMS_ONLY),--only $(GTK_AXIOMS_ONLY),) $(GTK_AXIOMS_RUNTIMES)

check-gtk-axioms:
	@echo "Checking the GTK axiom ledger against gtk-lush-axioms..."
	./scripts/check-gtk-axioms.py --self-test
	./scripts/check-gtk-axioms.py
	./scripts/run-gtk-axioms.sh --self-test

gtk-lush-stock-fixtures:
	@echo "Checking stock GTK Lush adoption fixtures..."
	@set -eu; \
	for fixture in $(GTK_LUSH_STOCK_FIXTURES); do \
		echo "Checking $$fixture..."; \
		CARGO_TARGET_DIR="$(CURDIR)/target" cargo check --manifest-path "$$fixture/Cargo.toml" --locked; \
	done

check-gtk-lush-adoption: gtk-lush-adoption-matrix gtk-lush-adoption-lab gtk-lush-stock-fixtures

gtk-lush-doctests:
	@echo "Running GTK Lush doctests..."
	$(TEMP_SCOPE) gtk-lush-doctests -- cargo test $(GTK_LUSH_PACKAGES) --doc

gtk-lush-examples:
	@echo "Compiling GTK Lush standalone examples..."
	cargo check $(GTK_LUSH_PACKAGES) --examples

gtk-lush-msrv:
	@echo "Checking GTK Lush family MSRV ($(GTK_LUSH_MSRV))..."
	cargo +$(GTK_LUSH_MSRV) check $(GTK_LUSH_PACKAGES) --all-targets

gtk-lush-semver-advisory:
	@echo "Running advisory GTK Lush semver checks..."
	@command -v cargo-semver-checks >/dev/null || { \
		echo "cargo-semver-checks is required for GTK Lush advisory checks."; \
		exit 1; \
	}; \
	status=0; \
	for crate in $(GTK_LUSH_CRATES); do \
		echo "Checking semver for $$crate..."; \
		(cd "$$crate" && cargo semver-checks) || status=1; \
	done; \
	if [ "$$status" -ne 0 ]; then \
		echo "Advisory only: cargo-semver-checks reported issues or missing baselines."; \
	fi

gtk-lush-public-api-advisory:
	@echo "Generating advisory GTK Lush public API snapshots..."
	@command -v cargo-public-api >/dev/null || { \
		echo "cargo-public-api is required for GTK Lush public API snapshots."; \
		exit 1; \
	}; \
	mkdir -p "$(GTK_LUSH_PUBLIC_API_OUT_DIR)"; \
	for crate in $(GTK_LUSH_CRATES); do \
		package=$$(basename "$$crate"); \
		output="$(GTK_LUSH_PUBLIC_API_OUT_DIR)/$$package.txt"; \
		echo "Generating public API for $$crate..."; \
		cargo +$(GTK_LUSH_PUBLIC_API_TOOLCHAIN) public-api --manifest-path "$$crate/Cargo.toml" >"$$output"; \
		test -s "$$output" || { \
			echo "GTK Lush public API snapshot is missing or empty: $$output"; \
			exit 1; \
		}; \
	done

gtk-lush-api-advisory: gtk-lush-semver-advisory gtk-lush-public-api-advisory

check-hakari:
	@echo "Checking cargo-hakari unification..."
	@if command -v cargo-hakari >/dev/null 2>&1; then \
		cargo hakari generate --diff --quiet && cargo hakari verify; \
	else \
		echo "cargo-hakari not installed; skipping hakari verification"; \
	fi

# Aggregate policy target for fast audits that sit beside rustfmt and Clippy.
check-policy: check-filesystem-boundary check-hexagonal-boundaries check-domain-value-types check-error-contracts check-idiomatic-state check-arc-safety check-temp-scope check-rustc-frontend-threads test-flatpak-install-origin check-flatpak-source-tree check-agent-helpers check-build-cache-helpers check-precommit-scope check-python-hygiene check-hakari check-session-hygiene check-cargo-public-api-install check-settings-writes check-font-zoom-registration check-signal-connections check-thresholds check-responsiveness-lane check-kani-shards check-widget-shards check-gtk-axioms check-blueprint check-automation-docs check-flatpak-permissions check-end-user-smoke-workflow check-workflow-timeouts check-flatpak-ci-builds check-explicit-simd check-workflow-boundaries check-accessibility-policy check-visual-proof-policy check-gtk-lush-policy gtk-lush-adoption-matrix automation-client-self-test check-terminology check-kill-point-gating check-workflow-scripts check-agent-docs

# Zero-Cargo / zero-blueprint-compiler script & static policy suite for tooling-only hooks and CI.
check-policy-scripts: check-filesystem-boundary check-hexagonal-boundaries check-domain-value-types check-error-contracts check-idiomatic-state check-arc-safety check-temp-scope check-rustc-frontend-threads test-flatpak-install-origin check-flatpak-source-tree check-agent-helpers check-build-cache-helpers check-precommit-scope check-python-hygiene check-session-hygiene check-cargo-public-api-install check-settings-writes check-font-zoom-registration check-signal-connections check-thresholds check-responsiveness-lane check-kani-shards check-widget-shards check-gtk-axioms check-ui-template-contract check-automation-docs check-flatpak-permissions check-end-user-smoke-workflow check-workflow-timeouts check-flatpak-ci-builds check-explicit-simd check-workflow-boundaries check-accessibility-policy check-gtk-lush-policy gtk-lush-adoption-matrix automation-client-self-test check-terminology check-kill-point-gating check-workflow-scripts check-agent-docs check-agent-skills
	@echo "Checking pure-script visual-proof policy shim and CI tool installer..."
	./scripts/check-visual-proof-policy.py --self-test --shim-only
	./scripts/install-ci-tool.sh --self-test

# Pure-script subset of check-policy (zero Cargo builds) for docs-only hooks and CI.
check-policy-docs: check-workflow-scripts check-agent-docs check-agent-skills check-workflow-timeouts check-flatpak-ci-builds check-precommit-scope check-python-hygiene check-terminology check-thresholds check-filesystem-boundary check-accessibility-policy check-automation-docs check-end-user-smoke-workflow check-workflow-boundaries check-gtk-axioms check-gtk-lush-policy gtk-lush-adoption-matrix

# Two-zone Arc safety, SharedPath/SharedStr adoption, and cold generic-Fn ratchet.
.PHONY: check-arc-safety
check-arc-safety:
	@echo "Checking Two-Zone Arc safety and cold generic-Fn ceilings..."
	python3 ./scripts/check-arc-safety.py --self-test
	python3 ./scripts/check-arc-safety.py

# Hexagonal crate boundaries and 1,000-line file-size ratchet.
check-hexagonal-boundaries:
	@echo "Checking hexagonal crate boundaries..."
	python3 ./scripts/check-hexagonal-boundaries.py --self-test
	python3 ./scripts/check-hexagonal-boundaries.py

# Zero-cost domain value types and raw generation/ID boundary discipline.
check-domain-value-types:
	@echo "Checking domain value types..."
	python3 ./scripts/check-domain-value-types.py --self-test
	python3 ./scripts/check-domain-value-types.py

# Typed domain/workflow thiserror contracts (no anyhow or Result<_, String> on production boundaries).
check-error-contracts:
	@echo "Checking typed error contracts..."
	python3 ./scripts/check-error-contracts.py --self-test
	python3 ./scripts/check-error-contracts.py

# Idiomatic Rust state machines and C/C++-ism ceilings (imp.rs sizes, callbacks, flat state bags, resets, sentinels).
check-idiomatic-state:
	@echo "Checking idiomatic state machines and C-ism ceilings..."
	python3 ./scripts/check-idiomatic-state.py --self-test
	python3 ./scripts/check-idiomatic-state.py

# The crash-kill-points feature gates only services::kill_point::reach, so the
# crash smoke's kill-point victim is the ordinary binary plus kill points.
check-kill-point-gating:
	@echo "Checking crash-kill-points gating sites..."
	./scripts/check-kill-point-gating.sh --self-test
	./scripts/check-kill-point-gating.sh

# Workspace folder-set terminology guard.
# Runs in the local gate as well as CI because it scans resources, docs, and
# data/ - including generated AppStream release notes - that no other
# pre-commit audit inspects, so a regression here otherwise surfaces only
# after the offending commit is already on main.
check-terminology:
	@echo "Checking workspace folder terminology..."
	PYTHONDONTWRITEBYTECODE=1 python3 -B ./scripts/check-terminology.py --self-test
	PYTHONDONTWRITEBYTECODE=1 python3 -B ./scripts/check-terminology.py

# Advisory lint discovery; fails if a finding category has no checked-in policy.
lint-advisory:
	@echo "Running advisory lint discovery..."
	./scripts/lint-advisory.py --self-test
	./scripts/lint-advisory.py

# Fetch uploaded SonarQube Cloud quality gate status and unresolved issues.
# This is API-only; CI owns scanner uploads for the Rust project.
sonar-local:
	@./scripts/sonar-local.sh

# Repo pre-commit gate
pre-commit: check-fmt check-clippy check-policy

# The pre-commit hook's gate for a docs-only commit (scripts/precommit-scope.py
# docs-only): `check-fmt` plus zero-compile `check-policy-docs` (no Clippy or
# Cargo test builds). `pre-commit` and `check` keep Clippy and full `check-policy`.
pre-commit-docs: check-fmt check-policy-docs

# The gate for an allowlisted tooling-only diff (`scripts/precommit-scope.py
# tooling-only`): `check-fmt` plus pure-script `check-policy-scripts` (no Clippy,
# Cargo test builds, or widget/smoke runs).
pre-commit-tooling: check-fmt check-policy-scripts

# Lint + format + fast policy check, then write working-tree pre-commit stamp.
check: pre-commit
	@if [ -x ./scripts/precommit-scope.py ]; then ./scripts/precommit-scope.py stamp-write; fi

# Fast local CI-parity gate (lint, default-feature binary, strict rustdoc, bench compile).
# When GATE_TREES_CHANGE is set, records 'make check' cleanly before proceeding.
verify-local-fast:
	@set -eu; \
	if [ -n "$(GATE_TREES_CHANGE)" ]; then \
		./scripts/gate-trees.sh record . --change "$(GATE_TREES_CHANGE)" --gate 'make check' -- $(MAKE) check; \
	else \
		$(MAKE) check; \
	fi
	@echo "Running fast local CI parity checks (bins, rustdoc, bench compile)..."
	cargo check -p lushtext --bins --locked
	RUSTDOCFLAGS="-D rustdoc::broken_intra_doc_links -D rustdoc::private_intra_doc_links -D rustdoc::bare_urls" cargo doc --workspace --no-deps
	cargo bench -p lushtext-model -p lushtext-services -p lushtext-ui --features test-utils --no-run

# Full local CI-parity gate on final code/archive tree.
# With VERIFY_RUN_SMOKES=auto (default), short-circuits to pre-commit-docs when
# SMOKE_PROOF_BASE_REF...HEAD is clean & docs-only (override VERIFY_FORCE_FULL=1),
# otherwise runs check/test plus only the UI smoke lanes needed by the diff.
# With GATE_TREES_CHANGE=<C>, records 'make check', 'make test', and any executed
# smoke lane under its canonical gate string.
verify-local:
	@set -eu; \
	base_ref="$(SMOKE_PROOF_BASE_REF)"; \
	if [ -n "$$base_ref" ]; then \
		git rev-parse --verify --quiet "$$base_ref^{commit}" >/dev/null 2>&1 || { echo "SMOKE_PROOF_BASE_REF '$$base_ref' could not be resolved" >&2; exit 1; }; \
	fi; \
	if [ "$(VERIFY_FORCE_FULL)" != "1" ]; then \
		scope=$$(./scripts/precommit-scope.py verify-scope-worktree "$$base_ref"); \
		case "$$scope" in \
			docs-only) \
				if [ -z "$$(git status --porcelain=v1 --untracked-files=all)" ]; then \
					echo "Docs-only branch relative to $$base_ref; running zero-Cargo verify-local docs gate..."; \
					if [ -n "$(GATE_TREES_CHANGE)" ]; then \
						./scripts/gate-trees.sh record . --change "$(GATE_TREES_CHANGE)" --gate 'make pre-commit-docs' -- $(MAKE) pre-commit-docs; \
					else \
						$(MAKE) pre-commit-docs; \
					fi; \
					exit 0; \
				fi ;; \
			tooling-only) \
				echo "Tooling-only scope relative to $${base_ref:-worktree}; running zero-compile verify-local tooling gate..."; \
				if [ -n "$(GATE_TREES_CHANGE)" ]; then \
					./scripts/gate-trees.sh record . --change "$(GATE_TREES_CHANGE)" --gate 'make pre-commit-tooling' -- $(MAKE) pre-commit-tooling; \
				else \
					$(MAKE) pre-commit-tooling; \
				fi; \
				$(MAKE) check-smoke-proof; \
				exit 0 ;; \
			full) ;; \
			*) echo "unexpected verify-scope output '$$scope'" >&2; exit 1 ;; \
		esac; \
	fi; \
	$(MAKE) verify-local-fast GATE_TREES_CHANGE="$(GATE_TREES_CHANGE)"; \
	echo "Running full local CI parity checks..."; \
	if command -v cargo-deny >/dev/null 2>&1; then \
		cargo deny check advisories bans sources licenses; \
	elif git status --porcelain -- Cargo.toml Cargo.lock deny.toml | grep -q . || \
	     ( [ -n "$$base_ref" ] && git diff --name-only "$$base_ref...HEAD" -- Cargo.toml Cargo.lock deny.toml | grep -q . ); then \
		echo "cargo-deny is required because dependency manifests changed" >&2; \
		exit 1; \
	else \
		echo "cargo-deny not installed; skipping dependency policy (no Cargo/deny manifest diff)"; \
	fi; \
	if [ -n "$(GATE_TREES_CHANGE)" ]; then \
		./scripts/gate-trees.sh record . --change "$(GATE_TREES_CHANGE)" --gate 'make test' -- $(MAKE) test; \
	else \
		$(MAKE) test; \
	fi; \
	$(MAKE) test-prop; \
	$(MAKE) fuzz-corpus-replay; \
	if [ "$(VERIFY_ALL_GTK_LUSH)" = "1" ] || ./scripts/precommit-scope.py gtk-lush-changed-worktree "$$base_ref"; then \
		$(MAKE) gtk-lush-doctests gtk-lush-examples gtk-lush-adoption-lab; \
	fi; \
	if [ "$(VERIFY_ALL_GTK_LUSH)" = "1" ] || ./scripts/precommit-scope.py stock-fixtures-changed-worktree "$$base_ref"; then \
		$(MAKE) gtk-lush-stock-fixtures; \
	fi; \
	if [ "$(VERIFY_ALL_GTK_LUSH)" = "1" ] || ./scripts/precommit-scope.py axioms-changed-worktree "$$base_ref"; then \
		$(MAKE) gtk-axioms GTK_LUSH_AXIOMS_INCLUDE_SLOW=0; \
	fi; \
	base_flag=""; \
	if [ -n "$$base_ref" ]; then \
		base_flag="--base-ref $$base_ref"; \
	fi; \
	run_a11y=0; run_vg=0; \
	case "$(VERIFY_RUN_SMOKES)" in \
		1) run_a11y=1; run_vg=1 ;; \
		0) ;; \
		auto) \
			if python3 ./scripts/accessibility_source_fingerprint.py --query-required $$base_flag >/dev/null; then \
				run_a11y=1; \
			else \
				rc=$$?; [ "$$rc" -eq 1 ] || exit "$$rc"; \
			fi; \
			if ./scripts/check-visual-proof-policy.py --query-required $$base_flag >/dev/null; then \
				run_vg=1; \
			else \
				rc=$$?; [ "$$rc" -eq 1 ] || exit "$$rc"; \
			fi ;; \
		*) echo "invalid VERIFY_RUN_SMOKES='$(VERIFY_RUN_SMOKES)' (expected auto, 1, or 0)" >&2; exit 2 ;; \
	esac; \
	run_lane() { \
		gate="$$1"; shift; \
		if [ -n "$(GATE_TREES_CHANGE)" ]; then \
			./scripts/gate-trees.sh record . --change "$(GATE_TREES_CHANGE)" --gate "$$gate" -- "$$@"; \
		else \
			"$$@"; \
		fi; \
	}; \
	if [ "$$run_a11y" -eq 1 ] && [ "$$run_vg" -eq 1 ]; then \
		$(MAKE) smoke-ui GATE_TREES_CHANGE="$(GATE_TREES_CHANGE)"; \
	elif [ "$$run_vg" -eq 1 ]; then \
		$(MAKE) build-debug composition-hold-build; \
		cargo build -q -p cargo-gtk-proof; \
		run_lane 'make visual-geometry-smoke' $(TEMP_SCOPE) vg -- cargo run -q -p cargo-gtk-proof -- run --artifact-dir "$(SMOKE_ARTIFACT_DIR)/visual-geometry" --scenario-dir scripts/visual-geometry-scenarios --binary "$(CURDIR)/target/debug/lushtext" --composition-hold-binary "$(CURDIR)/target/composition-hold/debug/lushtext" $$base_flag; \
	elif [ "$$run_a11y" -eq 1 ]; then \
		$(MAKE) build-debug smoke-read-faults-build; \
		if [ "$(SMOKE_PARALLEL)" = "1" ]; then \
			p1=""; p2=""; \
			trap 'kill -TERM "$$p1" "$$p2" 2>/dev/null || true' INT TERM; \
			run_lane 'make accessibility-smoke' $(TEMP_SCOPE) accessibility -- ./scripts/run-accessibility-smoke.sh --artifact-dir "$(SMOKE_ARTIFACT_DIR)/accessibility" --read-fault-binary "$(CURDIR)/target/smoke-read-faults/debug/lushtext" & p1=$$!; \
			run_lane 'make visual-smoke' $(TEMP_SCOPE) visual -- ./scripts/run-visual-smoke.sh --artifact-dir "$(SMOKE_ARTIFACT_DIR)/visual" --read-fault-binary "$(CURDIR)/target/smoke-read-faults/debug/lushtext" & p2=$$!; \
			rc=0; \
			wait "$$p1" || { code=$$?; if [ "$$rc" -eq 0 ]; then rc=$$code; fi; }; \
			wait "$$p2" || { code=$$?; if [ "$$rc" -eq 0 ]; then rc=$$code; fi; }; \
			trap - INT TERM; \
			[ "$$rc" -eq 0 ] || exit "$$rc"; \
		else \
			run_lane 'make accessibility-smoke' $(TEMP_SCOPE) accessibility -- ./scripts/run-accessibility-smoke.sh --artifact-dir "$(SMOKE_ARTIFACT_DIR)/accessibility" --read-fault-binary "$(CURDIR)/target/smoke-read-faults/debug/lushtext"; \
			run_lane 'make visual-smoke' $(TEMP_SCOPE) visual -- ./scripts/run-visual-smoke.sh --artifact-dir "$(SMOKE_ARTIFACT_DIR)/visual" --read-fault-binary "$(CURDIR)/target/smoke-read-faults/debug/lushtext"; \
		fi; \
	else \
		echo "No smoke-relevant changes detected; skipping UI smoke lanes."; \
	fi; \
	$(MAKE) check-smoke-proof

# Validate agent-facing rules and skills after guidance changes.
check-agent-docs:
	@echo "Checking agent documentation..."
	./scripts/check-agent-docs.sh

check-agent-skills:
	@echo "Checking maintained agent skills..."
	PYTHONDONTWRITEBYTECODE=1 python3 -B ./scripts/test-agent-topology.py
	PYTHONDONTWRITEBYTECODE=1 python3 -B ./scripts/test-gtk-debug-config.py
	PYTHONDONTWRITEBYTECODE=1 python3 -B ./scripts/test-validate-agent-skills.py
	PYTHONDONTWRITEBYTECODE=1 python3 -B ./scripts/validate-agent-skills.py
	./scripts/agent-topology.py validate

# Validate user/developer automation docs against the exported catalog, D-Bus
# interface, snapshot schema, and readiness blockers.
check-automation-docs:
	@echo "Checking automation documentation..."
	./scripts/check-automation-docs.py --self-test

# Install repo-managed Git hooks
install-git-hooks:
	@echo "Configuring core.hooksPath to use .githooks..."
	git config core.hooksPath .githooks
	chmod +x .githooks/pre-commit .githooks/pre-push
	@echo "Git hooks installed."

# Prepare local development tooling, including Flatpak runtime dependencies and
# helper tools used by live GTK debugging sessions.
dev-tools: flatpak-deps
	@echo "Installing local development helper tools..."
	./scripts/setup-dev-tools.sh

# Clean all build artifacts
clean:
	@echo "Cleaning build artifacts..."
	cargo clean

# Meson build (installed layout)
meson-build:
	@echo "Building with Meson..."
	meson setup _build -Dprofile=release
	meson compile -C _build

# Run Meson-registered desktop/AppStream metadata tests against the current build.
meson-test:
	@command -v desktop-file-validate >/dev/null || { echo "desktop-file-validate is required for meson-test."; exit 1; }
	@command -v appstreamcli >/dev/null || { echo "appstreamcli is required for meson-test."; exit 1; }
	meson setup _build --reconfigure -Dprofile=release
	meson compile -C _build
	@tests="$$(meson test -C _build --list)"; \
	for expected in lushtext:validate-desktop-file lushtext:validate-metainfo; do \
		printf '%s\n' "$$tests" | grep -Fx "$$expected" >/dev/null || { echo "Missing required Meson test: $$expected"; exit 1; }; \
	done
	@echo "Running Meson packaging metadata tests..."
	meson test -C _build --print-errorlogs

# Install the manifest's runtime, SDK, and SDK extensions into the user Flatpak installation.
flatpak-deps:
	@echo "Ensuring Flathub remote is available for user Flatpak builds..."
	flatpak remote-add --if-not-exists --user $(FLATPAK_REMOTE) $(FLATPAK_REMOTE_URL)
	@echo "Installing Flatpak runtime dependencies from $(FLATPAK_REMOTE)..."
	./scripts/build-cache.sh checkout >/dev/null
	flatpak-builder $(FLATPAK_BUILDER_FLAGS) $(FLATPAK_BUILDER_DEPS_FLAGS) --install-deps-only $(FLATPAK_BUILD_DIR) $(FLATPAK_MANIFEST)

# Flatpak build (sets up missing runtime/SDK deps from Flathub)
flatpak: flatpak-deps
	@echo "Building Flatpak..."
	./scripts/build-cache.sh checkout >/dev/null
	$(FLATPAK_STAGE_SOURCE)
	flatpak-builder $(FLATPAK_BUILDER_FLAGS) $(FLATPAK_BUILD_DIR) $(FLATPAK_STAGED_MANIFEST)

# Flatpak build and install into the user installation.
#
# The installed ref's origin remote (lushtext-origin) takes the export
# repository's file:// URL. Exporting into a checkout's own build cache (what
# `flatpak-builder --install` does) leaves that remote dangling once the
# checkout or worktree is deleted, and GNOME Software then reports "server has
# no summary file" on every refresh. So every checkout exports to ONE shared
# repository outside every checkout and cache, computed only by
# `flatpak-install-origin.sh path` ($XDG_DATA_HOME, not ~/.cache, which
# clear-lushtext-xdg, build-cache prunes and routine cache cleaning delete).
# flatpak-builder only exports (no --install); the script then, under a lock
# beside the repository, repoints and re-enables lushtext-origin, installs,
# prunes, and fails unless the deployed commit is the one the origin serves.
# A failed build touches no remote.
flatpak-install: flatpak-deps
	@echo "Building and installing Flatpak..."
	./scripts/build-cache.sh checkout >/dev/null
	$(FLATPAK_STAGE_SOURCE)
	repo="$$(./scripts/flatpak-install-origin.sh path)" && \
	./scripts/flatpak-install-origin.sh install "$$repo" "dev.cominotti.lushtext/$$(flatpak --default-arch)/master" -- \
		flatpak-builder $(FLATPAK_BUILDER_FLAGS) --repo="$$repo" $(FLATPAK_BUILD_DIR) $(FLATPAK_STAGED_MANIFEST)

# Verify the installed Flatpak export is the active production desktop identity
verify-flatpak-identity:
	@echo "Verifying Flatpak desktop identity..."
	./scripts/verify-flatpak-identity.sh

# Unit-style shell checks for the Flatpak identity verifier
test-flatpak-identity-verifier:
	@echo "Testing Flatpak identity verifier..."
	$(TEMP_SCOPE) flatpak-identity-verifier -- ./scripts/test-flatpak-identity-verifier.sh

# The git-visible source staging of flatpak and flatpak-install: shellcheck
# plus a fixture self-test (dirty edits, deletions, symlinks, modes, ignored
# and unreadable directories, and the refusals that protect directories the
# script does not own)
check-flatpak-source-tree:
	@echo "Checking the Flatpak source staging..."
	@if command -v shellcheck >/dev/null 2>&1; then \
		shellcheck -x scripts/flatpak-source-tree.sh; \
	else \
		echo "shellcheck not installed; skipping the lint half"; \
	fi
	$(TEMP_SCOPE) flatpak-source-tree -- ./scripts/flatpak-source-tree.sh --self-test

# The install-origin guard of flatpak-install, against real flatpak in a
# private FLATPAK_USER_DIR (prints SKIP: without flatpak, ostree or flock)
test-flatpak-install-origin:
	@echo "Testing the Flatpak install-origin guard..."
	$(TEMP_SCOPE) flatpak-install-origin -- ./scripts/test-flatpak-install-origin.sh

# Unit-style shell checks for development desktop-entry staging
test-dev-desktop-staging:
	@echo "Testing development desktop-entry staging..."
	./scripts/test-dev-desktop-staging.sh

# Refresh Cargo.lock under a 7-day publish-age cooldown, staying at the MSRV.
# Cargo 1.100's `registry.global-min-publish-age` is passed as environment
# only: cargo 1.98 (the pin) warns on the unknown key in .cargo/config.toml on
# every command. `resolver = "2"` is not MSRV-aware, so the fallback is asked
# for explicitly, and the 1.98 check proves the result. See build.md,
# "Dependency cooldown", for exceptions and the duplicate-skip policy.
UPDATE_DEPS_COOLDOWN_TOOLCHAIN ?= 1.100.0
UPDATE_DEPS_COOLDOWN_AGE ?= 7 days
update-deps-cooldown:
	@cargo +$(UPDATE_DEPS_COOLDOWN_TOOLCHAIN) --version >/dev/null 2>&1 || { \
		echo "update-deps-cooldown: needs the Rust $(UPDATE_DEPS_COOLDOWN_TOOLCHAIN) toolchain (registry.global-min-publish-age is stable from cargo 1.100); install it with: rustup toolchain install $(UPDATE_DEPS_COOLDOWN_TOOLCHAIN) --profile minimal" >&2; \
		exit 1; }
	@echo "1/5 cargo update under a $(UPDATE_DEPS_COOLDOWN_AGE) publish-age cooldown, MSRV fallback"
	CARGO_REGISTRY_GLOBAL_MIN_PUBLISH_AGE="$(UPDATE_DEPS_COOLDOWN_AGE)" \
		CARGO_RESOLVER_INCOMPATIBLE_RUST_VERSIONS=fallback \
		cargo +$(UPDATE_DEPS_COOLDOWN_TOOLCHAIN) update
	@echo "2/5 cargo hakari generate"
	cargo hakari generate
	@echo "3/5 make cargo-sources"
	$(MAKE) cargo-sources
	@echo "4/5 the refreshed graph builds on the pinned toolchain"
	cargo +1.98.0 check --workspace --all-targets --all-features --locked
	@echo "5/5 the whole dependency policy"
	cargo deny check advisories bans sources licenses

# Regenerate cargo-sources.json (requires flatpak-cargo-generator)
cargo-sources: Cargo.lock
	@echo "Generating cargo-sources.json..."
	flatpak-cargo-generator Cargo.lock -o build-aux/cargo-sources.json

# Generate a Flathub-facing manifest from an immutable Git release source.
# Usage: make flathub-manifest VERSION=v0.2.0 [FLATHUB_MANIFEST_COMMIT=<sha>]
flathub-manifest:
ifndef VERSION
	$(error VERSION is required. Usage: make flathub-manifest VERSION=v0.2.0)
endif
	@echo "Generating Flathub manifest for $(VERSION)..."
	./scripts/generate-flathub-manifest.sh "$(VERSION)" "$(FLATHUB_MANIFEST_COMMIT)" "$(FLATHUB_MANIFEST_OUT_DIR)"

# Verify the generated Flathub-facing manifest preserves the local packaging contract.
verify-flathub-manifest:
	@echo "Verifying Flathub manifest..."
	./scripts/verify-flathub-manifest.sh "$(FLATHUB_MANIFEST_OUT_DIR)/dev.cominotti.lushtext.json"

# Verify cominotti.dev is ready for Flathub app-id verification.
# Pass FLATHUB_VERIFICATION_TOKEN=<token> after Flathub gives you a token.
verify-flathub-domain:
	@echo "Verifying Flathub domain ownership endpoint..."
	./scripts/verify-flathub-domain.sh "$(FLATHUB_VERIFICATION_TOKEN)"

# Build signed Cominotti-owned Flatpak repository artifacts.
# Usage: make cominotti-flatpak-repo VERSION=v0.2.0 COMINOTTI_FLATPAK_PUBLIC_KEY=public.gpg COMINOTTI_FLATPAK_GPG_KEY=<key-id>
cominotti-flatpak-repo:
ifndef VERSION
	$(error VERSION is required. Usage: make cominotti-flatpak-repo VERSION=v0.2.0)
endif
	@echo "Generating Cominotti Flatpak repository artifacts for $(VERSION)..."
	./scripts/generate-cominotti-flatpak-repo.sh "$(VERSION)" "$(COMINOTTI_FLATPAK_COMMIT)" "$(COMINOTTI_FLATPAK_OUT_DIR)"

# Verify generated Cominotti Flatpak repository metadata and, when present, app refs.
verify-cominotti-flatpak-repo:
	@echo "Verifying Cominotti Flatpak repository artifacts..."
	./scripts/verify-cominotti-flatpak-repo.sh "$(COMINOTTI_FLATPAK_OUT_DIR)"

# Verify generated Cominotti Flatpak artifacts fit Cloudflare Pages static asset limits.
verify-cominotti-pages-limits:
	@echo "Verifying Cominotti Flatpak Cloudflare Pages limits..."
	./scripts/verify-cominotti-pages-limits.sh "$(COMINOTTI_FLATPAK_OUT_DIR)/flatpak"

# Strict local smoke check for generated repository output.
cominotti-flatpak-smoke:
	@echo "Smoke-testing Cominotti Flatpak repository artifacts..."
	COMINOTTI_FLATPAK_VERIFY_INSTALL=1 ./scripts/verify-cominotti-flatpak-repo.sh "$(COMINOTTI_FLATPAK_OUT_DIR)"

# Unit-style shell checks for Cominotti Flatpak repository metadata generation.
test-cominotti-flatpak-repo:
	@echo "Testing Cominotti Flatpak repository tooling..."
	./scripts/test-cominotti-flatpak-repo.sh

# Unit-style shell checks for release helper behavior.
test-release-helper:
	@echo "Testing release helper..."
	./scripts/test-release.sh

# Unit-style shell checks for Flathub manifest generation.
test-flathub-manifest:
	@echo "Testing Flathub manifest generation..."
	./scripts/test-flathub-manifest.sh

# Release: prepare metadata, validate, commit, create a signed tag, and push.
# Usage: make release VERSION=v0.2.0 RELEASE_NOTES_FILE=release-notes.md [YES=1] [DRY_RUN=1]
release:
ifeq ($(filter command line,$(origin VERSION)),)
	$(error VERSION is required. Usage: make release VERSION=v0.2.0 RELEASE_NOTES_FILE=release-notes.md)
endif
	@./scripts/release.sh tag "$(VERSION)" "$(YES)" "$(DRY_RUN)"

# Release bump: compute next version and run the release flow.
# Usage: make release-bump TYPE=minor [PRERELEASE=alpha] [PROMOTE=1] [YES=1] [DRY_RUN=1]
release-bump:
ifndef TYPE
	$(error TYPE is required (major, minor, or patch). Usage: make release-bump TYPE=minor)
endif
	@./scripts/release.sh bump "$(TYPE)" "$(PRERELEASE)" "$(PROMOTE)" "$(YES)" "$(DRY_RUN)"

# Build the Snap (LXD backend). GATED: needs the GNOME 50 platform snap to
# satisfy the GTK 4.22 floor; expected to fail against core24 (GTK 4.14) today.
snap:
	@echo "Building Snap (LXD backend)..."
	snapcraft pack --use-lxd

# Local confined smoke test of the built Snap. Skips cleanly when snapcraft or
# the GNOME 50 platform snap is unavailable.
snap-smoke:
	@echo "Running Snap confined smoke test..."
	./scripts/run-snap-smoke.sh

# Verify the Snap's confinement, plug connections, and common-id linkage.
# Pass a built artifact (make verify-snap-identity ARGS=./lushtext_*.snap) or run
# with no args against the installed snap.
verify-snap-identity:
	@echo "Verifying Snap identity and permissions..."
	./scripts/verify-snap-identity.sh $(ARGS)

# Check external Snap Store and platform readiness without registering,
# publishing, or mutating store state.
snap-store-readiness:
	@echo "Checking Snap Store and platform readiness..."
	./scripts/check-snap-store-readiness.sh

# Show available targets
help:
	@echo "LushText Build System"
	@echo ""
	@echo "Usage: make [target]"
	@echo ""
	@echo "Build targets:"
	@echo "  build        Release build (optimized)"
	@echo "  build-debug  Debug build"
	@echo "  build-fast   Opt-in fast local dev build via nightly Cranelift (isolated cache dir)"
	@echo "  run          Debug build and force a fresh dev run with GNOME desktop staging"
	@echo "  run-format-upgrade-newer-manual-test Launch with isolated future-version app data"
	@echo "  run-format-upgrade-older-manual-test Launch with isolated upgradeable old-version app data"
	@echo "  run-command-palette-notes-manual-test Launch with isolated Notes palette fixtures"
	@echo "  refresh-dock-icon Regenerate app icon assets + force a fresh dock icon reload in GNOME Shell"
	@echo "  clear-lushtext-xdg Remove LushText-owned XDG data/config/cache/state and reset app settings"
	@echo ""
	@echo "Test targets:"
	@echo "  test         All tests (unit + integration + widget)"
	@echo "  test-unit    Unit tests only (fast)"
	@echo "  test-pkg     Scoped unit tests for PKG (default: lushtext-ui) and optional FILTER"
	@echo "  test-fast    Opt-in fast Cranelift unit tests for PKG and optional FILTER"
	@echo "  test-int     Integration tests only"
	@echo "  test-prop    Bounded property tests for pure deterministic logic"
	@echo "  test-prop-deep Deeper property run with PROPTEST_DEEP_CASES"
	@echo "  test-widget  Widget tests under the private headless runner"
	@echo "  test-widget-headless Widget tests with the CI headless setup"
	@echo "  test-widget-shard WIDGET_SHARD=<shard> One CI widget shard"
	@echo "  test-workspace-row-states Focused workspace file-row state widget tests"
	@echo "  automation-smoke Real-process D-Bus automation smoke under headless Mutter"
	@echo "  builder-diagnostics-smoke GtkBuilder diagnostics under debug-enabled GTK"
	@echo "  command-palette-notes-smoke Focused Notes palette smoke with all note kinds"
	@echo "  check-end-user-smoke-workflow Verify scheduled/manual smoke matrix lanes"
	@echo "  check-workflow-timeouts Enforce the 30-minute GitHub Actions job budget"
	@echo "  check-flatpak-ci-builds Keep every CI Flatpak build on the shared composite action"
	@echo "  check-explicit-simd Enforce the explicit-SIMD policy (allowlist, no CPU flags, memchr std)"
	@echo "  check-workflow-boundaries Enforce workflow policy purity, mutation reach, and matrix roles"
	@echo "  check-signal-connections Keep string-named signal connects/emits on ui/signal_connect.rs (return type checked at connect time)"
	@echo "  check-accessibility-policy Enforce accessibility helper, matrix, and current-tree guardrails"
	@echo "  check-visual-proof-policy Require visual geometry proof for local visual-sensitive changes"
	@echo "  check-gtk-lush-policy Verify GTK Lush family scaffolding and dependency direction"
	@echo "  check-gtk-lush-adoption Run adoption lab, stock fixture, and matrix checks"
	@echo "  gtk-lush-adoption-lab Build/test the maintained GTK Lush adoption lab"
	@echo "  gtk-lush-stock-fixtures Check stock one-crate GTK Lush adoption fixtures"
	@echo "  gtk-lush-adoption-matrix Validate GTK Lush adoption matrix and evidence"
	@echo "  gtk-lush-doctests Run GTK Lush family doctests"
	@echo "  gtk-lush-examples Compile GTK Lush standalone examples"
	@echo "  gtk-lush-msrv Check GTK Lush family crates with GTK_LUSH_MSRV"
	@echo "  gtk-lush-api-advisory Run advisory semver/public-API checks"
	@echo "  gtk-axioms       Run every GTK axiom probe and sample --check headless"
	@echo "  gtk-axiom-sample Open one axiom sample: AXIOM=<id> [CHECK=1]"
	@echo "  gtk-axioms-runtimes LOCAL ONLY: sample checks inside installed GNOME SDKs (GTK_AXIOMS_ONLY=A28,A79 for a subset)"
	@echo "  check-gtk-axioms Keep the axiom ledger, catalogue, probes, and samples in agreement"
	@echo "  automation-client-self-test Validate the reusable D-Bus automation CLI helper"
	@echo "  check-agent-helpers Self-test scripts/with-memory-cap.sh, heavy.sh, measure.sh and wait-for.sh (memory caps, slice placement, shared-machine lock protocol), and the change-flow helpers (impl-slots.sh, gate-trees.sh, quiet-gate.py, check-fast-lane.py)"
	@echo "  check-workflow-scripts Check the versioned .claude/workflows/*.js scripts (syntax, phases, no personal data, no copied rule text, cited sections exist)"
	@echo "  visual-smoke Real-session screenshot smoke under headless Mutter"
	@echo "  visual-geometry-smoke Rust same-session visual invariant proof"
	@echo "  editor-glyph-live-smoke Live typing smoke for active-line editor glyph clipping"
	@echo "  portal-sandbox-smoke Confined runtime smoke for available Flatpak/Snap paths"
	@echo "  accessibility-smoke AT-SPI-enabled accessibility smoke"
	@echo "  performance-smoke Lightweight Criterion performance smoke"
	@echo "  end-user-smoke Run all host-supported end-user smoke lanes"
	@echo "  responsiveness-build Build the responsiveness-probes measurement binary (target/responsiveness)"
	@echo "  responsiveness-smoke Long-line responsiveness lane, RESPONSIVENESS_TIER=quick|full (not in end-user-smoke)"
	@echo "  check-responsiveness-lane Self-test the long-line fixture generator and lane driver"
	@echo "  (Smoke lanes preserve artifacts and are scheduled/manual/release checks, not default PR gates)"
	@echo ""
	@echo "Fuzz targets (explicit lanes):"
	@echo "  fuzz-corpus-replay Replay committed fuzz corpus seeds on stable Rust"
	@echo "  fuzz-list    List configured cargo-fuzz targets"
	@echo "  fuzz-smoke   Bounded cargo-fuzz smoke against temporary corpus copies"
	@echo "  fuzz-operation-smoke Bounded structured operation fuzz smoke"
	@echo ""
	@echo "Formal verification (explicit lane):"
	@echo "  kani         Run every Kani proof harness with the pinned Kani version"
	@echo "  proof-strength Kani harnesses as a mutation oracle beside the tests arm (PROOF_STRENGTH_MODULE/TIER/SHARD/ARM)"
	@echo "  proof-strength-list List the proof-strength mutant population without verifying"
	@echo "  formal-evaluation LOCAL ONLY: rerun the Quint vs TLA+ evaluation (FORMAL_EVAL_TARGET=install|versions|t1|t2|t3|all|report-data)"
	@echo "                    or the Verus evaluation (FORMAL_EVAL_TARGET=verus-install|verus-versions|verus-v1|verus-v2|verus-v3|verus-drift|verus-classify|verus-all)"
	@echo ""
	@echo "Mutation targets:"
	@echo "  mutants-smoke Small cargo-mutants smoke run"
	@echo "  mutants-diff Changed-code mutation against origin/main"
	@echo "  mutants-full Configured deterministic mutation scope"
	@echo "  mutants-list List configured mutants without running tests"
	@echo "  build-cache-prune Remove build-cache directories of missing checkouts and temporary flatpak-builder/build trees"
	@echo "  build-cache-status Show disk usage breakdown under the build cache root"
	@echo "  check-build-cache-helpers Self-test the build-cache, mutation-slot, address-space and pre-commit-scope helpers"
	@echo "  check-rustc-frontend-threads Self-test heavy.sh's parallel front-end rustc-wrapper and its next-wrapper resolver"
	@echo "  check-precommit-scope No Rust build input is on the docs-only commit allowlist"
	@echo "  pre-commit   Repo pre-commit gate (fmt + all-feature clippy + policy audits)"
	@echo "  pre-commit-docs The hook's docs-only gate (fmt + policy audits, no Clippy)"
	@echo "  check-policy Fast policy audits, including filesystem and Blueprint checks"
	@echo "  check-session-hygiene Only the session helper starts headless sessions"
	@echo "  check-gtk-lush-policy Verify GTK Lush family scaffolding and dependency direction"
	@echo "  check-gtk-lush-adoption Run adoption lab, stock fixture, and matrix checks"
	@echo "  gtk-lush-adoption-lab Build/test the maintained GTK Lush adoption lab"
	@echo "  gtk-lush-stock-fixtures Check stock one-crate GTK Lush adoption fixtures"
	@echo "  gtk-lush-adoption-matrix Validate GTK Lush adoption matrix and evidence"
	@echo "  blueprint-generate Regenerate GtkBuilder .ui files from Blueprint sources"
	@echo "  check-blueprint Validate Blueprint drift and UI template contract"
	@echo "  check-flatpak-permissions Verify Flatpak keeps intentional full filesystem access"
	@echo "  lint-blueprint Advisory grouped Blueprint lint triage"
	@echo "  lint-advisory Grouped advisory Rust lint discovery"
	@echo "  sonar-local Fail on SonarQube Cloud quality gate or unresolved issues"
	@echo "  install-git-hooks Configure this repo to use .githooks/"
	@echo ""
	@echo "Benchmark targets:"
	@echo "  bench            Run Criterion benchmarks"
	@echo "  bench-report     Run + generate markdown report (short)"
	@echo "  bench-report-full Run + generate markdown report (full)"
	@echo "  bench-baseline   Save current results as baseline"
	@echo "  bench-compare    Compare existing cases against baseline; admit new cases"
	@echo ""
	@echo "Packaging targets:"
	@echo "  meson-build     Meson release build (installed layout)"
	@echo "  meson-test      Build with Meson and run registered packaging metadata tests"
	@echo "  flatpak-deps    Install Flatpak runtime/SDK deps into the user installation"
	@echo "  flatpak         Build Flatpak (sets up missing runtime/SDK deps)"
	@echo "  flatpak-install Build and install Flatpak into the user installation"
	@echo "  verify-flatpak-identity Verify Flatpak desktop identity and MIME registration"
	@echo "  test-flatpak-identity-verifier Test the Flatpak identity verifier"
	@echo "  test-flatpak-install-origin Test the Flatpak install-origin guard (private installation)"
	@echo "  test-dev-desktop-staging Test dev-run desktop staging behavior"
	@echo "  cargo-sources   Regenerate cargo-sources.json"
	@echo "  update-deps-cooldown  Refresh Cargo.lock under a 7-day publish-age cooldown at the MSRV, then hakari, cargo-sources, a 1.98 check and cargo deny"
	@echo "  flathub-manifest Generate a Flathub-facing manifest for VERSION=vX.Y.Z"
	@echo "  verify-flathub-manifest Verify generated Flathub manifest invariants"
	@echo "  verify-flathub-domain Verify cominotti.dev Flathub verification endpoint"
	@echo "  cominotti-flatpak-repo Generate signed Cominotti Flatpak repo artifacts"
	@echo "  verify-cominotti-flatpak-repo Verify Cominotti Flatpak repo artifacts"
	@echo "  verify-cominotti-pages-limits Verify Cloudflare Pages size/count limits"
	@echo "  cominotti-flatpak-smoke Require installable app refs in generated Cominotti repo"
	@echo "  test-cominotti-flatpak-repo Test Cominotti Flatpak repo tooling"
	@echo "  test-release-helper Test release versioning and metadata helper"
	@echo "  test-flathub-manifest Test Flathub manifest generation"
	@echo "  release         Prepare, validate, commit, signed-tag, and push VERSION=vX.Y.Z"
	@echo "  release-bump    Compute next version from TYPE=major|minor|patch, then release"
	@echo "  snap            Build the Snap (LXD); gated on the GNOME 50 platform snap"
	@echo "  snap-smoke      Confined smoke test of the built Snap (skips if unavailable)"
	@echo "  verify-snap-identity Verify Snap confinement, plugs, and common-id"
	@echo "  snap-store-readiness Check Snap Store/platform gates without mutating them"
	@echo ""
	@echo "Other targets:"
	@echo "  check-fmt    rustfmt --check"
	@echo "  check-clippy clippy -D warnings"
	@echo "  clippy-pkg   Scoped clippy on PKG (default: lushtext-ui)"
	@echo "  check-pkg    check-fmt + clippy-pkg fast daily check loop"
	@echo "  gtk-lush-doctests Run GTK Lush family doctests"
	@echo "  gtk-lush-examples Compile GTK Lush standalone examples"
	@echo "  gtk-lush-msrv Check GTK Lush family crates with GTK_LUSH_MSRV"
	@echo "  gtk-lush-api-advisory Run advisory semver/public-API checks"
	@echo "  check        Clippy + format check"
	@echo "  dev-tools    Flatpak deps + GTK debug input/screenshot helpers"
	@echo "  clean        Remove build artifacts"
	@echo "  help         Show this help message"
	@echo ""
	@echo "Optional build accelerators (auto-detected):"
	@echo "  cargo-nextest    : parallel test execution"
	@echo "  cargo-hakari     : unified dependency features"
	@echo ""
	@echo "Release variables:"
	@echo "  VERSION                 Explicit release version, e.g. v0.2.0"
	@echo "  TYPE                    Bump type for release-bump: major, minor, or patch"
	@echo "  PRERELEASE              Pre-release label: alpha, beta, or rc"
	@echo "  PROMOTE                 Set to 1 to promote a prerelease stream to stable"
	@echo "  RELEASE_NOTES_FILE      Required for real releases; inserted into AppStream"
	@echo "  YES                     Set to 1 to skip release confirmation"
	@echo "  DRY_RUN                 Set to 1 to preview without mutating the repo"
	@echo "  FLATHUB_VERIFICATION_TOKEN Token from Flathub Developer Portal"
	@echo "  COMINOTTI_FLATPAK_PUBLIC_KEY Public GPG key file for Cominotti Flatpak metadata"
	@echo "  COMINOTTI_FLATPAK_GPG_KEY GPG signing key ID for Cominotti Flatpak publication"
	@echo "  COMINOTTI_FLATPAK_PAGES_MAX_FILE_BYTES Cloudflare Pages per-asset byte limit"
	@echo "  SONAR_TOKEN             Optional token for private SonarQube Cloud access"
	@echo "  SONAR_HOST_URL          Sonar host URL (default: https://sonarcloud.io)"
	@echo "  SONAR_PROJECT_KEY       Sonar project key (default: cominotti_lushtext)"
	@echo "  SONAR_BRANCH            Branch for quality gate/issues (default: current git branch)"
	@echo "  SONAR_PAGE_SIZE         Sonar issues page size (default: 500)"
	@echo "  SONAR_EXPECTED_REVISION Optional commit SHA sonar-local waits to see analyzed"
	@echo "  SONAR_WAIT_SECONDS      Seconds to wait for expected Sonar revision (default: 0)"
	@echo "  SONAR_POLL_INTERVAL     Seconds between Sonar revision polls (default: 5)"
	@echo "  COMINOTTI_FLATPAK_PAGES_MAX_FILES Cloudflare Pages file-count limit"
