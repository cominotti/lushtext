# Formal Verification — Aeneas + Lean 4 Exploration

Status: **desktop exploration (2026-12-01), not adopted** (not an OpenSpec change;
disposable exploration notes only). The programme record
[`formal-verification.md`](./formal-verification.md) owns maintained formal
verification decisions, phases, axioms, and deferrals.

## 1. Context and Current Verification Stack Baseline (2026-12-01)

As of 2026-12-01, LushText's verification stack combines bounded model checking,
UB/memory sanitizers, explicit-state model checking, and shell conformance:

- **Kani `0.68.0` / CBMC `6.11.0`** (`scripts/kani-shards.py`, 39 shards, 219
  harnesses) — the single maintained formal PR/CI verification gate.
- **Miri UB lane** (`nightly-2026-08-21`, `scripts/run-miri.sh`) — verifies
  unsafe AVX2 kernels (`health_avx2.rs`) and pure `lushtext-model` /
  `lushtext-services` scopes under both Stacked and Tree Borrows.
- **GTK Axiom Ledger (`A1`–`A135+`)** (`crates/gtk-axioms/`) — pins Gap A
  toolkit contracts against real GTK, Libadwaita, Pango, and GtkSourceView.
- **Shell Conformance + `cargo-mutants` (`proof-strength`)** — lockstep
  property suites against Kani-proven cores and mutation coverage to prevent
  vacuous proofs.
- **Verus evaluation (closed 2026-11-15)** — recorded in
  [`formal-verification-verus.md`](./formal-verification-verus.md); maintainer
  decided to keep Kani alone.
- **Complementary lanes Phase B (measured 2026-12-01)** — recorded in
  [`formal-verification-complementary-lanes.md`](./formal-verification-complementary-lanes.md):
  Track B1 (ESBMC `v8.8` over Kani GOTO binaries) was rejected/deferred after
  calibration timeouts and memory-ceiling hits; Track B2 (`stateright-shared` +
  `loom`) and Track B3 (ASan/LSan on C/FFI boundaries) were approved for
  follow-up adoption.

What remains outside Kani's practical reach is **unbounded deductive proof**
over safe Rust:

1. Variable-length loops, slices, and byte streams (for example `Utf8Carry`
   above 8 bytes, `protected_install` above 8 bytes, and the Replace All line
   engine).
2. Dynamic collections (`Vec`, maps) over unbounded operation counts (such as
   `SettingsWriteBatch` across arbitrary keys and steps).
3. Unbounded global inductive invariants over `N` windows and `M` draft IDs
   (deferred V2/V3 targets).

This note records whether the **Charon + Aeneas + Lean 4** toolchain fills
those gaps better than Kani or Verus, based on upstream state inspected on
2026-12-01 and four concrete PoC sketches against real LushText modules.

## 2. Upstream Toolchain Snapshot (Verified 2026-12-01)

| Component | Observed upstream state (2026-12-01) | Notes |
|---|---|---|
| `AeneasVerif/aeneas` | Snapshot `nightly-2026.12.01-b434e6e` | Publishes prebuilt tarballs (`aeneas-linux-x86_64.tar.gz`, `lean-build-aeneas-x86_64-unknown-linux-gnu.tar.gz`), avoiding local OCaml 5 / `opam` builds. |
| `AeneasVerif/charon` | Coupled commit pinned by `./charon-pin`; `rust-toolchain` pinned to `nightly-2026-11-25` (`rustc-dev`, `llvm-tools`, `rust-src`, `miri`) | Custom `rustc` driver extracting MIR -> ULLBC -> LLBC (`charon cargo --preset=aeneas`). |
| Lean 4 backend | `leanprover/lean4:v4.36.0` | Uses the `Result` error monad, backward continuations for returned `&mut T`, WP/Hoare specs (`⦃ ... => ... ⦄`, `@[step]`), and tactics (`step*`, `agrind`/`grind`, `scalar_tac`, `simp_lists`, `bv_tac`). |

