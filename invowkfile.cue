import "list"

invowk_version: ">=0.20.0"
default_shell:  "/bin/bash"

_plat_linux: [{name: "linux"}]

_watch_rust: {
	patterns: ["crates/**/*.rs", "crates/**/Cargo.toml", "Cargo.toml", "Cargo.lock"]
	ignore: ["target/**", "build/**"]
	debounce: "500ms"
}

_watch_blueprint: {
	patterns: ["resources/ui/**/*.blp"]
	ignore: ["target/**", "build/**"]
	debounce: "500ms"
}

_env_allow_base: [
	// System / shell / XDG / display / D-Bus / toolchain
	"PATH", "HOME", "USER", "LOGNAME", "SHELL", "TERM", "COLORTERM", "LANG",
	"LC_ALL", "LC_CTYPE", "LC_MESSAGES", "TZ", "TMPDIR",
	"XDG_CACHE_HOME", "XDG_CONFIG_HOME", "XDG_DATA_HOME", "XDG_STATE_HOME",
	"XDG_RUNTIME_DIR", "XDG_DATA_DIRS",
	"DISPLAY", "WAYLAND_DISPLAY", "DBUS_SESSION_BUS_ADDRESS", "NO_AT_BRIDGE",
	"GTK_A11Y", "G_MESSAGES_DEBUG", "GSK_RENDERER", "GDK_BACKEND",
	"LIBGL_ALWAYS_SOFTWARE", "XCURSOR_PATH",
	"CARGO", "CARGO_HOME", "RUSTUP_HOME", "RUSTC", "RUSTC_WRAPPER", "RUSTFLAGS",
	"RUSTDOCFLAGS", "CARGO_TARGET_DIR", "CARGO_BUILD_JOBS", "CARGO_BUILD_BUILD_DIR",
	"CARGO_BUILD_RUSTC_WRAPPER", "CARGO_INCREMENTAL", "CARGO_TERM_COLOR",
	"CARGO_PROFILE_DEV_DEBUG", "CARGO_FUZZ",
	"PKG_CONFIG_PATH", "LD_LIBRARY_PATH", "CC", "CXX", "CFLAGS", "BLUEPRINT_COMPILER",
	// CI / GitHub / git environment
	"CI", "GITHUB_ACTIONS", "GITHUB_WORKSPACE", "GITHUB_STEP_SUMMARY",
	"GITHUB_ENV", "GITHUB_PATH", "GITHUB_EVENT_NAME", "GITHUB_RUN_ID",
	"GIT_DIR", "GIT_WORK_TREE", "GIT_INDEX_FILE", "GIT_COMMON_DIR",
	"GIT_OBJECT_DIRECTORY", "GIT_PREFIX", "GIT_CONFIG_GLOBAL", "GIT_CONFIG_NOSYSTEM",
	// LushText workflow / verification / heavy / packaging / smoke / Sonar vars (excluding credentials & signing keys)
	"LUSHTEXT_BUILD_CACHE", "LUSHTEXT_PRECOMMIT", "LUSHTEXT_REQUIRE_PYTHON_TOOLS",
	"LUSHTEXT_ALLOW_NON_HEAVY", "LUSHTEXT_HEAVY_ENVELOPE", "LUSHTEXT_HEAVY_HELD",
	"LUSHTEXT_HEAVY_SLICE", "LUSHTEXT_HEAVY_MEMORY_MAX",
	"LUSHTEXT_AGENT_LOCK_HELD", "LUSHTEXT_AGENT_LOCK_DIR",
	"LUSHTEXT_ADMISSION_NOWAIT", "LUSHTEXT_ADMISSION_ONCE",
	"LUSHTEXT_ADMISSION_TICKET", "LUSHTEXT_ADMISSION_LOCK",
	"LUSHTEXT_MEMORY_CAP_KIB", "LUSHTEXT_MEMORY_RESERVE", "LUSHTEXT_ENVELOPE_REPORT",
	"LUSHTEXT_REFERENCE_CPUS", "LUSHTEXT_MEASURE_CPUS", "LUSHTEXT_MEASURE_CPUS_SOURCE",
	"LUSHTEXT_RUSTC_FRONTEND_THREADS", "LUSHTEXT_RUSTC_FRONTEND_ROOT",
	"LUSHTEXT_NEXT_RUSTC_WRAPPER",
	"LUSHTEXT_TEST_ADDRESS_SPACE", "LUSHTEXT_BUILDER_DIAGNOSTICS_PROVIDER",
	"LUSHTEXT_BUILDER_DIAGNOSTICS_REQUIRED", "LUSHTEXT_SKIP_PRECOMMIT_STAMP",
	"LUSHTEXT_HANDOFF_DIR", "LUSHTEXT_TEST_ISOLATION", "LUSHTEXT_RELEASE_REPO_ROOT",
	"LUSHTEXT_WIDGET_HEADLESS_MONITOR", "LUSHTEXT_WIDGET_HEADLESS_RUNNER",
	"LUSHTEXT_FLATPAK_SOURCE_URL", "LUSHTEXT_FLATHUB_SOURCE_URL",
	"LUSHTEXT_TOOLING_PINS", "LUSHTEXT_TOOL_ARCHIVE_FILE", "LUSHTEXT_TOOL_FORCE",
	"LUSHTEXT_CLEAR_APP_ID", "LUSHTEXT_CLEAR_ALLOW_RUNNING",
	"LUSHTEXT_CLEAR_ASSUME_YES", "LUSHTEXT_CLEAR_DRY_RUN",
	"LUSHTEXT_CLEAR_INCLUDE_FLATPAK", "LUSHTEXT_CLEAR_RESET_GSETTINGS",
	"SMOKE_ARTIFACT_DIR", "SMOKE_PROOF_BASE_REF", "SMOKE_PARALLEL",
	"SMOKE_TARGET_DIR", "SMOKE_PROFILE_DEBUG",
	"GATE_TREES_CHANGE", "VERIFY_RUN_SMOKES", "VERIFY_FORCE_FULL", "VERIFY_ALL_GTK_LUSH",
	"WIDGET_PARALLEL", "WIDGET_PARALLEL_JOBS", "WIDGET_BUILD_JOBS",
	"WIDGET_SHARD", "WIDGET_MEASURE", "WIDGET_BUILD_MEMORY_MAX", "WIDGET_SHARD_MEMORY_MAX",
	"KANI_SHARD", "KANI_TARGET_DIR", "KANI_MEASURE", "KANI_MEMORY_MAX", "KANI_BUILD_JOBS",
	"GTK_LUSH_MSRV", "GTK_LUSH_PUBLIC_API_TOOLCHAIN", "GTK_LUSH_PUBLIC_API_OUT_DIR",
	"GTK_LUSH_AXIOMS_INCLUDE_SLOW", "GTK_AXIOMS_ONLY", "GTK_AXIOMS_RUNTIMES", "AXIOM",
	"CHECK", "PKG", "FILTER", "CRANELIFT_TOOLCHAIN", "PROPTEST_DEEP_CASES",
	"PROOF_STRENGTH_MODULE", "PROOF_STRENGTH_MEMORY_MAX", "PROOF_STRENGTH_TIER",
	"PROOF_STRENGTH_SHARD", "PROOF_STRENGTH_ARM",
	"PROOF_STRENGTH_ALLOW_UNSHARDED_LOCAL", "PROOF_STRENGTH_KANI_BUILD_JOBS",
	"PROOF_STRENGTH_MEMORY_LIMIT_GIB", "PROOF_STRENGTH_MIN_AVAILABLE_GIB",
	"PROOF_STRENGTH_TESTS_BUILD_JOBS", "PROOF_STRENGTH_TESTS_THREADS", "PROOF_STRENGTH_WORKTREE",
	"FORMAL_EVAL_TARGET", "FORMAL_EVAL_TIMEOUT", "FORMAL_EVAL_MEM_MB",
	"FORMAL_EVAL_DIR", "FORMAL_EVAL_T2_DEPTHS", "FORMAL_EVAL_WORKERS",
	"FORMAL_EVAL_HEAVY_MEM", "FORMAL_EVAL_OBLIGATION", "VERUS_RELEASE", "VERUS_DRIFT_REV",
	"FORMAT_UPGRADE_TEST_HOME", "FORMAT_UPGRADE_TEST_VERSION",
	"COMMAND_PALETTE_NOTES_MANUAL_HOME", "COMMAND_PALETTE_NOTES_QUERY",
	"PERFORMANCE_SMOKE_GROUP", "RESPONSIVENESS_BUILD_JOBS",
	"RESPONSIVENESS_TIER", "RESPONSIVENESS_CASES",
	"BENCH_REPORT_OUT_DIR",
	"MUTANTS_LOCAL_JOBS", "MUTANTS_LOCAL_TEST_THREADS", "MUTANTS_LOCAL_BUILD_JOBS",
	"MUTANTS_MEMORY_MAX", "MUTANTS_PROFILE_DEBUG",
	"FLATPAK_REMOTE", "FLATPAK_REMOTE_URL", "FLATPAK_STATE_DIR",
	"FLATPAK_BUILD_DIR", "FLATPAK_SOURCE_DIR",
	"COMINOTTI_FLATPAK_COMMIT", "COMINOTTI_FLATPAK_PUBLIC_KEY",
	"COMINOTTI_FLATPAK_SKIP_BUILD", "COMINOTTI_FLATPAK_OUT_DIR",
	"COMINOTTI_FLATPAK_VERIFY_INSTALL", "COMINOTTI_FLATPAK_PAGES_MAX_FILE_BYTES",
	"COMINOTTI_FLATPAK_PAGES_MAX_FILES", "COMINOTTI_FLATPAK_PAGES_LARGEST_COUNT",
	"FLATHUB_MANIFEST_OUT_DIR", "FLATHUB_MANIFEST_COMMIT",
	"INCLUDE_FLATPAK", "RESET_GSETTINGS", "ALLOW_RUNNING", "ASSUME_YES",
	"FUZZ_TARGETS", "FUZZ_OPERATION_TARGET", "FUZZ_SMOKE_RUNS",
	"FUZZ_SMOKE_SECONDS", "FUZZ_SMOKE_MAX_LEN",
	"UPDATE_DEPS_COOLDOWN_TOOLCHAIN", "UPDATE_DEPS_COOLDOWN_AGE",
	"VERSION", "TYPE", "DRY_RUN", "RELEASE_NOTES_FILE", "YES", "PRERELEASE", "PROMOTE",
	"SONAR_HOST_URL", "SONAR_PROJECT_KEY", "SONAR_BRANCH", "SONAR_PULL_REQUEST",
	"SONAR_PAGE_SIZE", "SONAR_EXPECTED_REVISION", "SONAR_WAIT_SECONDS",
	"SONAR_POLL_INTERVAL", "SONAR_USER_HOME",
]

