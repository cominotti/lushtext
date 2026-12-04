# Friction-Driven API Review

Date: 2026-06-12

Scope: adoption lab, stock `gtk-lush-settle` fixture, and unrelated-project
spikes for `gtk4-rs` and Kooha.

## Decisions

- `gtk-lush-signals`: keep `SignalBag`, `BindingBag`, and `RegistrationBag`,
  and add `SignalSlot` for single replaceable weak-source handlers without
  allocating a `Vec`. The lab's recycle/rebind workflow confirms that explicit
  bags/slots are smaller than a signal DSL.
- `gtk-lush-settle`: keep `Debounce`, `SettleBurst`, `SupersedingTimer`, and
  `TimerToken`, adding `is_armed()` on `Debounce` and `SupersedingTimer` and
  eager `SourceId` cleanup on `SettleBurst` and `Debounce::advance()`. The
  stock fixture confirms the current shape is adoptable with ordinary gtk-rs
  widgets. No runtime or non-GTK scheduler will be added.
- `gtk-lush-tasks`: keep caller-owned freshness. The lab wraps simulated
  panics as `Result` values, which keeps the crate from becoming an executor or
  app-level error framework. Accepted limitation (`spawn-completion-priority`):
  completions are delivered one per dispatch, from one source at
  `completion_priority()`, above GtkTextView's validation idle (ledger A80).
  So a completion callback runs ahead of text layout and must fit the
  consumer's per-dispatch budget, and a completion cannot wait, inside a
  nested main loop, for another completion. The worker cap does not bound how
  long the source stays ready (a deep FIFO or a spawn chain refills it), so the
  source ages: after eight completions in a row or 16 ms of them it yields until
  the loop has reached `G_PRIORITY_DEFAULT_IDLE` once, or for 16 ms when a
  validation backlog keeps the loop above that. An earlier draft of this entry's
  change claimed the cap alone bounded it to eight dispatches; review disproved
  that. Measurement builds may enable the `completion-observer` feature
  (`set_completion_observer`) to see each completion's span.
- `gtk-lush-viewport`: keep adjustment-derived observer value objects.
  Consumers still own reactions to page-size and lower-edge changes.
- `gtk-lush-widgets`: keep `RenderHoldCapture::NotReady` as normal output.
  Capture needing mapped/drawable geometry is a GTK contract, not an API bug.
  Keep `ViewportSliceBin` discovering its outer `GtkScrolledWindow` by ancestry
  with an explicit `outer-scrolled-window` override, and keep `viewport_slice`
  a public pure function: consumers and property tests share one geometry.
  `outer_scroll_request` joins it for the same reason, after the inline version
  of that decision shipped a defect the whole suite missed: both of the bin's
  decisions are now pure, public, and property-tested. `classify_child_scroll`
  / `ChildScrollDecision` widen the second to its full outcome (rest, request,
  settle, defer) once the bin had to defer a divergence rather than overwrite
  it; `outer_scroll_request` stays as its request-only projection. Their
  rustdoc states the whole-pixel domain Kani proves them on (2026-09-23); the
  `cfg(kani)` harnesses are test-like and add no public API.
  `ClipBin` adds an additive, backwards-compatible `max-width` GObject property
  (`i32`, `UNBOUNDED_MAX_WIDTH = -1` default) backed by pure `clip_geometry`
  helpers (`2026-12-04`, `harden-zoom-minimap-and-glyph-rendering`), keeping
  existing uncapped `ClipBin` consumers unchanged while allowing hard width
  ceilings inside horizontal containers without GTK under-allocation warnings.
- `gtk-lush-proof-harness`: keep caller-owned environment mutation and test
  registry. The harness should not mutate process environment for consumers.
  The per-run scratch root (2026-09-29) keeps to that: the parent sets each
  child attempt's `TMPDIR` on the child `Command` only, and the one additive
  knob is `HarnessConfig::with_run_scratch_prefix`.
- `gtk-lush-proof-spine`: retired in `retire-gtk-lush-proof-spine` (zero
  production trait implementors; `ArtifactEnvelope` and `ProofStatus` inlined
  into `crates/cargo-gtk-proof`, `lushtext-model` test-only `to_proof_*`
  helpers removed, and `Automation1` preserved directly).
- `gtk-lush-axioms` (2026-09-24; relocated outside `crates/gtk-lush/` to
  `crates/gtk-axioms/` as a workspace verification crate in
  `streamline-gtk-axioms-and-relocate`): keep the static catalogue, the
  `Observation` / `Verdict` value, and one `probe_aNN()` per pinnable axiom.
  Fixtures are public only because the unified `sample` binary shares them;
  the crate's bounded main-context wait stays self-contained, and the
  `axiom_probes` runner now lives in `crates/gtk-axioms/tests/axiom_probes.rs`
  with `gtk-lush-proof-harness` in `[dev-dependencies]`.
  `probe-long-line-toolkit-costs` (2026-10-11) added the toolkit-crate
  dependencies `pango` and `sourceview5` (never a GTK Lush or LushText crate),
  the text fixtures (`TextViewFixture`, `SourceViewFixture`, `LogCapture`,
  the probe input method), the catalogue's `slow` field with
  `INCLUDE_SLOW_ENV`, `include_slow_probes` and `slow_skip_line`, and probes
  A23–A34; the same decision holds. `retest-upstream-fixes-on-nightly` added the sandbox
  skip (`SANDBOX_ENV`, `REMOTE_INPUT_AXIOMS`, `in_sdk_sandbox`,
  `remote_desktop_skip_line`) and the A54 fixture helpers
  (`fixtures::a54::surrounding_costs`, `SurroundingCosts`,
  `COST_PARAGRAPH_CHARS`); they serve the samples and the SDK runtimes lane, so
  the same decision holds (the A23 and A29 predicates stay crate-private).

## Rejected Overreach

- No view DSL.
- No component model.
- No application message loop.
- No custom runtime.
- No Libadwaita replacement.
- No runtime dependencies between GTK Lush family crates.

## Deferred Items

- Revisit non-GObject scheduling only if a future external adopter has a real
  GTK application workflow that cannot use weak GTK/GLib targets or pure token
  checks. No action is needed for the current internal platform.
- Choose a smaller third-party GTK4 app only if a later approved publication or
  graduation track needs a successful end-to-end external build without
  installing a large native dependency stack.