Compared with 2023–2024, prebuilt binaries and modern Lean 4 tactics (`step*`
and `agrind`) substantially reduce installation friction and integer/slice proof
boilerplate. However, Aeneas has **no stable versioned releases** and tracks
daily `nightly-YYYY.MM.DD-<sha>` snapshots coupled to a pinned Charon commit and
a recent `rustc` nightly.

## 3. Comparison: Kani vs. Verus vs. Aeneas + Lean 4

```text
  KANI (maintained)     VERUS (closed Nov 2026)        AENEAS + LEAN 4 (candidate)
  =================     =======================        ===========================
  Unmodified Rust       verus!/vstd or drift copy      Unmodified Rust (EXTRINSIC!)
        |                         |                              |
        v                         v                              v
  Kani nightly 0.68     Verus rustc (1.99.1)           Charon (nightly-2026-11-25)
        |                         |                              |
        v                         v                              v
  CBMC (SAT/bitvec)     VIR -> Z3 (SMT)                Aeneas -> Lean 4 (v4.36.0)
  Bounded complete      Unbounded SMT                  Unbounded kernel proofs
```

| Dimension | Kani `0.68.0` (current) | Verus (Nov 2026 evaluation) | Aeneas + Lean 4 (Dec 2026) |
|---|---|---|---|
| Bridge to production Rust | In-tree `#[cfg(kani)]` harnesses | Invasive (`vstd` + 8 crates in `Cargo.lock` + rewrites) or copy + drift tables | **Extrinsic (zero edits to `crates/` or `Cargo.toml`)** via `charon cargo --preset=aeneas` |
| Unbounded induction | Weak (`-Z loop-contracts` hit resource limits) | Yes (SMT / Z3) | **Yes (checked by Lean 4 kernel)** |
| Dynamic collections (`Vec`, slices) | Exhausts memory quickly (59.6 GiB in `SettingsWriteBatch`) | Yes (`Seq` / `Map` in `vstd`) | `Vec` and `Slice` modeled via `List` + `simp_lists`; **no ready `BTreeMap`/`HashMap`** in `Aeneas/Std` |
| Floating-point (`f32`/`f64`) | Yes (IEEE 754 bit-exact, e.g. `slice_geometry.rs`) | Limited / axiomatized | **Unsupported** (no IEEE 754 model in `Aeneas/Std`) |
| `NonZero*`, external crates, GTK | `NonZero*` supported; SIMD uses `#[cfg(kani)]` fallback | Needs `external_body` / wrappers | `NonZero*` absent from `Aeneas/Std/Core` (needs `TypesExternal`/`FunsExternal` models); external crates stubbed `--opaque` |
| Proof automation | Automatic (SAT) | Semi-automatic (Z3 + triggers) | **Interactive in Lean 4** (improved via `step*`/`agrind`/`scalar_tac`, but external `.lean` files must be kept aligned with Rust refactors) |
| Toolchain churn | 1 pinned version (`0.68.0`) | Weekly `vstd` + separate `rustc` | **3 coupled moving parts**: Charon nightly + Aeneas snapshot + Lean `v4.36.0` |
| Excluded Rust subsets | Real threads, C/FFI | Heavy concurrency, arbitrary `unsafe` | `unsafe`/SIMD (`health_avx2.rs`), concurrency (`gtk-lush-tasks`), interior mutability (`Cell`/`RefCell`), `return` in nested loops / outer `break`/`continue`, instantiating generics with `&mut T` (e.g. `iter_mut()`) |

## 4. Four Concrete PoC Sketches Against LushText Code

*(Exploration only: no `.lean` or `.rs` evaluation files were created in the
repository; sketches below reflect the inspected Rust modules and the Lean 4
backend patterns in `AeneasVerif/aeneas`.)*

### PoC 1 — `Utf8Carry` and `validate_utf8_bytewise` (Unbounded Chunk Independence)

- **Target:** `crates/lushtext-services/src/search/content_search/replace/stream/utf8.rs`
  and `utf8/kani_proofs.rs`.
