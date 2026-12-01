// SPDX-License-Identifier: GPL-3.0-or-later

//! Pure `Arc`-free state machine for one-active / one-latest single-flight
//! coordination.
//!
//! [`SingleFlightCoordinator`](super::SingleFlightCoordinator) wraps
//! [`SingleFlightCore`] with [`FlightCancellation`](super::FlightCancellation)
//! so cancellation atomics stay outside the Kani-verified core.
//!
//! Kani proof domain (`kani_proofs::single_flight_core_invariants_hold_over_six_steps`):
//! any 6-step interleaving of `submit_outcome`, `submit`, `finish` (current or
//! arbitrary generation), `invalidate`, and `clear_pending` on
//! `SingleFlightCore<u8, FlightGeneration>`.

use lushtext_model::values::{FlightGeneration, GenerationCounter};

/// Scalar ownership snapshot used by tests and benchmark evidence.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SingleFlightSnapshot {
    pub active: usize,
    pub pending: usize,
    pub active_high_water: usize,
    pub pending_high_water: usize,
    pub started: usize,
    pub cancellation_requests: usize,
}

#[derive(Debug)]
pub(super) struct CoreStart<R, G = FlightGeneration> {
    pub(super) generation: G,
    pub(super) request: R,
}

#[derive(Debug)]
pub(super) enum CoreSubmission<R, G = FlightGeneration> {
    Started(CoreStart<R, G>),
    Superseded {
        active_generation: G,
        cancel_active: bool,
    },
}

#[derive(Debug)]
struct ActiveFlightCore<G> {
    generation: G,
    cancelled: bool,
}

#[derive(Debug)]
struct PendingFlightCore<R, G> {
    generation: G,
    request: R,
}

#[derive(Debug)]
enum FlightStateCore<R, G> {
    Idle,
    Active(ActiveFlightCore<G>),
    ActiveWithPending {
        active: ActiveFlightCore<G>,
        pending: PendingFlightCore<R, G>,
    },
}

/// Pure one-active / one-latest single-flight state machine without atomics.
#[derive(Debug)]
pub(super) struct SingleFlightCore<R, G = FlightGeneration> {
    current_generation: G,
    state: FlightStateCore<R, G>,
    snapshot: SingleFlightSnapshot,
}

impl<R, G: GenerationCounter> Default for SingleFlightCore<R, G> {
    fn default() -> Self {
        Self {
            current_generation: G::ZERO,
            state: FlightStateCore::Idle,
            snapshot: SingleFlightSnapshot::default(),
        }
    }
}

impl<R, G: GenerationCounter> SingleFlightCore<R, G> {
    /// Submit a request, returning whether it started immediately or superseded
    /// an active generation (and whether this is the first cancellation request
    /// for that active generation).
    pub(super) fn submit_outcome(&mut self, request: R) -> CoreSubmission<R, G> {
        let generation = self.advance_generation();
        let previous = std::mem::replace(&mut self.state, FlightStateCore::Idle);
        match previous {
            FlightStateCore::Idle => CoreSubmission::Started(self.start(generation, request)),
            FlightStateCore::Active(mut active)
            | FlightStateCore::ActiveWithPending { mut active, .. } => {
                let cancel_active = !active.cancelled;
                if cancel_active {
                    active.cancelled = true;
                    self.snapshot.cancellation_requests =
                        self.snapshot.cancellation_requests.saturating_add(1);
                }
                let active_generation = active.generation;
                self.state = FlightStateCore::ActiveWithPending {
                    active,
                    pending: PendingFlightCore {
                        generation,
                        request,
                    },
                };
                self.snapshot.pending_high_water = self.snapshot.pending_high_water.max(1);
                CoreSubmission::Superseded {
                    active_generation,
                    cancel_active,
                }
            }
        }
    }

    /// Submit a request, starting it only when no older generation owns the worker.
    #[cfg(kani)]
    pub(super) fn submit(&mut self, request: R) -> Option<CoreStart<R, G>> {
        match self.submit_outcome(request) {
            CoreSubmission::Started(start) => Some(start),
            CoreSubmission::Superseded { .. } => None,
        }
    }

