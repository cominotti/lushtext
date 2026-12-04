# GTK Lush Governance

GTK Lush exists to extract LushText's hardened GTK4/Libadwaita patterns into
small, independently adoptable Rust crates. The program is governed so it stays
a leaf-crate family, not a framework.

## Current Posture

GTK Lush is currently maintained as stable in-tree LushText infrastructure.
The functional crates remain `0.0.0` workspace APIs consumed through path
dependencies. This is an intentional steady state, not a publication backlog.

Publication, first `0.1.0` release preparation, repository graduation,
LushText migration to published GTK Lush dependencies, and broad upstreaming
require a later maintainer-approved OpenSpec change. That change must cite
current adoption evidence, refresh any stale evidence, and record the release,
semver, docs.rs, changelog, credential, repository-history, and rollback work
before implementation.

## Constitution

Every GTK Lush crate, API, and follow-up change must pass this checklist:

- [ ] No ownership of GTK control flow. GTK owns the main loop, widget
      lifecycle, rendering, and scheduling; GTK Lush reacts to GTK.
- [ ] No view DSL. Blueprint, GtkBuilder XML, and ordinary gtk-rs code stay
      authoritative. Macros are allowed only when derive-style and additive.
- [ ] No state, message, or component system. The family must not introduce a
      model/update loop, actor tree, component hierarchy, or message bus.
- [ ] Leaf crates only. A GTK Lush crate must not depend on another GTK Lush
      crate as a runtime dependency.
- [ ] Adwaita remains authoritative for adaptive behavior. The family must not
      reimplement split views, breakpoints, sheets, or animations provided by
      Libadwaita.
- [ ] Pixels and contracts over claims. Each crate must ship the proof
      appropriate to its surface: docs, doctests, unit tests, widget tests for
      widget-facing behavior, and visual-geometry evidence for rendered
      invariants.

If an API cannot satisfy the afternoon-adoption test -- a stock gtk-rs
application can adopt exactly one crate in an afternoon without restructuring
anything else -- the API is redesigned or rejected.

## Exception Register

No constitution exceptions are approved.

Future exceptions must be added here before merge. Each entry must include:

- date and approver
- affected crate/API
- violated constitution principle
- invariant that makes the exception safe
- sunset condition or removal plan

## Treadmill SLAs

GTK Lush treats upstream GTK and Rust movement as part of maintenance, not as
optional cleanup.

- New gtk-rs major releases are supported within one GTK Lush family release
  cycle.
- The tested GNOME SDK floor may be raised at most once per calendar year.
- At publication time, the MSRV must be no newer than latest stable minus two.
- A blocked gtk-rs bump stops functional publishing rather than forking GTK or
  Libadwaita behavior.

## Publishing Gates

These are dormant future-track gates. They do not block ordinary in-tree
LushText development or internal GTK Lush stewardship, but they become
mandatory if a future proposal explicitly reopens publication or graduation.

`0.0.0` reservations may exist only to protect names. A reservation package
must contain no public API, must point readers to `docs/next/gtk-lush.md`, and
must say plainly that it is not ready for functional use.

No crate may publish `0.1.0` or later until all gates below are true:

- `validate-gtk-lush-adoption-surface` has archived.
- LushText is one real consumer.
- At least one additional non-contrived application is a real consumer.
- A fresh timed afternoon-adoption test has passed for the crate.
- At least one unrelated existing gtk-rs or Libadwaita project adoption spike
  has been recorded for a GTK Lush crate.
- All friction from that adoption test is filed as issues or fixed.
- `cargo-semver-checks` and public-API tooling are green.
- The crate README, doctests, examples, changelog, and docs.rs metadata satisfy
  the engineering bar.
- The final constitution checklist for the release is recorded in this file.

Publishing requires explicit maintainer approval. Placeholder reservations and
functional releases must not be automated from CI without that approval.

## Maintenance Honesty

Each family crate must list a bus-factor plan before functional publication.
Until there is a broader maintainer group, the minimum plan is:

- keep the API surface small enough for a single maintainer to audit;
- prefer upstream documentation or bug reports when that would eliminate a
  carried workaround;
- document any release-blocking maintainer, gtk-rs, GNOME SDK, or MSRV risk in
  the release checklist.

Maintainer handoff must be deliberate before any functional publication. A
handoff entry in this file must name the outgoing and incoming maintainers,
list the crates and release authority being transferred, link to the final
review or issue, and record the date the incoming maintainer verified local
build, policy, MSRV, semver, public-API, and publication credentials. Until a
handoff is recorded, the previous maintainer remains accountable and functional
publishing stays stopped if that maintainer cannot review the release.

If a crate or the family can no longer meet the treadmill SLAs or maintainer
coverage commitments, functional publishing stops. The recovery choice must be
recorded before the next release:

- recovery plan with owner and deadline, or
- archive/deprecation decision with migration notes.

Silent rot is not allowed. An unmaintained crate must be archived deliberately.

## Repository Graduation

GTK Lush stays in this repository as the current internal-platform state.
Workspace path dependencies are intentional for LushText development, testing,
and release preparation. A dedicated `gtk-lush` repository, preserved-history
split, and LushText migration to published versions may happen only after a
future maintainer-approved publication or graduation change reopens this track
and satisfies the dormant gates above.

## Review Log

### 2026-06-10 — Foundation Audit (`establish-gtk-lush-program`)

Scope: initial `0.0.0` placeholder packages for `gtk-lush-signals` and
`gtk-lush-settle`, plus workspace, policy, documentation, and CI rails.

- [x] No ownership of GTK control flow. The crates expose no public API, and
      their standalone examples use a stock `gtk::Application`.
- [x] No view DSL. The foundation adds no macro, builder, template, or custom
      syntax surface.
- [x] No state, message, or component system. The placeholders contain only
      crate documentation.
- [x] Leaf crates only. `invowk cmd check gtk-lush-policy` rejects runtime
      dependencies on LushText crates or other GTK Lush crates.
- [x] Adwaita remains authoritative. No adaptive behavior is implemented or
      replaced in this foundation change.
- [x] Pixels and contracts over claims. The foundation proof is policy,
      packaging, doctests, standalone example compilation, MSRV verification,
      dependency policy, and the full fast LushText gate set; no runtime or
      visual-sensitive files changed, so widget and visual-geometry lanes were
      not required.

Exceptions: none.

Publication posture: only explicit maintainer approval may publish the `0.0.0`
reservations, and no functional `0.1.0` release may proceed until the
publishing gates above are satisfied and this log records the release audit.

### 2026-06-11 — Phase 2 Functional API Audit (`extract-gtk-lush-signals-and-settle`)

Scope: first functional in-tree `0.0.0` APIs for `gtk-lush-signals` and
`gtk-lush-settle`, plus LushText migration from fitting manual signal,
binding, and private settle-helper ownership.

- [x] No ownership of GTK control flow. The crates store registrations and
      schedule callbacks on GLib's existing main loop; GTK still owns widget
      lifecycle, rendering, and dispatch.
- [x] No view DSL. The APIs use ordinary gtk-rs `connect_*`,
      `bind_property`, and GLib timer calls; no macros or custom UI syntax were
      added.
- [x] No state, message, or component system. The crates expose RAII
      registration owners and generation counters only.
- [x] Leaf crates only. `gtk-lush-signals` and `gtk-lush-settle` have no
      runtime dependency on LushText or any other GTK Lush crate.
- [x] Adwaita remains authoritative. No adaptive behavior, split view,
      breakpoint, sheet, or animation API is reimplemented.
- [x] Pixels and contracts over claims. The phase proof includes crate unit
      tests, property tests, doctests, standalone example compilation, LushText
      migration tests, policy checks, widget verification, and visual proof
      where affected.

Exceptions: none.

Publication posture: these are functional in-tree `0.0.0` APIs for LushText.
They are not stable external dependencies, and no `0.1.0` release may proceed
until a future approved publication track satisfies the dormant gates above.

