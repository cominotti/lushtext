# Flatpak Rust Toolchain — Build-Only Module Direction & Rust 1.100.x Fit

Status: **policy direction recorded (2026-12-01), deferred** (exploration and
adversarial review only — no OpenSpec change, manifest edit, or toolchain bump
is queued yet).

## 1. Upstream Flathub vs. Rust Stable Status (Verified 2026-12-01)

LushText currently pins Rust `1.98.0` (`rust-toolchain.toml`, `Cargo.toml`
`workspace.package.rust-version`, CI workflows, and `openspec/specs/rust-toolchain-adoption/spec.md`)
to match `org.freedesktop.Sdk.Extension.rust-stable//26.08` used by
`org.gnome.Sdk//51`.

Verified status on `2026-12-01`:

| Surface | Version | Date / State | Notes |
|---|---|---|---|
| Upstream Rust `1.98.0` | `1.98.0` | 2026-08-20 | Current LushText MSRV and pin. |
| Upstream Rust `1.98.1` | `1.98.1` | 2026-09-03 | Shipped on Flathub `branch/25.08` (`GNOME 50`). |
| Upstream Rust `1.99.0` | `1.99.0` | 2026-10-01 | `extern "C"` variadics, `#[no_mangle]` generic error, `raw_borrows_via_references`, Edition 2024 workspace `default-features = false`. |
| Upstream Rust `1.99.1` | `1.99.1` | 2026-10-15 | Point release. |
| Upstream Rust `1.100.0` | `1.100.0` | 2026-11-12 | Stabilized never type (`!`), `core::mem::DropGuard`, `Allocator` API, `cargo::unused_dependencies`, `min-publish-age`. |
| Upstream Rust `1.100.1` | `1.100.1` | 2026-11-27 | Latest stable; fixes `1.100.0` `Iterator` inference regression (`rust-lang/rust#166229`). |
| Flathub `rust-stable//26.08` | **`1.98.0`** | Commit `14774ceb` (2026-09-03) | Checked via `flatpak remote-info --user flathub-user org.freedesktop.Sdk.Extension.rust-stable//26.08`. |
| Flathub `rust-stable` PR `#553` | `1.99.0` | `open`, `mergeable_state: blocked` (2026-10-01) | Bot test build passed; waiting on maintainer merge. |
| Flathub `rust-stable` issue `#554` | `1.99.1` | `open`, no comments (2026-10-26) | No PR opened yet for `1.100.0` or `1.100.1` on `branch/26.08`. |

Because `rust-stable//26.08` lags upstream by multiple minor releases, keeping
the workspace pinned to Flathub's SDK extension blocks adopting Rust `1.100.1`
even though LushText distributes its Flatpak primarily through its own
publisher remote (`https://flatpak.cominotti.dev/`).

## 2. Why Decoupling Rust Does Not Require Forking the GNOME SDK

Flatpak splits build and runtime into three independent layers:

```text
  1. Runtime (org.gnome.Platform//51)   --> Ships to end users (GTK4, Adw, Wayland)
  2. Base SDK (org.gnome.Sdk//51)       --> Build-time only (C/GTK headers, Meson, GCC)
  3. Rust toolchain                     --> Build-time only (NEVER ships to end users)
```

Forking `org.gnome.Platform` / `org.gnome.Sdk` is unjustified: it would mean
maintaining security builds of hundreds of C libraries and breaking shared
runtime reuse (`RuntimeRepo=https://dl.flathub.org/repo/flathub.flatpakrepo` in
`lushtext.flatpakref`). Only layer 3 (the build-time Rust compiler) limits the
workspace MSRV.

## 3. Adversarial Review: Build-Only Manifest Module vs. Custom SDK Extension

Two self-managed options were evaluated against LushText's real Flatpak scripts,
CI container, and hosting constraints.

### 3.1 Option B — Custom SDK Extension (Rejected)

Building and publishing our own Flatpak SDK extension has **three structural
blockers** in the current architecture:

1. **`org.gnome.Sdk//51` namespace lock:**
   `flatpak info --show-metadata org.gnome.Sdk//51` declares:
   ```ini
   [Extension org.freedesktop.Sdk.Extension]
   subdirectories = true
   directory = lib/sdk
   no-autodownload = true
   add-ld-path = lib
   version = 26.08
   ```
   `org.gnome.Sdk//51` only mounts extensions under the
   `org.freedesktop.Sdk.Extension.*` namespace. A `dev.cominotti.*` extension ID
   cannot be mounted without forking `org.gnome.Sdk`, while reusing
   `org.freedesktop.Sdk.Extension.rust-stable` collides with Flathub and the
   preinstalled extension inside `ghcr.io/flathub-infra/flatpak-github-actions:gnome-51`.
