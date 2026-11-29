// SPDX-License-Identifier: GPL-3.0-or-later

//! Plain-Rust policy for transient editor file-load ownership.
//!
//! GTK adapters keep weak page references and dispatch workers, while this
//! module owns byte weights, queue fairness, exclusive oversize admission, and
//! exact-once permit accounting without knowing about widgets or threads.

use std::collections::BTreeMap;

use crate::values::Bytes;

/// Shared transient payload budget for ordinary file loads.
///
/// This matches the live-editor upper budget so ordinary restore bursts cannot
/// retain more document-sized source/decode/install ownership than one full
/// steady-state editor budget. A supported request above this charge remains
/// possible, but only as the sole admitted payload.
///
/// Kind: cap; a power of two, rounded down.
pub const TRANSIENT_LOAD_SHARED_BUDGET_BYTES: u64 = 256 * 1024 * 1024;

/// Fixed per-load allowance for result metadata and allocator slack.
///
/// Kind: cap; a power of two, rounded down.
pub const TRANSIENT_LOAD_FIXED_OVERHEAD_BYTES: u64 = 1024 * 1024;

/// Conservative source-byte multiplier across read, decode, and GTK install.
///
/// Eight covers one raw source byte, up to three UTF-8 bytes after a legacy
/// single-byte decode, and the live editor's four-byte-per-character residency
/// estimate while decoded ownership overlaps installation. It is a policy
/// bound rather than an allocator/RSS measurement.
///
/// Once the worker read is done the raw source is gone, and the charge
/// shrinks to [`install_retained_weight`]: the decoded body plus that same
/// four-byte-per-character residency for every character the install has not
/// yet put into the buffer (the live editor budget only learns of them once
/// installed), so what this budget admits still covers every byte the load
/// owns while it overlaps the install (`defer-background-tab-layout`, review).
pub const TRANSIENT_LOAD_SOURCE_MULTIPLIER: u64 = 8;

/// The live editor's residency estimate per character (four UTF-8 bytes at
/// most), which a load still charges for characters not yet installed.
///
/// Kind: external fact; kept exact.
pub const LIVE_RESIDENCY_BYTES_PER_CHAR: u64 = 4;

/// Maximum UTF-8 body bytes produced from one admitted source byte.
///
/// The supported legacy single-byte encodings can expand one source byte to
/// one three-byte Unicode scalar. Reserving this bound before decode ensures a
/// successful body never waits unguarded for worker-side disposal capacity.
pub const DECODED_BODY_SOURCE_MULTIPLIER: u64 = 3;

/// Decoded content up to this size may be installed in one GTK turn.
///
/// Kind: derived; computed from the constants it names, not rounded.
pub const SYNCHRONOUS_INSTALL_THRESHOLD_BYTES: usize =
    super::buffer_replacement::SYNCHRONOUS_REPLACEMENT_THRESHOLD_BYTES;

/// Maximum decoded UTF-8 bytes considered by one chunked GTK install turn.
///
/// Kind: derived; computed from the constants it names, not rounded.
pub const INSTALL_SLICE_BYTES: usize = super::buffer_replacement::REPLACEMENT_INSERT_SLICE_BYTES;

/// Match the generic worker cap without making workers wait for admission.
///
/// Kind: cap; a power of two, rounded down.
pub const MAX_ADMITTED_FILE_LOADS: usize = 8;

/// Bound consecutive times active-tab priority may bypass the oldest request.
///
/// Kind: cap; a power of two, rounded down.
const MAX_CONSECUTIVE_ACTIVE_BYPASSES: u8 = 2;

/// Calculate one conservative transient charge with saturating arithmetic.
#[must_use]
pub const fn transient_load_weight(source_bytes: Bytes) -> Bytes {
    source_bytes
        .saturating_mul(TRANSIENT_LOAD_SOURCE_MULTIPLIER)
        .saturating_add(Bytes::from_bytes(TRANSIENT_LOAD_FIXED_OVERHEAD_BYTES))
}