### 2026-06-12 — Phase 5a Adoption Validation (`validate-gtk-lush-adoption-surface`)

Scope: maintain a second-consumer adoption lab outside `crates/gtk-lush/`,
prove every functional family crate through a crate-by-crate adoption matrix,
run a timed stock gtk-rs adoption exercise, record an unrelated existing
project adoption spike, clean stale proof-tool wording, and complete
friction-driven API review without publishing crates.

- [x] No ownership of GTK control flow. The lab and fixtures use ordinary GTK,
      Libadwaita, GLib, and GTK Lush APIs as consumers; they do not wrap the
      GTK main loop, widget lifecycle, rendering, or scheduling.
- [x] No view DSL. The adoption surfaces use programmatic gtk-rs or ordinary
      GtkBuilder/Blueprint patterns only; no replacement UI syntax is added.
- [x] No state, message, or component system. The lab may hold local demo
      state, but the family APIs and consumer checks do not create an app
      framework, model/update loop, actor tree, or message bus.
- [x] Leaf crates only. The lab may depend on multiple family crates because
      it is a consumer, while every crate under `crates/gtk-lush/` remains a
      runtime leaf with no LushText or sibling family dependency.
- [x] Adwaita remains authoritative. The adoption lab does not reimplement
      Adwaita split views, breakpoints, sheets, or adaptive behavior.
- [x] Pixels and contracts over claims. The phase proof includes family
      policy, doctests, standalone examples, adoption-lab checks, stock
      fixture checks, adoption matrix validation, API advisory output, widget
      or visual proof when required, and the full LushText gate.

Adoption evidence completed before archive:

- [x] adoption lab workflow for every functional crate
- [x] crate-by-crate adoption matrix
- [x] timed stock gtk-rs adoption journal
- [x] unrelated existing project adoption spike note
- [x] API review classification and decisions
- [x] specialist review notes for GTK testing, GTK runtime/contracts,
      performance, data safety/privacy, architecture, and comments

Exceptions: none until explicitly recorded above.

Verification evidence:

- `invowk cmd check gtk-lush-policy`
- `invowk cmd gtk-lush doctests`
- `invowk cmd gtk-lush examples`
- `invowk cmd gtk-lush msrv`
- `invowk cmd gtk-lush api-advisory`
- `invowk cmd gtk-lush adoption-lab`
- `invowk cmd gtk-lush stock-fixtures`
- `invowk cmd gtk-lush matrix`
- `cargo test -p lushtext --test widget gtk_lush_adoption`
- `invowk cmd test widget-headless`
- `invowk cmd smoke visual-geometry`
- `invowk cmd check visual-proof-policy`
- `invowk cmd check`
- OpenSpec strict validation for the change, all changes, specs, and all

Publication posture: this phase may reshape breaking `0.0.0` APIs based on
adoption friction, but it does not publish functional crates, prepare `0.1.0`,
split the repository, move LushText to published dependencies, or perform a
broad upstreaming round.

### 2026-06-12 — Phase 4 Proof Toolchain Audit (`extract-gtk-lush-proof-toolchain`)

Scope: functional in-tree `0.0.0` APIs for `gtk-lush-proof-harness` and
`gtk-lush-proof-spine` (subsequently retired in `retire-gtk-lush-proof-spine`;
see 2026-11-29 entry), plus the separate `cargo-gtk-proof` workspace tool for
schema, corpus, PNG, and policy proof work.

- [x] No ownership of GTK control flow. The harness relaunches tests into a
      private headless session and runs caller-registered functions, while
      consuming applications still own GTK initialization, resources, fixtures,
      and test registries. The spine crate is GTK-free value objects and traits.
- [x] No view DSL. No template, macro, builder, or custom UI syntax was added.
- [x] No state, message, or component system. The spine carries bounded proof
      values, not app state ownership; the harness runs tests, not an update
      loop.
- [x] Leaf crates only. The proof family crates do not depend on LushText or on
      other GTK Lush crates. `cargo-gtk-proof` is deliberately outside the
      family and may depend on `gtk-lush-proof-spine`.