2. **Incompatible with `flatpak.cominotti.dev` (Cloudflare Pages 25 MiB limit):**
   `scripts/verify-cominotti-pages-limits.sh` enforces Cloudflare Pages' strict
   `26,214,400`-byte (25 MiB) per-file limit. Rust toolchain artifacts such as
   `libLLVM-*.so` (~80–120 MiB single file) cannot be hosted on the existing
   Cloudflare Pages repository.
3. **Breaks `--install-deps-from=flathub` across all four Flatpak paths:**
   `scripts/flatpak-tasks.sh`, `scripts/generate-cominotti-flatpak-repo.sh`,
   `.github/actions/flatpak-build/action.yml`, and `scripts/run-portal-sandbox-smoke.sh`
   all invoke `flatpak-builder --install-deps-from=flathub`. A custom extension
   would force pre-build extension installation/compilation in every workflow,
   smoke runner, and developer machine, increasing exposure to the CI
   `overlayfs` / `EXDEV` rename hazard handled by
   `scripts/ci-flatpak-installation.py`.

### 3.2 Option A — Build-Only `rust` Module in `Flatpak.json` (Selected Direction)

Adding a `rust` build-only module directly before `lushtext` in
`build-aux/dev.cominotti.lushtext.Flatpak.json` downloads official `static.rust-lang.org`
release tarballs (`x86_64` and `aarch64`, SHA-256 pinned) during `flatpak-builder`'s
source fetch phase, installs into `/app`, builds `lushtext` offline, and cleans
the toolchain out at the end of the build.

`scripts/generate-cominotti-flatpak-repo.sh` already uses `jq` to rewrite only
the `.name == "lushtext"` module and preserves earlier modules intact, while
`scripts/check-flatpak-permissions.py` inspects only `finish-args`.

#### Adversarial Risks & Mandatory Hardening Controls (for Future Implementation)

| Risk | Failure mode | Mandatory control when implemented |
|---|---|---|
| Toolchain leak into exported `/app` | If `install.sh` writes into `/app/bin` or `/app/lib` and a `cleanup` rule misses a file, the exported bundle bloats by 600 MB–1 GB and violates Cloudflare Pages' 25 MiB limit. | Install into an isolated prefix (`--prefix=/app/rust-toolchain`), set `"cleanup": ["*"]` on the `rust` module, and add fail-closed checks in `scripts/verify-flatpak-identity.sh` and `scripts/verify-cominotti-flatpak-repo.sh` verifying `/app/rust-toolchain`, `rustc`, and `cargo` do not exist in the exported build/repo. |
| Slow `eu-strip` and oversized `.Debug` ref | `flatpak-builder` strips and extracts debuginfo for ~500 MB of `rustc` and `libLLVM.so` before `cleanup` removes them. | Set `"build-options": { "strip": false, "no-debuginfo": true }` on the `rust` module and pass `--without=rust-docs --without=rust-docs-json-preview --disable-ldconfig` to `./install.sh`. |
| Phantom compiler or version drift | `ghcr.io/flathub-infra/flatpak-github-actions:gnome-51` ships `rust-stable//26.08` (`1.98.0`), or `Flatpak.json` drifts from `rust-toolchain.toml` / `Cargo.toml`. | Remove `sdk-extensions` from `build-aux/dev.cominotti.lushtext.Flatpak.json`, set `prepend-path: "/app/rust-toolchain/bin"` instead of `append-path`, enforce `rust-toolchain.toml` == `Cargo.toml` `rust-version` == `Flatpak.json` tarball version == CI/Snap via policy check, and assert expected `rustc --version` in `build-aux/cargo.sh` or policy verification. |
| CI cache footprint, release network fetch, and multi-arch drift | PR cache stores an extra ~400–600 MB OSTree commit for the `rust` module; clean `$RUNNER_TEMP` release builds fetch ~220 MB from `static.rust-lang.org`; `x86_64` and `aarch64` hashes must stay in sync. | Use `only-arches: ["x86_64"]` and `only-arches: ["aarch64"]` archive sources with pinned SHA-256 digests, monitor `.github/workflows/flatpak.yml` cache usage against GitHub's 10 GB repo limit, and fail policy checks if either architecture is missing or mismatched. |

### 3.3 Deferred Decisions for the Future OpenSpec Change

Before opening an OpenSpec change to adopt this policy, two scope choices remain:

1. **Flathub publication path (`openspec/specs/flathub-publication/spec.md`,
   `scripts/generate-flathub-manifest.sh`, `scripts/verify-flathub-manifest.sh`):**
   Flathub does not permit bundling a custom Rust tarball inside an app manifest.
   Decide whether to retire the optional Flathub manifest tooling or keep it
   explicitly marked dormant (available only when Flathub's `rust-stable`
   extension reaches LushText's MSRV).
2. **Rollout granularity:** Decouple Flatpak via the build-only module first
   (while still on `1.98.0` for clean isolation), or combine decoupling and
   the bump to `1.100.1` in one change.

## 4. Rust `1.98.1` -> `1.100.1` Feature Fit (Hex / DDD / Value Types / Algebraic Types)

Target **`1.100.1`** rather than `1.100.0` when upgrading, because `1.100.1`
fixed an `Iterator` type-inference regression (`rust-lang/rust#166229`).

### High Fit (Direct Architectural Value)

- **Stabilized Never Type `!` + `Infallible = !` + `impl AsRef<T> / AsMut<T> for !` (`1.100.0`):**
  Completes algebraic sum types ($T + 0 \cong T$) across hexagonal port traits
  and parameterized error wrappers such as `Result<ContentDigest, BoundedStreamError<Infallible>>`
  (`crates/lushtext-services/src/search/content_search/replace/apply.rs:1027`)
  and `Result<PathBuf, Infallible>` (`crates/lushtext-model/src/workspace/workspace_search.rs:392`),
  eliminating unreachable match arms without `unreachable!()` (keeping
  `clippy::unreachable = "deny"`).
- **`core::mem::DropGuard` (`1.100.0`):**
  Zero-dependency affine rollback guard in `core::mem` (`DropGuard::new` /
  `DropGuard::dismiss`), matching LushText's numerous manual RAII guards
  (for example `ReentrancyGuard` in `crates/lushtext-ui/src/ui/mod.rs:64`,
  `CompletionUnwindGuard` in `crates/gtk-lush/tasks/src/lib.rs:259`,
  `ReplacementGuard`, `AgingTimeoutGuard`, and service/test fault guards).
- **Cargo `cargo::unused_dependencies` lint + `min-publish-age` + Edition 2024 `default-features = false` overrides (`1.99.0`–`1.100.0`):**
  - `[lints.cargo]` `unused_dependencies` enforces hexagonal layer hygiene
    across `lushtext-model`, `lushtext-services`, `lushtext-ui`, and `gtk-lush/*`
    natively without third-party tools.
  - Edition 2024 workspace dependency `default-features = false` overrides
    (`1.99.0`, RFC 3945) allow keeping centralized `[workspace.dependencies]`
    while stripping default features inside pure domain crates.
  - `min-publish-age` (`1.100.0`, RFC 3923) adds dependency cooldown protection
    alongside `cargo deny`.
- **Layout and low-level safety lints (`1.99.0`–`1.100.0`):**
  Duplicate `#[repr(..)]` lint (`1.100.0`) and `aligned_fields_in_packed`
  (`1.100.0`) harden `#[repr(transparent)]` value-type macros
  (`crates/lushtext-model/src/values/`); `unconditional_panic` covers
  `chunks(0)` / `windows(0)` (`1.99.0`); allow-by-default `raw_borrows_via_references`
  (`1.99.0`) is worth evaluating for `"deny"` near FFI/SIMD boundaries
  alongside the Miri Tree Borrows lane.

### Moderate / Surgical Fit

- `String::from_utf8_lossy_owned` and `FromUtf8Error::into_utf8_lossy` (`1.99.0`)
  avoid extra `.into_owned()` allocations in process-output helpers across
  `cargo-gtk-proof` and `gtk-lush/proof-harness`.
- `str::trim_prefix`, `[T]::trim_prefix`, and `Path::trim_prefix` (`1.100.0`)
  simplify idempotent prefix normalization (keeping `strip_prefix` where
  presence/absence branches differ).
- `std::fs::set_times` / `set_times_nofollow` (`1.99.0`) inside the
  `lushtext-services/src/filesystem/` boundary.
- `<LocalKey<Cell<T>>>::update` (`1.99.0`) and `bool::toggle` (`1.100.0`) for
  thread-local UI state.
- `Box::map` / `Rc::map` / `Arc::map` (`1.100.0`) and `PartialEq<Cow<'_, [U]>>`
  (`1.100.0`) for immutable projections and cold `SharedStr`/`SharedPath` paths.
- `std::alloc::Allocator` (`Vec::new_in`, `Box::new_in`, `1.100.0`) as a
  benchmark-gated future option for request-scoped arenas in indexing or search.
- `#[my_macro] mod foo;` (`1.99.0`) and tighter `if let` closure captures (`1.100.0`).

### Not Yet Available in `1.100.1`

Pattern types (`u8 is 1..=12`), stable `const trait`, enum variant types, and
newtype delegation remain unstable; `TabWidth(u8)`, `LineNumber(NonZeroU64)`,
and `define_generation!` / `define_id!` continue to rely on encapsulated
`const fn` constructors and `const _` layout assertions.

### Compatibility Checkpoints for a Future `1.100.1` Bump

When bumping past `1.98.0`, check the workspace (starting with
`.github/workflows/next-stable.yml`) for:
1. All-editions change of the never-type fallback to `!` (`1.100.0`).
2. Tighter `if let` closure captures (`1.100.0`).
3. Type inference changes from generalized `Box<T, A>` impls (`1.100.0`).