/// The charge a load keeps once its worker read is done
/// ([`FileLoadAdmissionPolicy::retain_for_install`]): the decoded body, the
/// live editor's four-byte residency for each of its characters not yet
/// installed (at most one per byte, and none is installed yet), and the fixed
/// overhead. Never more than the grant it replaces.
#[must_use]
pub const fn install_retained_weight(body_bytes: Bytes) -> Bytes {
    body_bytes
        .saturating_add(body_bytes.saturating_mul(LIVE_RESIDENCY_BYTES_PER_CHAR))
        .saturating_add(Bytes::from_bytes(TRANSIENT_LOAD_FIXED_OVERHEAD_BYTES))
}

/// Calculate the conservative future-disposal charge for decoded text.
#[must_use]
pub const fn decoded_body_reservation_weight(source_bytes: Bytes) -> Bytes {
    source_bytes.saturating_mul(DECODED_BODY_SOURCE_MULTIPLIER)
}

/// Current UI priority for one compact queued request.
#[derive(Clone, Copy, Debug, Default, Eq, Ord, PartialEq, PartialOrd)]
pub enum FileLoadPriority {
    /// Background or non-selected tab.
    #[default]
    Normal,
    /// Currently selected editor tab.
    Active,
}

/// Scalar request retained before payload work is admitted.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct FileLoadAdmissionRequest {
    pub request_id: u64,
    pub owner_id: u64,
    pub sequence: u64,
    pub weight: u64,
    pub priority: FileLoadPriority,
}

/// One admitted payload charge that must later be released exactly once.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct FileLoadAdmissionGrant {
    pub request_id: u64,
    pub weight: u64,
    pub exclusive: bool,
}

/// Observable scalar accounting for tests, diagnostics, and smoke evidence.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct FileLoadAdmissionSnapshot {
    pub queued_count: usize,
    /// Grants still reading and decoding on a worker.
    pub active_count: usize,
    /// Grants whose decoded body is being installed into its buffer
    /// ([`FileLoadAdmissionPolicy::retain_for_install`]).
    pub installing_count: usize,
    pub active_weight: u64,
    pub high_water_weight: u64,
    pub exclusive_active: bool,
}

/// Deterministic byte-weighted queue and active-permit accounting.
#[derive(Debug)]
pub struct FileLoadAdmissionPolicy {
    budget: u64,
    max_active: usize,
    queued: BTreeMap<(u64, u64), FileLoadAdmissionRequest>,
    queued_by_id: BTreeMap<u64, (u64, u64)>,
    active: BTreeMap<u64, FileLoadAdmissionGrant>,
    /// Grants past their worker read, by request id, with the weight they
    /// still hold and whether they still run alone.
    installing: BTreeMap<u64, FileLoadAdmissionGrant>,
    active_weight: u64,
    high_water_weight: u64,
    exclusive_active: bool,
    consecutive_active_bypasses: u8,
}

impl Default for FileLoadAdmissionPolicy {
    fn default() -> Self {
        Self::new(TRANSIENT_LOAD_SHARED_BUDGET_BYTES, MAX_ADMITTED_FILE_LOADS)
    }
}

/// External transient pressure supplied alongside an admission pass.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct ExternalLoadPressure {
    /// Whether protected editor residency currently exceeds the live budget.
    pub protected_residency_over_budget: bool,
    /// Total byte weight held by active external workflows.
    pub active_weight: u64,
    /// Whether an exclusive external payload currently blocks concurrent loads.
    pub exclusive_active: bool,
}

impl FileLoadAdmissionPolicy {
    /// Build a policy with explicit bounds for deterministic tests and tools.
    #[must_use]
    pub const fn new(budget: u64, max_active: usize) -> Self {
        Self {
            budget,
            max_active,
            queued: BTreeMap::new(),
            queued_by_id: BTreeMap::new(),
            active: BTreeMap::new(),
            installing: BTreeMap::new(),
            active_weight: 0,
            high_water_weight: 0,
            exclusive_active: false,
            consecutive_active_bypasses: 0,
        }
    }

    /// Queue or replace one scalar request without admitting payload ownership.
    pub fn queue(&mut self, request: FileLoadAdmissionRequest) {
        self.cancel_queued(request.request_id);
        let key = (request.sequence, request.request_id);
        self.queued.insert(key, request);
        self.queued_by_id.insert(request.request_id, key);
    }