    /// Release one completed active generation and start only the latest request.
    pub(super) fn finish(&mut self, generation: G) -> Option<CoreStart<R, G>> {
        let matches_active = matches!(
            &self.state,
            FlightStateCore::Active(active) | FlightStateCore::ActiveWithPending { active, .. }
                if active.generation == generation
        );
        if !matches_active {
            return None;
        }
        match std::mem::replace(&mut self.state, FlightStateCore::Idle) {
            FlightStateCore::Idle | FlightStateCore::Active(_) => None,
            FlightStateCore::ActiveWithPending { pending, .. } => {
                Some(self.start(pending.generation, pending.request))
            }
        }
    }

    /// Invalidate visible work while retaining only the active token until
    /// completion. Returns whether the active generation transitioned to
    /// cancelled for the first time.
    pub(super) fn invalidate(&mut self) -> bool {
        self.advance_generation();
        let mut cancel_active = false;
        self.state = match std::mem::replace(&mut self.state, FlightStateCore::Idle) {
            FlightStateCore::Idle => FlightStateCore::Idle,
            FlightStateCore::Active(mut active)
            | FlightStateCore::ActiveWithPending { mut active, .. } => {
                if !active.cancelled {
                    active.cancelled = true;
                    self.snapshot.cancellation_requests =
                        self.snapshot.cancellation_requests.saturating_add(1);
                    cancel_active = true;
                }
                FlightStateCore::Active(active)
            }
        };
        cancel_active
    }

    /// Drop only the latest pending request, leaving the active generation intact.
    pub(super) fn clear_pending(&mut self) {
        self.state = match std::mem::replace(&mut self.state, FlightStateCore::Idle) {
            FlightStateCore::Idle => FlightStateCore::Idle,
            FlightStateCore::Active(active) | FlightStateCore::ActiveWithPending { active, .. } => {
                FlightStateCore::Active(active)
            }
        };
    }

    /// Return whether active or latest work still belongs to the coordinator.
    #[must_use]
    pub(super) fn has_work(&self) -> bool {
        !matches!(self.state, FlightStateCore::Idle)
    }

    /// Return the currently active generation, if one owns the worker.
    #[must_use]
    pub(super) fn active_generation(&self) -> Option<G> {
        match &self.state {
            FlightStateCore::Idle => None,
            FlightStateCore::Active(active) | FlightStateCore::ActiveWithPending { active, .. } => {
                Some(active.generation)
            }
        }
    }

    /// Return whether the active generation has already been marked cancelled.
    #[cfg(kani)]
    #[must_use]
    pub(super) fn active_is_cancelled(&self) -> bool {
        match &self.state {
            FlightStateCore::Idle => false,
            FlightStateCore::Active(active) | FlightStateCore::ActiveWithPending { active, .. } => {
                active.cancelled
            }
        }
    }

    /// Return whether a completion still belongs to the latest requested generation.
    #[must_use]
    pub(super) fn is_current(&self, generation: G) -> bool {
        self.current_generation == generation
    }

    /// Return scalar ownership and high-water evidence without exposing requests.
    #[must_use]
    pub(super) fn snapshot(&self) -> SingleFlightSnapshot {
        let (active, pending) = match &self.state {
            FlightStateCore::Idle => (0, 0),
            FlightStateCore::Active(_) => (1, 0),
            FlightStateCore::ActiveWithPending { .. } => (1, 1),
        };
        SingleFlightSnapshot {
            active,
            pending,
            ..self.snapshot
        }
    }

    fn advance_generation(&mut self) -> G {
        self.current_generation = self.current_generation.next();
        self.current_generation
    }

    fn start(&mut self, generation: G, request: R) -> CoreStart<R, G> {
        self.state = FlightStateCore::Active(ActiveFlightCore {
            generation,
            cancelled: false,
        });
        self.snapshot.started = self.snapshot.started.saturating_add(1);
        self.snapshot.active_high_water = self.snapshot.active_high_water.max(1);
        CoreStart {
            generation,
            request,
        }
    }
}

#[cfg(kani)]
mod kani_proofs;