- [x] Adwaita remains authoritative. No adaptive behavior, split view,
      breakpoint, sheet, or animation API is reimplemented.
- [x] Pixels and contracts over claims. The phase now has crate tests, schema
      tests, PNG corpus checks, policy self-tests, Automation1 ABI drift tests,
      live visual-runner parity, wrapper migration, and final visual proof
      evidence.

Exceptions: none.

Publication posture: these are functional in-tree `0.0.0` APIs for LushText.
They are not stable external dependencies, and no `0.1.0` release may proceed
until a future approved publication track satisfies the dormant gates above.

### 2026-06-12 — Internal Platform Stabilization (`stabilize-gtk-lush-internal-platform`)

Scope: declare GTK Lush's current successful state as in-tree LushText
infrastructure, keep local verification gates alive, and make publication,
repository graduation, and broad upstreaming explicit dormant tracks.

- [x] No ownership of GTK control flow. This is a documentation/spec posture
      change and does not alter GTK runtime, scheduling, widgets, proof
      runners, or app control flow.
- [x] No view DSL. No UI syntax, builder layer, macros, or public API shape is
      changed.
- [x] No state, message, or component system. The change adds stewardship
      criteria only.
- [x] Leaf crates only. Workspace path dependencies remain intentional and no
      family crate gains a sibling runtime dependency.
- [x] Adwaita remains authoritative. No adaptive behavior changes.
- [x] Pixels and contracts over claims. The verification surface remains local
      OpenSpec validation, GTK Lush policy/adoption checks, agent-doc checks,
      `invowk cmd check`, and `git diff --check`.

Exceptions: none.

Publication posture: GTK Lush remains a functional in-tree `0.0.0` platform
for LushText. Publication, `0.1.0`, repository graduation, published LushText
dependencies, and broad upstreaming require a future maintainer-approved
proposal with refreshed evidence.

### 2026-06-12 — Phase 4 Proof Parity Closeout (`complete-gtk-lush-proof-parity`)

Scope: close the Rust/Python proof parity gap for the separate
`cargo-gtk-proof` workspace tool, migrate the default visual-geometry wrapper
to Rust, keep frozen compatibility corpus replay for diagnostics, and defer Phase 5
publication work.

- [x] No ownership of GTK control flow. The proof tool launches isolated
      headless sessions for smoke evidence, but GTK applications still own
      their main loop, widgets, resources, and app state.
- [x] No view DSL. The change adds no UI syntax, builder layer, or macros.
- [x] No state, message, or component system. The proof runner aggregates
      artifacts and statuses; it does not introduce application state
      ownership.
- [x] Leaf crates only. `cargo-gtk-proof` remains outside the GTK Lush family
      crates, while the family crates keep their existing leaf-crate posture.
- [x] Adwaita remains authoritative. The runner observes rendered geometry and
      screenshots; it does not reimplement Adwaita layout or animation
      behavior.
- [x] Pixels and contracts over claims. The closeout records corpus parity,
      PNG/crop/rendered-anchor tests, animation-stream evidence, warning scans,
      Automation1 artifact-summary checks, Rust policy checks, and the migrated
      `invowk cmd smoke visual-geometry` wrapper.

Exceptions: none.

Publication posture: this completes the Phase 4 proof toolchain parity work
inside the repository only. It does not approve publication, a second
consumer, crates.io release, repository split, Flathub-style external
distribution for GTK Lush crates, or a broad upstreaming track. The legacy
Python visual runner has since been retired (`retire-legacy-python-visual-oracle`);
frozen `fixtures/proof-corpus/` fixtures stay covered via `cargo gtk-proof corpus`.

### 2026-06-11 — Phase 3 Runtime Geometry Audit (`extract-gtk-lush-runtime-geometry`)

Scope: functional in-tree `0.0.0` APIs for `gtk-lush-tasks`,
`gtk-lush-viewport`, and `gtk-lush-widgets`, plus LushText migration from the
app-local background dispatcher, viewport adjustment bookkeeping, shrinkable
content bin, and minimap render-hold mechanics.