    /// Remove a request that has not yet acquired payload ownership.
    pub fn cancel_queued(&mut self, request_id: u64) -> bool {
        self.queued_by_id
            .remove(&request_id)
            .and_then(|key| self.queued.remove(&key))
            .is_some()
    }

    /// Refresh selected-tab priority without changing sequence fairness.
    pub fn update_priority(&mut self, request_id: u64, priority: FileLoadPriority) -> bool {
        let Some(key) = self.queued_by_id.get(&request_id).copied() else {
            return false;
        };
        let Some(request) = self.queued.get_mut(&key) else {
            return false;
        };
        request.priority = priority;
        true
    }

    /// Admit at most one current request.
    ///
    /// When protected live residency is already above its preferred bound, one
    /// payload may still make progress, but a second waits until it releases.
    /// The oldest capacity-blocked request also prevents later small requests
    /// from starving it indefinitely.
    pub fn admit_next(
        &mut self,
        protected_residency_over_budget: bool,
    ) -> Option<FileLoadAdmissionGrant> {
        self.admit_next_with_external(ExternalLoadPressure {
            protected_residency_over_budget,
            active_weight: 0,
            exclusive_active: false,
        })
    }

    /// Admit at most one request while accounting another transient lane.
    pub fn admit_next_with_external(
        &mut self,
        external: ExternalLoadPressure,
    ) -> Option<FileLoadAdmissionGrant> {
        if self.queued.is_empty()
            || self.max_active == 0
            || self.active.len() >= self.max_active
            || self.exclusive_active
            || external.exclusive_active
            || (external.protected_residency_over_budget
                && (!self.active.is_empty()
                    || !self.installing.is_empty()
                    || external.active_weight > 0))
        {
            return None;
        }

        let (&oldest_key, &oldest_request) = self.queued.first_key_value()?;
        if !self.request_fits(oldest_request, external.active_weight) {
            return None;
        }
        let chosen_key = if oldest_request.priority == FileLoadPriority::Normal
            && self.consecutive_active_bypasses < MAX_CONSECUTIVE_ACTIVE_BYPASSES
        {
            self.queued
                .iter()
                .skip(1)
                .find(|(_, request)| {
                    request.priority == FileLoadPriority::Active
                        && self.request_fits(**request, external.active_weight)
                })
                .map_or(oldest_key, |(key, _)| *key)
        } else {
            oldest_key
        };

        if chosen_key == oldest_key {
            self.consecutive_active_bypasses = 0;
        } else {
            self.consecutive_active_bypasses = self.consecutive_active_bypasses.saturating_add(1);
        }

        let request = self.queued.remove(&chosen_key)?;
        self.queued_by_id.remove(&request.request_id);
        let exclusive = request.weight > self.budget;
        let grant = FileLoadAdmissionGrant {
            request_id: request.request_id,
            weight: request.weight,
            exclusive,
        };
        self.active_weight = self.active_weight.saturating_add(request.weight);
        self.high_water_weight = self.high_water_weight.max(self.active_weight);
        self.exclusive_active = exclusive;
        self.active.insert(request.request_id, grant);
        Some(grant)
    }

    /// One grant's worker read is done and its decoded body goes into its
    /// buffer (`defer-background-tab-layout`): it no longer holds a reading
    /// slot (`max_active` mirrors the worker cap, and an install uses no
    /// worker), and its charge shrinks to `retained_weight`
    /// ([`install_retained_weight`]: the decoded body plus the residency of
    /// the characters not yet installed), never more than it was granted. An
    /// oversize grant keeps running alone until it is released: its install
    /// still overlaps a body and a buffer of a size the budget never admitted
    /// alongside other loads. Returns false for an unknown or already
    /// installing grant.
    pub fn retain_for_install(&mut self, request_id: u64, retained_weight: u64) -> bool {
        let Some(mut grant) = self.active.remove(&request_id) else {
            return false;
        };
        let retained = retained_weight.min(grant.weight);
        self.active_weight = self
            .active_weight
            .saturating_sub(grant.weight)
            .saturating_add(retained);
        grant.weight = retained;
        self.installing.insert(request_id, grant);
        true
    }

