// SPDX-License-Identifier: GPL-3.0-or-later

//! Workflow-neutral one-active/one-latest single-flight coordination.
//!
//! Several workflows keep at most one active background request and at most one
//! latest superseding request: command-palette search, notes browsing, bookmark
//! excerpt previews, local-history preview selection, and workspace content
//! search. They all share this GTK-free primitive rather than re-implementing
//! submit/finish/supersede generation semantics per workflow. Palette search
//! keeps its palette-named aliases in `services::palette::runtime`; non-palette
//! consumers depend on these neutral names directly.

use std::sync::Arc;
#[cfg(test)]
use std::sync::atomic::AtomicUsize;
use std::sync::atomic::{AtomicBool, Ordering};

use lushtext_model::values::{FlightGeneration, GenerationCounter};

/// Cooperative cancellation token scoped to one active generation.
#[derive(Clone, Debug, Default)]
pub struct FlightCancellation {
    cancelled: Arc<AtomicBool>,
    #[cfg(test)]
    cancel_after_checks: Arc<AtomicUsize>,
    #[cfg(test)]
    checks: Arc<AtomicUsize>,
}

impl FlightCancellation {
    /// Request cancellation and report whether this is the first request.
    #[must_use]
    pub fn cancel(&self) -> bool {
        !self.cancelled.swap(true, Ordering::Relaxed)
    }

    /// Return whether the owning generation has been superseded.
    #[must_use]
    pub fn is_cancelled(&self) -> bool {
        #[cfg(test)]
        {
            let cancel_after = self.cancel_after_checks.load(Ordering::Relaxed);
            if cancel_after > 0
                && self
                    .checks
                    .fetch_add(1, Ordering::Relaxed)
                    .saturating_add(1)
                    >= cancel_after
            {
                self.cancelled.store(true, Ordering::Relaxed);
            }
        }
        self.cancelled.load(Ordering::Relaxed)
    }

    #[cfg(test)]
    pub(crate) fn cancel_after_checks_for_test(&self, checks: usize) {
        self.checks.store(0, Ordering::Relaxed);
        self.cancel_after_checks
            .store(checks.max(1), Ordering::Relaxed);
    }
}

/// One request admitted as the coordinator's sole active generation.
#[derive(Debug)]
pub struct SingleFlightStart<R, G = FlightGeneration> {
    pub generation: G,
    pub request: R,
    pub cancellation: FlightCancellation,
}

/// Outcome of submitting one request to [`SingleFlightCoordinator`].
#[derive(Debug)]
pub enum FlightSubmission<R, G = FlightGeneration> {
    /// Coordinator was idle and admitted the request under its new generation.
    Started(SingleFlightStart<R, G>),
    /// An active generation already owns the worker; this request is retained
    /// as latest pending and supersedes prior requests.
    Superseded { active_generation: G },
}

#[derive(Debug)]
struct ActiveFlight<G> {
    generation: G,
    cancellation: FlightCancellation,
}

#[derive(Debug)]
struct PendingFlight<R, G> {
    generation: G,
    request: R,
}

#[derive(Debug)]
enum FlightState<R, G> {
    Idle,
    Active(ActiveFlight<G>),
    ActiveWithPending {
        active: ActiveFlight<G>,
        pending: PendingFlight<R, G>,
    },
}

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

/// Retain at most one active request and one latest superseding request.
#[derive(Debug)]
pub struct SingleFlightCoordinator<R, G = FlightGeneration> {
    current_generation: G,
    state: FlightState<R, G>,
    snapshot: SingleFlightSnapshot,
}

impl<R, G: GenerationCounter> Default for SingleFlightCoordinator<R, G> {
    fn default() -> Self {
        Self {
            current_generation: G::ZERO,
            state: FlightState::Idle,
            snapshot: SingleFlightSnapshot::default(),
        }
    }
}

impl<R, G: GenerationCounter> SingleFlightCoordinator<R, G> {
    /// Submit a request, returning a typed admission/supersession decision.
    pub fn submit_outcome(&mut self, request: R) -> FlightSubmission<R, G> {
        let generation = self.advance_generation();
        let previous = std::mem::replace(&mut self.state, FlightState::Idle);
        match previous {
            FlightState::Idle => FlightSubmission::Started(self.start(generation, request)),
            FlightState::Active(active) | FlightState::ActiveWithPending { active, .. } => {
                if active.cancellation.cancel() {
                    self.snapshot.cancellation_requests =
                        self.snapshot.cancellation_requests.saturating_add(1);
                }
                let active_generation = active.generation;
                self.state = FlightState::ActiveWithPending {
                    active,
                    pending: PendingFlight {
                        generation,
                        request,
                    },
                };
                self.snapshot.pending_high_water = self.snapshot.pending_high_water.max(1);
                FlightSubmission::Superseded { active_generation }
            }
        }
    }

    /// Submit a request, starting it only when no older generation owns the worker.
    pub fn submit(&mut self, request: R) -> Option<SingleFlightStart<R, G>> {
        match self.submit_outcome(request) {
            FlightSubmission::Started(start) => Some(start),
            FlightSubmission::Superseded { .. } => None,
        }
    }

