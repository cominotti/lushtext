// SPDX-License-Identifier: MIT OR Apache-2.0

//! Kani harnesses over the pure [`GenerationGate`] and [`TimerToken`]
//! primitives (`crates/gtk-lush/settle/src/lib.rs`).
//!
//! Domain: exhaustive over every `u32` initial generation and probe token,
//! including `u32::MAX -> TimerToken(0)` wrap-around.
//!
//! Compiled only under `cfg(kani)` (`invowk cmd kani`).

use std::cell::Cell;

use super::{GenerationGate, TimerToken};

/// [`GenerationGate`] advances monotonically modulo `2^32`, wraps cleanly from
/// `u32::MAX` to `TimerToken(0)`, invalidates the prior token, and matches only
/// the newest token via [`GenerationGate::is_current`].
#[kani::proof]
fn generation_gate_advances_and_invalidates_with_wrap_around() {
    let default_gate = GenerationGate::default();
    assert!(default_gate.is_current(TimerToken(0)));
    assert_eq!(default_gate.advance(), TimerToken(1));

    let initial: u32 = kani::any();
    let gate = GenerationGate {
        generation: Cell::new(initial),
    };
    let prev = TimerToken(initial);
    assert!(gate.is_current(prev));

    let t1 = gate.advance();
    assert_eq!(t1.value(), initial.wrapping_add(1));
    assert!(gate.is_current(t1));
    assert!(!gate.is_current(prev));
    assert_ne!(t1, prev);

    let t2 = gate.invalidate();
    assert_eq!(t2.value(), t1.value().wrapping_add(1));
    assert!(gate.is_current(t2));
    assert!(!gate.is_current(t1));

    let probe: u32 = kani::any();
    assert_eq!(gate.is_current(TimerToken(probe)), probe == t2.value());

    let wrap_gate = GenerationGate {
        generation: Cell::new(u32::MAX),
    };
    let wrapped = wrap_gate.advance();
    assert_eq!(wrapped, TimerToken(0));
    assert_eq!(wrapped.value(), 0);
    assert!(wrap_gate.is_current(TimerToken(0)));
    assert!(!wrap_gate.is_current(TimerToken(u32::MAX)));

    kani::cover!(initial == u32::MAX);
    kani::cover!(initial == 0);
}

/// Pin: saturating generation increments instead of wrapping at `u32::MAX`
/// would fail to invalidate the previous `TimerToken(u32::MAX)`.
#[kani::proof]
#[kani::should_panic]
fn generation_gate_saturating_advance_collides_at_u32_max() {
    let gate = GenerationGate {
        generation: Cell::new(u32::MAX),
    };
    let token = TimerToken(u32::MAX);
    assert!(gate.is_current(token));

    // Broken advance using saturating_add instead of wrapping_add:
    gate.generation.set(gate.generation.get().saturating_add(1));
    assert!(!gate.is_current(token));
}