- [x] No ownership of GTK control flow. The task crate uses GLib main-loop
      dispatch, viewport observation reacts to GTK adjustments, and widgets
      stay ordinary GTK objects.
- [x] No view DSL. Templates remain Blueprint/GtkBuilder XML, and widget
      adoption uses normal gtk-rs type registration.
- [x] No state, message, or component system. Freshness tokens, rest-state
      helpers, `ClipBin`, and `RenderHoldOverlay` do not introduce app state
      ownership or message routing.
- [x] Leaf crates only. The Phase 3 crates have no runtime dependency on
      LushText or any other GTK Lush crate.
- [x] Adwaita remains authoritative. Split views, breakpoints, sheets, and
      adaptive behavior stay in Libadwaita and LushText shell code.
- [x] Pixels and contracts over claims. The phase proof includes crate tests,
      doctests/examples, LushText compile checks, policy checks, widget proof,
      and visual-geometry proof for minimap/sidebar render invariants.

Exceptions: none.

Publication posture: these are functional in-tree `0.0.0` APIs for LushText.
They are not stable external dependencies, and no `0.1.0` release may proceed
until a future approved publication track satisfies the dormant gates above.

### 2026-09-24 — Axiom Crate Audit (`extract-gtk-lush-axiom-samples`)

Scope (superseded by relocation to `crates/gtk-axioms/`): originally added as
an in-tree `0.0.0` family crate, `gtk-lush-axioms` was later moved outside
`crates/gtk-lush/` to `crates/gtk-axioms/` (`publish = false`) alongside its own
`tests/axiom_probes.rs` runner (`gtk-lush-proof-harness` in `[dev-dependencies]`),
while keeping its pure-toolkit dependency discipline (`gtk4`, `glib`,
`libadwaita`, `pango`, `sourceview5`). Original audit record:

Originally scoped as a new functional in-tree `0.0.0` family crate, `gtk-lush-axioms`,
holding a catalogue of every GTK axiom ledger id, isolated probes for A1, A2,
A3, A4, A5, A6, A7, A9, A11, and A13 (four of them moved unchanged out of
LushText's widget-test binary), and one interactive/`--check` sample per
probe. The headless probe runner is a test target of the adoption lab.

- [x] No ownership of GTK control flow. A probe presents its fixture in a
      plain `AdwWindow`, drives the default main context with a small bounded
      wait (sleep, then drain ready sources; realization waits at most 5 s),
      closes the window, and returns. Spinning the main context here is test
      tooling, as it is in `gtk-lush-proof-harness`, confined to the probe
      call; the crate installs no main loop, no application, and no
      long-lived source. The samples use a stock `AdwApplication`.
- [x] No view DSL. Fixtures and samples are ordinary gtk-rs widget code.
- [x] No state, message, or component system. The crate exposes a static
      catalogue, a result value (`Observation` / `Verdict`), and fixture
      builders.
- [x] Leaf crates only. `gtk-lush-axioms` depends on `gtk4`, `glib`, and
      `libadwaita` only, in every dependency section. The probe runner, which
      needs `gtk-lush-proof-harness`, lives in `gtk-lush-adoption-lab`
      (`tests/axiom_probes.rs`), outside the family, so no exception is
      needed; the maintainer chose this over a governed dev-dependency
      exception.
- [x] Adwaita remains authoritative. The probes observe GTK and Adwaita
      behaviour; they reimplement none of it.
- [x] Pixels and contracts over claims. Each probe records every measured
      value and the running toolkit versions; `invowk cmd gtk-axioms` runs every
      probe and sample headless in CI; `invowk cmd check gtk-axioms` keeps the
      ledger, catalogue, probes, and samples in agreement. The moved probes
      measured identical values before and after the move on GTK 4.22.5 /
      Libadwaita 1.9.3.

Exceptions: none.

Publication posture: a functional in-tree `0.0.0` API on the dormant
publication track, like the rest of the family. This is the first family crate
that depends on Libadwaita, so the MSRV and API-advisory CI jobs now install
`libadwaita-devel`.

### 2026-11-29 — Retirement of `gtk-lush-proof-spine` (`retire-gtk-lush-proof-spine`)

Scope: deliberately retire and remove `crates/gtk-lush/proof-spine/` under the
Maintenance Honesty archiving policy above. Auditing the workspace showed zero
production trait implementors (`crates/lushtext-ui/src/ui/automation.rs` never
imported it, `lushtext-model`'s `to_proof_*` helpers were `#[cfg(test)]`-only,
and `cargo-gtk-proof` consumed only `ArtifactEnvelope` and `ProofStatus`).

Migration and wire compatibility:

- `ArtifactEnvelope`, `ProofStatus`, and `VersionInfo` were inlined directly
  into `crates/cargo-gtk-proof/src/model.rs`, preserving the nested `version`
  JSON wire format (`schema_version`, `interface_version`, `tool_version`) and
  unifying envelope validation.
- The `Automation1` D-Bus contract in `lushtext-model` and `ui/automation.rs`
  remains unchanged; only the unused `to_proof_*` test-only glue was removed.
- Family lists (`Cargo.toml`, `invowkfile.cue` / `scripts/tooling-pins.toml`, `crates/gtk-lush/README.md`,
  `scripts/check-gtk-lush-{policy,adoption}.py`, `crates/gtk-lush-adoption-lab`,
  and `docs/gtk-lush-adoption/matrix.toml`) now govern the 6 remaining family
  crates (`signals`, `settle`, `tasks`, `viewport`, `widgets`, `proof-harness`).
- Wrapper migration status: `invowk cmd smoke visual-geometry` continues to invoke
  `cargo gtk-proof run` directly without `gtk-lush-proof-spine`.

Verification gates:

- `invowk cmd check gtk-lush-policy`
- `invowk cmd gtk-lush adoption`
- `invowk cmd gtk-lush matrix`
- `invowk cmd check thresholds`
- `invowk cmd check automation-docs`
- `invowk cmd check visual-proof-policy`
- `invowk cmd check agent-docs`
- `invowk cmd check`
- `invowk cmd verify local`
- `cargo test -p cargo-gtk-proof -p lushtext-model -p gtk-lush-adoption-lab`
- `cargo run -q -p cargo-gtk-proof -- corpus --parity`
- `openspec validate --type spec`

Exceptions: none.

### 2026-12-04 — `ClipBin` Horizontal `max-width` Ceiling (`harden-zoom-minimap-and-glyph-rendering`)

Scope: extend `ClipBin` (`crates/gtk-lush/widgets/`) at internal `0.0.0` with an
optional `max-width` property (`-1` uncapped default) and pure integer geometry
helpers (`clip_geometry.rs`) with Kani (`widgets-geometry`), property, mutation,
and widget proof coverage.

- [x] No ownership of GTK control flow. `ClipBin` remains a pure layout/clipping
      container controlled via `WidgetImpl` and `max-width` GObject property.
- [x] No view DSL. Templates stay Blueprint/GtkBuilder XML (`$GtkLushClipBin`).
- [x] No state, message, or component system. `max-width` is a single scalar
      `Cell<i32>` property with explicit notify and `queue_resize()`.
- [x] Leaf crates only. `gtk-lush-widgets` keeps zero new dependencies and
      `#![forbid(unsafe_code)]` / `#![deny(missing_docs)]`.
- [x] Adwaita remains authoritative.
- [x] Pixels and contracts over claims. Verified by unit/property tests,
      `widgets-geometry` Kani harnesses and `proof-strength`, adoption lab,
      examples, doctests, MSRV, `api-advisory`, `gtk_lush_adoption` widget
      tests, `first-frame-shell-chrome`, and `zoom-minimap-and-editor-geometry`.

Exceptions: none.

Publication posture: functional in-tree `0.0.0` API on the dormant publication
track.