    /// Release one completed active generation and start only the latest request.
    pub fn finish(&mut self, generation: G) -> Option<SingleFlightStart<R, G>> {
        let matches_active = matches!(
            &self.state,
            FlightState::Active(active) | FlightState::ActiveWithPending { active, .. }
                if active.generation == generation
        );
        if !matches_active {
            return None;
        }
        match std::mem::replace(&mut self.state, FlightState::Idle) {
            FlightState::Idle | FlightState::Active(_) => None,
            FlightState::ActiveWithPending { pending, .. } => {
                Some(self.start(pending.generation, pending.request))
            }
        }
    }

    /// Invalidate visible work while retaining only the active token until completion.
    pub fn invalidate(&mut self) {
        self.advance_generation();
        self.state = match std::mem::replace(&mut self.state, FlightState::Idle) {
            FlightState::Idle => FlightState::Idle,
            FlightState::Active(active) | FlightState::ActiveWithPending { active, .. } => {
                if active.cancellation.cancel() {
                    self.snapshot.cancellation_requests =
                        self.snapshot.cancellation_requests.saturating_add(1);
                }
                FlightState::Active(active)
            }
        };
    }

    /// Drop only the latest pending request, leaving the active generation to
    /// drain on its own. Unlike [`invalidate`](Self::invalidate) this does not
    /// advance the generation or cancel the active token.
    pub fn clear_pending(&mut self) {
        self.state = match std::mem::replace(&mut self.state, FlightState::Idle) {
            FlightState::Idle => FlightState::Idle,
            FlightState::Active(active) | FlightState::ActiveWithPending { active, .. } => {
                FlightState::Active(active)
            }
        };
    }

    /// Return whether active or latest work still belongs to the coordinator.
    #[must_use]
    pub fn has_work(&self) -> bool {
        !matches!(self.state, FlightState::Idle)
    }

    /// Return the currently active generation, if one owns the worker.
    #[must_use]
    pub fn active_generation(&self) -> Option<G> {
        match &self.state {
            FlightState::Idle => None,
            FlightState::Active(active) | FlightState::ActiveWithPending { active, .. } => {
                Some(active.generation)
            }
        }
    }

    /// Return whether a completion still belongs to the latest requested generation.
    #[must_use]
    pub fn is_current(&self, generation: G) -> bool {
        self.current_generation == generation
    }

    /// Return scalar ownership and high-water evidence without exposing requests.
    #[must_use]
    pub fn snapshot(&self) -> SingleFlightSnapshot {
        let (active, pending) = match &self.state {
            FlightState::Idle => (0, 0),
            FlightState::Active(_) => (1, 0),
            FlightState::ActiveWithPending { .. } => (1, 1),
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

    fn start(&mut self, generation: G, request: R) -> SingleFlightStart<R, G> {
        let cancellation = FlightCancellation::default();
        self.state = FlightState::Active(ActiveFlight {
            generation,
            cancellation: cancellation.clone(),
        });
        self.snapshot.started = self.snapshot.started.saturating_add(1);
        self.snapshot.active_high_water = self.snapshot.active_high_water.max(1);
        SingleFlightStart {
            generation,
            request,
            cancellation,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn coordinator_retains_only_active_and_latest_request() {
        let mut coordinator: SingleFlightCoordinator<&str> = SingleFlightCoordinator::default();
        let first = coordinator.submit("first").expect("first request starts");
        assert!(coordinator.submit("middle").is_none());
        assert!(coordinator.submit("latest").is_none());
        assert!(first.cancellation.is_cancelled());
        assert_eq!(coordinator.active_generation(), Some(first.generation));
        assert_eq!(
            coordinator.snapshot(),
            SingleFlightSnapshot {
                active: 1,
                pending: 1,
                active_high_water: 1,
                pending_high_water: 1,
                started: 1,
                cancellation_requests: 1,
            }
        );

        let latest = coordinator
            .finish(first.generation)
            .expect("latest request starts after active finishes");
        assert_eq!(latest.request, "latest");
    }

    #[test]
    fn clear_pending_drops_latest_without_cancelling_active() {
        let mut coordinator: SingleFlightCoordinator<&str> = SingleFlightCoordinator::default();
        let first = coordinator.submit("first").expect("first request starts");
        assert!(coordinator.submit("latest").is_none());
        coordinator.clear_pending();
        assert_eq!(coordinator.snapshot().pending, 0);
        assert_eq!(coordinator.active_generation(), Some(first.generation));
        assert!(coordinator.finish(first.generation).is_none());
    }

    #[test]
    fn submit_outcome_reports_started_and_superseded_with_domain_generation() {
        use lushtext_model::values::HistoryPreviewGeneration;

        let mut coordinator: SingleFlightCoordinator<&'static str, HistoryPreviewGeneration> =
            SingleFlightCoordinator::default();
        let super::FlightSubmission::Started(first) = coordinator.submit_outcome("first") else {
            panic!("first idle submission must start immediately");
        };
        let super::FlightSubmission::Superseded { active_generation } =
            coordinator.submit_outcome("queued")
        else {
            panic!("concurrent submission must report Superseded");
        };
        assert_eq!(active_generation, first.generation);
        assert!(first.cancellation.is_cancelled());
    }
}
