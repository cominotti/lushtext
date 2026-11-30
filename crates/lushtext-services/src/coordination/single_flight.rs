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

mod core;

use std::sync::Arc;
#[cfg(test)]
use std::sync::atomic::AtomicUsize;
use std::sync::atomic::{AtomicBool, Ordering};

pub use core::SingleFlightSnapshot;
use core::{CoreSubmission, SingleFlightCore};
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

/// Retain at most one active request and one latest superseding request.
#[derive(Debug)]
pub struct SingleFlightCoordinator<R, G = FlightGeneration> {
    core: SingleFlightCore<R, G>,
    active_cancellation: Option<FlightCancellation>,
}

impl<R, G: GenerationCounter> Default for SingleFlightCoordinator<R, G> {
    fn default() -> Self {
        Self {
            core: SingleFlightCore::default(),
            active_cancellation: None,
        }
    }
}

impl<R, G: GenerationCounter> SingleFlightCoordinator<R, G> {
    /// Submit a request, returning a typed admission/supersession decision.
    pub fn submit_outcome(&mut self, request: R) -> FlightSubmission<R, G> {
        match self.core.submit_outcome(request) {
            CoreSubmission::Started(start) => {
                let cancellation = FlightCancellation::default();
                self.active_cancellation = Some(cancellation.clone());
                FlightSubmission::Started(SingleFlightStart {
                    generation: start.generation,
                    request: start.request,
                    cancellation,
                })
            }
            CoreSubmission::Superseded {
                active_generation,
                cancel_active,
            } => {
                if cancel_active && let Some(cancellation) = &self.active_cancellation {
                    let _ = cancellation.cancel();
                }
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
        if self.core.active_generation() != Some(generation) {
            return None;
        }
        self.active_cancellation = None;
        self.core.finish(generation).map(|start| {
            let cancellation = FlightCancellation::default();
            self.active_cancellation = Some(cancellation.clone());
            SingleFlightStart {
                generation: start.generation,
                request: start.request,
                cancellation,
            }
        })
    }

    /// Invalidate visible work while retaining only the active token until completion.
    pub fn invalidate(&mut self) {
        if self.core.invalidate()
            && let Some(cancellation) = &self.active_cancellation
        {
            let _ = cancellation.cancel();
        }
    }

    /// Drop only the latest pending request, leaving the active generation to
    /// drain on its own. Unlike [`invalidate`](Self::invalidate) this does not
    /// advance the generation or cancel the active token.
    pub fn clear_pending(&mut self) {
        self.core.clear_pending();
    }

    /// Return whether active or latest work still belongs to the coordinator.
    #[must_use]
    pub fn has_work(&self) -> bool {
        self.core.has_work()
    }

    /// Return the currently active generation, if one owns the worker.
    #[must_use]
    pub fn active_generation(&self) -> Option<G> {
        self.core.active_generation()
    }

    /// Return whether a completion still belongs to the latest requested generation.
    #[must_use]
    pub fn is_current(&self, generation: G) -> bool {
        self.core.is_current(generation)
    }

    /// Return scalar ownership and high-water evidence without exposing requests.
    #[must_use]
    pub fn snapshot(&self) -> SingleFlightSnapshot {
        self.core.snapshot()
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
