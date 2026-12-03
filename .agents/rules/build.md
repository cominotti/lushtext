---
description: Build system, CI, packaging and lane rules
paths:
  - "Cargo.toml"
  - "Cargo.lock"
  - "*/Cargo.toml"
  - "crates/**/Cargo.toml"
  - "crates/gtk-lush/**"
  - "crates/gtk-lush-adoption-lab/**"
  - "crates/cargo-gtk-proof/**"
  - "**/benches/**"
  - "**/kani_proofs.rs"
  - "invowkfile.cue"
  - "scripts/tooling-pins.toml"
  - ".cargo/**"
  - ".config/**"
  - ".github/workflows/**"
  - "**/build.rs"
  - "meson.build"
  - "**/meson.build"
  - "meson_options.txt"
  - "build-aux/**"
  - "scripts/**"
  - "snap/**"
  - "fuzz/**"
  - "sonar-project.properties"
---

# Build Rules

Rules that every Rust edit needs (test isolation, temporary files, proof
obligations, gate order, Kani and axiom authoring, runtime warnings) are in
[`testing.md`](./testing.md). How agents run heavy work and measurements on
the shared workstation, and which verification runs a change makes, is in
[`verification-runs.md`](./verification-runs.md).

## Dev Builds

Use `invowk cmd` commands for development; `invowk cmd` prints the catalogue.
Fast local loops (`check fmt`, `check pkg`, `test pkg`, `test unit`, `test fast`,
`build fast`, and `blueprint generate`) define scoped `watch` patterns so
`invowk cmd --ivk-watch` (`-W`) re-runs on relevant source edits while ignoring
`target/**` and `build/**`, and `invowk completion <bash|zsh|fish> --alias <name> --prefix "cmd"`
can generate wrapper shell completions.

When modifying `invowkfile.cue` or Invowk task wiring, follow the Invowk `0.20.0`
authoring and verification loop:
1. Consult `invowk agent guide` and `invowk agent schema invowkfile` before changing CUE fields.
2. Validate syntax, tree rules, and command names with `invowk validate ./invowkfile.cue`.
3. Inspect runtime/env resolution without side effects via `invowk cmd --ivk-dry-run <command>`.
4. Run `invowk audit --severity low ./invowkfile.cue` (enforced by `invowk cmd check invowkfile`).
5. Keep host environment inheritance scoped to least-privilege runtime profiles (`_rt_native`, `_rt_release`, `_rt_cominotti_signing`, `_rt_flathub_domain`, `_rt_sonar`) rather than adding credentials to `_env_allow_base`.

For fast single-package feedback loops during local editing, `invowk cmd check clippy-pkg`,
`invowk cmd check pkg`, and `invowk cmd test pkg` accept `PKG=<crate>` (defaulting to
`lushtext-ui`, with `--filter <substring>` on `invowk cmd test pkg`), keeping the shared
`target/` debug fingerprints intact; `invowk cmd build fast` and `invowk cmd test fast`
provide an opt-in Cranelift backend (`CRANELIFT_TOOLCHAIN`, defaulting to
`nightly-2026-08-21`) in each checkout's isolated build-cache directory while
keeping `invowk cmd check`, `invowk cmd verify pre-commit`, CI, benchmarks, and releases on the
pinned LLVM 1.98.0 toolchain. `invowk cmd test` auto-detects nextest for non-widget tests across the
workspace; `.config/nextest.toml` excludes the `widget` binary (and
`binary(=axiom_probes)`) from nextest's default filter, while widget coverage in
`invowk cmd test` flows through the shared headless `scripts/run-widget-tests.sh`
path so local verification matches CI.

**Bounded warning scans.** The widget runner, the GTK axiom runner and the
mutation runner scan the output of the command they run in a stage beside the
live stream (`scripts/bounded-log-scan.sh`), never in a whole-output file. The
stage applies the runner's own `grep -E` / `grep -Ev` regexes, reading the
stream as text (`grep -a`: a NUL byte would otherwise make GNU grep report only
"binary file matches" and hide every match after it), keeps an exact
count of unexpected lines and at most 64 KiB of them for the report, keeps at
most 1 MiB of the lines a runner parses later (the axiom runner's result,
slow-skip and observation lines; the mutation runner's no-mutants phrase, by
its exact count), reads its input to EOF, and writes only to files unlinked as
soon as they are open. Any unexpected line fails the run whatever the cap
kept; a scan that did not finish, or axiom kept lines over 1 MiB, fail it
closed. The widget runner starts and awaits the stage in its top-level shell,
which owns the trap ([why](../../docs/memorials/2026-10-20-test-data-incidents.md)).
`invowk cmd check temp-scope` (in `invowk cmd check policy`) shellchecks
`bounded-log-scan.sh` and `run-widget-tests.sh` and runs
`run-widget-tests.sh --self-test`, which runs the widget classification,
memory-report and capture cases, the stage's self-test and the temp scope's,
each once.