    /// Release one active request, returning false for stale or duplicate drops.
    pub fn release(&mut self, request_id: u64) -> bool {
        let Some(grant) = self
            .active
            .remove(&request_id)
            .or_else(|| self.installing.remove(&request_id))
        else {
            return false;
        };
        self.active_weight = self.active_weight.saturating_sub(grant.weight);
        if grant.exclusive {
            self.exclusive_active = false;
        }
        true
    }

    /// Return scalar state without exposing queue or permit internals.
    #[must_use]
    pub fn snapshot(&self) -> FileLoadAdmissionSnapshot {
        FileLoadAdmissionSnapshot {
            queued_count: self.queued.len(),
            active_count: self.active.len(),
            installing_count: self.installing.len(),
            active_weight: self.active_weight,
            high_water_weight: self.high_water_weight,
            exclusive_active: self.exclusive_active,
        }
    }

    fn request_fits(&self, request: FileLoadAdmissionRequest, external_weight: u64) -> bool {
        if request.weight > self.budget {
            self.active.is_empty() && self.installing.is_empty() && external_weight == 0
        } else {
            self.active_weight
                .saturating_add(external_weight)
                .saturating_add(request.weight)
                <= self.budget
        }
    }
}

/// Return the next UTF-8-safe byte boundary for one install slice.
///
/// A **named domain synonym**, not a second implementation: the load workflow
/// narrates in load vocabulary ("install slice"), while the arithmetic belongs to
/// the cross-cutting bounded buffer-replacement policy
/// ([`next_replacement_boundary`](super::buffer_replacement::next_replacement_boundary),
/// owned by `WFR-BUFFER-REPLACEMENT`, itself the entry point of
/// [`slice_end_after_paragraph`](super::paragraph_boundary::slice_end_after_paragraph)).
/// Calling through here rather than copying it is what keeps the
/// **paragraph-boundary contract** single-sourced: every slice ends just after a
/// GTK paragraph delimiter (`\n`, `\r`, `\r\n` kept whole, or U+2029) so GTK
/// never re-lays-out an already-installed paragraph, and a paragraph larger than
/// the slice budget installs in one turn. Read those functions' documentation
/// for the contract itself; this wrapper adds nothing but the name.
#[must_use]
pub fn next_install_boundary(text: &str, start: usize) -> usize {
    super::buffer_replacement::next_replacement_boundary(text, start)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn request(
        request_id: u64,
        owner_id: u64,
        sequence: u64,
        weight: u64,
        priority: FileLoadPriority,
    ) -> FileLoadAdmissionRequest {
        FileLoadAdmissionRequest {
            request_id,
            owner_id,
            sequence,
            weight,
            priority,
        }
    }

    #[test]
    fn weight_and_install_bounds_saturate_and_preserve_unicode() {
        assert_eq!(
            transient_load_weight(Bytes::from_bytes(10)).as_bytes(),
            TRANSIENT_LOAD_FIXED_OVERHEAD_BYTES + 10 * TRANSIENT_LOAD_SOURCE_MULTIPLIER
        );
        assert_eq!(transient_load_weight(Bytes::MAX), Bytes::MAX);
        assert_eq!(
            decoded_body_reservation_weight(Bytes::from_bytes(10)).as_bytes(),
            30
        );
        assert_eq!(decoded_body_reservation_weight(Bytes::MAX), Bytes::MAX);

        let text = format!("{}\n🙂tail", "a".repeat(INSTALL_SLICE_BYTES - 1));
        let end = next_install_boundary(&text, 0);
        assert!(text.is_char_boundary(end));
        assert_eq!(end, INSTALL_SLICE_BYTES);
        assert!(text[..end].ends_with('\n'));
        assert_eq!(next_install_boundary(&text, text.len()), text.len());
    }

    #[test]
    fn install_slices_end_after_every_gtk_paragraph_delimiter() {
        // The load install path shares the GTK delimiter contract: CR-only and
        // U+2029-separated documents above the synchronous threshold install
        // in several bounded slices, and a CRLF pair at the budget edge stays
        // whole.
        for delimiter in ["\r", "\u{2029}", "\r\n"] {
            let line = format!("{}{delimiter}", "x".repeat(1_000));
            let text = line.repeat(SYNCHRONOUS_INSTALL_THRESHOLD_BYTES / line.len() + 1);
            let mut start = 0;
            let mut slices = 0;
            while start < text.len() {
                let end = next_install_boundary(&text, start);
                assert!(end > start && end - start <= INSTALL_SLICE_BYTES);
                assert!(text[..end].ends_with(delimiter));
                start = end;
                slices += 1;
            }
            assert!(slices > 1, "{delimiter:?} document installed in one turn");
        }
    }

    #[test]
    fn an_installing_grant_frees_its_reading_slot_and_keeps_only_its_retained_weight() {
        let mut policy = FileLoadAdmissionPolicy::new(100, 1);
        policy.queue(request(1, 1, 1, 65, FileLoadPriority::Normal));
        policy.queue(request(2, 2, 2, 65, FileLoadPriority::Normal));
        assert_eq!(
            policy.admit_next(false).map(|grant| grant.request_id),
            Some(1)
        );
        assert_eq!(
            policy.admit_next(false),
            None,
            "one reading slot, and no budget"
        );

        assert!(policy.retain_for_install(1, 9));
        assert!(
            !policy.retain_for_install(1, 9),
            "a grant moves to installing once"
        );
        let snapshot = policy.snapshot();
        assert_eq!(snapshot.active_count, 0);
        assert_eq!(snapshot.installing_count, 1);
        assert_eq!(snapshot.active_weight, 9);
        assert_eq!(
            policy.admit_next(false).map(|grant| grant.request_id),
            Some(2)
        );
        assert_eq!(policy.snapshot().active_weight, 74);
        assert_eq!(policy.snapshot().high_water_weight, 74);

        assert!(policy.release(1));
        assert!(
            !policy.release(1),
            "an installing grant is released exactly once"
        );
        assert_eq!(policy.snapshot().active_weight, 65);
        assert!(policy.release(2));
        assert_eq!(policy.snapshot().active_weight, 0);
        assert_eq!(policy.snapshot().installing_count, 0);
    }

    #[test]
    fn an_installing_grant_never_grows_and_an_oversize_one_keeps_running_alone() {
        let mut policy = FileLoadAdmissionPolicy::new(10, 8);
        policy.queue(request(1, 1, 1, 11, FileLoadPriority::Normal));
        policy.queue(request(2, 2, 2, 4, FileLoadPriority::Normal));
        assert!(
            policy
                .admit_next(false)
                .is_some_and(|grant| grant.exclusive)
        );
        assert_eq!(policy.admit_next(false), None);
        // Retaining more than was granted keeps the grant's charge.
        assert!(policy.retain_for_install(1, 20));
        assert_eq!(policy.snapshot().active_weight, 11);
        assert!(
            policy.snapshot().exclusive_active,
            "an oversize body still runs alone"
        );
        assert_eq!(policy.admit_next(false), None);
        assert!(policy.release(1));

        policy.queue(request(3, 3, 3, 11, FileLoadPriority::Normal));
        assert_eq!(
            policy.admit_next(false).map(|grant| grant.request_id),
            Some(2)
        );
        assert!(policy.release(2));
        assert!(
            policy
                .admit_next(false)
                .is_some_and(|grant| grant.exclusive)
        );
        assert!(policy.retain_for_install(3, 5));
        let snapshot = policy.snapshot();
        assert!(
            snapshot.exclusive_active,
            "an oversize load keeps running alone while it installs"
        );
        assert_eq!(snapshot.active_weight, 5);
        policy.queue(request(4, 4, 4, 1, FileLoadPriority::Normal));
        assert_eq!(policy.admit_next(false), None, "nothing joins it");
        assert!(policy.release(3));
        assert_eq!(
            policy.admit_next(false).map(|grant| grant.request_id),
            Some(4)
        );
        assert!(
            !policy.retain_for_install(99, 1),
            "an unknown grant changes nothing"
        );
    }

    #[test]
    fn the_install_charge_covers_the_body_and_the_residency_not_yet_installed() {
        let mib = 1024 * 1024;
        assert_eq!(
            install_retained_weight(Bytes::ZERO).as_bytes(),
            TRANSIENT_LOAD_FIXED_OVERHEAD_BYTES
        );
        // A UTF-8 body as large as its source: body + 4 bytes per character.
        assert_eq!(
            install_retained_weight(Bytes::from_bytes(32 * mib)).as_bytes(),
            5 * 32 * mib + TRANSIENT_LOAD_FIXED_OVERHEAD_BYTES
        );
        assert!(
            install_retained_weight(Bytes::from_bytes(32 * mib))
                <= transient_load_weight(Bytes::from_bytes(32 * mib))
        );
        assert_eq!(install_retained_weight(Bytes::MAX), Bytes::MAX);
    }

    #[test]
    fn installing_loads_never_overcommit_the_budget_with_live_residency() {
        // The review's case: eight 24 MiB UTF-8 loads against 256 MiB. With
        // only the body retained, every one of them was admitted while each
        // install still owed its buffer's 4-byte residency (the read slot freed for each).
        let mib = 1024 * 1024;
        let budget = TRANSIENT_LOAD_SHARED_BUDGET_BYTES;
        let mut policy = FileLoadAdmissionPolicy::new(budget, MAX_ADMITTED_FILE_LOADS);
        for id in 1..=8 {
            policy.queue(request(
                id,
                id,
                id,
                transient_load_weight(Bytes::from_bytes(24 * mib)).as_bytes(),
                FileLoadPriority::Normal,
            ));
        }
        let mut installing = 0u64;
        while let Some(grant) = policy.admit_next(false) {
            assert!(policy.retain_for_install(
                grant.request_id,
                install_retained_weight(Bytes::from_bytes(24 * mib)).as_bytes()
            ));
            installing += 1;
        }
        // Body + residency per install, bounded by the shared budget.
        assert!(
            installing * install_retained_weight(Bytes::from_bytes(24 * mib)).as_bytes() <= budget
        );
        assert!(policy.snapshot().active_weight <= budget);
        assert!(installing < 8, "not all eight overlap: {installing}");
    }

    #[test]
    fn ordinary_requests_share_budget_and_release_exactly_once() {
        let mut policy = FileLoadAdmissionPolicy::new(10, 8);
        policy.queue(request(1, 1, 1, 4, FileLoadPriority::Normal));
        policy.queue(request(2, 2, 2, 6, FileLoadPriority::Normal));

        assert_eq!(
            policy.admit_next(false).map(|grant| grant.request_id),
            Some(1)
        );
        assert_eq!(
            policy.admit_next(false).map(|grant| grant.request_id),
            Some(2)
        );
        assert_eq!(policy.snapshot().active_weight, 10);
        assert!(policy.release(1));
        assert!(!policy.release(1));
        assert!(policy.release(2));
        assert_eq!(policy.snapshot().active_weight, 0);
    }

    #[test]
    fn exclusive_oversize_runs_alone_and_blocks_later_small_work() {
        let mut policy = FileLoadAdmissionPolicy::new(10, 8);
        policy.queue(request(1, 1, 1, 11, FileLoadPriority::Normal));
        policy.queue(request(2, 2, 2, 1, FileLoadPriority::Normal));

        let exclusive = policy.admit_next(false).expect("exclusive grant");
        assert!(exclusive.exclusive);
        assert!(policy.admit_next(false).is_none());
        assert!(policy.release(exclusive.request_id));
        assert_eq!(
            policy.admit_next(false).map(|grant| grant.request_id),
            Some(2)
        );
    }

    #[test]
    fn capacity_blocked_oldest_is_not_starved_by_later_small_requests() {
        let mut policy = FileLoadAdmissionPolicy::new(10, 8);
        policy.queue(request(1, 1, 1, 6, FileLoadPriority::Normal));
        policy.queue(request(2, 2, 2, 6, FileLoadPriority::Normal));
        policy.queue(request(3, 3, 3, 4, FileLoadPriority::Normal));

        assert_eq!(
            policy.admit_next(false).map(|grant| grant.request_id),
            Some(1)
        );
        assert!(policy.admit_next(false).is_none());
        assert!(policy.release(1));
        assert_eq!(
            policy.admit_next(false).map(|grant| grant.request_id),
            Some(2)
        );
    }

    #[test]
    fn active_priority_is_bounded_by_fifo_fairness() {
        let mut policy = FileLoadAdmissionPolicy::new(1, 1);
        policy.queue(request(1, 1, 1, 1, FileLoadPriority::Normal));
        policy.queue(request(2, 2, 2, 1, FileLoadPriority::Active));
        policy.queue(request(3, 3, 3, 1, FileLoadPriority::Active));
        policy.queue(request(4, 4, 4, 1, FileLoadPriority::Active));

        for expected in [2, 3, 1, 4] {
            let grant = policy.admit_next(false).expect("grant");
            assert_eq!(grant.request_id, expected);
            assert!(policy.release(grant.request_id));
        }
    }

    #[test]
    fn active_priority_can_change_while_queued() {
        let mut policy = FileLoadAdmissionPolicy::new(1, 1);
        policy.queue(request(1, 1, 1, 1, FileLoadPriority::Normal));
        policy.queue(request(2, 2, 2, 1, FileLoadPriority::Normal));
        assert!(policy.update_priority(2, FileLoadPriority::Active));
        assert_eq!(
            policy.admit_next(false).map(|grant| grant.request_id),
            Some(2)
        );
    }

    #[test]
    fn protected_over_budget_state_allows_one_payload_then_waits() {
        let mut policy = FileLoadAdmissionPolicy::new(10, 8);
        policy.queue(request(1, 1, 1, 4, FileLoadPriority::Normal));
        policy.queue(request(2, 2, 2, 4, FileLoadPriority::Normal));

        let first = policy.admit_next(true).expect("first progress grant");
        assert!(policy.admit_next(true).is_none());
        assert!(policy.release(first.request_id));
        assert!(policy.admit_next(true).is_some());
    }

    #[test]
    fn external_save_pressure_shares_capacity_and_exclusivity() {
        let mut policy = FileLoadAdmissionPolicy::new(10, 8);
        policy.queue(request(1, 1, 1, 6, FileLoadPriority::Active));
        assert!(
            policy
                .admit_next_with_external(ExternalLoadPressure {
                    protected_residency_over_budget: false,
                    active_weight: 5,
                    exclusive_active: false,
                })
                .is_none()
        );
        assert!(
            policy
                .admit_next_with_external(ExternalLoadPressure {
                    protected_residency_over_budget: false,
                    active_weight: 4,
                    exclusive_active: false,
                })
                .is_some()
        );

        let mut policy = FileLoadAdmissionPolicy::new(10, 8);
        policy.queue(request(2, 2, 2, 1, FileLoadPriority::Active));
        assert!(
            policy
                .admit_next_with_external(ExternalLoadPressure {
                    protected_residency_over_budget: false,
                    active_weight: 0,
                    exclusive_active: true,
                })
                .is_none()
        );
    }

    #[test]
    fn stale_requests_cancel_without_consuming_budget() {
        let mut policy = FileLoadAdmissionPolicy::new(10, 8);
        policy.queue(request(1, 10, 1, 4, FileLoadPriority::Normal));
        policy.queue(request(2, 20, 2, 4, FileLoadPriority::Normal));
        assert!(policy.cancel_queued(1));
        assert!(!policy.cancel_queued(1));
        assert_eq!(
            policy.admit_next(false).map(|grant| grant.request_id),
            Some(2)
        );
        assert_eq!(policy.snapshot().high_water_weight, 4);
    }

    #[test]
    fn multi_owner_restore_interleaving_tracks_high_water() {
        let mut policy = FileLoadAdmissionPolicy::new(12, 2);
        for (id, owner, sequence) in [(1, 100, 1), (2, 200, 2), (3, 100, 3), (4, 200, 4)] {
            policy.queue(request(id, owner, sequence, 6, FileLoadPriority::Normal));
        }

        let first = policy.admit_next(false).expect("first window grant");
        let second = policy.admit_next(false).expect("second window grant");
        assert_eq!((first.request_id, second.request_id), (1, 2));
        assert!(policy.admit_next(false).is_none());
        assert_eq!(policy.snapshot().high_water_weight, 12);

        assert!(policy.release(second.request_id));
        let third = policy.admit_next(false).expect("third restore grant");
        assert_eq!(third.request_id, 3);
        assert!(policy.release(first.request_id));
        assert!(policy.release(third.request_id));
        assert_eq!(
            policy.admit_next(false).map(|grant| grant.request_id),
            Some(4)
        );
    }
}