_rt_native: [{
	name:              "native"
	env_inherit_mode:  "allow"
	env_inherit_allow: _env_allow_base
}]

_rt_release: [{
	name:              "native"
	env_inherit_mode:  "allow"
	env_inherit_allow: list.Concat([_env_allow_base, ["SSH_AUTH_SOCK", "GNUPGHOME", "GPG_TTY", "COMINOTTI_FLATPAK_GPG_KEY"]])
}]

_rt_cominotti_signing: [{
	name:              "native"
	env_inherit_mode:  "allow"
	env_inherit_allow: list.Concat([_env_allow_base, ["GNUPGHOME", "GPG_TTY", "COMINOTTI_FLATPAK_GPG_KEY", "COMINOTTI_FLATPAK_GPG_HOMEDIR"]])
}]

_rt_flathub_domain: [{
	name:              "native"
	env_inherit_mode:  "allow"
	env_inherit_allow: list.Concat([_env_allow_base, ["FLATHUB_VERIFICATION_TOKEN"]])
}]

_rt_sonar: [{
	name:              "native"
	env_inherit_mode:  "allow"
	env_inherit_allow: list.Concat([_env_allow_base, ["SONAR_TOKEN"]])
}]

cmds: [
	// =========================================================================
	// Build, Run, Format & Clean
	// =========================================================================
	{
		name:        "build"
		category:    "build"
		description: "Build the project (release, optimized)"
		implementations: [{
			script: {content: "echo 'Building LushText (release)...' && cargo build --release"}
			runtimes:  _rt_native
			platforms: _plat_linux
		}]
	},
	{
		name:        "build debug"
		category:    "build"
		description: "Build the project (debug)"
		implementations: [{
			script: {content: "echo 'Building LushText (debug)...' && cargo build"}
			runtimes:  _rt_native
			platforms: _plat_linux
		}]
	},
	{
		name:        "build fast"
		category:    "build"
		description: "Opt-in fast local dev build via nightly Cranelift in isolated cache dir"
		flags: [
			{name: "toolchain", type: "string", description: "Nightly Cranelift toolchain override"},
		]
		watch: _watch_rust
		implementations: [{
			script: {content: "./scripts/dev-tasks.sh build-fast"}
			runtimes:  _rt_native
			platforms: _plat_linux
		}]
	},
	{
		name:        "run"
		category:    "build"
		description: "Debug build and force a fresh dev run with GNOME desktop staging"
		implementations: [{
			script: {content: "./scripts/dev-tasks.sh run"}
			runtimes:  _rt_native
			platforms: _plat_linux
		}]
	},
	{
		name:        "fmt"
		category:    "build"
		description: "Format all Rust sources including standalone widget test files"
		implementations: [{
			script: {content: "./scripts/dev-tasks.sh fmt"}
			runtimes:  _rt_native
			platforms: _plat_linux
		}]
	},
	{
		name:        "clean"
		category:    "build"
		description: "Remove Cargo build artifacts"
		implementations: [{
			script: {content: "echo 'Cleaning build artifacts...' && cargo clean"}
			runtimes:  _rt_native
			platforms: _plat_linux
		}]
	},

	// =========================================================================
	// Primary Checks & Policy Audits
	// =========================================================================
	{
		name:        "check"
		category:    "check"
		description: "Run formatting, all-feature Clippy, and full policy audits, then stamp tree"
		implementations: [{
			script: {content: "./scripts/verify-local.sh check"}
			runtimes:  _rt_native
			platforms: _plat_linux
		}]
	},
	{
		name:        "check fmt"
		category:    "check"
		description: "Check formatting across workspace and widget test modules"
		watch: _watch_rust
		implementations: [{
			script: {content: "./scripts/dev-tasks.sh check-fmt"}
			runtimes:  _rt_native
			platforms: _plat_linux
		}]
	},
	{
		name:        "check clippy"
		category:    "check"
		description: "Run workspace all-targets all-features Clippy gate matching CI"
		implementations: [{
			script: {content: "echo 'Running clippy...' && cargo clippy --workspace --all-targets --all-features -- -D warnings"}
			runtimes:  _rt_native
			platforms: _plat_linux
		}]
	},
	{
		name:        "check clippy-pkg"
		category:    "check"
		description: "Scoped Clippy on a single workspace package"
		flags: [
			{name: "pkg", type: "string", description: "Workspace package name (default: lushtext-ui)"},
		]
		implementations: [{
			script: {content: "./scripts/dev-tasks.sh clippy-pkg"}
			runtimes:  _rt_native
			platforms: _plat_linux
		}]
	},
	{
		name:        "check pkg"
		category:    "check"
		description: "Fast daily loop: check-fmt + scoped package Clippy"
		flags: [
			{name: "pkg", type: "string", description: "Workspace package name (default: lushtext-ui)"},
		]
		watch: _watch_rust
		implementations: [{
			script: {content: "./scripts/dev-tasks.sh check-pkg"}
			runtimes:  _rt_native
			platforms: _plat_linux
		}]
	},
	{
		name:        "check invowkfile"
		category:    "check"
		description: "Validate invowkfile.cue schema, security audit, and driver shellcheck"
		implementations: [{
			script: {content: "./scripts/check-policy.sh only invowkfile"}
			runtimes:  _rt_native
			platforms: _plat_linux
		}]
	},
	{
		name:        "check policy"
		category:    "check"
		description: "Run aggregate fast policy audits alongside rustfmt and Clippy"
		implementations: [{
			script: {content: "./scripts/check-policy.sh full"}
			runtimes:  _rt_native
			platforms: _plat_linux
		}]
	},
	{
		name:        "check policy-scripts"
		category:    "check"
		description: "Zero-Cargo / zero-blueprint-compiler script & static policy suite"
		implementations: [{
			script: {content: "./scripts/check-policy.sh scripts"}
			runtimes:  _rt_native
			platforms: _plat_linux
		}]
	},
	{
		name:        "check policy-docs"
		category:    "check"
		description: "Zero-Cargo policy subset for docs-only hooks and CI"
		implementations: [{
			script: {content: "./scripts/check-policy.sh docs"}
			runtimes:  _rt_native
			platforms: _plat_linux
		}]
	},
	{
		name:        "check python-hygiene"
		category:    "check"
		description: "Run 3-layer Python Sonar parity checks (AST rules + pinned ruff and ty)"
		flags: [
			{name: "base-ref", type: "string", description: "Base ref used when locally checking Python diffs"},
		]
		implementations: [{
			script: {content: "./scripts/check-python-hygiene.sh"}
			runtimes:  _rt_native
			platforms: _plat_linux
		}]
	},
	{
		name:        "check smoke-proof"
		category:    "check"
		description: "Check accessibility and visual-geometry smoke proof freshness against base ref"
		flags: [
			{name: "artifact-dir", type: "string", description: "Smoke artifact directory (default: build/smoke)"},
			{name: "base-ref", type: "string", description: "Git base ref"},
		]
		implementations: [{
			script: {content: "./scripts/check-smoke-proof.sh"}
			runtimes:  _rt_native
			platforms: _plat_linux
		}]
	},
	{
		name:        "check accessibility-policy"
		category:    "check"
		description: "Check static accessibility helper and matrix guardrails"
		implementations: [{
			script: {content: "./scripts/check-policy.sh only accessibility-policy"}
			runtimes:  _rt_native
			platforms: _plat_linux
		}]
	},
	{
		name:        "check visual-proof-policy"
		category:    "check"
		description: "Run visual geometry proof policy self-tests (delegating to cargo-gtk-proof)"
		implementations: [{
			script: {content: "./scripts/check-policy.sh only visual-proof-policy"}
			runtimes:  _rt_native
			platforms: _plat_linux
		}]
	},
	{
		name:        "check filesystem-boundary"
		category:    "check"
		description: "Check filesystem boundary policy and fixture gating"
		implementations: [{
			script: {content: "./scripts/check-policy.sh only filesystem-boundary"}
			runtimes:  _rt_native
			platforms: _plat_linux
		}]
	},
	{
		name:        "check hexagonal-boundaries"
		category:    "check"
		description: "Check hexagonal crate boundaries and file-size ratchet"
		implementations: [{
			script: {content: "./scripts/check-policy.sh only hexagonal-boundaries"}
			runtimes:  _rt_native
			platforms: _plat_linux
		}]
	},
	{
		name:        "check domain-value-types"
		category:    "check"
		description: "Check zero-cost domain value types and raw ID discipline"
		implementations: [{
			script: {content: "./scripts/check-policy.sh only domain-value-types"}
			runtimes:  _rt_native
			platforms: _plat_linux
		}]
	},
	{
		name:        "check error-contracts"
		category:    "check"
		description: "Check typed domain/workflow thiserror contracts"
		implementations: [{
			script: {content: "./scripts/check-policy.sh only error-contracts"}
			runtimes:  _rt_native
			platforms: _plat_linux
		}]
	},
	{
		name:        "check idiomatic-state"
		category:    "check"
		description: "Check idiomatic Rust state machines and C-ism ceilings"
		implementations: [{
			script: {content: "./scripts/check-policy.sh only idiomatic-state"}
			runtimes:  _rt_native
			platforms: _plat_linux
		}]
	},
	{
		name:        "check arc-safety"
		category:    "check"
		description: "Check Two-Zone Arc safety and cold generic-Fn ceilings"
		implementations: [{
			script: {content: "./scripts/check-policy.sh only arc-safety"}
			runtimes:  _rt_native
			platforms: _plat_linux
		}]
	},
	{
		name:        "check rust-ast-policy"
		category:    "check"
		description: "Run deterministic syn AST policy linter and ratchet verification"
		implementations: [{
			script: {content: "./scripts/check-policy.sh only rust-ast-policy"}
			runtimes:  _rt_native
			platforms: _plat_linux
		}]
	},
	{
		name:        "check temp-scope"
		category:    "check"
		description: "Check temporary-file scope and bounded widget log scan self-tests"
		implementations: [{
			script: {content: "./scripts/check-policy.sh only temp-scope"}
			runtimes:  _rt_native
			platforms: _plat_linux
		}]
	},
	{
		name:        "check rustc-frontend-threads"
		category:    "check"
		description: "Self-test heavy.sh parallel rustc front-end wrapper and resolver"
		implementations: [{
			script: {content: "./scripts/check-policy.sh only rustc-frontend-threads"}
			runtimes:  _rt_native
			platforms: _plat_linux
		}]
	},
	{
		name:        "check build-cache-helpers"
		category:    "check"
		description: "Audit and self-test build-cache, mutation-slot, and precommit helpers"
		implementations: [{
			script: {content: "./scripts/check-policy.sh only build-cache-helpers"}
			runtimes:  _rt_native
			platforms: _plat_linux
		}]
	},
	{
		name:        "check precommit-scope"
		category:    "check"
		description: "Check precommit scope allowlist and git hook scratch-repo suite"
		implementations: [{
			script: {content: "./scripts/check-policy.sh only precommit-scope"}
			runtimes:  _rt_native
			platforms: _plat_linux
		}]
	},
	{
		name:        "check hakari"
		category:    "check"
		description: "Check cargo-hakari workspace unification"
		implementations: [{
			script: {content: "./scripts/check-policy.sh only hakari"}
			runtimes:  _rt_native
			platforms: _plat_linux
		}]
	},
	{
		name:        "check session-hygiene"
		category:    "check"
		description: "Check headless session spawns stay confined to proof-harness"
		implementations: [{
			script: {content: "./scripts/check-policy.sh only session-hygiene"}
			runtimes:  _rt_native
			platforms: _plat_linux
		}]
	},
	{
		name:        "check cargo-public-api-install"
		category:    "check"
		description: "Self-test cargo-public-api installer offline"
		implementations: [{
			script: {content: "./scripts/check-policy.sh only cargo-public-api-install"}
			runtimes:  _rt_native
			platforms: _plat_linux
		}]
	},
	{
		name:        "check settings-writes"
		category:    "check"
		description: "Check GSettings writes route through ui/settings_writes.rs"
		implementations: [{
			script: {content: "./scripts/check-policy.sh only settings-writes"}
			runtimes:  _rt_native
			platforms: _plat_linux
		}]
	},
	{
		name:        "check font-zoom-registration"
		category:    "check"
		description: "Check monospace widgets register with ui/font_zoom.rs"
		implementations: [{
			script: {content: "./scripts/check-policy.sh only font-zoom-registration"}
			runtimes:  _rt_native
			platforms: _plat_linux
		}]
	},
	{
		name:        "check signal-connections"
		category:    "check"
		description: "Check string-named signals go through ui/signal_connect.rs"
		implementations: [{
			script: {content: "./scripts/check-policy.sh only signal-connections"}
			runtimes:  _rt_native
			platforms: _plat_linux
		}]
	},
	{
		name:        "check thresholds"
		category:    "check"
		description: "Check integer threshold inventory and power-of-two discipline"
		implementations: [{
			script: {content: "./scripts/check-policy.sh only thresholds"}
			runtimes:  _rt_native
			platforms: _plat_linux
		}]
	},
	{
		name:        "check responsiveness-lane"
		category:    "check"
		description: "Self-test responsiveness lane fixtures and derivation"
		implementations: [{
			script: {content: "./scripts/check-policy.sh only responsiveness-lane"}
			runtimes:  _rt_native
			platforms: _plat_linux
		}]
	},
	{
		name:        "check kani-shards"
		category:    "check"
		description: "Check Kani shard and oracle tables plus proof-strength self-test"
		implementations: [{
			script: {content: "./scripts/check-policy.sh only kani-shards"}
			runtimes:  _rt_native
			platforms: _plat_linux
		}]
	},
	{
		name:        "check widget-shards"
		category:    "check"
		description: "Check widget shard table completeness and budgets"
		implementations: [{
			script: {content: "./scripts/check-policy.sh only widget-shards"}
			runtimes:  _rt_native
			platforms: _plat_linux
		}]
	},
	{
		name:        "check gtk-axioms"
		category:    "check"
		description: "Check GTK axiom ledger, catalogue, probes, and samples agree"
		implementations: [{
			script: {content: "./scripts/check-policy.sh only gtk-axioms"}
			runtimes:  _rt_native
			platforms: _plat_linux
		}]
	},
	{
		name:        "check blueprint"
		category:    "check"
		description: "Check Blueprint template drift and generated UI contract"
		implementations: [{
			script: {content: "./scripts/check-policy.sh only blueprint"}
			runtimes:  _rt_native
			platforms: _plat_linux
		}]
	},
	{
		name:        "check ui-template-contract"
		category:    "check"
		description: "Check generated UI template contract without Blueprint compiler"
		implementations: [{
			script: {content: "./scripts/check-policy.sh only ui-template-contract"}
			runtimes:  _rt_native
			platforms: _plat_linux
		}]
	},
	{
		name:        "check automation-docs"
		category:    "check"
		description: "Check automation docs against exported catalog and schema"
		implementations: [{
			script: {content: "./scripts/check-policy.sh only automation-docs"}
			runtimes:  _rt_native
			platforms: _plat_linux
		}]
	},
	{
		name:        "check automation-client"
		category:    "check"
		description: "Run self-test for scripts/lushtext-automation.py"
		implementations: [{
			script: {content: "./scripts/check-policy.sh only automation-client"}
			runtimes:  _rt_native
			platforms: _plat_linux
		}]
	},
	{
		name:        "check flatpak-permissions"
		category:    "check"
		description: "Check Flatpak manifest keeps intentional filesystem=host permission"
		implementations: [{
			script: {content: "./scripts/check-policy.sh only flatpak-permissions"}
			runtimes:  _rt_native
			platforms: _plat_linux
		}]
	},
	{
		name:        "check end-user-smoke-workflow"
		category:    "check"
		description: "Check scheduled/manual end-user smoke workflow matrix alignment"
		implementations: [{
			script: {content: "./scripts/check-policy.sh only end-user-smoke-workflow"}
			runtimes:  _rt_native
			platforms: _plat_linux
		}]
	},
	{
		name:        "check workflow-timeouts"
		category:    "check"
		description: "Check all GitHub Actions jobs declare timeout-minutes <= 30"
		implementations: [{
			script: {content: "./scripts/check-policy.sh only workflow-timeouts"}
			runtimes:  _rt_native
			platforms: _plat_linux
		}]
	},
	{
		name:        "check flatpak-ci-builds"
		category:    "check"
		description: "Check CI Flatpak builds go through .github/actions/flatpak-build"
		implementations: [{
			script: {content: "./scripts/check-policy.sh only flatpak-ci-builds"}
			runtimes:  _rt_native
			platforms: _plat_linux
		}]
	},
	{
		name:        "check explicit-simd"
		category:    "check"
		description: "Check explicit-SIMD allowlist and build-flag rules"
		implementations: [{
			script: {content: "./scripts/check-policy.sh only explicit-simd"}
			runtimes:  _rt_native
			platforms: _plat_linux
		}]
	},
	{
		name:        "check workflow-boundaries"
		category:    "check"
		description: "Check workflow readability purity, mutation reach, and matrix roles"
		implementations: [{
			script: {content: "./scripts/check-policy.sh only workflow-boundaries"}
			runtimes:  _rt_native
			platforms: _plat_linux
		}]
	},
	{
		name:        "check gtk-lush-policy"
		category:    "check"
		description: "Check GTK Lush family scaffolding and dependency direction"
		implementations: [{
			script: {content: "./scripts/check-policy.sh only gtk-lush-policy"}
			runtimes:  _rt_native
			platforms: _plat_linux
		}]
	},
	{
		name:        "check terminology"
		category:    "check"
		description: "Check workspace folder-set terminology across source and docs"
		implementations: [{
			script: {content: "./scripts/check-policy.sh only terminology"}
			runtimes:  _rt_native
			platforms: _plat_linux
		}]
	},
	{
		name:        "check kill-point-gating"
		category:    "check"
		description: "Check crash-kill-points gates only services::kill_point::reach"
		implementations: [{
			script: {content: "./scripts/check-policy.sh only kill-point-gating"}
			runtimes:  _rt_native
			platforms: _plat_linux
		}]
	},
	{
		name:        "check workflow-scripts"
		category:    "check"
		description: "Check versioned .claude/workflows scripts and harnesses"
		implementations: [{
			script: {content: "./scripts/check-policy.sh only workflow-scripts"}
			runtimes:  _rt_native
			platforms: _plat_linux
		}]
	},
	{
		name:        "check agent-docs"
		category:    "check"
		description: "Validate agent-facing rules, skills, and AGENTS index"
		implementations: [{
			script: {content: "./scripts/check-policy.sh only agent-docs"}
			runtimes:  _rt_native
			platforms: _plat_linux
		}]
	},
	{
		name:        "check agent-skills"
		category:    "check"
		description: "Validate maintained agent skills and topology selectors"
		implementations: [{
			script: {content: "./scripts/check-policy.sh only agent-skills"}
			runtimes:  _rt_native
			platforms: _plat_linux
		}]
	},
	{
		name:        "check agent-helpers"
		category:    "check"
		description: "Self-test heavy.sh, measure.sh, wait-for.sh, impl-slots.sh, gate-trees.sh, quiet-gate.py, check-fast-lane.py"
		implementations: [{
			script: {content: "./scripts/check-policy.sh only agent-helpers"}
			runtimes:  _rt_native
			platforms: _plat_linux
		}]
	},
	{
		name:        "check flatpak-identity-verifier"
		category:    "check"
		description: "Test the Flatpak desktop identity verifier"
		implementations: [{
			script: {content: "./scripts/check-policy.sh only flatpak-identity-verifier"}
			runtimes:  _rt_native
			platforms: _plat_linux
		}]
	},
	{
		name:        "check flatpak-source-tree"
		category:    "check"
		description: "Self-test Flatpak source tree staging script"
		implementations: [{
			script: {content: "./scripts/check-policy.sh only flatpak-source-tree"}
			runtimes:  _rt_native
			platforms: _plat_linux
		}]
	},
	{
		name:        "check flatpak-install-origin"
		category:    "check"
		description: "Test the Flatpak install-origin guard in an isolated installation"
		implementations: [{
			script: {content: "./scripts/check-policy.sh only flatpak-install-origin"}
			runtimes:  _rt_native
			platforms: _plat_linux
		}]
	},
	{
		name:        "check release-helper"
		category:    "check"
		description: "Test release versioning and metadata helper"
		implementations: [{
			script: {content: "./scripts/check-policy.sh only release-helper"}
			runtimes:  _rt_native
			platforms: _plat_linux
		}]
	},

	// =========================================================================
	// Pre-Commit & Local CI Parity Verification
	// =========================================================================
	{
		name:        "verify pre-commit"
		category:    "verify"
		description: "Full pre-commit gate (rustfmt + all-feature Clippy + full policy audits)"
		implementations: [{
			script: {content: "./scripts/verify-local.sh pre-commit"}
			runtimes:  _rt_native
			platforms: _plat_linux
		}]
	},
	{
		name:        "verify pre-commit-docs"
		category:    "verify"
		description: "Docs-only pre-commit gate (rustfmt + zero-compile policy audits)"
		implementations: [{
			script: {content: "./scripts/verify-local.sh pre-commit-docs"}
			runtimes:  _rt_native
			platforms: _plat_linux
		}]
	},
	{
		name:        "verify pre-commit-tooling"
		category:    "verify"
		description: "Allowlisted tooling-only pre-commit gate (rustfmt + pure-script policy audits)"
		implementations: [{
			script: {content: "./scripts/verify-local.sh pre-commit-tooling"}
			runtimes:  _rt_native
			platforms: _plat_linux
		}]
	},
	{
		name:        "verify fast"
		category:    "verify"
		description: "Fast local CI-parity gate (check, bins, strict rustdoc, bench compile)"
		flags: [
			{name: "change", type: "string", description: "Change name for gate-trees.sh record"},
		]
		implementations: [{
			script: {content: "./scripts/verify-local.sh fast"}
			runtimes:  _rt_native
			platforms: _plat_linux
		}]
	},
	{
		name:        "verify local"
		category:    "verify"
		description: "Full scoped local CI-parity gate on final code/archive tree"
		flags: [
			{name: "change", type: "string", description: "Change name for gate-trees.sh record"},
			{name: "base-ref", type: "string", description: "Git base ref for tier and smoke scope classification"},
			{name: "force-full", type: "bool", default_value: "false", description: "Force full verification even on docs-only or tooling-only diffs"},
			{name: "run-smokes", type: "string", validation: "^(auto|all|none|1|0)$", description: "UI smoke mode: auto, all, none (default: auto)"},
			{name: "all-gtk-lush", type: "bool", default_value: "false", description: "Always run GTK Lush doctests, examples, fixtures, and axioms"},
		]
		implementations: [{
			script: {content: "./scripts/verify-local.sh local"}
			runtimes:  _rt_native
			platforms: _plat_linux
		}]
	},

	// =========================================================================
	// Tests
	// =========================================================================
	{
		name:        "test"
		category:    "test"
		description: "Run all non-widget and headless widget tests"
		flags: [
			{name: "filter", type: "string", description: "Test filter passed to nextest/cargo test"},
			{name: "serial", type: "bool", default_value: "false", description: "Run widget tests in single serial session"},
		]
		implementations: [{
			script: {content: "./scripts/test-tasks.sh all"}
			runtimes:  _rt_native
			platforms: _plat_linux
		}]
	},
	{
		name:        "test unit"
		category:    "test"
		description: "Run workspace library unit tests only"
		flags: [
			{name: "filter", type: "string", description: "Unit test filter"},
		]
		watch: _watch_rust
		implementations: [{
			script: {content: "./scripts/test-tasks.sh unit"}
			runtimes:  _rt_native
			platforms: _plat_linux
		}]
	},
	{
		name:        "test int"
		category:    "test"
		description: "Run workspace integration tests only"
		flags: [
			{name: "filter", type: "string", description: "Integration test filter"},
		]
		implementations: [{
			script: {content: "./scripts/test-tasks.sh int"}
			runtimes:  _rt_native
			platforms: _plat_linux
		}]
	},
	{
		name:        "test pkg"
		category:    "test"
		description: "Run unit tests for a single workspace package"
		flags: [
			{name: "pkg", type: "string", description: "Workspace package name (default: lushtext-ui)"},
			{name: "filter", type: "string", description: "Unit test filter"},
		]
		watch: _watch_rust
		implementations: [{
			script: {content: "./scripts/test-tasks.sh pkg"}
			runtimes:  _rt_native
			platforms: _plat_linux
		}]
	},
	{
		name:        "test fast"
		category:    "test"
		description: "Opt-in fast Cranelift unit tests in isolated cache dir"
		flags: [
			{name: "pkg", type: "string", description: "Workspace package name (default: lushtext-ui)"},
			{name: "filter", type: "string", description: "Unit test filter"},
			{name: "toolchain", type: "string", description: "Nightly Cranelift toolchain override"},
		]
		watch: _watch_rust
		implementations: [{
			script: {content: "./scripts/dev-tasks.sh test-fast"}
			runtimes:  _rt_native
			platforms: _plat_linux
		}]
	},
	{
		name:        "test prop"
		category:    "test"
		description: "Run bounded property tests across deterministic logic crates"
		implementations: [{
			script: {content: "./scripts/test-tasks.sh prop"}
			runtimes:  _rt_native
			platforms: _plat_linux
		}]
	},
	{
		name:        "test prop-deep"
		category:    "test"
		description: "Run deeper opt-in property tests with configurable case count"
		flags: [
			{name: "cases", type: "int", validation: "^[1-9][0-9]*$", description: "Generated cases per property (default: 512)"},
		]
		implementations: [{
			script: {content: "./scripts/test-tasks.sh prop-deep"}
			runtimes:  _rt_native
			platforms: _plat_linux
		}]
	},
	{
		name:        "test widget"
		category:    "test"
		description: "Run widget tests under isolated headless runner"
		flags: [
			{name: "filter", type: "string", description: "Widget test filter (serial mode)"},
			{name: "serial", type: "bool", default_value: "false", description: "Run widget tests in single serial session"},
		]
		implementations: [{
			script: {content: "./scripts/test-tasks.sh widget"}
			runtimes:  _rt_native
			platforms: _plat_linux
		}]
	},
	{
		name:        "test widget-headless"
		category:    "test"
		description: "Run widget tests with CI headless retries setup"
		flags: [
			{name: "filter", type: "string", description: "Widget test filter (serial mode)"},
			{name: "serial", type: "bool", default_value: "false", description: "Run widget tests in single serial session"},
		]
		implementations: [{
			script: {content: "./scripts/test-tasks.sh widget-headless"}
			runtimes:  _rt_native
			platforms: _plat_linux
		}]
	},
	{
		name:        "test widget-shard"
		category:    "test"
		description: "Run one CI widget shard or all sequentially"
		flags: [
			{name: "shard", type: "string", description: "Widget shard name or all (default: all)"},
			{name: "measure", type: "string", description: "JSON measurement output path"},
		]
		implementations: [{
			script: {content: "./scripts/test-tasks.sh widget-shard"}
			runtimes:  _rt_native
			platforms: _plat_linux
		}]
	},
	{
		name:        "test search-retirement-release"
		category:    "test"
		description: "Run search-retirement proof with debug assertions disabled"
		implementations: [{
			script: {content: "./scripts/test-tasks.sh search-retirement-release"}
			runtimes:  _rt_native
			platforms: _plat_linux
		}]
	},
	{
		name:        "test workspace-row-states"
		category:    "test"
		description: "Run focused workspace file-row state widget tests"
		implementations: [{
			script: {content: "./scripts/test-tasks.sh workspace-row-states"}
			runtimes:  _rt_native
			platforms: _plat_linux
		}]
	},

	// =========================================================================
	// Smoke Builds & Live Smoke Lanes
	// =========================================================================
	{
		name:        "smoke read-faults-build"
		category:    "smoke"
		description: "Build isolated smoke-read-faults debug binary"
		implementations: [{
			script: {content: "./scripts/smoke-ui.sh read-faults-build"}
			runtimes:  _rt_native
			platforms: _plat_linux
		}]
	},
	{
		name:        "smoke composition-hold-build"
		category:    "smoke"
		description: "Build isolated composition-hold debug binary"
		implementations: [{
			script: {content: "./scripts/smoke-ui.sh composition-hold-build"}
			runtimes:  _rt_native
			platforms: _plat_linux
		}]
	},
	{
		name:        "smoke responsiveness-build"
		category:    "smoke"
		description: "Build release responsiveness-probes measurement binary"
		flags: [
			{name: "jobs", type: "int", validation: "^[1-9][0-9]*$", description: "Parallel Cargo build jobs override (capped at 16 by default)"},
		]
		implementations: [{
			script: {content: "./scripts/smoke-ui.sh responsiveness-build"}
			runtimes:  _rt_native
			platforms: _plat_linux
		}]
	},
	{
		name:        "smoke ui"
		category:    "smoke"
		description: "Run accessibility, visual, and visual-geometry smokes after one shared build"
		flags: [
			{name: "artifact-dir", type: "string", description: "Smoke artifact directory (default: build/smoke)"},
			{name: "base-ref", type: "string", description: "Git base ref"},
			{name: "change", type: "string", description: "Change name for gate-trees.sh record"},
			{name: "serial", type: "bool", default_value: "false", description: "Run UI smoke lanes sequentially instead of parallel"},
		]
		implementations: [{
			script: {content: "./scripts/smoke-ui.sh ui"}
			runtimes:  _rt_native
			platforms: _plat_linux
		}]
	},
	{
		name:        "smoke accessibility"
		category:    "smoke"
		description: "Run AT-SPI accessibility smoke lane"
		flags: [
			{name: "artifact-dir", type: "string", description: "Smoke artifact directory (default: build/smoke)"},
			{name: "base-ref", type: "string", description: "Git base ref"},
		]
		implementations: [{
			script: {content: "./scripts/smoke-ui.sh accessibility"}
			runtimes:  _rt_native
			platforms: _plat_linux
		}]
	},
	{
		name:        "smoke visual"
		category:    "smoke"
		description: "Run real-session screenshot visual smoke lane"
		flags: [
			{name: "artifact-dir", type: "string", description: "Smoke artifact directory (default: build/smoke)"},
			{name: "base-ref", type: "string", description: "Git base ref"},
		]
		implementations: [{
			script: {content: "./scripts/smoke-ui.sh visual"}
			runtimes:  _rt_native
			platforms: _plat_linux
		}]
	},
	{
		name:        "smoke visual-geometry"
		category:    "smoke"
		description: "Run Rust same-session visual geometry proof lane via cargo-gtk-proof"
		flags: [
			{name: "artifact-dir", type: "string", description: "Smoke artifact directory (default: build/smoke)"},
			{name: "base-ref", type: "string", description: "Git base ref"},
		]
		implementations: [{
			script: {content: "./scripts/smoke-ui.sh visual-geometry"}
			runtimes:  _rt_native
			platforms: _plat_linux
		}]
	},
	{
		name:        "smoke automation"
		category:    "smoke"
		description: "Run real-process D-Bus automation smoke lane"
		flags: [
			{name: "artifact-dir", type: "string", description: "Smoke artifact directory (default: build/smoke)"},
		]
		implementations: [{
			script: {content: "./scripts/smoke-ui.sh automation"}
			runtimes:  _rt_native
			platforms: _plat_linux
		}]
	},
	{
		name:        "smoke builder-diagnostics"
		category:    "smoke"
		description: "Run GtkBuilder runtime diagnostics smoke lane"
		flags: [
			{name: "artifact-dir", type: "string", description: "Smoke artifact directory (default: build/smoke)"},
		]
		implementations: [{
			script: {content: "./scripts/smoke-ui.sh builder-diagnostics"}
			runtimes:  _rt_native
			platforms: _plat_linux
		}]
	},
	{
		name:        "smoke command-palette-notes"
		category:    "smoke"
		description: "Run focused command palette Notes visual smoke lane"
		flags: [
			{name: "artifact-dir", type: "string", description: "Smoke artifact directory (default: build/smoke)"},
			{name: "query", type: "string", description: "Notes search query (default: palette)"},
		]
		implementations: [{
			script: {content: "./scripts/smoke-ui.sh command-palette-notes"}
			runtimes:  _rt_native
			platforms: _plat_linux
		}]
	},
	{
		name:        "smoke editor-glyph-live"
		category:    "smoke"
		description: "Run editor glyph live typing smoke lane"
		flags: [
			{name: "artifact-dir", type: "string", description: "Smoke artifact directory (default: build/smoke)"},
		]
		implementations: [{
			script: {content: "./scripts/smoke-ui.sh editor-glyph-live"}
			runtimes:  _rt_native
			platforms: _plat_linux
		}]
	},
	{
		name:        "smoke crash-recovery"
		category:    "smoke"
		description: "Run real-process crash/restart recovery smoke lane"
		flags: [
			{name: "artifact-dir", type: "string", description: "Smoke artifact directory (default: build/smoke)"},
		]
		implementations: [{
			script: {content: "./scripts/smoke-ui.sh crash-recovery"}
			runtimes:  _rt_native
			platforms: _plat_linux
		}]
	},
	{
		name:        "smoke portal-sandbox"
		category:    "smoke"
		description: "Run confined runtime smoke for Flatpak/Snap paths"
		flags: [
			{name: "artifact-dir", type: "string", description: "Smoke artifact directory (default: build/smoke)"},
		]
		implementations: [{
			script: {content: "./scripts/smoke-ui.sh portal-sandbox"}
			runtimes:  _rt_native
			platforms: _plat_linux
		}]
	},
	{
		name:        "smoke performance"
		category:    "smoke"
		description: "Run lightweight Criterion performance smoke lane"
		flags: [
			{name: "artifact-dir", type: "string", description: "Smoke artifact directory (default: build/smoke)"},
			{name: "group", type: "string", validation: "^(search-index|io-recovery)$", description: "Optional performance group (search-index or io-recovery)"},
		]
		implementations: [{
			script: {content: "./scripts/smoke-ui.sh performance"}
			runtimes:  _rt_native
			platforms: _plat_linux
		}]
	},
	{
		name:        "smoke responsiveness"
		category:    "smoke"
		description: "Run long-line responsiveness lane (quick or full tier)"
		flags: [
			{name: "artifact-dir", type: "string", description: "Smoke artifact directory (default: build/smoke)"},
			{name: "tier", type: "string", validation: "^(quick|full)$", description: "Responsiveness tier: quick or full (default: quick)"},
			{name: "cases", type: "string", description: "Comma-separated responsiveness case subset"},
		]
		implementations: [{
			script: {content: "./scripts/smoke-ui.sh responsiveness"}
			runtimes:  _rt_native
			platforms: _plat_linux
		}]
	},
	{
		name:        "smoke end-user"
		category:    "smoke"
		description: "Run all host-supported end-user smoke lanes sequentially"
		flags: [
			{name: "artifact-dir", type: "string", description: "Smoke artifact directory (default: build/smoke)"},
			{name: "base-ref", type: "string", description: "Git base ref"},
		]
		implementations: [{
			script: {content: "./scripts/smoke-ui.sh end-user"}
			runtimes:  _rt_native
			platforms: _plat_linux
		}]
	},

	// =========================================================================
	// Kani & Formal Verification
	// =========================================================================
	{
		name:        "kani"
		category:    "formal"
		description: "Run Kani formal verification harnesses with pinned Kani version"
		flags: [
			{name: "shard", type: "string", description: "Shard name or all (default: all)"},
			{name: "target-dir", type: "string", description: "Kani cargo target dir (default: target/kani)"},
			{name: "measure", type: "string", description: "Measurement JSON output path"},
			{name: "build-jobs", type: "int", validation: "^[1-9][0-9]*$", description: "Kani Cargo build jobs (default: 4)"},
		]
		implementations: [{
			script: {content: "./scripts/mutants-bench-fuzz.sh kani"}
			runtimes:  _rt_native
			platforms: _plat_linux
		}]
	},
	{
		name:        "kani proof-strength"
		category:    "formal"
		description: "Measure proof strength (Kani vs cargo-mutants tests oracle)"
		flags: [
			{name: "module", type: "string", description: "Oracle module path or all (default: all)"},
			{name: "tier", type: "string", validation: "^(ci|all)$", description: "Tier: ci or all (default: ci)"},
			{name: "shard", type: "string", description: "Optional k/n shard slice"},
			{name: "arm", type: "string", validation: "^(tests|kani|both)$", description: "Oracle arm: tests, kani, or both (default: both)"},
		]
		implementations: [{
			script: {content: "./scripts/mutants-bench-fuzz.sh proof-strength"}
			runtimes:  _rt_native
			platforms: _plat_linux
		}]
	},
	{
		name:        "kani proof-strength-list"
		category:    "formal"
		description: "List proof-strength mutant population without running verification"
		flags: [
			{name: "module", type: "string", description: "Oracle module path or all (default: all)"},
			{name: "tier", type: "string", validation: "^(ci|all)$", description: "Tier: ci or all (default: ci)"},
		]
		implementations: [{
			script: {content: "./scripts/mutants-bench-fuzz.sh proof-strength-list"}
			runtimes:  _rt_native
			platforms: _plat_linux
		}]
	},
	{
		name:        "kani formal-eval"
		category:    "formal"
		description: "Run disposable Quint/TLA+/Verus evaluation models under formal/evaluation"
		flags: [
			{name: "target", type: "string", description: "Evaluation target name (default: t1)"},
		]
		implementations: [{
			script: {content: "./scripts/mutants-bench-fuzz.sh formal-eval"}
			runtimes:  _rt_native
			platforms: _plat_linux
		}]
	},

	// =========================================================================
	// GTK Lush & GTK Axioms
	// =========================================================================
	{
		name:        "gtk-lush matrix"
		category:    "gtk-lush"
		description: "Validate GTK Lush adoption matrix and evidence"
		implementations: [{
			script: {content: "./scripts/gtk-lush-tasks.sh matrix"}
			runtimes:  _rt_native
			platforms: _plat_linux
		}]
	},
	{
		name:        "gtk-lush adoption-lab"
		category:    "gtk-lush"
		description: "Build and test GTK Lush adoption lab binary targets"
		implementations: [{
			script: {content: "./scripts/gtk-lush-tasks.sh adoption-lab"}
			runtimes:  _rt_native
			platforms: _plat_linux
		}]
	},
	{
		name:        "gtk-lush stock-fixtures"
		category:    "gtk-lush"
		description: "Check stock one-crate GTK Lush adoption fixtures"
		implementations: [{
			script: {content: "./scripts/gtk-lush-tasks.sh stock-fixtures"}
			runtimes:  _rt_native
			platforms: _plat_linux
		}]
	},
	{
		name:        "gtk-lush adoption"
		category:    "gtk-lush"
		description: "Run GTK Lush matrix, adoption-lab, and stock-fixture checks"
		implementations: [{
			script: {content: "./scripts/gtk-lush-tasks.sh adoption"}
			runtimes:  _rt_native
			platforms: _plat_linux
		}]
	},
	{
		name:        "gtk-lush doctests"
		category:    "gtk-lush"
		description: "Run GTK Lush family doctests"
		implementations: [{
			script: {content: "./scripts/gtk-lush-tasks.sh doctests"}
			runtimes:  _rt_native
			platforms: _plat_linux
		}]
	},
	{
		name:        "gtk-lush examples"
		category:    "gtk-lush"
		description: "Compile GTK Lush standalone examples"
		implementations: [{
			script: {content: "./scripts/gtk-lush-tasks.sh examples"}
			runtimes:  _rt_native
			platforms: _plat_linux
		}]
	},
	{
		name:        "gtk-lush msrv"
		category:    "gtk-lush"
		description: "Check GTK Lush family crates with MSRV toolchain"
		flags: [
			{name: "msrv", type: "string", description: "MSRV toolchain override"},
		]
		implementations: [{
			script: {content: "./scripts/gtk-lush-tasks.sh msrv"}
			runtimes:  _rt_native
			platforms: _plat_linux
		}]
	},
	{
		name:        "gtk-lush semver-advisory"
		category:    "gtk-lush"
		description: "Run advisory GTK Lush semver checks"
		implementations: [{
			script: {content: "./scripts/gtk-lush-tasks.sh semver-advisory"}
			runtimes:  _rt_native
			platforms: _plat_linux
		}]
	},
	{
		name:        "gtk-lush public-api-advisory"
		category:    "gtk-lush"
		description: "Generate advisory GTK Lush public API snapshots"
		flags: [
			{name: "toolchain", type: "string", description: "Nightly toolchain override"},
			{name: "out-dir", type: "string", description: "Output snapshot directory"},
		]
		implementations: [{
			script: {content: "./scripts/gtk-lush-tasks.sh public-api-advisory"}
			runtimes:  _rt_native
			platforms: _plat_linux
		}]
	},
	{
		name:        "gtk-lush api-advisory"
		category:    "gtk-lush"
		description: "Run advisory GTK Lush semver and public-API checks"
		flags: [
			{name: "toolchain", type: "string", description: "Nightly toolchain override"},
			{name: "out-dir", type: "string", description: "Output snapshot directory"},
		]
		implementations: [{
			script: {content: "./scripts/gtk-lush-tasks.sh api-advisory"}
			runtimes:  _rt_native
			platforms: _plat_linux
		}]
	},
	{
		name:        "gtk-axioms"
		category:    "gtk-axioms"
		description: "Run GTK axiom probes and sample checks headless"
		flags: [
			{name: "include-slow", type: "string", validation: "^(true|false|1|0)$", description: "Include slow axiom probes (true|false|1|0; default: GTK_LUSH_AXIOMS_INCLUDE_SLOW or 1)"},
		]
		implementations: [{
			script: {content: "./scripts/gtk-lush-tasks.sh axioms"}
			runtimes:  _rt_native
			platforms: _plat_linux
		}]
	},
	{
		name:        "gtk-axioms sample"
		category:    "gtk-axioms"
		description: "Run one GTK axiom sample interactively or with --check"
		flags: [
			{name: "axiom", type: "string", validation: "^[Aa]?0*[1-9][0-9]*$", description: "Axiom ID (e.g. A28)"},
			{name: "check", type: "bool", default_value: "false", description: "Run headless --check verdict instead of interactive window"},
		]
		implementations: [{
			script: {content: "./scripts/gtk-lush-tasks.sh axiom-sample"}
			runtimes:  _rt_native
			platforms: _plat_linux
		}]
	},
	{
		name:        "gtk-axioms runtimes"
		category:    "gtk-axioms"
		description: "Run sample checks inside installed GNOME SDK runtimes"
		flags: [
			{name: "only", type: "string", description: "Comma-separated axiom IDs"},
			{name: "runtimes", type: "string", description: "Space-separated SDK refs"},
		]
		implementations: [{
			script: {content: "./scripts/gtk-lush-tasks.sh axiom-runtimes"}
			runtimes:  _rt_native
			platforms: _plat_linux
		}]
	},

	// =========================================================================
	// Blueprint, Meson & Build Cache
	// =========================================================================
	{
		name:        "blueprint generate"
		category:    "blueprint"
		description: "Regenerate GtkBuilder .ui files from Blueprint sources"
		watch: _watch_blueprint
		implementations: [{
			script: {content: "echo 'Generating GtkBuilder templates from Blueprint sources...' && ./scripts/blueprint-templates.sh generate"}
			runtimes:  _rt_native
			platforms: _plat_linux
		}]
	},
	{
		name:        "blueprint lint"
		category:    "blueprint"
		description: "Run advisory grouped Blueprint lint triage"
		implementations: [{
			script: {content: "echo 'Running advisory Blueprint lint triage...' && ./scripts/blueprint-templates.sh lint"}
			runtimes:  _rt_native
			platforms: _plat_linux
		}]
	},
	{
		name:        "meson build"
		category:    "meson"
		description: "Run Meson release build (installed layout)"
		implementations: [{
			script: {content: "./scripts/flatpak-tasks.sh meson-build"}
			runtimes:  _rt_native
			platforms: _plat_linux
		}]
	},
	{
		name:        "meson test"
		category:    "meson"
		description: "Build with Meson and run registered desktop/AppStream metadata tests"
		implementations: [{
			script: {content: "./scripts/flatpak-tasks.sh meson-test"}
			runtimes:  _rt_native
			platforms: _plat_linux
		}]
	},
	{
		name:        "cache prune"
		category:    "cache"
		description: "Remove orphaned build-cache checkout dirs and stale flatpak unpack trees"
		flags: [
			{name: "dry-run", type: "bool", default_value: "false", description: "Preview without deleting"},
		]
		implementations: [{
			script: {content: """
if [ "$INVOWK_FLAG_DRY_RUN" = "true" ]; then
    ./scripts/build-cache.sh prune --dry-run
else
    ./scripts/build-cache.sh prune
fi
"""}
			runtimes:  _rt_native
			platforms: _plat_linux
		}]
	},
	{
		name:        "cache status"
		category:    "cache"
		description: "Show disk usage breakdown under the build cache root"
		implementations: [{
			script: {content: "./scripts/build-cache.sh status"}
			runtimes:  _rt_native
			platforms: _plat_linux
		}]
	},

	// =========================================================================
	// Mutants, Benchmarks & Fuzzing
	// =========================================================================
	{
		name:        "mutants smoke"
		category:    "mutants"
		description: "Run cargo-mutants smoke scope in mirror slots"
		implementations: [{
			script: {content: "./scripts/mutants-bench-fuzz.sh mutants-smoke"}
			runtimes:  _rt_native
			platforms: _plat_linux
		}]
	},
	{
		name:        "mutants diff"
		category:    "mutants"
		description: "Run cargo-mutants against changed code in mirror slots"
		flags: [
			{name: "base-ref", type: "string", description: "Git base ref"},
		]
		implementations: [{
			script: {content: "./scripts/mutants-bench-fuzz.sh mutants-diff"}
			runtimes:  _rt_native
			platforms: _plat_linux
		}]
	},
	{
		name:        "mutants full"
		category:    "mutants"
		description: "Run configured deterministic cargo-mutants scope in mirror slots"
		implementations: [{
			script: {content: "./scripts/mutants-bench-fuzz.sh mutants-full"}
			runtimes:  _rt_native
			platforms: _plat_linux
		}]
	},
	{
		name:        "mutants list"
		category:    "mutants"
		description: "List configured cargo-mutants scope without running tests"
		implementations: [{
			script: {content: "./scripts/mutants-bench-fuzz.sh mutants-list"}
			runtimes:  _rt_native
			platforms: _plat_linux
		}]
	},
	{
		name:        "bench"
		category:    "bench"
		description: "Run Criterion benchmarks including 2^20-file scale groups"
		implementations: [{
			script: {content: "./scripts/mutants-bench-fuzz.sh bench"}
			runtimes:  _rt_native
			platforms: _plat_linux
		}]
	},
	{
		name:        "bench report"
		category:    "bench"
		description: "Run short benchmarks and generate markdown report"
		flags: [
			{name: "out-dir", type: "string", description: "Report output directory (default: docs/benchmarks)"},
		]
		implementations: [{
			script: {content: "./scripts/mutants-bench-fuzz.sh bench-report"}
			runtimes:  _rt_native
			platforms: _plat_linux
		}]
	},
	{
		name:        "bench report-full"
		category:    "bench"
		description: "Run full benchmarks and generate diagnostic markdown report"
		flags: [
			{name: "out-dir", type: "string", description: "Report output directory (default: docs/benchmarks)"},
		]
		implementations: [{
			script: {content: "./scripts/mutants-bench-fuzz.sh bench-report-full"}
			runtimes:  _rt_native
			platforms: _plat_linux
		}]
	},
	{
		name:        "bench baseline"
		category:    "bench"
		description: "Save current Criterion benchmark results as baseline"
		implementations: [{
			script: {content: "./scripts/mutants-bench-fuzz.sh bench-baseline"}
			runtimes:  _rt_native
			platforms: _plat_linux
		}]
	},
	{
		name:        "bench compare"
		category:    "bench"
		description: "Compare benchmarks against baseline while admitting new IDs"
		implementations: [{
			script: {content: "./scripts/mutants-bench-fuzz.sh bench-compare"}
			runtimes:  _rt_native
			platforms: _plat_linux
		}]
	},
	{
		name:        "fuzz list"
		category:    "fuzz"
		description: "List configured cargo-fuzz targets"
		implementations: [{
			script: {content: "./scripts/mutants-bench-fuzz.sh fuzz-list"}
			runtimes:  _rt_native
			platforms: _plat_linux
		}]
	},
	{
		name:        "fuzz corpus-replay"
		category:    "fuzz"
		description: "Replay committed fuzz corpus seeds on stable Rust"
		implementations: [{
			script: {content: "./scripts/mutants-bench-fuzz.sh fuzz-corpus-replay"}
			runtimes:  _rt_native
			platforms: _plat_linux
		}]
	},
	{
		name:        "fuzz smoke"
		category:    "fuzz"
		description: "Run bounded cargo-fuzz smoke against temporary corpus copies"
		implementations: [{
			script: {content: "./scripts/mutants-bench-fuzz.sh fuzz-smoke"}
			runtimes:  _rt_native
			platforms: _plat_linux
		}]
	},
	{
		name:        "fuzz operation-smoke"
		category:    "fuzz"
		description: "Run bounded cargo-fuzz smoke for operation_script target"
		implementations: [{
			script: {content: "./scripts/mutants-bench-fuzz.sh fuzz-operation-smoke"}
			runtimes:  _rt_native
			platforms: _plat_linux
		}]
	},

	// =========================================================================
	// Flatpak, Flathub, Cominotti Flatpak & Snap Packaging
	// =========================================================================
	{
		name:        "flatpak deps"
		category:    "packaging"
		description: "Install Flatpak runtime/SDK dependencies into user installation"
		flags: [
			{name: "remote", type: "string", description: "Flatpak remote name (default: flathub)"},
			{name: "remote-url", type: "string", description: "Flatpak remote URL (default: https://dl.flathub.org/repo/flathub.flatpakrepo)"},
		]
		implementations: [{
			script: {content: "./scripts/flatpak-tasks.sh flatpak-deps"}
			runtimes:  _rt_native
			platforms: _plat_linux
		}]
	},
	{
		name:        "flatpak build"
		category:    "packaging"
		description: "Build Flatpak bundle using staged source tree and cache-root state dir"
		implementations: [{
			script: {content: "./scripts/flatpak-tasks.sh flatpak-build"}
			runtimes:  _rt_native
			platforms: _plat_linux
		}]
	},
	{
		name:        "flatpak install"
		category:    "packaging"
		description: "Build and install Flatpak via shared persistent lushtext-origin"
		implementations: [{
			script: {content: "./scripts/flatpak-tasks.sh flatpak-install"}
			runtimes:  _rt_native
			platforms: _plat_linux
		}]
	},
	{
		name:        "flatpak verify-identity"
		category:    "packaging"
		description: "Verify installed Flatpak desktop identity and MIME registration"
		implementations: [{
			script: {content: "./scripts/flatpak-tasks.sh flatpak-verify-identity"}
			runtimes:  _rt_native
			platforms: _plat_linux
		}]
	},
	{
		name:        "flatpak cargo-sources"
		category:    "packaging"
		description: "Regenerate build-aux/cargo-sources.json from Cargo.lock"
		implementations: [{
			script: {content: "./scripts/flatpak-tasks.sh cargo-sources"}
			runtimes:  _rt_native
			platforms: _plat_linux
		}]
	},
	{
		name:        "flathub manifest"
		category:    "packaging"
		description: "Generate Flathub manifest from an immutable release tag"
		flags: [
			{name: "release-version", type: "string", description: "Release version tag (e.g. v0.2.0)"},
			{name: "commit", type: "string", description: "Target git commit SHA"},
			{name: "out-dir", type: "string", description: "Output directory"},
		]
		implementations: [{
			script: {content: "./scripts/flatpak-tasks.sh flathub-manifest"}
			runtimes:  _rt_native
			platforms: _plat_linux
		}]
	},
	{
		name:        "flathub verify"
		category:    "packaging"
		description: "Verify generated Flathub manifest invariants"
		flags: [
			{name: "out-dir", type: "string", description: "Manifest output directory"},
		]
		implementations: [{
			script: {content: "./scripts/flatpak-tasks.sh flathub-verify"}
			runtimes:  _rt_native
			platforms: _plat_linux
		}]
	},
	{
		name:        "flathub verify-domain"
		category:    "packaging"
		description: "Verify cominotti.dev Flathub domain verification endpoint"
		flags: [
			{name: "token", type: "string", description: "Flathub verification token"},
		]
		implementations: [{
			script: {content: "./scripts/flatpak-tasks.sh flathub-verify-domain"}
			runtimes:  _rt_flathub_domain
			platforms: _plat_linux
		}]
	},
	{
		name:        "flathub test-manifest"
		category:    "packaging"
		description: "Run unit-style shell checks for Flathub manifest generation"
		implementations: [{
			script: {content: "./scripts/flatpak-tasks.sh flathub-test"}
			runtimes:  _rt_native
			platforms: _plat_linux
		}]
	},
	{
		name:        "cominotti-flatpak repo"
		category:    "packaging"
		description: "Build signed Cominotti Flatpak repository artifacts"
		flags: [
			{name: "release-version", type: "string", description: "Release version tag (e.g. v0.2.0)"},
			{name: "commit", type: "string", description: "Target git commit SHA"},
			{name: "out-dir", type: "string", description: "Output directory"},
		]
		implementations: [{
			script: {content: "./scripts/flatpak-tasks.sh cominotti-repo"}
			runtimes:  _rt_cominotti_signing
			platforms: _plat_linux
		}]
	},
	{
		name:        "cominotti-flatpak verify"
		category:    "packaging"
		description: "Verify generated Cominotti Flatpak repository metadata and refs"
		implementations: [{
			script: {content: "./scripts/flatpak-tasks.sh cominotti-verify"}
			runtimes:  _rt_native
			platforms: _plat_linux
		}]
	},
	{
		name:        "cominotti-flatpak limits"
		category:    "packaging"
		description: "Verify generated Cominotti Flatpak artifacts fit Cloudflare Pages limits"
		implementations: [{
			script: {content: "./scripts/flatpak-tasks.sh cominotti-limits"}
			runtimes:  _rt_native
			platforms: _plat_linux
		}]
	},
	{
		name:        "cominotti-flatpak smoke"
		category:    "packaging"
		description: "Strict smoke check for installable refs in generated Cominotti repo"
		implementations: [{
			script: {content: "./scripts/flatpak-tasks.sh cominotti-smoke"}
			runtimes:  _rt_native
			platforms: _plat_linux
		}]
	},
	{
		name:        "cominotti-flatpak test"
		category:    "packaging"
		description: "Run unit-style checks for Cominotti Flatpak repo tooling"
		implementations: [{
			script: {content: "./scripts/flatpak-tasks.sh cominotti-test"}
			runtimes:  _rt_native
			platforms: _plat_linux
		}]
	},
	{
		name:        "snap build"
		category:    "packaging"
		description: "Build Snap package with LXD backend"
		implementations: [{
			script: {content: "./scripts/flatpak-tasks.sh snap-build"}
			runtimes:  _rt_native
			platforms: _plat_linux
		}]
	},
	{
		name:        "snap smoke"
		category:    "packaging"
		description: "Run confined smoke test of built Snap"
		implementations: [{
			script: {content: "./scripts/flatpak-tasks.sh snap-smoke"}
			runtimes:  _rt_native
			platforms: _plat_linux
		}]
	},
	{
		name:        "snap verify-identity"
		category:    "packaging"
		description: "Verify Snap confinement, plugs, and common-id linkage"
		passthrough: true
		implementations: [{
			script: {content: "./scripts/flatpak-tasks.sh snap-verify-identity \"$@\""}
			runtimes:  _rt_native
			platforms: _plat_linux
		}]
	},
	{
		name:        "snap readiness"
		category:    "packaging"
		description: "Check Snap Store and platform readiness without mutating store state"
		implementations: [{
			script: {content: "./scripts/flatpak-tasks.sh snap-readiness"}
			runtimes:  _rt_native
			platforms: _plat_linux
		}]
	},

	// =========================================================================
	// Release, SonarQube, Advisory & Developer Helpers
	// =========================================================================
	{
		name:        "release"
		category:    "release"
		description: "Prepare metadata, validate, commit, create signed tag, and push release"
		flags: [
			{name: "release-version", type: "string", description: "Explicit release version tag (e.g. v0.2.0)"},
			{name: "release-notes-file", type: "string", description: "Markdown release notes file path"},
			{name: "yes", type: "bool", default_value: "false", description: "Skip interactive confirmation"},
			{name: "dry-run", type: "bool", default_value: "false", description: "Validate without mutating repo or pushing"},
		]
		implementations: [{
			script: {content: "./scripts/dev-tasks.sh release"}
			runtimes:  _rt_release
			platforms: _plat_linux
		}]
	},
	{
		name:        "release bump"
		category:    "release"
		description: "Compute next version and run release flow"
		flags: [
			{name: "type", type: "string", validation: "^(major|minor|patch)$", description: "SemVer bump component: major, minor, or patch"},
			{name: "prerelease", type: "string", validation: "^(alpha|beta|rc)$", description: "Pre-release label: alpha, beta, or rc"},
			{name: "promote", type: "bool", default_value: "false", description: "Promote current prerelease to stable"},
			{name: "release-notes-file", type: "string", description: "Markdown release notes file path"},
			{name: "yes", type: "bool", default_value: "false", description: "Skip interactive confirmation"},
			{name: "dry-run", type: "bool", default_value: "false", description: "Validate without mutating repo or pushing"},
		]
		implementations: [{
			script: {content: "./scripts/dev-tasks.sh release-bump"}
			runtimes:  _rt_release
			platforms: _plat_linux
		}]
	},
	{
		name:        "sonar local"
		category:    "advisory"
		description: "Fetch uploaded SonarQube Cloud quality gate status and unresolved issues"
		implementations: [{
			script: {content: "./scripts/sonar-local.sh"}
			runtimes:  _rt_sonar
			platforms: _plat_linux
		}]
	},
	{
		name:        "lint advisory"
		category:    "advisory"
		description: "Run grouped advisory Rust lint discovery"
		implementations: [{
			script: {content: "echo 'Running advisory lint discovery...' && ./scripts/lint-advisory.py --self-test && ./scripts/lint-advisory.py"}
			runtimes:  _rt_native
			platforms: _plat_linux
		}]
	},
	{
		name:        "dev tools"
		category:    "dev"
		description: "Install Flatpak runtime deps and live GTK debugging helper tools"
		implementations: [{
			script: {content: "./scripts/dev-tasks.sh dev-tools"}
			runtimes:  _rt_native
			platforms: _plat_linux
		}]
	},
	{
		name:        "dev install-hooks"
		category:    "dev"
		description: "Configure git core.hooksPath to .githooks and ensure hooks are executable"
		implementations: [{
			script: {content: "./scripts/dev-tasks.sh install-hooks"}
			runtimes:  _rt_native
			platforms: _plat_linux
		}]
	},
	{
		name:        "dev refresh-icon"
		category:    "dev"
		description: "Regenerate app icon PNGs, rebuild debug, and relaunch GNOME desktop app"
		implementations: [{
			script: {content: "./scripts/dev-tasks.sh refresh-icon"}
			runtimes:  _rt_native
			platforms: _plat_linux
		}]
	},
	{
		name:        "dev clear-xdg"
		category:    "dev"
		description: "Remove LushText-owned user XDG state and optionally reset GSettings"
		flags: [
			{name: "yes", type: "bool", default_value: "false", description: "Skip interactive confirmation"},
			{name: "dry-run", type: "bool", default_value: "false", description: "Preview removals without deleting"},
		]
		implementations: [{
			script: {content: "./scripts/dev-tasks.sh clear-xdg"}
			runtimes:  _rt_native
			platforms: _plat_linux
		}]
	},
	{
		name:        "dev update-deps-cooldown"
		category:    "dev"
		description: "Refresh Cargo.lock under publish-age cooldown at MSRV, hakari, cargo-sources, and deny"
		flags: [
			{name: "toolchain", type: "string", description: "Cargo toolchain for cooldown update"},
			{name: "age", type: "string", description: "Minimum publish age (e.g. '7 days')"},
		]
		implementations: [{
			script: {content: "./scripts/dev-tasks.sh update-deps-cooldown"}
			runtimes:  _rt_native
			platforms: _plat_linux
		}]
	},
	{
		name:        "dev test-desktop-staging"
		category:    "dev"
		description: "Run unit-style shell checks for dev desktop-entry staging"
		implementations: [{
			script: {content: "echo 'Testing development desktop-entry staging...' && ./scripts/test-dev-desktop-staging.sh"}
			runtimes:  _rt_native
			platforms: _plat_linux
		}]
	},
	{
		name:        "dev manual-format-upgrade"
		category:    "dev"
		description: "Launch isolated manual format-upgrade drill (newer or older)"
		flags: [
			{name: "mode", type: "string", default_value: "newer", validation: "^(newer|older)$", description: "Drill mode: newer or older"},
			{name: "home", type: "string", description: "Isolated XDG_DATA_HOME override"},
		]
		implementations: [{
			script: {content: "./scripts/dev-tasks.sh manual-format-upgrade"}
			runtimes:  _rt_native
			platforms: _plat_linux
		}]
	},
	{
		name:        "dev manual-palette-notes"
		category:    "dev"
		description: "Launch isolated manual drill with command palette open in Notes mode"
		flags: [
			{name: "home", type: "string", description: "Isolated XDG_DATA_HOME override"},
			{name: "query", type: "string", description: "Initial palette query (default: palette)"},
		]
		implementations: [{
			script: {content: "./scripts/dev-tasks.sh manual-palette-notes"}
			runtimes:  _rt_native
			platforms: _plat_linux
		}]
	},
]