- **Current limit:** Kani proves `utf8_seams_do_not_depend_on_the_chunk_size`
  only up to `CARRY_SOURCE = 8` bytes and fixed chunk sizes `1..=4`
  (`#[kani::unwind(10)]`). In Phase B, ESBMC `8.8.0` hit the `14,336 MiB`
  memory ceiling (`15,353 MiB` peak in `55.6 s`) on this harness. The Replace All
  line engine itself exceeded `8 GiB` in CBMC even at 2 symbolic bytes.
- **How Aeneas handles it:** `Utf8Carry` (`pending: [u8; 4]`, `len: usize`) and
  `validate_utf8_bytewise` translate cleanly into pure Lean functions over
  `Array U8 4#usize` and `Slice U8`, turning `&mut self` in `feed` into
  state-passing `(Result Unit InvalidUtf8Error × Utf8Carry)`.
- **Unbounded Lean 4 claim beyond Kani:**
  - Define an invariant `Utf8Carry.Valid (c : Utf8Carry) (carried : List U8)`
    capturing `c.len.val = carried.length < 4` and incomplete UTF-8 prefix
    validity.
  - Prove `@[step] theorem Utf8Carry.feed.spec` for **any** `chunk : Slice U8`
    of arbitrary length against a compositional `validate_utf8_spec`.
  - Prove by structural induction over `chunks : List (Slice U8)` that any
    arbitrary heterogeneous partition of any byte stream yields the exact same
    accept/reject verdict as one-shot validation.
- **Practical caveat:** Just like Kani, Aeneas cannot verify `simdutf8::compat::from_utf8`
  (`unsafe` runtime-dispatched SIMD), so the `validate_utf8_bytewise` boundary
  remains an unverified equivalence gap pinned by tests.

### PoC 2 — `SettingsWriteBatch<K, V>` (`Vec`-Backed Batch vs. Kani's 59.6 GB OOM)

- **Target:** `crates/lushtext-model/src/persistence/settings_write_batch.rs` and
  `settings_write_batch/kani_proofs.rs`.
- **Current limit:** Trying to verify the whole `SettingsWriteBatch` in Kani
  (`BTreeMap`, sorted `Vec`, unsorted `Vec`) drove the workstation to `59.6 GB`
  at just 2 keys and 2 steps. The maintained Kani harness verifies only
  `KeyWriteState<u8>` (1 key, `VALUES = 3`, `STEPS = 6`).
- **How Aeneas handles it:**
  1. **`KeyWriteState<V>`:** Translates as a polymorphic `KeyWriteState V`
     structure in Lean. An inductive invariant over `RecordOutcome`,
     `observe_persisted`, `begin_flush`, and `acknowledge` proves the
     last-writer-wins / in-flight-baseline property for **any** `V` with lawful
     `Eq` and **unbounded** operation sequences (catching the same
     `in_flight`-first defect Kani originally uncovered).
  2. **The `SmallMap(Vec<(K, V)>)` wrapper (friction revealed):**
     `SmallMap::get_or_insert_with` accepts `impl FnOnce() -> V` and returns
     `&mut V`, and `SettingsWriteBatch::begin_flush` uses `self.keys.iter_mut()`.
     Instantiating generics/traits with `&mut T` (such as `Iterator::Item = &mut (K, V)`)
     is a documented Aeneas limitation. Translating `SettingsWriteBatch` whole
     would require rewriting `iter_mut()` loops into indexed `0..len` loops.
- **Assessment:** Shows both Aeneas's strength (polymorphic unbounded state
  machines over `Vec`) and its real-world ergonomic friction against idiomatic
  Rust iterators and closures.

### PoC 3 — `clamped_preview_width` (`Sp` Value Type, 3-Way Comparison)