The widget session's launcher (the `widget` profile of the session helper,
below) sets the **seven** settings returned by
`gtk_lush_proof_harness::recommended_pre_gtk_environment()` before the bus
starts, so every service the bus activates inherits them; the per-test child
only verifies them and fails, naming the variable, before GTK starts when one
is missing. They include `GTK_A11Y=test` (a test AT context: accessible state
stays queryable through `gtk_test_accessible_*` and no `org.a11y.Bus` starts;
`none` would drop the context), `ADW_DISABLE_PORTAL=1` (`GDK_DEBUG=no-portals`
alone does not stop Libadwaita's portal) and
`GTK_IM_MODULE=gtk-im-context-simple`: the private compositor advertises
desktop services it cannot provide, so the client half is not started against
it. The input-method entry is a crash guard, not a claim that the underlying
GTK race is fixed — see `crates/gtk-lush/proof-harness/README.md` and
`docs/next/persistent-format-hardening.md` S7B-6.

**Validation gates.** These must stay aligned between the `invowkfile.cue`, the
pre-commit hook, CI, and contributor docs:

- rustfmt and the blocking Clippy command `cargo clippy --workspace
  --all-targets --all-features -- -D warnings`, identical everywhere unless a
  narrower command is documented as a non-blocking smoke shortcut;
- the fast policy audits, `invowk cmd check policy` (`invowk cmd check policy-repo`
  always + `invowk cmd check policy-self-tests` fail-closed via
  `scripts/precommit-scope.py self-tests-needed-worktree` when `origin/main...HEAD`
  or the working tree touches `scripts/**`, `.githooks/**`, `.github/**`,
  `.agents/skills/*/scripts/**`, `.claude/workflows/**`, `build-aux/**`,
  `invowkfile.cue`, `rust-toolchain.toml`, `ruff.toml`, `ty.toml`, or
  `sonar-project.properties`, or when `VERIFY_FORCE_FULL=1` /
  `LUSHTEXT_FORCE_SELF_TESTS=1` or git/base-ref resolution fails; bounded
  `LUSHTEXT_POLICY_JOBS=4` parallelism for pure non-Cargo read-only audits,
  filesystem boundary, Blueprint drift and template contract, workflow
  boundaries, static accessibility policy (`--static-only`), visual-proof policy
  self-tests (`--self-test` via `scripts/check-visual-proof-policy.py`
  delegating to `cargo-gtk-proof`; `.githooks/pre-commit` alone passes
  `LUSHTEXT_PRECOMMIT=1` to skip the Cargo half when neither
  `crates/cargo-gtk-proof/src/policy.rs` nor
  `scripts/check-visual-proof-policy.py` changed in `origin/main...HEAD` or the
  working tree), `cargo-hakari` drift verification (`check-hakari`, guarded by
  `command -v cargo-hakari`), Python hygiene (`invowk cmd check python-hygiene`),
  terminology, automation docs, the CI job timeouts (`check-workflow-timeouts`),
  the CI Flatpak build mechanism (`check-flatpak-ci-builds`), and `agent-skills`);
- `invowk cmd check policy-repo` — live repo/code/doc/toolchain-sync invariant
  audits (`json-schemas`, including `[tools.cue]` / `LUSHTEXT_REQUIRE_CUE=1`,
  and `policy-repo --ci` in CI `Lint` alongside Fedora's dedicated steps to
  close non-Cargo parity gaps);
- `invowk cmd check policy-self-tests` — isolated script `--self-test` suites
  (including `agent-helpers` live `systemd-run --user` cgroup probes, which CI
  containers skip and which stay locally blocking on tooling diffs);
- `invowk cmd check json-schemas` — validates all 18 persistent v1 `KIND_*`
  schemas under `crates/lushtext-services/schemas/persistence/v1/*.cue`, checked-in
  JSON fixtures, and live Rust fixture serialization (`LUSHTEXT_REQUIRE_CUE=1`
  fails when `cue` is missing; included in `check policy` and `policy-scripts`);
- `invowk cmd check smoke-proof` — branch-level live smoke freshness over
  `origin/main...HEAD` (enforced by `.githooks/pre-push` and `invowk cmd verify local`,
  closing S7(b));
- `invowk cmd verify fast` and `invowk cmd verify local` — full local CI parity
  (`VERIFY_RUN_SMOKES=auto` default classifies via `precommit-scope.py verify-scope-worktree`
  to short-circuit `docs-only` branches to `invowk cmd verify pre-commit-docs`
  — even dirty when `--change` / `GATE_TREES_CHANGE` is unset, while `--change`
  delegates to `gate-trees.sh record` which refuses dirty trees — or allowlisted
  `tooling-only` branches to `invowk cmd verify pre-commit-tooling` +
  `check-smoke-proof` unless `VERIFY_FORCE_FULL=1`; on `full`, runs
  default-feature bin check, strict `rustdoc` gate, `cargo bench --no-run`,
  `cargo deny`, unit/integration/property tests, fuzz corpus replay, conditional
  GTK Lush checks via `precommit-scope.py` with `VERIFY_ALL_GTK_LUSH=1` to
  force all, auto-selected single or full smoke lanes, and `check-smoke-proof`;
  setting `GATE_TREES_CHANGE=<C>` records `'invowk cmd verify pre-commit-docs'`,
  `'invowk cmd verify pre-commit-tooling'`, or `'invowk cmd check'`, `'invowk cmd test'`, and each
  executed smoke lane under its canonical gate string);
- `invowk cmd check policy-docs` — doc-reading subset of `invowk cmd check policy`
  (zero Cargo compilation, plus `workflow-scripts` for `.agents/rules/*.md`
  headings, omitting `python-hygiene` since all `*.py`/`*.sh`/`*.js`/`*.mjs`
  stay outside `docs-only`), shared by `invowk cmd verify pre-commit-docs` and CI
  `Lint (Docs-only)`;
- `invowk cmd check policy-scripts` / `invowk cmd verify pre-commit-tooling` —
  zero-Cargo script & doc policy suite (repo checks + self-tests minus `hakari`,
  `visual-proof-policy` Cargo half, `rust-ast-policy`, and `blueprint`,
  substituting `ui-template-contract`,
  `./scripts/check-visual-proof-policy.py --self-test --shim-only`,
  and `./scripts/install-ci-tool.sh --self-test`) shared by `.githooks/pre-commit`,
  `verify-local`, and CI `Lint (Tooling-only)`;
- `invowk cmd smoke ui` — single pre-build + parallel execution (`SMOKE_PARALLEL=1`,
  `0` for serial) of `invowk cmd smoke accessibility`, `invowk cmd smoke visual`, and
  `invowk cmd smoke visual-geometry` (with optional `GATE_TREES_CHANGE=<change>` to record
  canonical `gate-trees.sh` entries safely under `flock`);
- `cargo deny check advisories bans sources licenses`;
- `openspec validate --all --strict` for OpenSpec changes and specs.

`invowk cmd check` runs rustfmt (`invowk cmd check fmt`, which also covers the widget test
modules), all-feature Clippy, `invowk cmd check policy`, and records a 30-minute
working-tree `git write-tree` stamp via a temporary index (`scripts/precommit-scope.py
stamp-write`, so `edit -> invowk cmd check -> git add -> git commit` hits cleanly
when all working-tree changes are staged, while partial staging or post-check
edits fail closed; refuses `MERGE_HEAD`); `invowk cmd verify pre-commit` is the same static
gate. The repo-managed Git hooks live under `.githooks/`;
install them with `invowk cmd dev install-hooks`, which sets `core.hooksPath` for
this checkout and ensures both `pre-commit` and `pre-push` are executable.
The pre-commit hook reuses the tree stamp first via
`scripts/precommit-scope.py stamp-valid` (requiring a clean working tree whose
`git write-tree` matches the stamped working-tree hash within 1800 s, zero
untracked files, no `MERGE_HEAD`, and `LUSHTEXT_SKIP_PRECOMMIT_STAMP != 1`),
else on a **docs-only commit** (`scripts/precommit-scope.py docs-only`: non-merge,
nonzero diff under `docs/`, `openspec/`, non-workflow `.claude/`, non-script/non-manifest `.agents/`, or root `*.md`, excluding all `*.py`/`*.sh`/`*.js`/`*.mjs`/`*.rs`) runs
`invowk cmd verify pre-commit-docs` (zero-compile `invowk cmd check policy-docs`, omitting `check-fmt`, ~3 s),
else on an allowlisted **tooling-only commit** (`scripts/precommit-scope.py
tooling-only`: docs plus exact allowlisted policy/audit scripts, `.claude/workflows/**`, `.agents/skills/skill-policy.toml`, `.githooks/`,
`sonar-project.properties`, `ruff.toml`, `ty.toml`,
and `scripts/lint-advisory-policy.toml`; never `scripts/tooling-pins.toml` (`SHARED_BUILD_EXACT`), `invowkfile.cue`, `.github/**`,
`.agents/skills/*/scripts/**`, `scripts/kani-shards.py`, `scripts/precommit-scope.py`, crates, or smoke/build
runners) runs `invowk cmd verify pre-commit-tooling` (zero-compile
`invowk cmd check policy-scripts`, omitting `check-fmt`), and otherwise runs `invowk cmd verify pre-commit`. Anything else,
including an empty commit, a merge, `*.md` under `crates/`, and any git error,
runs the full gate, so every skip fails closed. `.githooks/pre-push` runs
`invowk cmd check smoke-proof` on non-delete, non-tag pushes so smoke-relevant branch
diffs cannot reach remote branches without fresh smokes. `invowk cmd check precommit-scope` (in `invowk cmd check policy`) keeps the allowlist honest: it
fails when a compile-time input of a Rust source resolves to an allowlisted
path (an `include_str!`/`include_bytes!`/`include!` argument or a `#[path]`
attribute, resolved against its file, or a path a `build.rs` names; an include
it cannot resolve fails when it names one), proves zero `*.rs` paths match
`docs-only` or `tooling-only`, enforces symmetric `full` (`repo` + `self-tests`) ↔ `scripts` parity with zero orphan `run_one()` targets (`scripts/test-git-hooks.sh` runs in `policy-self-tests` against isolated scratch repositories). Runtime reads of documentation stay
allowed. `invowk cmd verify pre-commit` and `invowk cmd check` always include Clippy. A docs-only
commit skips `check-fmt` and Clippy and runs `invowk cmd verify pre-commit-docs` (zero-Cargo
`invowk cmd check policy-docs`); run full `invowk cmd check` and Cargo commands
through `scripts/heavy.sh`.

`invowk cmd check agent-docs` verifies the `services::filesystem` guidance in rules
and skills, runs the raw filesystem no-leftovers audit, self-tests rename-safe
Cargo/release/test topology discovery and the agent-skill validator, and
validates every rule's scope and every maintained skill's metadata, links and
structure. `.agents/skills/skill-policy.toml` is the single source of truth for
maintained skill exclusions, implicit invocation, performance umbrella/leaf
roles, filesystem-contract consumers, and required release workflow roles.
Cargo packages expose move-safe review roots through
`[package.metadata.lushtext-agent]`; keep those roots beside the package they
describe and update them in the same change as an internal layout move.
Required release workflows carry an `agent-release-role` marker, and
`scripts/agent-topology.py validate` rejects missing role roots, missing or
duplicate required workflow owners, and required workflows that no longer
trigger on `v*` tags. Do not duplicate these registries in shell or Python
allowlists.

`invowk cmd check session-hygiene` (in `invowk cmd check policy`) keeps every private
headless session on the session helper. It scans every tracked file by kind
(shell, `invowkfile.cue` recipes, workflow `run:` blocks, Containerfiles, Python
literals, Rust literals) and fails when anything other than the helper
(`crates/gtk-lush/proof-harness/src/session/`) names the session bus
launcher, the bus daemon, the compositor or the media daemons, when a copy of
the shared "headless session services" warning family appears outside
`scripts/smoke_warning_classifiers.py` and the parity-tested `cargo-gtk-proof`
scanner, when the helper's quiet configuration drifts, and when the helper has
no sanctioned spawn (a gate keyed on nothing). Version and path records come
from `check-tools --json` instead; see its docstring for the exempt contexts.

`invowk cmd check signal-connections` (in `invowk cmd check policy`) fails on a
string-named signal connection or emission (`connect`, `connect_local`,
`connect_closure`, `connect_unsafe`, their `_id` forms, and the
`emit_by_name` family) anywhere in `crates/lushtext-ui/src` outside
`ui/signal_connect.rs`, whose helpers check the signal's declared return type
when the handler is connected; tests and the GTK axiom probes are outside its
scope. Its `--self-test` seeds each form, including a call split over lines.
The rule is in [`widget-wiring.md`](./widget-wiring.md), "Signal And Binding
Lifetimes".

`invowk cmd check workflow-boundaries` (in `invowk cmd check policy`) enforces the
mechanical half of the workflow readability convention; the rules it checks
are normative in [`workflow-convention.md`](./workflow-convention.md), and the
script's own docstring lists them. `docs/workflow-readability-matrix.md` is the
completion source of truth, and the ordered procedure is the
`lushtext-workflow` skill.

`invowk cmd check terminology` (in both `invowk cmd check policy` and `invowk cmd check policy-docs`)
runs `scripts/check-terminology.py` (zero Cargo builds), which scans `AGENTS.md`, `README.md`,
`data/`, `docs/`, `openspec/specs/`, `resources/ui/`, and the crate sources for
the retired folder-root and note vocabulary, allowing it only inside the named
sidecar compatibility constants and fixtures. Keep it in the local gate: it is
the only gate that reads the AppStream release notes `scripts/release.sh`
inserts ([why](../../docs/memorials/release-terminology-guard.md)). Never quote
the retired vocabulary in `docs/`.

`invowk cmd smoke builder-diagnostics` runs runtime GtkBuilder diagnostics
(`GTK_DEBUG=builder,builder-objects`, standalone templates where possible,
manifest-backed widget probes under headless Mutter; artifacts under
`build/smoke/builder-diagnostics`). Local runs choose `auto`, `host`, or
`container` through `LUSHTEXT_BUILDER_DIAGNOSTICS_PROVIDER`; scheduled CI uses
the debug GTK image from `.github/workflows/builder-diagnostics-runtime.yml`. A
local unsupported-host skip is evidence about the host only, not template
coverage.

Run `invowk cmd lint advisory` after Rust/Clippy toolchain updates or lint-policy
reviews. It fails if a new category appears without a classification in
`scripts/lint-advisory-policy.toml`. Rules with `max_count = 0`, including
`clippy::debug_assert_with_mut_call`, document release-safety invariants and
must stay zero across every target: fix the call site instead of adding an
allow/expect or widening its path scope.

`invowk cmd dev tools` sets up a fresh checkout for deep GTK debugging or template
editing (Flatpak runtime/SDK through `flatpak-deps`, headless screenshot and
input tooling, AT-SPI bindings, `blueprint-compiler`). It must remain idempotent
and must not pollute the host: no shell-wide exports, no pip installs, no
dotfile edits, and no automatic rpm-ostree host layering (that requires
`LUSHTEXT_DEV_TOOLS_ALLOW_RPM_OSTREE=1`).

**Live desktop runs** ([how the launcher works](../../docs/runbooks/dev-desktop-staging.md)):

- `invowk cmd run` must fail rather than activate stale code when an existing
  `dev.cominotti.lushtext` owner refuses to quit, must quarantine a stale
  same-ID non-Flatpak `~/.local/share/applications/dev.cominotti.lushtext.desktop`
  shadow, and must refresh the applications desktop database after staging or
  restoring its desktop file.
- All dev staging, temporary or persistent, uses a non-production ID such as
  `dev.cominotti.lushtext.Devel`; a same-ID non-Flatpak desktop file shadows
  the Flatpak export and makes GNOME Settings treat LushText as unsandboxed.
- After Flatpak or desktop-entry work, run `invowk cmd flatpak install` immediately
  before `invowk cmd flatpak verify-identity`, so the verifier cannot pass against an
  older installed build. Every checkout installs through the same shared
  repository (Flatpak section below), so the install origin survives deleting
  the worktree. If the task does not authorize modifying the user's
  Flatpak installation, omit installed-state verification and report only
  build-time evidence.
- `invowk cmd dev clear-xdg` is destructive: it refuses to delete when stdin is
  not a TTY unless `ASSUME_YES=1` is given. Never invoke
  `scripts/clear-lushtext-xdg.sh` speculatively to discover its usage; use
  `DRY_RUN=1` to preview.
- For GNOME Settings File Types work, the desktop entry's explicit `MimeType=`
  line is the allowlist source of truth; inherited `gio mime` output is never
  proof that the allowlist is wrong.
- After icon asset changes, run `invowk cmd dev refresh-icon`, which regenerates the
  fixed-size PNG fallbacks from the canonical SVG and replaces the running dev
  instance.

### Build Cache Root

Lanes that own their build state keep it outside the snapshotted checkout, in
the repository's **build cache root**, which only `scripts/build-cache.sh`
computes: `${LUSHTEXT_BUILD_CACHE:-${XDG_CACHE_HOME:-$HOME/.cache}/lushtext-build}`.
Each checkout gets `checkouts/<basename>-<sha256(realpath)[:16]>` there (with
a `CACHEDIR.TAG` and a record of its real path; `checkout-path` resolves it
without creating it, for `scripts/flatpak-tasks.sh`'s `build_cache_checkout` and
`proof-strength.py`'s import), and the mutation slots live in `mutants/`.
`invowk cmd cache status` reports disk usage under the root, and
`invowk cmd cache prune` removes the directories of checkouts that no longer
exist plus temporary `<checkout>/flatpak-builder/build` unpack trees inside
live checkouts (while preserving `cache/`, `downloads/`, `checksums/`,
`ccache/` and `mutants/`). `scripts/flatpak-tasks.sh`'s `builder_flags` also passes
`--delete-build-dirs` on new builds. Debug smoke lanes (`composition-hold-build`,
`smoke-read-faults-build`, and `crash-recovery-smoke`'s kill-point build) share
`SMOKE_TARGET_DIR` (`target/smoke`) with `SMOKE_PROFILE_DEBUG` (`0`) under a
shared lock and stage each binary at its legacy path; local mutation mirror
slots likewise receive `CARGO_PROFILE_DEV_DEBUG` from `scripts/mutants-bench-fuzz.sh` (`MUTANTS_PROFILE_DEBUG` (`0`)
from the `invowkfile.cue` so neither touches the shared `target/` build-dir
fingerprints. `invowk cmd check build-cache-helpers` (in
`invowk cmd check policy`) self-tests the helpers and audits the `invowkfile.cue`, `scripts/`
and `.githooks/`: nothing exports `CARGO_INCREMENTAL=1`, the widget, test,
Clippy and dev-build targets (and `run-widget-tests.sh`, `widget-shards.py`)
never set `CARGO_INCREMENTAL` (they share the checkout's build dir, where a
toggle recompiles every member), and no other script names a build path under
the home cache. Ordinary builds keep CST's per-checkout
`build.build-dir` and `target/` as they are; their final artifacts are reflinks
of build-dir extents.

## Compilation Speed

These patterns are replicated from invowk-rust and must be maintained:

1. **Profiles** in workspace `Cargo.toml` — do not change without benchmarking.
2. **rust-lld** — default linker on x86_64-linux since Rust 1.90. No manual linker override needed.
3. **cargo-hakari** — run `cargo hakari generate` after any dependency change.
4. **.config/nextest.toml** — configure nextest parallelism for non-widget tests here. CI pins one cargo-nextest version, `CARGO_NEXTEST_VERSION` (currently **0.9.151**), in **every** workflow that installs it (`ci.yml` and `mutation-testing.yml`; they must agree). The floor is **0.9.143**: the first release that resolves dylib and artifact paths under Cargo's build-directory layout v2 and `build.build-dir`, which a cargo newer than the pin writes. The local install is upgraded separately, with `cargo install --locked cargo-nextest --version <pin>`; cargo 1.98 still writes layout v1, so an older local nextest keeps working until the pin moves.
5. **`rust-version`** — keep `rust-version = "1.98.0"` in `[workspace.package]`, inherited by every package, so `cargo check` surfaces MSRV violations early. `rust-toolchain.toml` (and every CI toolchain step and the Snap bootstrap) pins **1.98.0**, the compiler the shipped Flatpak's SDK extension ships (`org.freedesktop.Sdk.Extension.rust-stable//26.08`, the branch `org.gnome.Sdk//51` declares), because the binary we test and measure must be built by the same compiler as the binary we ship. Before changing the pin, check what that extension ships: `flatpak remote-info --user flathub-user runtime/org.freedesktop.Sdk.Extension.rust-stable/x86_64/26.08`. GTK Lush crates also have the `invowk cmd gtk-lush msrv` lane so their independently adoptable surface cannot drift ahead of the workspace floor.

   **Front-end threads.** `heavy.sh`'s wrapper passes the unstable `-Zthreads=N` to every dev unit of the checkout ("Compiler parallelism"), and upstream is renaming it (`--jobs-frontend`, then a stable `-j`). `invowk cmd check rustc-frontend-threads` compiles a crate through the wrapper with the pinned rustc; run it with `RUSTUP_TOOLCHAIN=<new pin>` before moving the pin (1.99.1 and 1.100.0 pass), and switch the wrapper to the new option in the same change if it fails.

   **Version policy.** Some releases are never pinned, whatever the extension ships:
   - **Never Rust 1.99.0.** It miscompiles FFI `bool` returns on x86_64 (rust#163911, fixed in 1.99.1). LushText has no `extern "C" fn … -> bool` today (gtk-rs passes `gboolean`, an `i32`), but the miscompile is silent, so no build of the shipped binary may use that compiler. **1.99.1** is the floor of any 1.99 pin. If Flathub moves `rust-stable//26.08` to 1.99.0, the pin does **not** follow: LushText stays on the current pin and waits for an extension that ships 1.99.1 or later.
   - **The shipped 1.98.0 lacks the 1.98.1 fix** for a vtable miscompile reported against a boxed `async` service (rust#161441). LushText's exposure is low, because it has no `async` services; a change that introduces one while the pin is 1.98.0 must re-check that issue first.

   **Exceptions to "every CI toolchain step pins 1.98.0".** The nightly lanes (Kani's own nightly, fuzz smoke, the GTK Lush public-API snapshot) and the weekly **advisory next-stable lane**, `.github/workflows/next-stable.yml`. That lane runs `cargo +stable clippy --workspace --all-targets --all-features --locked -- -D warnings` on the latest stable toolchain, weekly and on manual dispatch. It prints the version it tested, and it names `+stable` explicitly, because otherwise `rust-toolchain.toml` would pin it back to 1.98.0. It never runs on pull requests or pushes and is not a required check. Its failures are advisory: whoever reads one fixes the churn with APIs available at the 1.98 MSRV (as `rust-1-100-adoption` did for Clippy 1.100's `map_unwrap_or` sites) or records why not.

## Compiler parallelism

`scripts/heavy.sh` sets each heavy command's compiler parallelism once it
holds `LOCK` ([measurements and reasons](../../docs/memorials/2026-11-17-compiler-front-end-threads.md)):

- **Alone** (it is the only shared holder of `LOCK` in `/proc/locks`, which
  sees the host and every toolbox): `CARGO_BUILD_JOBS` = its CPUs, at most
  16, and **8** front-end threads. **Sharing the machine**:
  `CARGO_BUILD_JOBS=4` and 1 thread. A command whose `--mem` cap is below
  the 12G default keeps 4 jobs and 1 thread too, since that cap was sized for
  them. For `heavy.sh --envelope <size>` the envelope size is the cap. A nested `heavy.sh` keeps what the outer one set; one inside a
  measurement takes the shared setting. The policy is
  the pure `heavy_parallelism`; its table is in `heavy.sh --self-test`.
- The threads go to the checkout's own crates through
  `scripts/rustc-frontend-threads.sh`, installed as `RUSTC_WRAPPER` and
  chained to the wrapper cargo would otherwise run
  (`scripts/next-rustc-wrapper.py`). It adds `-Zthreads=N` with
  `RUSTC_BOOTSTRAP=<crate name>` only to unoptimized units (no `-C opt-level`
  other than 0) of crates under the checkout, compiled by `rustc` or
  `clippy-driver` (no `--cap-lints`, `--crate-name` equal to
  `CARGO_CRATE_NAME`): dependencies, build-script probes, `kani-compiler`,
  the mutation passthrough and every release or bench unit — what ships and
  what a timing verdict measures — stay on the sequential front end.
- **Never set `RUSTC_BOOTSTRAP=1` globally**, in `rustflags`, `[env]` or the
  environment: anyhow, thiserror and proc-macro2 probe for it and compile
  nightly-only code into the dependencies. A committed `.cargo/config.toml`
  is not the place either: it reaches CI, release, Snap and the Flatpak tree.
- The wrapper is invisible to cargo's fingerprints, so turning it on or off
  rebuilds nothing. rustc's incremental cache does track whether unstable
  options are on, so the wrapper keeps the bootstrap at one thread and only
  the count varies. A build outside `heavy.sh` (an IDE, a plain `cargo`) in
  the same build directory has no bootstrap, so the first build after
  switching between the two redoes the workspace crates' incremental state
  once.
- `LUSHTEXT_RUSTC_FRONTEND_THREADS=0` from the caller turns the wrapper into a
  passthrough for one command; other inherited values are replaced.
- Lanes with their own caps keep their own job counts: Kani's compile phase
  (`KANI_BUILD_JOBS`, 4; every job is a `kani-compiler`), proof-strength's
  Kani arm (`PROOF_STRENGTH_KANI_BUILD_JOBS`, 4) and tests arm, the mutation
  slots, the widget shards' shared build (`--build-jobs`, 4) and the
  responsiveness build (`RESPONSIVENESS_BUILD_JOBS`).
- The 16-job ceiling is the largest measured: the whole workspace cold with
  sccache off peaked at 9.5 GiB, inside the default 12G cap. Raising it, or
  the thread count, needs new peaks and an update here.
- The answer to "how many front-end threads" is 8, and only while a command
  is alone: one long holder of `LOCK` (a detached Kani shard, `invowk cmd test`)
  puts every other command back on 4 jobs and 1 thread. A command that started
  alone keeps 16 jobs while others start beside it; if widget shards turn
  `FLAKY` in such a window, that overlap is the first lever.
- Each worktree runs its own copy of `heavy.sh`: a worktree branched before
  this change gets it by merging `main`.
- `invowk cmd check rustc-frontend-threads` (in `invowk cmd check policy`) shellchecks the
  wrapper, runs its fake-compiler self-test and the resolver's self-test.

## SonarQube Cloud Scope

`sonar-project.properties` is a maintained CI contract. Any change that adds,
removes, renames, or materially changes a source-bearing directory, workflow
family, script family, build/packaging surface, generated-output directory,
local cache/artifact root, or intentional Sonar suppression must review and
update `sonar.sources`, `sonar.exclusions`, and any
`sonar.issue.ignore.multicriteria` entry in the same change.

Keep `sonar.sources` explicit and code-focused: Rust crates, scripts,
workflows, packaging/build inputs, resources, and root build/configuration
files. Do not let broad repo-root scanning pull in docs, agent guidance,
archived OpenSpec changes, local worktrees, proof/smoke artifacts, generated
vendoring data, or build output.

When the first scan after a scope or suppression change reports new issues,
triage them before marking the Sonar work complete: fix actionable findings, or
add a documented rule-and-resource-scoped suppression with a project-specific
rationale. Blanket ignores without a concrete first-scan finding are not
allowed.

`invowk cmd sonar local` (`scripts/sonar-local.sh`) is also the CI verifier after the
scan upload. On a pull request it checks that pull request's analysis:
`.github/workflows/sonarqube.yml` passes `SONAR_PULL_REQUEST` and
`SONAR_EXPECTED_REVISION` as the PR **head** SHA, because SonarQube Cloud
records a pull-request analysis against its head commit, never the merge ref
`github.sha` names. Branch runs keep `github.sha`. Locally,
`SONAR_PULL_REQUEST=<n> invowk cmd sonar local` reads one PR. When
`api/project_pull_requests/list` omits an analyzed PR, the verifier falls back
to the latest successful REPORT task's scanner context, which is why the scan
step passes `sonar.scm.revision` explicitly.

## Adding Dependencies

1. Add to `[workspace.dependencies]` in root `Cargo.toml`.
2. Reference with `{ workspace = true }` in crate `Cargo.toml`.
3. Run `cargo hakari generate` to update workspace-hack.
4. Verify gtk-rs version alignment if adding any gtk/glib/gio/pango crate (`rust.md`, "Version Alignment").
5. Run `invowk cmd flatpak cargo-sources` to regenerate `build-aux/cargo-sources.json` for Flatpak.

Adding a new internal workspace crate still requires `cargo hakari generate`
and `Cargo.lock` review. Run `invowk cmd flatpak cargo-sources` whenever the lockfile or
external dependency set changes in a way that affects Flatpak vendoring; if
the generated `build-aux/cargo-sources.json` stays byte-identical, note that
in the verification summary.

### Dependency cooldown

Refresh the lockfile with **`invowk cmd dev update-deps-cooldown`**, never a bare
`cargo update`. It runs five steps and stops at the first failure:

1. `cargo +1.100.0 update` with `CARGO_REGISTRY_GLOBAL_MIN_PUBLISH_AGE="7 days"`
   (no release younger than a week is chosen) and
   `CARGO_RESOLVER_INCOMPATIBLE_RUST_VERSIONS=fallback` (the workspace's
   `resolver = "2"` is not MSRV-aware, so the fallback to versions whose
   `rust-version` the 1.98.0 MSRV satisfies is asked for explicitly);
2. `cargo hakari generate`;
3. `invowk cmd flatpak cargo-sources`;
4. `cargo +1.98.0 check --workspace --all-targets --all-features --locked`,
   which proves the refreshed graph builds with the pinned compiler;
5. the whole dependency policy, `cargo deny check advisories bans sources licenses`.

It fails with a clear message when the 1.100.0 toolchain is missing.

- **Environment variables only.** The cooldown lives in the target's
  environment, never in `.cargo/config.toml`: cargo 1.98 warns on the unknown
  `registry.global-min-publish-age` key on every command. `cargo install`
  ignores the cooldown, so a tool installed that way is not covered by it.
- **Exceptions.** Cargo has no per-package override, and
  `CARGO_RESOLVER_INCOMPATIBLE_PUBLISH_AGE=allow` drops the cooldown for every
  crate, so it is never used. A release needed before its week is up is taken
  **after** the cooldown run, without the cooldown, with
  `CARGO_RESOLVER_INCOMPATIBLE_RUST_VERSIONS=fallback cargo +1.100.0 update -p <crate> --precise <version>`,
  followed by steps 2–5. Record the exception here with its reason, versions,
  command and expiry (publish time plus seven days). Until it expires,
  `invowk cmd dev update-deps-cooldown` fails at step 1 with Cargo's "too new" message,
  which is accepted and expected.
- **Duplicate majors.** `multiple-versions = "deny"` stays. A duplicate that no
  LushText manifest can unify (an upstream crate moved to a new major while
  others still use the old one) gets a version-scoped `skip` entry in
  `deny.toml` (`{ crate = "<name>@<major>", reason = … }`) whose reason names
  the lagging crates and the condition for removing it. A `--precise` hold on
  the newer side is not used for this: the next cooldown run undoes it and it
  keeps upstream fixes out.
- **New licence, advisory or source.** A refresh that fails one of these
  stops; it is never waved through. A new licence is added to
  `[licenses] allow` only if it is compatible with distributing a
  GPL-3.0-or-later application, with a `deny.toml` comment naming the crate
  that brought it; otherwise that crate is held with `--precise` and the hold
  recorded. An advisory is fixed by a newer release or a `--precise` hold; an
  `[advisories] ignore` entry needs a reason and a removal condition. Every
  source stays crates.io. (`zlib-rs`, licence `Zlib`, is in `Cargo.lock` but
  outside cargo-deny's graph for the configured targets; `cargo-sources.json`
  still vendors it, which is accepted: `Zlib` is GPL-compatible, and a
  vendored but unbuilt crate is not distributed in the binary.)
- **Side lockfiles.** `fuzz/Cargo.lock` depends on `lushtext-ui` by path and
  inherits the workspace's manifest floors, so it is refreshed with step 1's
  command in `fuzz/` in the same change (before any floor moves past what the
  cooldown allows), checked with
  `cargo +1.100.0 metadata --locked --format-version 1 --manifest-path fuzz/Cargo.toml`.
  `fixtures/gtk-lush-adoption/stock-settle/Cargo.lock` is refreshed the same
  way. `formal/models/Cargo.lock` serves the standalone `formal/models/`
  workspace (`stateright-journal` depends by path on `lushtext-model` and
  `lushtext-services`, and `tasks-concurrency` depends on `gtk-lush-tasks`)
  outside the root workspace and Flatpak cargo-sources: refresh
  `formal/models/Cargo.lock` and check it with
  `cargo metadata --locked --format-version 1 --manifest-path formal/models/Cargo.toml`
  in the same change whenever dependencies or floors of `lushtext-model`,
  `lushtext-services`, or `gtk-lush-tasks` change.
  `formal/evaluation/stateright/Cargo.lock` is disposable, local-only
  evaluation tooling and is left alone.

**Current exceptions:**

- **sourceview5 / sourceview5-sys 0.11.3** (`rust-1-100-adoption`, 2026-11-14).
  Published 2026-11-14 08:57 UTC; the cooldown held them at 0.11.2. Reason:
  0.11.3 contains LushText's upstream fix (sourceview5-rs#19, !42), so
  `SearchContext::replace_all` returns `Result<u32, glib::Error>` and no longer
  panics when nothing matches, which retires the one `unsafe` FFI block in
  `ui/search_bar/execution.rs`; the workspace floor is therefore `"0.11.3"`.
  Applied after the cooldown run, in the root workspace and in `fuzz/`:
  `CARGO_RESOLVER_INCOMPATIBLE_RUST_VERSIONS=fallback cargo +1.100.0 update -p sourceview5 -p sourceview5-sys --precise 0.11.3`.
  **Expires 2026-11-21 08:57 UTC.** Until then `invowk cmd dev update-deps-cooldown`
  fails at step 1 with `failed to select a version for the requirement
  sourceview5 = "^0.11.3"` / `version 0.11.3 is too new (published … ago,
  minimum age 7 days)`, and leaves `Cargo.lock` untouched. After the expiry
  the target runs normally; delete this entry then.

The same refresh found that sourceview5 0.11.2 made `View` implement
`gtk::Accessible` only under a `gtk_v4_*` feature (0.11.0 did unconditionally),
so the workspace dependency enables `gtk_v4_18`; see the comment in the root
`Cargo.toml`.

## GTK Lush Family Foundation

GTK Lush family crates live under `crates/gtk-lush/<member>` and must stay
independently adoptable leaf crates. They are current in-tree LushText platform
APIs; use the family lanes while working on them: `invowk cmd check gtk-lush-policy`,
`invowk cmd gtk-lush adoption`, `invowk cmd gtk-lush adoption-lab`,
`invowk cmd gtk-lush stock-fixtures`, `invowk cmd gtk-lush matrix`,
`invowk cmd gtk-lush doctests`, `invowk cmd gtk-lush examples`, `invowk cmd gtk-lush msrv`, and
`invowk cmd gtk-lush api-advisory`.

`invowk cmd check gtk-lush-policy` (in `invowk cmd check policy`, with `--self-test`) fails on
missing family scaffolding, missing MIT/Apache license metadata, missing SPDX
headers (including `tests/` and `benches/`), `scripts/tooling-pins.toml` `[gtk_lush]` (`packages` /
`crates`) drift, missing `publish = false` or workspace metadata on
internal tools (`cargo-gtk-proof`, `gtk-lush-adoption-lab`, `crates/gtk-axioms`),
LushText or internal-tool (`workspace-hack`, `cargo-gtk-proof`,
`gtk-lush-axioms`) dependencies in family crates, or runtime dependencies
between GTK Lush family crates; internal `publish = false` tools
(`cargo-gtk-proof`, `gtk-lush-adoption-lab`) share `workspace-hack` to unify
dependency features. `invowk cmd gtk-lush matrix` (also in
`invowk cmd check policy`, with `--self-test`) fails if the adoption lab, stock
fixtures, matrix (including file existence of all `standalone_example` and
`stock_fixtures` paths plus `gtk-lush-adoption-lab` workspace inheritance),
evidence documents, ignored artifact roots, or one-crate fixture dependency
contracts drift. `gtk-lush-doctests` and `gtk-lush-adoption-lab` run under
`scripts/with-temp-scope.sh`; `gtk-lush-doctests` and `gtk-lush-examples` cover
what `nextest` does not exercise.

`gtk-lush-api-advisory` runs `cargo-semver-checks` and `cargo-public-api`
snapshots in advisory mode on scheduled/manual CI triggers (`schedule` /
`workflow_dispatch`) and locally via `invowk cmd gtk-lush api-advisory` while GTK Lush
remains an internal platform. A missing published baseline may produce advisory
output, but missing tools, command rot, or missing/empty public API snapshots
are infrastructure failures, and the lane must leave inspectable public API
snapshots. Once a crate publishes, its semver/public-API job must become
blocking for that crate. `invowk cmd check cargo-public-api-install` stays active in
both `invowk cmd check policy` and CI `Lint`.

CI installs `cargo-public-api` through `scripts/install-cargo-public-api.sh`,
not `cargo install --locked cargo-public-api`: 0.52.0 (the newest release)
locks `openssl-sys` 0.9.88, which refuses the Fedora 45 image's OpenSSL 4. The
script downloads the crate, checks it against `CARGO_PUBLIC_API_SHA256`, raises
exactly one lockfile entry, `openssl-sys`, to
`CARGO_PUBLIC_API_OPENSSL_SYS_VERSION`, refuses any other lock change, and
installs with `--locked` from the crate. The job also installs
`libcurl-devel`, so `curl-sys` links the image's libcurl: its bundled curl
8.10.1 does not compile against OpenSSL 4, and either half alone fails.
**Retirement:** drop the override (and `libcurl-devel`, if nothing else needs
it) once a release locks `openssl-sys >= 0.9.114` and a `curl-sys` that builds
there. The script enforces it: it fails when the crate's own lock already pins
`openssl-sys` at or above the override, so the first such version bump is red
until the override is removed. `invowk cmd check cargo-public-api-install` (in
`invowk cmd check policy`, and a step of the advisory job itself, since CI runs no
`check-policy`) self-tests the script offline, with a fake crate and a fake
`cargo`. To reproduce the CI install, run the script in a `fedora:45`
container with the three variables from `ci.yml`.
Governance and publication gates are in `crates/gtk-lush/GOVERNANCE.md`.

## Property Testing

- Framework: `proptest`, wired for the property-test targets across `lushtext-model`, `lushtext-services`, `lushtext-ui`, `gtk-lush-settle` (`--lib`), and `gtk-lush-widgets` (`tests/properties.rs` plus crate-internal `--lib` properties in `slice_geometry.rs` and `scroll_request.rs`)
- Feature: `property-tests` per crate (implies `test-utils` in `lushtext-services` and `lushtext-ui`, because the suite seeds bodies through the test-only fixture modules; honors `LUSHTEXT_PROPTEST_CASES`, bounded `1..=4096`)
- Targets: `cargo nextest run -p lushtext-model -p lushtext-services -p lushtext-ui -p gtk-lush-widgets --features property-tests --test properties --profile property`, `cargo nextest run -p gtk-lush-widgets --features property-tests --lib --profile property`, and `cargo nextest run -p gtk-lush-settle --features property-tests --lib --profile property`
- `invowkfile.cue` commands: `invowk cmd test prop` (64 cases per property, the CI-safe default), `invowk cmd test prop-deep` (`PROPTEST_DEEP_CASES=1024` or `--cases 1024` for a manual or scheduled pass)
- Regression files: `crates/lushtext-services/proptest-regressions/properties.txt`, plus module-scoped `.txt`/`.proptest-regressions` files in `crates/lushtext-model` and `crates/lushtext-ui`
- Docs: `docs/property-testing.md`

The property target is guarded by `required-features = ["property-tests"]` and
must stay outside default non-widget nextest and default mutation runs. Do not
raise the default case count to investigate one broad invariant; tighten the
generator or use the deep lane. Use it for pure deterministic invariants over
bounded generated data and tiny deterministic tempdir-backed service fixtures,
never for GTK widget construction, compositor behavior, D-Bus/portal state,
file chooser flows, watcher timing, or live session behavior.

**Fixture gating.** Both fixture modules, `services::filesystem::fixture` and
`services::draft_service::fixture`, compile only under
`#[cfg(any(test, feature = "test-utils"))]`. `test-utils` is never a default
feature, and no shipping build (the `lushtext` `[dependencies]`,
`build-aux/cargo.sh`, the Flatpak manifest, Snap) enables it, directly or
through a feature that implies it (the check resolves those from the
manifests). The raw backend operations only the filesystem fixture uses live in
one gated `sys::fixture_ops` module. `invowk cmd check filesystem-boundary` enforces
all of that, and CI's lint job runs `cargo check -p lushtext --bins --locked`
with default features, the build that fails if production names a fixture.
Unit tests get the fixtures from `cfg(test)`, the `lushtext` tests from their
dev-dependency feature, and every benchmark command passes
`--features test-utils`.

Failure-path fixtures use per-invocation fault seams, never ambient Unix
permissions ([`testing.md`](./testing.md)); see the Replace/Undo
after-metadata hook registry for a seam keyed by operation target that returns
cleanup ownership from registration.

**The conformance tap is the durable-write injection seam.**
`services/filesystem/backend_tap.rs` (`cfg(any(test, feature =
"test-utils"))`; inline no-ops otherwise, and its marker strings are on the
crash-recovery smoke's no-kill-point list) records every action of every
`protocol_drive::drive` run and every fallible `sys.rs` primitive, and injects
typed backend errors, before-action hooks and crashes (`resume_unwind`, no
panic hook) through a `TapPlan` installed on the calling thread
(`tap::install`, uninstalled by its guard). New durable-write fault tests
address it (by protocol run and action ordinal, by destination, scope-wide by
call index, or by action name), never a new thread-local. A new fallible
primitive in `sys.rs` goes through `tap::call`, or the pin in
`backend_tap/tests.rs` fails.

**Conformance properties** (`verify-shell-conformance-against-proven-cores`,
`extend-shell-conformance-replace-and-history`).
`crates/lushtext-services/src/instrumentation/conformance/` (`write_shell.rs`,
`draft_service.rs`, `replace_shell.rs`, `local_history.rs`) holds drivers that
take a caller-owned root and the operations to run, and name neither `proptest`
nor `tempfile`; strategies, each case's `TempDir`, the 256-iter / 45 s shrink
budget (`max_shrink_iters = 256`, `max_shrink_time = 45_000`), and the deterministic
reach-floor tests live in `crates/lushtext-services/tests/properties/`
(`shell_conformance_write.rs`, `shell_conformance_drafts.rs`,
`shell_conformance_replace.rs`, `shell_conformance_local_history.rs`). Operations
are generated **enabled-indexed**: an index picks one of the actions the run (or
the model) enables, modulo their count, so every script is valid and proptest's own
shrinking stays sound. A shrunk divergence is committed as a failing deterministic
`#[test]` before its fix.

## Formal Verification (Kani)

Which shards a change runs, and when, is decided by
[`verification-runs.md`](./verification-runs.md); harness placement and style
are in [`testing.md`](./testing.md). This section covers the lane.

- **Tool.** Kani is the programme's primary verifier
  (`docs/next/formal-verification.md` §2), supplemented by the surgical Miri
  UB lane and the promoted Track B2 concurrency/state-space lanes in
  `formal/models/` (`stateright-journal` over live `journal_model.rs` via
  non-shipping `lushtext-services` feature `formal-models`, and
  `tasks-concurrency` using `stateright 0.31.0` + `loom 0.7.3` over
  `gtk-lush-tasks`). Do not add another specification language without a
  recorded maintainer decision. The remaining disposable evaluation models in
  `formal/evaluation/` run only through the local-only
  `invowk cmd formal eval` (`invowk cmd kani formal-eval` alias;
  `--target verus-*`, `esbmc-*`, `b2-shared`, `b2-tasks`, `b2-all`,
  `asan-probe`, `phase-b-all`, where `b2-shared`/`b2-tasks` now delegate to
  `scripts/formal-models.sh`; run directly, never inside one `heavy.sh`: the
  script wraps each build/check in its own `heavy.sh --mem 16G` call), which
  is never a prerequisite of `invowk cmd check`, `invowk cmd check policy`,
  `test`, `kani`, or `end-user-smoke`. Standalone packages under
  `formal/evaluation/` (`verus/proofs`, `verus/drift`) and `formal/models/`
  stay excluded in the root `Cargo.toml`.
- **Promoted Stateright and Loom lanes.** `invowk cmd formal stateright`
  (`--full` for exhaustive 8-step `SingleWindowScope`) and
  `invowk cmd formal loom` run `scripts/formal-models.sh` with `1..=4`
  bounded worker threads, an isolated `target/formal-models` directory, and a
  `16G` `with-memory-cap.sh` scope (`formal-concurrency.yml` on path-filtered
  PRs/pushes plus weekly/manual `--full`). `invowk cmd check formal-models-policy`
  and `invowk cmd check formal-models-lane` (in `invowk cmd check policy`)
  verify that `formal/models/` stays excluded from root `Cargo.lock` and
  that the `formal-models` feature never enters shipping builds (`cargo check
  -p lushtext --bins --locked`, `cargo-sources.json`, `workspace-hack`).
- **Pin.** `[rust].kani_version` in `scripts/tooling-pins.toml`, currently `0.68.0` (CBMC 6.11.0), is
  the only copy: `.github/workflows/kani.yml`'s `shards` job derives it from
  the `invowkfile.cue`. Kani pins its own nightly, independent of
  `rust-toolchain.toml`; upgrades are deliberate. Install with
  `cargo install --locked kani-verifier --version 0.68.0 && cargo kani setup`.
  `cfg(kani)` is a declared expected cfg, so ordinary builds, Clippy and tests
  compile none of the harnesses.
- **Lane.** `invowk cmd kani` runs every harness, shard by shard, through
  `scripts/kani-shards.py` with its own `KANI_TARGET_DIR` (`target/kani`), and
  fails when the installed Kani is not the pinned version or any harness
  fails; `invowk cmd kani --shard <shard>` runs one shard
  (`scripts/kani-shards.py list`). Kani cannot run two jobs on one target
  directory. It runs with `CARGO_INCREMENTAL=0`: Kani's units sit in the
  build dir's own target-triple tree, which no other build shares, and an
  incremental cache there (22 MB per `gtk-lush-widgets` compile, 355 MB per
  `lushtext-ui` one) bought a 12% faster rebuild (design D3 of
  `reduce-build-disk-writes`).
- **Memory.** The run executes inside a memory-capped systemd user scope
  (`scripts/with-memory-cap.sh`, `KANI_MEMORY_MAX`, default `16G`, no swap,
  each process held to 7/8 of the cap in address space), admitted into the
  host-wide `user-lushtext-heavy.slice`; the wrapper's header documents
  admission, the desktop reserve, nested in-place runs and the scope settings.
  The `user-` prefix nests that slice under the user manager's `user.slice`
  (`user.slice/user-lushtext.slice/user-lushtext-heavy.slice`), so heavy work
  inherits the toolboxes' CPU policy from the host's CPU tooling (CST: its
  cpuset, `CPUWeight=30`, and the idle class on CPUs 12-23 during a game); the
  wrapper sets no CPU property. Every scope checks its own placement before its
  command runs (under both slices, affinity within the inner `user.slice`'s
  effective cpuset) and exits 78 otherwise. Admission also counts the legacy
  `lushtext-heavy.slice`, where copies of the wrapper from before the rename
  still start scopes, and never touches it. One risk is recorded, not changed:
  systemd-oomd's per-slice pressure kill (80% for 20 s) on the inner
  `user.slice` now sees our scopes' pressure, and its candidates include the
  toolbox containers; a thrashing heavy scope is normally the one killed, and
  each scope's no-swap cap makes the kernel kill inside it first, so an oomd
  kill of a toolbox is traced to here. Agents run the lane as
  `scripts/heavy.sh --envelope 16G -- invowk cmd kani`, which gives the run its
  `KANI_MEMORY_MAX` of 16G (`heavy.sh -- invowk cmd kani` runs it in place in
  `heavy.sh`'s default 12G scope, and `--mem none` is refused by the recipe's
  preflight); an envelope's sub-slice is seen by systemd-oomd like a scope.
  Any command
  run under the wrapper sizes its own parallelism to fit the cap (Kani keeps
  `cargo -j 4` through `KANI_BUILD_JOBS` whatever `heavy.sh` set, at most 4
  test threads), one capped heavy run per agent at a time. A run that
  hit the cap is discarded, and hitting it is a finding to fix by the fit
  order, never a reason to raise it; do not retry a harness that hits the
  limit, shrink its bounds first. Locally the wrapper refuses to run uncapped
  when no user manager exists (`KANI_MEMORY_MAX=none` opts out explicitly); CI
  containers run uncapped under the shard budget.
- **Shards.** Every harness belongs to exactly one shard, and
  `invowk cmd check kani-shards` (in `invowk cmd check policy`, no Kani needed) fails when
  a harness anywhere under `crates/` matches no shard or several. The
  workflow's `shards` job builds its matrix from
  `scripts/kani-shards.py github-outputs`; CI runs one shard per matrix job in
  `.github/workflows/kani.yml` (Fedora 45 container, `timeout-minutes: 30`).
- **Shard gates and budgets.** Each `SHARDS` record carries a `gate`
  (`pull-request` or `scheduled`) and its measured CI runner budget
  (`ci_minutes`, `ci_peak_gib`, and `measured_in`, the run ids it came from;
  developer-machine timing does not count). Pull requests and pushes to `main`
  run only the `pull-request` shards; the weekly schedule and
  `workflow_dispatch` run every shard. `invowk cmd check kani-shards` fails when a
  shard is unmeasured, over 25 minutes, over 12 GiB, or gated `pull-request`
  while over 15 minutes. A record **pending dispatch** may hold a local figure
  only as `PENDING DISPATCH (owed by <change>)`, and the check fails on a
  pending record (`PENDING DISPATCH` or `provisional`) whose owner is not an
  active directory under `openspec/changes/`, so the commit that archives a
  change still owing a figure fails its hook. Record a budget from a
  dispatched run, the larger of two (when to dispatch, and who reads the
  runs: [`verification-runs.md`](./verification-runs.md), "Kani"); when a
  shard breaks a margin, fit it by
  the order in [`docs/runbooks/kani-shards.md`](../../docs/runbooks/kani-shards.md)
  (split, then solver, then a recorded bound reduction). Never raise
  `timeout-minutes` instead. The Kani install is cached on `[rust].kani_version` (`KANI_VERSION`).
- **Counterexamples** are triaged like a failing test: decide whether the code,
  the stated domain, or the envelope is wrong, and record the outcome in the
  programme record.
- **Shared environment models.** A model the harnesses and a conformance
  driver both run lives beside its core, outside `kani_proofs.rs`
  (`write_protocol/disk_model.rs`, `draft_service/journal_model.rs`,
  `replace/protocol/env_model.rs`): every
  choice is an argument or goes through a `Choices` trait, which the
  harnesses answer with `kani::any()`/`kani::assume` and the drivers with
  what the real backend or service did. Such a module is excluded from the
  mutation scope and listed in `NOT_ORACLE_MODULES`. The journal fault domain
  (`Fault { None, BeforeEffect, AfterEffect }`) covers before-effect errors and
  after-rename/dir-sync failures. A divergence between a shell and its model is
  classified (shell, environment model, or core defect) and recorded in the
  programme record.
- **Surgical Miri UB lane.** `invowk cmd formal miri` (`scripts/run-miri.sh`)
  runs Miri under both Stacked and Tree Borrows on pure/SIMD scopes (`simd`
  with `-C target-feature=+avx2,+popcnt` and `health_avx2.rs`'s `#[cfg(miri)]`
  anti-false-green guard; `model`; `services` with `-Zmiri-disable-isolation` and
  FFI/syscall/exhaustive skips), using `[rust].miri_toolchain` in
  `scripts/tooling-pins.toml` (`MIRI_MEMORY_MAX`, default `12G`), unsetting
  `RUSTC_WRAPPER` / `CARGO_BUILD_RUSTC_WRAPPER`, and isolating `target/miri`.
  Scheduled weekly and path-filtered on PRs/`main` via
  `.github/workflows/miri.yml`; self-tested offline in
  `invowk cmd check miri-lane`.
- **Proof strength.** `ORACLES` in `scripts/kani-shards.py` maps every
  Kani-checked module (optionally scoped to named functions) to its harnesses,
  cheapest first, with each harness's measured local seconds and a `ci` or
  `local` tier; `NOT_ORACLE_HARNESSES` and `NOT_ORACLE_MODULES` name the
  deliberate exceptions with reasons. `invowk cmd check kani-shards` fails when an
  oracle harness is missing, a harness is in no oracle list and not excepted,
  or a harness file imports from a module that is neither, so a new harness is
  added to both tables. `invowk cmd kani proof-strength` (`scripts/proof-strength.py`,
  `docs/mutation-testing.md`; `PROOF_STRENGTH_MEMORY_MAX`, default `16G`,
  started as `scripts/heavy.sh --envelope 16G -- invowk cmd kani proof-strength ...`) runs
  the module's mutants against those harnesses in a disposable worktree,
  `<checkout-cache>/proof-strength/wt` in the build cache root (results stay in
  `target/proof-strength/results`). The Kani arm pins its build dir inside the
  worktree with `CARGO_INCREMENTAL=0`; the tests arm runs `cargo mutants
  --in-place` in the same clean worktree, without `--jobs`, with its own pinned
  build and target dirs, workspace crates out of sccache and the per-test
  address-space limit. A `target/proof-strength/wt` left by an earlier version
  is safe to delete (`./scripts/proof-strength.py clean` only removes the
  current default). It is a measurement lane, not a gate. A survivor is triaged in the programme
  record: a real defect is fixed failing-first; a missing property gets an
  assertion or a harness in the owning shard, re-measured against the shard's
  budget.

## GTK Axioms and Toolkit Updates

The ledger's isolated probes live in the workspace verification crate
`gtk-lush-axioms` (`crates/gtk-axioms/`, `publish = false`, outside
`crates/gtk-lush/`), with one unified sample binary `examples/sample.rs`
(`--axiom <id>`) covering every probe via modular builders under
`examples/sample/`. Its `tests/axiom_probes.rs` integration test (`harness = false`)
runs every probe under `gtk-lush-proof-harness`, so `.config/nextest.toml`
excludes `binary(=axiom_probes)` from nextest's default filter.

```
invowk cmd gtk-axioms                          # axiom_probes + representative sample --check smokes, private headless Mutter (CI job `GTK Axioms`)
invowk cmd gtk-axioms sample --axiom A9           # interactive sample on the current desktop, for a person to watch
invowk cmd gtk-axioms sample --axiom A9 --check   # that sample's headless verdict (exit 0 holds, 1 violated, 2 fixture invalid)
invowk cmd gtk-axioms runtimes                 # LOCAL ONLY: sample checks inside each installed GNOME SDK (50 floor, 51 shipped, nightly); GTK_AXIOMS_ONLY=A28,A79 for a subset
invowk cmd check gtk-axioms                    # (in check-policy) ledger, catalogue, probes, unified sample registry agree
```

**Slow probes.** The runner and a sample's `--check` skip a probe marked `slow`
unless `GTK_LUSH_AXIOMS_INCLUDE_SLOW=1`, printing `skipped (slow): <id>`. Local
`invowk cmd gtk-axioms` and `invowk cmd gtk-axioms sample` default it to `1`; the
`GTK Axioms` PR jobs run with `0`; the nightly
`.github/workflows/responsiveness-smoke.yml` runs with `1`. A92 is marked slow.
The text probes build GtkTextView, Pango and GtkSourceView fixtures, so the
`GTK Axioms` jobs install `gtksourceview5-devel`.

A sample's `--check` refuses with exit 77 unless `GTK_LUSH_AXIOMS_HEADLESS=1`,
which only the headless wrapper sets. `--help`/`-h` print the usage and exit 0,
and any argument a sample does not know prints the usage and exits 2, both
before GTK starts (`gtk_lush_axioms::classify_sample_args`, `support::guard`).

**Warning scan.** `scripts/run-gtk-axioms.sh` fails the lane on **any**
`WARNING`, `CRITICAL`, `Broken pipe`, `cannot remove`, or `MESA: error:` line
in the probe or sample output, whatever process printed it, except the private
session's own `dbus-daemon` / `libmutter-Message` / EGL lines, mutter's
sliced-pipeline line, and the shared "headless session services" family its
`BENIGN_NOISE_REGEX` reads from `scripts/smoke_warning_classifiers.py
--print-regex headless-session-services` (no copy of the family lives in a
runner; `invowk cmd check session-hygiene` fails one). The runtimes lane runs every
SDK sandbox with `--no-session-bus --no-a11y-bus --no-documents-portal`
(`SANDBOX_FLAGS`). `./scripts/run-gtk-axioms.sh --self-test` (in
`invowk cmd check gtk-axioms`) asserts the benign lines pass and each defect class
fails; a new class gets a case there, never a wider benign list
([why](../../docs/memorials/axiom-lane-warning-scan.md)). The scan is
streamed and bounded ("Bounded warning scans" under Dev Builds): the output
goes live to the caller, the counts and the runtimes summary read the kept
`{"axiom"…}` and `skipped (…)` lines (at most 1 MiB, an overflow fails the
run), and no log is written.

**Toolkit updates.** On any GTK, Libadwaita, GtkSourceView, Pango or GLib
version change — the CI Fedora container image, the shipped GNOME runtime in
the Flatpak manifest (51), the GNOME 50 source floor, the Snap `core26`
platform — run `invowk cmd gtk-axioms` **first**, before any other work. A failing
probe is an axiom change: never adjust a probe to match the new behaviour
first, and when the shipped runtime and the floor disagree, version-qualify the
entry rather than rewrite it (`invowk cmd check gtk-axioms` enforces the ledger
form). A classification of a toolkit warning
exists only while the shipped toolkit has the defect: the widget runner's
benign entry for GTK 4.24's `gdk_frame_timings_presented() called on
discarded frame.` (ledger A134) is removed in the change that brings a shipped
toolkit and CI image carrying GTK d2595c6b, which A134's `GTK >= 4.24` branch
then fails on. The steps are in
[`docs/runbooks/gtk-toolkit-update.md`](../../docs/runbooks/gtk-toolkit-update.md).
Interleaved `GTK_AXIOMS_ONLY` re-test rounds run through `scripts/measure.sh`.
A nightly verdict is a preview of the next adoption, never a ledger
restatement on its own.

**PipeWire and WirePlumber updates.** The session helper's WirePlumber
fragment (`crates/gtk-lush/proof-harness/src/session/wireplumber-quiet.conf`)
repeats module lists of the installed `/usr/share/wireplumber/wireplumber.conf`
(the `client-context` component and the main `context.modules`) to leave
module-rt out. On a PipeWire or WirePlumber version change, re-read those lists
against the new defaults and update the fragment and the version in its header
comment; then run one screencast session (`invowk cmd smoke visual-geometry`). A
changed default that loads module-rt, a hardware monitor or reaches rtkit
fails that run with `SESSION-HYGIENE:` lines, which is the intended signal.
On a WirePlumber update, also re-check the readiness signal the helper waits
for (`session::observe::wireplumber_policy_ready`): that
`/usr/share/wireplumber/scripts/session-services.lua` still sets the client's
`session.services` and lists `policy.linking.standard` in it, and that
`wireplumber.conf`'s component rules still order `support.session-services`
after every other component. A renamed service or property fails the first
screencast session before its command, with a `WirePlumber did not load its
linking policy` line and `pw-dump-not-ready.json` in its log directory.

## Fuzzing

- Framework: `cargo-fuzz`, isolated under `fuzz/`
- Feature: `lushtext-ui/fuzzing`
- Targets: `editor_bytes`, `markdown_preprocess`, `operation_script`
- `invowkfile.cue` commands: `invowk cmd fuzz list`, `invowk cmd fuzz corpus-replay`, `invowk cmd fuzz smoke`, `invowk cmd fuzz operation-smoke`
- Default tool: `cargo +nightly fuzz` (override with `CARGO_FUZZ=...`)
- Docs: `docs/fuzzing.md`

The fuzz project is excluded from the normal Cargo workspace. Default
`invowk cmd test`, nextest, property, widget, benchmark, and mutation lanes must not
invoke fuzz targets or corpus replay, and must not require fuzz-only
dependencies. CI runs stable corpus replay as its own job through
`invowk cmd fuzz corpus-replay`; coverage-guided `cargo-fuzz` smoke stays in
scheduled/manual lanes. Local fuzz smoke needs a nightly toolchain,
`cargo-fuzz`, and a C++ compiler for `libfuzzer-sys`.

Fuzz targets must stay deterministic and must not start GTK, construct widgets,
open file choosers, watch filesystems, use D-Bus/portals, or require a
compositor. `invowk cmd fuzz smoke` and `invowk cmd fuzz operation-smoke` run with explicit
run, time, and input-length bounds against temporary corpus copies (the
operation-script harness caps scripts at 32 operations); longer runs are manual
or scheduled with explicit budgets. `invowk cmd fuzz corpus-replay` must stay
read-only: no corpus mutation, no fuzz artifact or coverage writes, no
`cargo-fuzz`, no `libfuzzer-sys`, no sanitizer flags, no nightly, and no C/C++
compiler.

Do not add LibAFL unless a future OpenSpec change identifies a concrete need.
Minimize real crashes with `cargo +nightly fuzz tmin <target> <crash>` and fix
them with a minimized corpus seed, a deterministic regression test, or a
reviewed rationale for why no durable seed is appropriate.

## GResources

- **Dev builds**: `build.rs` in `lushtext-ui` compiles resources via `glib-build-tools`, embedded through `include_bytes!` in `lib.rs`.
- **Installed/Flatpak builds**: `resources/meson.build` compiles resources via `gnome.compile_resources()` and installs them to `$(pkgdatadir)/`. `lib.rs` loads the `.gresource` file from `LUSHTEXT_PKGDATADIR` at runtime, falling back to `include_bytes!`.
- **UI templates**: edit `resources/ui/*.blp`, then run `invowk cmd blueprint generate` and `invowk cmd check blueprint`. The generated `resources/ui/*.ui` files stay committed because every runtime, Meson, Flatpak, and Snap resource build consumes GtkBuilder XML; `blueprint-compiler` is a contributor and CI tool only. Unknown compile warnings are blocking. `invowk cmd blueprint lint` is curated advisory triage: promoted diagnostics stay clean and accepted findings are bounded by rule/file ceilings.

## GSettings Schemas

- Schema XML: `data/dev.cominotti.lushtext.gschema.xml`
- `build.rs` in `lushtext-ui` runs `glib-compile-schemas data/` to produce `data/gschemas.compiled` (gitignored), and skips it when `LUSHTEXT_PKGDATADIR` is set (the source tree may be read-only in Flatpak).
- `lib.rs::init_schema_dir()` sets `GSETTINGS_SCHEMA_DIR` to `data/` for dev builds. Installed builds use the system schema directory.
- Requires `glib-compile-schemas` on the build machine (from `glib2-devel` / `libglib2.0-dev`).

## Mutation Testing

- Framework: `cargo-mutants` 27.x, configured in `.cargo/mutants.toml`
- Test runner: `cargo nextest`, matching the non-widget CI lane
- Wrapper: `scripts/run-mutants.sh`
- `invowkfile.cue` commands: `invowk cmd mutants smoke`, `invowk cmd mutants diff`, `invowk cmd mutants full`, `invowk cmd mutants list`
- Output: `mutants.out` / `mutants.out.old` (gitignored)
- Docs: `docs/mutation-testing.md`

Mutation tests are local-only by default. The GitHub Actions workflow stays as
a re-enable template whose jobs are gated by the repository variable
`LUSHTEXT_ENABLE_MUTATION_CI=true`; leave it unset for normal CI.

The default scope is deterministic and decided by **convention, not
directory**: `examine_globs` covers `model/**`, `services/**`,
`crates/lushtext-ui/src/ui/**/policy.rs`, and the pure geometry/scroll
classification modules in `gtk-lush-widgets`
(`crates/gtk-lush/widgets/src/{slice_geometry,scroll_request}.rs`). A `policy.rs` module must contain no
`gtk4`, `glib`, `gio`, `libadwaita`, or `sourceview5` import; that purity is
what makes it eligible. Do not add GTK widget construction, live signal wiring,
file dialogs, or display-server-dependent code to the scope. The remaining
hand-listed UI entries and the `exclude_re` entries naming GTK adapter methods
retire when their workflow's pure logic lands in a `policy.rs`, never by being
widened. When pure policy relocates, mutation-coverage parity is required
evidence: record the generated and killed counts before and after the move via
`invowk cmd mutants diff`.

Default mutation runs omit `lushtext-ui/property-tests`. For survivor
triage `scripts/run-mutants.sh` accepts `MUTANTS_RE`, `MUTANTS_EXCLUDE` and
`MUTANTS_EXCLUDE_RE`. Keep `MUTANTS_LOCAL_JOBS=1` and small per-job thread caps
when the user has asked to keep Rust build pressure low.

**Local runs go in place in mirror slots** (`MUTANTS_MIRROR=1`, which the
`invowk cmd mutants smoke|diff|full` sets). The run syncs the checkout's tracked and
untracked, non-ignored files, uncommitted edits included and `.git` never, into
`MUTANTS_LOCAL_JOBS` (default 3) slots of a host-wide pool
(`<build-cache root>/mutants/slot-<k>`, `MUTANTS_POOL_SIZE`, default 3), and
each slot runs `cargo mutants --in-place` from its `src/` with its own fixed
`target/` and `build/`. Only bytes that differ are rewritten, so a warm slot
rebuilds only the members that changed; symlinks and the executable bit are
mirrored, and a symlink resolving outside the slot is refused. The checkout is
never mutated, and an interrupted mutant heals at the slot's next sync. Copy
mode used to cold-build one tree per job (5.2 GB each) into a new
`~/.cache/cargo-build/<hash>` that nothing deleted.

- **Slots are taken without waiting.** A slot is held by a non-inheritable
  `flock` on its `lock`, with an `owner` record; a stale record whose lock is
  free is replaced and reported. If no slot is free the run **exits 75** and
  names every holder; retry later, or with `MUTANTS_LOCAL_JOBS=1` once one
  slot is free. Waiting would hold `heavy.sh`'s shared lock and starve a
  pending measurement.
- **Parallelism is sharding.** cargo-mutants refuses `--in-place` together
  with any `--jobs` or `CARGO_MUTANTS_JOBS`, so N slots run `--shard i/N` side
  by side and mirror mode never passes a jobs count. A user `MUTANTS_SHARD`
  with more than one slot is refused. Static shards can finish unevenly.
- **One report.** The slots' reports are merged into the checkout's
  `mutants.out` (the previous one rotated to `mutants.out.old`): every slot's
  logs and diffs under `log/slot-<k>/` and `diff/slot-<k>/` (each shard
  restarts the `_001` suffixes and writes its own baseline), counters summed,
  and the exit status as cargo-mutants computes it (a failure status first,
  then 3 for timeouts, then 2 for missed mutants). One slot writes
  `mutants.out` directly.
- **Build state.** Each slot keeps incremental compilation in its own build
  dir (design D3: without it a mutant's build took 2.2x as long, past the 25%
  bar) and passes workspace crates straight to rustc (`RUSTC_WORKSPACE_WRAPPER`, a copy of
  `scripts/rustc-passthrough.sh` at one stable path, because Cargo hashes the
  wrapper's path into every member), so mutated crates never enter the shared
  sccache; dependencies still use it. A slot whose `build/` plus `target/`
  exceeds `MUTANTS_SLOT_MAX_GIB` (default 24, about twice a warm slot) is
  emptied before use.
- **A runaway test is stopped alone.** Every test process runs under
  `RLIMIT_AS` through a Cargo target runner
  (`scripts/test-address-space-runner.sh`, `LUSHTEXT_TEST_ADDRESS_SPACE`,
  default `4G`, derived from the unmutated baselines in
  `openspec/changes/archive/2026-11-15-reduce-build-disk-writes/evidence/address-space.md`); rustc,
  the linker, build scripts, nextest and cargo-mutants are not limited. A
  caught mutant whose log shows an allocation failure is listed in
  `mutants.out/address-space-caught.txt` and counted in the summary: it is
  still caught (the unmutated code passes under the same limit), but triage
  confirms each one the way it confirms any non-assertion kill. Such a run is
  **not** discarded. The whole-run `MUTANTS_MEMORY_MAX` scope (default `36G`,
  with `MUTANTS_LOCAL_BUILD_JOBS=4` and `MUTANTS_LOCAL_TEST_THREADS=4` per slot)
  stays, for builds; a run whose scope was OOM-killed is still discarded,
  because an OOM-killed test reads as caught. Agents start the targets as
  `scripts/heavy.sh --envelope <MUTANTS_MEMORY_MAX> -- invowk cmd mutants <lane>`
  (`--envelope 36G` by default, `24G` with `MUTANTS_MEMORY_MAX=24G`), so the
  scope is admitted against the envelope instead of waiting under `LOCK`; a
  run's own exit 75 (every slot busy) comes back unchanged.
- **Disk.** The pool is bounded by its size, not by the number of worktrees:
  at most 3 x `MUTANTS_SLOT_MAX_GIB` (24 GiB). A warm slot holds about
  10-11 GiB per dependency set, and one past the bound is emptied and built
  cold at its next run. `invowk cmd cache prune` never touches the slots.

`MUTANTS_IN_PLACE=1` without mirror mode (calling `scripts/run-mutants.sh`
directly) mutates the checkout itself and keeps refusing a dirty worktree
outside CI. The CI modes (`ci-pr`, `ci-full`) and `list` are unchanged: they
run in copy or in-place mode exactly as before and never use slots. If the CI
mutation lane is re-enabled, it leaves the local knobs unset and fans out
through `MUTANTS_SHARD`.

Treat survivors in order: decide whether the mutant is a real missed behavior,
then add or tighten deterministic tests, then consider small refactors that
make the behavior testable. Exclude only equivalent or explicitly out-of-scope
mutants, narrowly enough that nearby behavior still mutates.

## End-User Smoke Lanes

`docs/end-user-coverage.md` is the coverage map for behavior that unit,
integration, property, fuzz, widget, benchmark, and mutation lanes cannot prove
honestly; keep its lane boundaries current when adding smoke checks. Each
script owns its dependency checks, artifact paths (under `build/smoke/<lane>`)
and skip messages; `invowk cmd smoke end-user` runs the host-supported lanes together.

**Every private headless session starts through the session helper**:
`scripts/headless-session` (the `gtk-lush-session` binary of
`gtk-lush-proof-harness`, built on demand, or `GTK_LUSH_SESSION_BIN`) or the
crate's `session` library (`run_under_compositor`, `session_command`,
`compositor_command`). Stages: `session --profile P -- <inner>` (the bus,
a private monitored system bus, quiet media, the runtime guard),
`compositor --monitor WxH -- <child>` inside it, `run` (both), and
`check-tools --profile P [--json]` for prerequisites and version lines. A lane
never names the session bus launcher, the compositor or the media daemons
itself (`invowk cmd check session-hygiene`). Profiles:

- `widget`: no AT-SPI (`GTK_A11Y=test`), no media, no portals, plus the
  recommended pre-GTK environment (widget tests, GTK axioms, builder
  diagnostics);
- `plain`: portals on, nothing else (automation, editor-glyph,
  portal/sandbox, the Xvfb capture, responsiveness without `at`);
- `screencast`: quiet PipeWire and WirePlumber for mutter's ScreenCast
  (visual, visual-geometry, command-palette notes);
- `accessibility`: AT-SPI plus quiet media (accessibility smoke, crash
  recovery, responsiveness with `at`; `--media off` where no screenshot is
  taken).

The private system bus keeps rtkit and bluetoothd out of reach whatever a
client's configuration, and quiet media load no module-rt and no hardware
monitors. At teardown the runtime guard prints
`SESSION-HYGIENE: <class>: <detail>` (`rtkit`, `bluez`, `hardware-device`,
`module-rt`, `accessibility-bus`, `portal`, `config`) and exits **93** when
the session touched the host. Lanes report it as its own failure class
(`session-hygiene` in manifests and the automation client), never retry it,
and verify no invariant from that case; the widget shard runner prints
`SESSION-HYGIENE: <shard>: <class>`.

- `invowk cmd smoke automation`: the app under isolated headless Mutter and a private
  D-Bus session, exercised through the automation object and
  `scripts/lushtext-automation.py`, with a runtime-log warning scan.
- `invowk cmd check automation-client`: the client's parser, status envelope,
  action-parameter rendering and artifact summaries, without the app; a policy
  gate, not a replacement for real-process smoke.
- `invowk cmd smoke visual-geometry`: same-session before/after screenshots and
  bounded geometry snapshots, protected regions compared exactly, with a
  visual-sensitive diff fingerprint.
- `invowk cmd smoke visual` and `invowk cmd smoke accessibility` (AT-SPI bridge enabled;
  the widget harness runs `GTK_A11Y=test` with no AT-SPI bus and cannot prove
  this class). Both
  run their failed-load captures on a second binary built with the smoke-only
  `smoke-read-faults` feature (`invowk cmd smoke read-faults-build`,
  `target/smoke-read-faults`, `LUSHTEXT_DENY_READ=<fixture>`), because a
  mode-000 fixture is still readable by root. The same binary carries
  `smoke-list-budgets` (`LUSHTEXT_SEARCH_RETAINED_BYTES`,
  `LUSHTEXT_SIDEBAR_DIRECTORY_RETAINED_BYTES`). The accessibility lane's
  warning allowlist lives once in `scripts/accessibility_warning_allowlist.py`;
  edit it there instead of embedding a second predicate copy.
- `invowk cmd smoke command-palette-notes` and
  `invowk cmd dev manual-palette-notes`: a focused Notes palette drill
  and its live manual launch with isolated XDG directories; not part of
  `invowk cmd smoke end-user`.
- `invowk cmd smoke crash-recovery`: draft/session recovery through a real
  `SIGKILL` and relaunch, plus a second binary built with the smoke-only
  `crash-kill-points` feature (`target/crash-kill-points`,
  `LUSHTEXT_KILL_AT`) aborted inside named protocol windows. Launches have
  roles (the driver's `LAUNCH_ROLES`): `seed` and `relaunch` always run the
  ordinary binary, and only the `victim` runs the kill-point binary, which is
  the ordinary binary plus kill points because the feature gates only
  `services::kill_point::reach` (`invowk cmd check kill-point-gating`, in
  `invowk cmd check policy`). The lane fails before any scenario when the ordinary
  binary, or `target/release/lushtext` if built, carries a kill-point marker
  (`KILL_POINT_MARKERS`, `assertions/no-kill-points.json`).
- `invowk cmd smoke portal-sandbox`: Flatpak/Snap runtime state and confined checks.
  It skips explicitly when neither runtime is available; a skip is not proof
  that confinement works, and its diagnostics must not imply a portals-only
  migration while the Flatpak keeps host filesystem access.
- `invowk cmd smoke performance`: a small Criterion filter with coarse timing
  artifacts (`PERFORMANCE_SMOKE_GROUP=search-index|io-recovery` runs one half);
  forgiving enough to avoid shared-runner noise, distinct from `invowk cmd bench report`.
- `invowk cmd smoke responsiveness` (`RESPONSIVENESS_TIER=quick|full`): long-line
  responsiveness of a **separate** release binary built with the smoke-only
  `responsiveness-probes` feature into `target/responsiveness/`
  (`invowk cmd smoke responsiveness-build`), so `target/debug/lushtext` never carries it.
  It generates synthetic fixtures only (`scripts/generate-long-line-fixtures.py`,
  seeded, written into the run's temp scope), runs with an affinity of at most
  16 CPUs taken from the inherited mask (never widened), never writes a
  fixture, and fails on any fixture digest change. Under `scripts/measure.sh`
  it runs on the reference CPU set measure.sh pinned and fails before any case
  when its inherited affinity differs from it or it exceeds the cap (never
  trimmed); it records the set and its source, and labels unpinned runs,
  overrides and mixed merges as not comparable with reference runs. Budget overruns are results,
  not failures. The nightly `quick` tier is trend evidence only; verdicts come
  from a `full` run on the reference machine under the reference
  precondition, through `scripts/measure.sh`, recorded in
  `docs/next/long-line-documents.md`. It is not part of `invowk cmd smoke end-user`.
  How to drive it and read its failure classes:
  [`docs/runbooks/responsiveness-lane.md`](../../docs/runbooks/responsiveness-lane.md).
  `invowk cmd check responsiveness-lane` (in `invowk cmd check policy`) self-tests the
  generator and driver.

The default pull-request path stays bounded: wire only cheap and stable parts
of these lanes into PR CI, and keep screenshot, portal/sandbox, AT-SPI,
installed-package, and deeper performance checks scheduled, manual,
release-only, or opt-in until a change proves one reliable as a blocking gate.
`.github/workflows/end-user-smoke.yml` is the scheduled/manual artifact lane.

## Meson Build (Installed / Flatpak)

Meson wraps Cargo for installed and Flatpak builds:
- Root `meson.build` → `subdir('resources')`, `subdir('data')`, `subdir('po')` → `cargo.sh` → `cargo build`
- `build-aux/cargo.sh` bridges Meson→Cargo, exports `LUSHTEXT_PKGDATADIR` for the GResource/GSettings dual path
- `data/meson.build` installs desktop file, metainfo, icons, GSettings schema
- `gnome.post_install()` compiles schemas, updates icon cache and desktop database
- `invowk cmd meson test` builds with Meson and runs the registered desktop/AppStream metadata tests

## Flatpak

- Manifest: `build-aux/dev.cominotti.lushtext.Flatpak.json` (local builds, `type: "dir"`)
- **Local builds use a staged source, never the checkout.** A `dir` source copies every file under its path, ignored ones included, so building the manifest in place made `target/`, mutation output and agent handoffs build input, and an unreadable directory there (a `nobody`-owned `debuginfod-cache` under `.claude/handoffs/`) aborted `invowk cmd flatpak install` before the first compile. `invowk cmd flatpak build` and `invowk cmd flatpak install` therefore run `scripts/flatpak-source-tree.sh stage`, which rebuilds `<checkout-cache>/flatpak-source/tree` (`FLATPAK_SOURCE_DIR`) from exactly what git sees: tracked files as they are on disk, local edits included and deletions left out, plus untracked files no `.gitignore` excludes, with modes and symlinks kept and no `.git`. They build that copy's manifest (`FLATPAK_STAGED_MANIFEST`); `FLATPAK_MANIFEST`, CI (a clean checkout), the release manifest generators and every manifest check still read the in-tree file. The script owns its directory through a stamp, refuses a destination inside the checkout or containing it, and replaces nothing it did not stage. `invowk cmd check flatpak-source-tree` (in `invowk cmd check policy`) shellchecks and self-tests it. A file the build needs must therefore be tracked, or at least not ignored
- Runtime: `org.gnome.Platform` 51 (GTK 4.24, GtkSourceView 5.22, Libadwaita 1.10), SDK extension `org.freedesktop.Sdk.Extension.rust-stable` (the SDK's `26.08` branch, Rust 1.98.0). The gtk-rs feature set stays at the GNOME 50 source floor, so compiling on 4.24 proves no newer API is used.
- The Rust stable extension must satisfy the workspace MSRV. If a local user installation is stale after an MSRV bump, update it with `flatpak update --user org.freedesktop.Sdk.Extension.rust-stable//26.08` before treating a Flatpak build failure as an application regression.
- `invowk cmd flatpak build` builds without installing; it first ensures the user Flathub remote and manifest runtime/SDK dependencies are available
- `flatpak-builder`'s state dir (it holds the whole release Cargo build) and the app dir live in the checkout's build-cache directory, side by side on one mount because flatpak-builder hardlinks between them: `FLATPAK_STATE_DIR` (`<checkout-cache>/flatpak-builder`, passed as `--state-dir`) and `FLATPAK_BUILD_DIR` (`<checkout-cache>/flatpak-app`). The release validation build uses `<checkout-cache>/flatpak-release-builder` and `flatpak-release-app`; the Cominotti repository generator keeps its state dir beside its app dir under its output dir (`$out_dir/flatpak-builder`), because in CI that dir is on another mount than `$HOME`. A `.flatpak-builder/` or `build-flatpak/` left in the checkout by an earlier version is no longer used and is safe to delete.
- `invowk cmd flatpak install` builds and installs the checkout into the user Flatpak installation; idempotent. It exports with `--repo` (never `--install`) into **one shared install repository**, `${XDG_DATA_HOME:-$HOME/.local/share}/lushtext-flatpak-install/repo`, computed only by `scripts/flatpak-install-origin.sh path` (`LUSHTEXT_FLATPAK_INSTALL_REPO` is a test hook, never a per-checkout setting). The installed ref's origin remote `lushtext-origin` takes that repository's `file://` URL, so it must outlive every checkout, worktree and cache: a per-checkout location (the old `.flatpak-builder/cache`, or anything a build-cache prune reclaims) dangles once deleted, `~/.cache` is disposable by XDG definition, and `invowk cmd dev clear-xdg` deletes `$XDG_CACHE_HOME/lushtext` and `$XDG_DATA_HOME/lushtext`. `scripts/flatpak-install-origin.sh install` then, under `flock` on `<repo>.lock`, repoints and re-enables `lushtext-origin` (flatpak reuses a disabled origin with a matching URL and skips the update with exit 0), installs, prunes the repository to its heads, and fails unless the deployed commit is the one the enabled origin serves; a failed build touches no remote
- `invowk cmd flatpak verify-identity` starts with the install-origin guard (`flatpak-install-origin.sh check`): it fails when a `lushtext*-origin` remote, enabled or disabled, points at a path with no OSTree `config` and `summary` (GNOME Software's "server has no summary file"), and prints the one-line fix, `invowk cmd flatpak install` from any checkout (or `flatpak uninstall --user dev.cominotti.lushtext//master`). `invowk cmd check flatpak-install-origin` (in `invowk cmd check policy`) proves the guard and the flatpak behaviour it relies on against real `flatpak` in a private `FLATPAK_USER_DIR`, and prints `SKIP:` without `flatpak`, `ostree` or `flock`
- `invowk cmd check flatpak-permissions` after automation, portal/sandbox, or packaging changes proves the manifest still declares the intentional `--filesystem=host` permission
- `invowk cmd flatpak verify-identity` after install/export changes catches stale same-ID dev launchers and verifies `X-Flatpak`, permissions, and MIME registration
- `build-aux/cargo-sources.json` vendors all Cargo dependencies for offline builds; regenerate after dependency changes with `invowk cmd flatpak cargo-sources` (requires `flatpak-cargo-generator`). Update chain: `invowk cmd dev update-deps-cooldown`, which runs the cooldown `cargo update` → `cargo hakari generate` → `invowk cmd flatpak cargo-sources` → a `cargo +1.98.0` check → `cargo deny` (see "Dependency cooldown" under Adding Dependencies)

## Flatpak Release Automation

The release procedure is the `publish-release` skill. Rules:

- Commands: `invowk cmd release --release-version vX.Y.Z --release-notes-file ...` or `invowk cmd release bump --type major|minor|patch`; use `DRY_RUN=1` first. `PRERELEASE=alpha|beta|rc` starts or continues a prerelease stream, and `PROMOTE=1` is required to promote one to stable.
- Real releases run from a clean `main`. The helper stages only intended release files, commits `chore(release): vX.Y.Z`, creates a signed tag, and pushes `main` plus the tag only after validation passes.
- `RELEASE_NOTES_FILE` is mandatory for real releases: the notes become the AppStream release description in `data/dev.cominotti.lushtext.metainfo.xml.in`.
- Version surfaces that move together: `meson.build`, `crates/lushtext/Cargo.toml`, `crates/lushtext-ui/Cargo.toml`, `crates/lushtext-services/Cargo.toml`, `crates/lushtext-model/Cargo.toml`, `Cargo.lock`, AppStream releases, and `build-aux/cargo-sources.json`.
- The Flatpak publication channel is the Cominotti-owned remote at `https://flatpak.cominotti.dev/` (`invowk cmd cominotti-flatpak repo`, then always `invowk cmd cominotti-flatpak verify` and `invowk cmd cominotti-flatpak limits`). Cloudflare Pages is the default backend, `COMINOTTI_FLATPAK_DEPLOY_COMMAND` an override, and Cloudflare R2 the first fallback when Pages limits are exceeded.
- Public Cominotti install instructions keep GPG verification enabled; never publish `flatpak remote-add --no-gpg-verify` for the Cominotti remote except in clearly private local-testing notes.
- **Flathub publication is not planned, and this is a standing decision rather than a deferral.** A skipped Flathub PR is expected output: do not report it as an outstanding action, do not treat absent `FLATHUB_TOKEN` / `FLATHUB_REPOSITORY` as configuration to complete, and do not propose work to enable it. The dormant `invowk cmd flathub manifest`, `invowk cmd flathub verify` and `invowk cmd flathub verify-domain` tooling stays covered by `scripts/test-flathub-manifest.sh`. The Flathub *remote* remains the source of the GNOME runtime and SDK.

## Snap

- Manifest: `snap/snapcraft.yaml`. Strict confinement + `home` / `removable-media` plugs; the `gnome` extension supplies Wayland/X11/GPU/portals. Identity stays `dev.cominotti.lushtext` via `common-id`; the snap NAME (`lushtext`) lives in Snap's flat namespace.
- **Reuses the Meson/Cargo build**: the `meson` plugin drives the same `meson.build` → `cargo.sh` path as the Flatpak. A `layout:` bind-mounts the baked `LUSHTEXT_PKGDATADIR` (`/usr/share/lushtext`) to `$SNAP/usr/share/lushtext`, so `register_resources()` / `init_schema_dir()` work under confinement with no Rust changes.
- No `cargo-sources.json` for Snap: snap builds are online.
- **Rust toolchain**: Ubuntu 24.04 packages `rustc` below the MSRV, so the manifest bootstraps the pinned toolchain via rustup in a `rust-toolchain` part.
- **App schema compile**: meson's `gnome.post_install()` skips `glib-compile-schemas` under DESTDIR staging, so the part compiles `dev.cominotti.lushtext.gschema.xml` explicitly in `override-build`.
- **GATED on the GNOME 50 platform snap**: LushText needs GTK 4.22; the extension currently provides only `gnome-46-2404` (GTK 4.14, `core24`). The `core26` / GNOME 50 platform snap is not published yet, so `invowk cmd snap build` is expected to fail until `base:` is switched to `core26`. Do not vendor the GNOME stack from source or lower the GTK floor to work around this.
- Building locally: `invowk cmd snap build` (LXD build), `invowk cmd snap smoke` (confined smoke; skips cleanly until the platform snap exists; fails on AppArmor/seccomp denials), `invowk cmd snap verify-identity` (confinement/plugs/common-id), and `invowk cmd snap readiness` (non-mutating store/platform gate report; exits nonzero while a gate is pending).
- **Release posture**: Unlisted visibility + `edge`-only channel (`snap install lushtext --edge`). Promotion to stable/public is a store action, not a rebuild.

## Benchmarks

- Framework: Criterion.rs (`criterion = "0.8"` with `html_reports`)
- Benchmark targets: `crates/lushtext-model/benches/benchmarks.rs`, `crates/lushtext-services/benches/benchmarks.rs`, and `crates/lushtext-ui/benches/benchmarks.rs` (36 Criterion groups across the three crates); all benchmarked code is GTK-free
- Every command passes `--features test-utils`: `cargo bench -p lushtext-model -p lushtext-services -p lushtext-ui --features test-utils` (the `invowkfile.cue` `bench*` targets, `scripts/bench-report.sh`, `scripts/run-performance-smoke.sh`, and CI's bench compile already do)
- `[profile.bench]`: `opt-level = 3`, `lto = "thin"`, `codegen-units = 1` (no strip — criterion needs symbols)
- `FileIndex::from(Vec<OwnedIndexedFile>)` and the streaming `FileIndex::from_paths` (both `test-utils`) build synthetic indexes; a 2^20-file fixture streams through `from_paths`, never a `Vec` of owned paths
- The 2^20-file groups (`file_index_scale`, `file_index_scale_rebuild`, `palette_pipeline_hardening_1048576`) run only with `LUSHTEXT_BENCH_SCALE=1`, which `invowk cmd bench` sets: their setup runs before Criterion's filter, so ungated they would build the index and write a million files in every filtered run
- `scripts/bench-report.sh` clears stale Criterion `new/` results, fails closed if `cargo bench` fails, and writes `docs/benchmarks/<timestamp>.md` (requires `jq`; `--scope release` is the bounded release-safe report, `--scope diagnostic` the deeper one, splittable with repeated `--filter`)
- `invowkfile.cue` targets: `bench`, `bench-report` (release-safe), `bench-report-full` (diagnostic), `bench-baseline` (saves "main"), `bench-compare` (lenient: benchmark IDs added after the baseline are measured without aborting)

## CI

All CI jobs use container images, because `ubuntu-latest` ships GTK 4.14. Test,
measurement and lint jobs run `fedora:45` (the shipped GNOME 51 toolkit); only
`GTK Axioms (GNOME 50 floor)` (`gtk-axioms-floor`) runs `fedora:44`, so the
floor's toolkit behaviour stays pinned by the axioms. The Snap change must run
the widget suite on its platform first.

- `.github/workflows/ci.yml` — `Scope` (`scripts/precommit-scope.py verify-scope-range`
  setting `docs_only` and `tooling_only`, plus `gtk-lush-changed-range`, `axioms-changed-range`, and
  `stock-fixtures-changed-range`, and comparing `GTK_LUSH_MSRV` against
  `rust-toolchain.toml`), `Lint (Docs-only)` (`invowk cmd check policy-docs`),
  `Lint (Tooling-only)` on `ubuntu-latest`
  with Rust `1.98.0`, cached pinned `ruff`/`ty`/`cue`, and
  `LUSHTEXT_REQUIRE_PYTHON_TOOLS=1 LUSHTEXT_REQUIRE_CUE=1 invowk cmd verify pre-commit-tooling`,
  `Lint` (`invowk cmd check fmt` including widget tests, all-targets/all-features
  Clippy, filesystem-boundary audit, workflow-timeout policy, Python hygiene with
  cached pinned `ruff` + `ty` and `LUSHTEXT_REQUIRE_PYTHON_TOOLS=1`,
  `invowk cmd check json-schemas` with pinned `cue` and `LUSHTEXT_REQUIRE_CUE=1`,
  Blueprint drift and contract, `invowk cmd check gtk-axioms`,
  `invowk cmd check session-hygiene`, `invowk cmd check cargo-public-api-install`,
  `invowk cmd check policy-repo --ci` with `nodejs` closing the remaining
  non-Cargo/non-systemd repo audits, the
  rustdoc gate, and the default-feature
  `cargo check -p lushtext --bins --locked`), `Non-widget Tests`
  (`invowk cmd check visual-proof-policy`, conditional `gtk-lush-doctests` and
  `gtk-lush-examples` gated on `gtk_lush_changed`, and
  `gtk-lush-stock-fixtures` gated on `stock_fixtures_changed`;
  `nextest --workspace` already covers `gtk-lush-adoption-lab`), `GTK Lush MSRV`
  (automatically skipped when `GTK_LUSH_MSRV == rust-toolchain.toml`),
  `GTK Lush API Advisory` (scheduled/manual triggers), `GTK Axioms`
  and `GTK Axioms (GNOME 50 floor)` (two jobs rather than a matrix, so the
  shipped-runtime check keeps its name; both short-circuit heavy steps on
  `docs_only`, `tooling_only`, or non-`axioms_changed` PRs while still emitting green `Success` for Ruleset `23911547`),
  `Widget Shard Table`, `Widget Tests (<shard>)`, `Property Tests` (keep it
  separate from the non-widget and mutation jobs), `Bench Compile`, and
  `Dependency Policy` (`cargo deny check advisories bans sources licenses`).
  `.github/workflows/kani.yml` also guards `scope` similarly (keeping its three
  ruleset-required matrix jobs emitting green `Success` on `docs_only` and
  `tooling_only` PRs), `flatpak.yml` and `snap.yml` skip build/validation jobs on
  `docs_only` and `tooling_only` PRs, and `sonarqube.yml` keeps running on
  `tooling_only` PRs (skipping only `docs_only`). Required checks on `main` include `GTK Axioms`, `GTK Axioms
  (GNOME 50 floor)` and the Kani `widgets-geometry`, `core-geometry-policies`
  and `core-minimap-fit` shards.
- **Widget shards.** `scripts/widget-shards.py` is the single source of truth
  for membership; its docstring documents the parallel local run, logs,
  summary and retries. A test is owned by the shard naming it explicitly, else
  by the shard listing its module; there is no catch-all, so a **new widget
  module file must be added to a shard** or `invowk cmd check widget-shards` (in
  `invowk cmd check policy`) fails, as it does for a module or name in two shards, a
  stale entry, or a redundant explicit name. Each shard job cross-checks the
  static discovery against the binary's `--list` and the harness's
  `running N tests`, so the shards provably sum to the full suite. Each shard
  records `ci_minutes` and `measured_in` (the largest widget-step wall time
  across at least two CI runs; developer timing never counts), and the check
  fails when a shard is unmeasured or over 20 minutes. When a shard nears the
  margin, move a module or one slow test by name; never raise
  `timeout-minutes` (`scripts/check-workflow-timeouts.py` enforces the hard
  ceiling) and never shrink a threshold-sized test.
- **CI image lane.** A widget failure seen only on CI is run in the CI widget
  job's own image under the runner's CPU budget before it is treated as
  CI-only: `scripts/ci-image-widget-test.sh` reads the `widget-tests` job's
  image and `dnf` line from `ci.yml`, refuses to run when the image's toolkit
  differs from the host's, and runs the binary already built here (build it
  first, `scripts/heavy.sh -- cargo test -p lushtext --test widget --no-run`,
  and the session helper, `scripts/heavy.sh -- cargo build -p
  gtk-lush-proof-harness --bin gtk-lush-session`, which it passes as
  `GTK_LUSH_SESSION_BIN` because the image has no cargo) in a fresh container per run, N times (`--runs`), limited by `--cpus N` (a
  quota; never `taskset`). Each run is CI's own step, with `cargo` shimmed to
  that binary: `scripts/run-widget-tests.sh --headless --retries 1 -- <test
  args>`, or `scripts/widget-shards.py run NAME` for `--shard NAME`, one shard
  per call (`--runs 1`). So the temp scope, the warning scan and both retries
  are CI's; the kernel, cgroup driver and virtualisation are not. Run each
  call as `scripts/heavy.sh --mem none -- scripts/ci-image-widget-test.sh ...`
  and keep single-test batches under about 15 minutes, so a call holds the
  heavy-work lock once. A run is green only with exit 0, no `FLAKY:` or
  `FLAKY-SHARD:` line and, for a shard, exactly the shard's tests selected. A
  failure reproduced there is fixed failing-first against it and proved by 20
  consecutive green lane runs; one seen only inside a full shard runs the
  whole shard there at least five times first. A test run alone in the lane
  sees two-digit process ids in its temporary paths (seven on a busy host), so
  a test whose verdict follows path length shows up there first. Its
  `--self-test` runs in `invowk cmd check agent-helpers`; it exits 77 without
  Docker.
- **Retries make flakes loud, not acceptable.** The harness retries a **test**
  once in a fresh process and reports `ok (FLAKY: passed on attempt N)` plus a
  stderr `FLAKY:` line; `--retries 1` reruns a failed **shard** in a new
  session and prints `FLAKY-SHARD:`. Both are blockers per
  `preexisting-blockers.md`. Under `with-memory-cap.sh` a run that OOM-killed
  anything fails with `OOM-KILL:`, never green, and so does an envelope.
  Agents start `invowk cmd test`, `invowk cmd test widget` and `invowk cmd test widget-headless`
  as `scripts/heavy.sh --envelope 16G -- invowk cmd <command>`: they admit one scope
  for the shared build and one per shard, which inside the envelope are
  admitted against its 16G alone (`heavy.sh --mem none` is refused by the
  recipe's preflight; `verification-runs.md`, "Shared-machine agent work");
  `invowk cmd test widget-shard --shard <shard>` reproduces one CI shard. The runner defaults to `GSK_RENDERER=cairo`.
- `.github/workflows/kani.yml` — the Kani lane in measurement mode, one shard
  per matrix job; pull requests and pushes to `main` run only the
  `pull-request` shards (`widgets-geometry`, `core-geometry-policies`,
  `core-minimap-fit`, `core-list-budget`, `core-protected-fold`,
  `core-replace-protocol`); schedule and dispatch run every shard.
- `.github/workflows/formal-concurrency.yml` — path-filtered standalone
  concurrency model-checking lane running `invowk cmd check formal-models-policy`,
  `invowk cmd formal stateright` (+ `--full`), and `invowk cmd formal loom` over
  `formal/models/`.
- `.github/workflows/end-user-smoke.yml` — scheduled/manual smoke lanes plus a
  split benchmark-report matrix. Its containers run as root with no system
  D-Bus and no `/dev/fuse`: failed-load fixtures use the `smoke-read-faults`
  binary, missing-bus and FUSE reports are classified once in
  `scripts/smoke_warning_classifiers.py` (self-tested by
  `invowk cmd check end-user-smoke-workflow`), and the screenshot pipeline needs
  `pipewire-gstreamer` and `gstreamer1-plugins-good`. Keep it outside required
  PR checks unless a lane is proven cheap and stable.
- `.github/workflows/flatpak.yml` — Flatpak build in the
  `ghcr.io/flathub-infra/flatpak-github-actions:gnome-51` container
  (`--privileged`), with cache keys tied to the Flatpak build inputs; also
  `workflow_dispatch`. It builds through the composite action
  `.github/actions/flatpak-build`, the **only** place that names
  `flatpak/flatpak-github-actions/flatpak-builder@`. The image keeps its GNOME
  SDK and Platform in the system installation `/var/lib/flatpak` on overlayfs;
  when Flathub has newer refs, flatpak's update renames deployment directories,
  an overlay without `redirect_dir` refuses that for lower-layer directories
  (`Invalid cross-device link`, then a flatpak-builder segfault, exit 139).
  Which runners fail varies (PR #98, run `43642169956`: two attempts failed,
  a rerun on another runner image passed); the passing runner's cause
  (`redirect_dir` on, or another snapshotter) is unverified, and the fix does
  not depend on it. So the action
  first runs `scripts/ci-flatpak-installation.py diagnose` (one log group:
  kernel, `redirect_dir`, overlay mounts, `findmnt`/`df` of the installation and
  `$RUNNER_TEMP`, and a `rename(2)` probe of the first runtime's deployed commit
  directory), then `relocate`: `cp -a` of the installation to
  `$RUNNER_TEMP/flatpak-system` and a `mount(2)` bind over `/var/lib/flatpak`
  (the image has no `mount` binary), refused inside the checkout, failing unless
  the re-probe returns `ok`, and logging its wall time and `df -h` (budget 90 s,
  judged from CI logs, never enforced). Shell steps read `$RUNNER_TEMP` and
  `$GITHUB_WORKSPACE` from the environment, never the `${{ }}` contexts.
  `invowk cmd check flatpak-ci-builds` (in `invowk cmd check policy` and CI's `Lint` job)
  fails when a workflow names `flatpak-builder@`, when a job in a
  `flatpak-github-actions` container lacks `uses: ./.github/actions/flatpak-build`
  after its checkout, or when the one exemption (`release.yml`
  `cominotti-flatpak`, which installs with `--user` into the host-bound
  `$HOME`) no longer passes `--user`.
- `.github/workflows/release-dry-run.yml` — path-filtered release automation
  check (release helper, Flathub manifest and Cominotti repository tests, a
  no-mutation preview, metadata validation).
- `.github/workflows/release.yml` — `v*` tag release validation and manual
  dry run; its Flathub PR step stays skipped. A tag push builds the tag. A
  dispatch builds the dispatched commit (`checkout-ref` is `$GITHUB_SHA`) in
  every job; a dispatch that is not a dry run is refused unless it came from
  `refs/heads/main`. A dry run (the default) validates an **untagged** version
  (`invowk cmd release --dry-run` refuses an existing tag, so use one such as
  `v0.8.4-dryrun.1`), generates the Flathub artifact from `HEAD`, and runs the
  `Release Flatpak Build` job through `.github/actions/flatpak-build`, so a dry
  run dispatched from a branch proves a release-workflow change before merge;
  the Cominotti repository, deploy and publish jobs stay skipped.
- `.github/workflows/release-benchmark.yml` — release-safe benchmark report on
  `v*` tags or recovery dispatches, `fedora:45`.
- `.github/workflows/snap.yml` — `validate` runs `snapcraft expand-extensions`;
  `build-publish` (release `edge`, `SNAPCRAFT_STORE_CREDENTIALS`) is gated on the
  `SNAP_PLATFORM_AVAILABLE` repository variable.

Rust validation helpers installed in CI are version-pinned in workflow `env`
blocks: `CARGO_DENY_VERSION=0.19.8`, `CARGO_NEXTEST_VERSION=0.9.151`,
`CARGO_FUZZ_VERSION=0.13.1`, `CARGO_MUTANTS_VERSION=27.0.0`,
`CARGO_SEMVER_CHECKS_VERSION=0.48.0`, `CARGO_PUBLIC_API_VERSION=0.52.0`
(with `CARGO_PUBLIC_API_SHA256=80f55cea…7511`, the crate's checksum, and
`CARGO_PUBLIC_API_OPENSSL_SYS_VERSION=0.9.118`, its one lockfile override; see
the GTK Lush Family Foundation section), `GTK_LUSH_MSRV=1.98.0`, and `GTK_LUSH_PUBLIC_API_TOOLCHAIN=nightly-2026-06-01`;
`KANI_VERSION` and `[tools.invowk]`, `[tools.ruff]`, `[tools.ty]`, and `[tools.cue]` come from `scripts/tooling-pins.toml`. Update the pin and rerun the affected
local validation command when intentionally refreshing a tool.

**When bumping gtk-rs:** update the Fedora version in `ci.yml` and
`release-benchmark.yml`, and the GNOME tag of every
`flatpak-github-actions` image use (`flatpak.yml`, and both container jobs of
`release.yml`: `flatpak` and `cominotti-flatpak`) and of the Flatpak manifest,
to match the new minimum GTK requirement.