- **Target:** `crates/lushtext-ui/src/ui/markdown_preview/policy.rs:78-84`.
- **3-way comparison:**
  - **Kani:** `< 0.2 s`, 100% complete over every `i32` (`Sp`), in-tree.
  - **Verus (V1):** `~1.0 s`, 100% complete, required copy + drift table or
    `vstd` rewrite + compiling `lushtext-ui` GTK dependencies under a second
    `rustc` (`~107 s` cold).
  - **Aeneas:** Zero edits to `policy.rs` (`Sp` becomes `structure Sp where _0 : I32`),
    proves no-panic, floor, `1/3` bound, and 2-call monotonicity with `step*` +
    `agrind`. However, running `charon cargo` on `lushtext-ui` pays the same
    GTK `-sys` build tax under Charon's nightly, while delivering **zero
    additional verification strength** over Kani's already complete finite-`i32`
    proof.
- **Assessment:** Clear loss vs. Kani on bounded `i32` / whole-pixel UI policies.

### PoC 4 — `ProtectedInstallLimits` / `ProtectedInstallCursor` vs. Draft Journal V2

- **4A (`crates/lushtext-model/src/document/protected_install.rs`, strong fit):**
  - `ProtectedInstallLimits::for_settle_budget` (`u64`/`u128` integer math in
    GTK-free `lushtext-model` with `#![forbid(clippy::float_arithmetic)]`): Kani
    K10 proves only non-panic and range `[MIN, MAX]`; **optimality** ("largest
    byte count fitting budget") was left to `proptest` due to CBMC `u128`
    multiplication/division cost. Lean 4 (`scalar_tac +nonLin` / `agrind`)
    handles exact `u128` optimality cleanly.
  - `ProtectedInstallCursor`: Kani's one-step induction covers documents of at
    most 8 bytes and up to 2 fold ranges (`head_chars` `0..=3`). Aeneas + Lean 4
    can lift the bound to arbitrary `text.len` and arbitrary ordered fold ranges,
    though `str` UTF-8 boundary helpers require `Aeneas/Std/String` lemmas.
- **4B (Draft Journal V2 — `journal_core.rs` + `journal_model.rs`, poor fit):**
  - Kani already proves `journal_core.rs` exhaustively in `0.35 s`, and
    Track B2 (`stateright-shared`) checks bounded multi-window/process scopes in
    `0.1 s`–`3.4 s` without drift.
  - As documented in [`formal-verification-verus.md`](./formal-verification-verus.md),
    the V2 bottleneck is discovering and maintaining a ~31+ conjunct quantified
    inductive invariant across 16 transitions, not the bridge to `journal_core`.
    Encoding and maintaining 16 Lean preservation lemmas across `RestoreEnding`
    or journal changes would carry higher manual proof-maintenance cost than
    Verus (where Z3 automates more of the invariant checks).

## 5. Decision and Revisit Triggers

**Decision (2026-12-01): Do not adopt Aeneas in the maintained verification stack.**

Rationale:

1. **Single-maintainer fixed cost:** Adding a second formal stack (Charon nightly
   + Aeneas nightly + Lean `v4.36.0`) violates the consolidation principle in
   [`formal-verification.md`](./formal-verification.md) without closing an
   urgent bug class.
2. **Higher-value complementary lanes already validated:** Track B2
   (`stateright-shared` + `loom`) and Track B3 (ASan/LSan) directly target
   concurrency, wakeup/slab protocols, and C/FFI heap safety — areas Aeneas
   cannot model and where real defects occur (alongside Gap A GTK axioms and
   imperative shell coordination).
3. **Subset and maintenance friction:** No `f64`, no `BTreeMap`/`HashMap`, no
   `iter_mut()` / `&mut`-instantiated generics, no `NonZero*` std model, and
   external `.lean` proofs break whenever Rust functions are refactored.

**When Aeneas beats Verus and warrants a disposable spike:**

If a future trigger genuinely requires an **unbounded deductive proof** of a
**pure sequential integer/slice/vector algorithm** inside `lushtext-model` or
`lushtext-services` (such as `Utf8Carry`, `protected_install`, `kept_run_offset`,
or a new rope/folding/search engine) **and** keeping production crates free of
`vstd` / `verus!` annotations is a priority, Aeneas's strictly extrinsic model
makes it a stronger candidate than Verus for a time-boxed, disposable evaluation
in `formal/evaluation/`.
