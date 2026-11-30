// SPDX-License-Identifier: GPL-3.0-or-later

//! Pure decisions for the draft-recovery workflow.
//!
//! Three stage orders' worth of policy, with no GTK anywhere: which tabs an
//! autosave pass may write, when an in-flight pass must be re-run rather than
//! queued, how a bounded orphan-cleanup pass continues or backs off, how a
//! partial pipeline's failures are reported, and the main-thread ordering that
//! keeps a delete from being undone by an older autosave.
//!
//! **This is the workflow whose decisions decide whether the user's unsaved work
//! survives a crash**, so as much of that as can be made pure is made pure — a
//! decision inside a GTK adapter is one mutation testing cannot reach.

use std::collections::HashMap;
use std::time::Duration;

use lushtext_model::values::DraftGeneration;

// --- timing policy ---------------------------------------------------------

/// First-dirty draft autosave delay after a clean edit cycle.
///
/// 750 ms persists new unsaved work sooner than the regular 5 s autosave tick
/// while still coalescing quick typing into one draft write.
pub(super) const FIRST_DIRTY_AUTOSAVE_DEBOUNCE_MS: u64 = 750;
/// Interval of the always-running autosave tick.
pub(super) const AUTOSAVE_TICK_INTERVAL: Duration = Duration::from_secs(5);
/// Longest wait, in periodic autosave ticks, between two attempts at a failed
/// set-aside copy of an unrestored recovery body.
///
/// Twelve 5 s ticks is one minute. While the copy fails, autosave holds the
/// id and does not write the user's newer edits to it, so a retry must follow
/// the cause clearing (a disk freed, a directory made writable) within a
/// minute; one small worker a minute is the cost.
///
/// Kind: out: time; one minute of `AUTOSAVE_TICK_INTERVAL` ticks.
pub(super) const UNRESTORED_COPY_MAX_RETRY_TICKS: u64 = 12;
/// Delay before startup releases preloaded bodies and begins orphan inspection.
///
/// Two seconds lets restored editors consume their recovery snapshots before a
/// background cleanup worker revalidates the same persisted artifacts. Read only
/// on the production path; the test build substitutes its own value, which is why
/// a default-feature build is the only one that references it.
#[cfg_attr(
    feature = "test-utils",
    expect(dead_code, reason = "the test build substitutes this delay")
)]
pub(super) const ORPHAN_CLEANUP_START_DELAY: Duration = Duration::from_secs(2);
/// Delay for the one permitted follow-up bounded cleanup pass.
///
/// Thirty seconds avoids a tight retry loop when permissions or storage remain
/// unavailable while still making progress on a directory that exceeded the cap.
pub(super) const ORPHAN_CLEANUP_FOLLOWUP_DELAY: Duration = Duration::from_secs(30);
/// Maximum delay between retryable orphan-cleanup attempts.
pub(super) const ORPHAN_CLEANUP_MAX_FAILURE_BACKOFF: Duration = Duration::from_secs(15 * 60);
/// Low-frequency close/readiness poll while ordered recovery work drains.
pub(super) const DRAFT_MUTATION_WAIT_POLL_INTERVAL: Duration = Duration::from_millis(25);

// --- autosave admission ----------------------------------------------------

/// Whether one tab's buffer may be written to its draft right now.
///
/// The `buffer_untrusted` term is a **data-safety guard**, not an
/// optimisation (`LushtextEditorPage::draft_capture_blocked`). It holds in two
/// cases:
///
/// - a cancelled bounded load installation empties the buffer and clears
///   `modified` **without** clearing `draft_dirty`, so one keystroke afterwards
///   would otherwise make a near-empty buffer look like an ordinary dirty
///   candidate — and the pass would write it over a draft that still holds
///   real unsaved work. Migrated `WFR-DOCUMENT-SAVE` refuses on the same flag
///   with `EditorSaveError::IncompleteLoadInstallation`;
/// - a load installation or a whole-buffer replacement owns the buffer
///   (`sliced-protected-install` review). Mid-replacement the buffer holds part
///   of the old text, part of the new, or, for a protected body, a tail
///   without its head (the head goes in after the tail, ledger A76), so an
///   editor that was already draft-dirty would write that mixture over its
///   intact draft. The draft stays as it was until the terminal, and the next
///   pass writes the replaced text.
///
/// `require_draft_dirty` is what separates the two collection passes: an autosave
/// writes only tabs whose draft is behind the buffer, while a close writes every
/// modified tab because there is no later pass to catch it.
/// Eligibility inputs evaluated to decide whether a tab is a draft candidate.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "pure policy fact bundle for draft recovery"
)]
pub struct DraftCandidateFacts {
    /// Whether the editor holds unsaved modifications or held input.
    pub modified: bool,
    /// Whether edits happened after the last accepted draft flush.
    pub draft_dirty: bool,
    /// Whether the tab's document has been memory-evicted.
    pub evicted: bool,
    /// Whether a partial/cancelled load or replacement leaves the buffer untrusted.
    pub buffer_untrusted: bool,
    /// Whether the caller is autosave (requires `draft_dirty`) vs close (takes any modified tab).
    pub require_draft_dirty: bool,
}

#[must_use]
pub const fn draft_candidate_is_eligible(facts: DraftCandidateFacts) -> bool {
    facts.modified
        && !facts.evicted
        && !facts.buffer_untrusted
        && (facts.draft_dirty || !facts.require_draft_dirty)
}

/// Live tab safety state re-checked after a chunked buffer snapshot completes.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) struct SnapshotLivenessFacts {
    /// Whether the editor is still modified.
    pub(super) modified: bool,
    /// Whether the tab was evicted while capturing.
    pub(super) evicted: bool,
    /// Whether replacement or load invalidation happened while capturing.
    pub(super) buffer_untrusted: bool,
}

/// Whether a captured snapshot still describes the editor it came from.
///
/// Chunked capture spans main-loop turns, so identity and generation are both
/// re-read afterwards. A mismatch is *unconfirmed*, never "close enough": the
/// close path blocks rather than publishing stale text, and the autosave path
/// re-arms rather than writing it. `buffer_untrusted` is the same guard as
/// [`draft_candidate_is_eligible`]'s: a replacement that began while the
/// capture yielded makes its text unconfirmed too.
#[must_use]
pub(super) fn captured_snapshot_is_current(
    live_draft_id: Option<&lushtext_model::values::DraftId>,
    expected_draft_id: &lushtext_model::values::DraftId,
    live_dirty_generation: DraftGeneration,
    expected_dirty_generation: DraftGeneration,
    liveness: SnapshotLivenessFacts,
) -> bool {
    live_draft_id == Some(expected_draft_id)
        && live_dirty_generation == expected_dirty_generation
        && liveness.modified
        && !liveness.evicted
        && !liveness.buffer_untrusted
}

/// What an autosave tick does when the lane is already owned.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum AutosaveAdmission {
    /// Start a pass now.
    Start,
    /// Mark a follow-up pass needed and return.
    ///
    /// Deliberately *not* a queue: only "another pass is needed" is remembered,
    /// so a burst of ticks during one long pass cannot fan out into many.
    MarkPending,
}

/// Active journal/autosave lane owners checked before admitting an autosave pass.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) struct AutosaveLaneState {
    pub(super) autosave_inflight: bool,
    pub(super) mutation_inflight: bool,
    pub(super) cleanup_inflight: bool,
}

/// Decide whether an autosave tick may start a pass.
#[must_use]
pub(super) const fn autosave_admission(lanes: AutosaveLaneState) -> AutosaveAdmission {
    if lanes.autosave_inflight || lanes.mutation_inflight || lanes.cleanup_inflight {
        AutosaveAdmission::MarkPending
    } else {
        AutosaveAdmission::Start
    }
}

/// Active draft recovery work that blocks immediate close flushing.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "pure policy fact bundle for close flush readiness"
)]
pub(super) struct CloseFlushWaitFacts {
    pub(super) mutation_inflight: bool,
    pub(super) cleanup_inflight: bool,
    pub(super) pending_deletes: bool,
    pub(super) restores_inflight: bool,
}

/// Whether close-safety work must wait for the recovery lane to drain.
///
/// A close that ran while a delete or restore was mid-flight could write a draft
/// the user had just discarded, or race a restore's own manifest update.
#[must_use]
pub(super) const fn close_flush_must_wait(state: CloseFlushWaitFacts) -> bool {
    state.mutation_inflight
        || state.cleanup_inflight
        || state.pending_deletes
        || state.restores_inflight
}

/// In-flight draft recovery/autosave lanes checked for automation readiness.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "pure policy fact bundle for draft readiness"
)]
pub(super) struct DraftReadinessFacts {
    pub(super) autosave_inflight: bool,
    pub(super) mutation_inflight: bool,
    pub(super) pending_deletes: bool,
    pub(super) restores_inflight: bool,
    pub(super) lazy_restore_inflight: bool,
    pub(super) lazy_queue_non_empty: bool,
}

/// Whether draft persistence or deferred startup restore blocks readiness.
#[must_use]
pub(super) const fn draft_workflow_blocks_readiness(state: DraftReadinessFacts) -> bool {
    state.autosave_inflight
        || state.mutation_inflight
        || state.pending_deletes
        || state.restores_inflight
        || state.lazy_restore_inflight
        || state.lazy_queue_non_empty
}

// --- write-ahead registration ----------------------------------------------
//
// The registration rules (`registration_required`,
// `may_write_after_registration`) and every other journal ordering and
// ownership decision moved to `services::draft_service::journal_core`, the pure
// state machine the service drives too and Kani checks. This workflow calls
// them there rather than keeping a second copy.

// --- stale-draft warning ------------------------------------------------------

/// Label of the stale-draft warning's action that opens local history.
pub(super) const SHOW_IN_LOCAL_HISTORY_LABEL: &str = "Show in _Local History";

/// Body text of the stale-draft warning, naming where the edits were kept.
#[must_use]
pub(super) fn stale_draft_alert_body(
    preservation: lushtext_model::persistence::draft::StaleDraftPreservation,
    set_aside_dir: &std::path::Path,
) -> String {
    use lushtext_model::persistence::draft::StaleDraftPreservation;
    match preservation {
        StaleDraftPreservation::LocalHistory => "The file changed on disk, so unsaved changes from a previous session were kept in Local History instead of being restored.".to_string(),
        StaleDraftPreservation::SetAside => format!(
            "The file changed on disk, so unsaved changes from a previous session were kept in {} instead of being restored.",
            set_aside_dir.display()
        ),
        StaleDraftPreservation::Kept => "The file changed on disk, so unsaved changes from a previous session were not restored. They remain in the recovery drafts.".to_string(),
    }
}

/// Status when the set-aside copy of an unrestored recovery body failed. The
/// body stays the only copy, so autosave of that document waits and the copy
/// is retried.
pub(super) const UNRESTORED_COPY_FAILED_STATUS: &str = "Unsaved changes from a previous session \
could not be set aside; they remain in the recovery drafts, and autosave of this document waits \
until they are kept.";

/// Status-bar text for a preserved earlier draft when its tab is already being
/// edited, so no inline alert is shown.
#[must_use]
pub(super) fn stale_draft_status_message(
    preservation: lushtext_model::persistence::draft::StaleDraftPreservation,
    set_aside_dir: &std::path::Path,
) -> String {
    use lushtext_model::persistence::draft::StaleDraftPreservation;
    match preservation {
        StaleDraftPreservation::LocalHistory => {
            "Unsaved changes from a previous session were kept in Local History.".to_string()
        }
        StaleDraftPreservation::SetAside => format!(
            "Unsaved changes from a previous session were kept in {}.",
            set_aside_dir.display()
        ),
        StaleDraftPreservation::Kept => {
            "Unsaved changes from a previous session remain in the recovery drafts.".to_string()
        }
    }
}

// --- pipeline failure reporting --------------------------------------------

/// Failures accumulated without retaining any completed draft bodies.
///
/// Counts and bounded detail strings only: a pipeline that retained the bodies
/// it failed on would hold one document per failure.
#[derive(Debug, Default)]
pub(super) struct DraftPipelineFailures {
    /// Candidates cancelled or invalidated before acceptance.
    pub(super) snapshot_cancelled: usize,
    /// Candidates rejected by the automatic-recovery byte policy.
    pub(super) over_limit: usize,
    /// Body-write details retained without retaining body text.
    pub(super) body_write: Vec<String>,
}

impl DraftPipelineFailures {
    /// Total candidates that failed an acceptance stage.
    #[must_use]
    pub(super) fn total(&self) -> usize {
        self.snapshot_cancelled
            .saturating_add(self.over_limit)
            .saturating_add(self.body_write.len())
    }

    /// Whether every candidate reached acceptance.
    #[must_use]
    pub(super) fn all_confirmed(&self) -> bool {
        self.total() == 0
    }

    /// The user-facing retryable-documents message, or `None` when there is
    /// nothing to report.
    #[must_use]
    pub(super) fn retryable_status_message(&self) -> Option<String> {
        if self.all_confirmed() {
            return None;
        }
        Some(format!(
            "Draft autosave left {} document(s) retryable (cancelled: {}, over limit: {}, write: {}).",
            self.total(),
            self.snapshot_cancelled,
            self.over_limit,
            self.body_write.len(),
        ))
    }
}

// --- orphan cleanup continuation -------------------------------------------

/// Whether a bounded orphan-cleanup pass schedules another, and when.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum OrphanCleanupFollowUp {
    Stop,
    Schedule {
        manifest_offset: usize,
        delay: Duration,
        next_failure_streak: u32,
    },
}

/// Revoke manifest trust only when orphan cleanup fails to commit its
/// updated manifest (`Manifest::Write`), leaving on-disk metadata uncertain
/// (post-rename `SyncDir` or manifest commit failure); `Manifest::Load`,
/// `Delete`, and `Status` failures never modify persisted manifest authority.
#[must_use]
pub(super) fn orphan_cleanup_revokes_authority(
    failures: &[lushtext_services::persistence::draft_service::DraftOrphanCleanupFailure],
) -> bool {
    use lushtext_services::persistence::draft_service::{
        DraftOrphanCleanupFailure, DraftOrphanCleanupManifestError,
    };
    failures.iter().any(|failure| {
        matches!(
            failure,
            DraftOrphanCleanupFailure::Manifest(DraftOrphanCleanupManifestError::Write { .. })
        )
    })
}

/// Decide the continuation for one finished orphan-cleanup pass.
///
/// The exponential backoff exists so a directory that cannot be read — a removed
/// volume, a permissions change — does not retry every thirty seconds forever.
/// A pass with *no* retryable failure resets the streak, so a transient problem
/// does not leave a long backoff behind. A cursorless failure restarts from
/// offset zero rather than guessing, because a wrong offset would silently skip
/// entries the pass never inspected.
/// Whether the orphan-cleanup directory walk has remaining manifest entries.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum OrphanCleanupWork {
    More,
    Exhausted,
}

/// Outcome class of the just-finished orphan-cleanup pass.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum OrphanCleanupFailureKind {
    Clean,
    Retryable,
}

#[must_use]
pub(super) fn orphan_cleanup_follow_up(
    work: OrphanCleanupWork,
    next_manifest_offset: Option<usize>,
    failure: OrphanCleanupFailureKind,
    failure_streak: u32,
) -> OrphanCleanupFollowUp {
    if matches!(work, OrphanCleanupWork::Exhausted) {
        return OrphanCleanupFollowUp::Stop;
    }

    let retryable_failure = matches!(failure, OrphanCleanupFailureKind::Retryable);
    let next_failure_streak = if retryable_failure {
        failure_streak.saturating_add(1)
    } else {
        0
    };
    let delay = if retryable_failure {
        let exponent = next_failure_streak.saturating_sub(1).min(31);
        ORPHAN_CLEANUP_FOLLOWUP_DELAY
            .saturating_mul(1u32 << exponent)
            .min(ORPHAN_CLEANUP_MAX_FAILURE_BACKOFF)
    } else {
        ORPHAN_CLEANUP_FOLLOWUP_DELAY
    };
    OrphanCleanupFollowUp::Schedule {
        manifest_offset: next_manifest_offset.unwrap_or(0),
        delay,
        next_failure_streak,
    }
}

/// Periodic autosave ticks to wait after the `failures`-th failed set-aside
/// copy of an unrestored recovery body before the next attempt.
///
/// Doubles from one tick, `2^(failures - 1)`, up to
/// `UNRESTORED_COPY_MAX_RETRY_TICKS`; the exponent is guarded like
/// `orphan_cleanup_follow_up`'s, so any count, `u32::MAX` included, is defined.
/// Counted from the tick at which the first failure is recorded, attempts
/// follow at ticks 1, 3, 7, 15, 27, then every 12 ticks. `failures` of 0 (no
/// failure yet) asks for the next tick.
#[must_use]
pub(super) fn unrestored_copy_retry_delay_ticks(failures: u32) -> u64 {
    let exponent = failures.saturating_sub(1).min(31);
    (1u64 << exponent).min(UNRESTORED_COPY_MAX_RETRY_TICKS)
}

/// Build one grouped cleanup status message without exposing private recovery
/// contents.
#[must_use]
pub(super) fn orphan_cleanup_failure_message(
    status: usize,
    delete: usize,
    manifest: usize,
) -> String {
    format!(
        "Draft recovery cleanup preserved retryable items (status: {status}, delete: {delete}, manifest: {manifest})"
    )
}

/// Group typed cleanup failures by category and render the grouped message.
///
/// The walk lives here rather than in the journal adapter so that both the
/// enum-to-count mapping *and* the message wording stay inside the mutation
/// scope. The service enum it matches on is plain data with no GTK dependency,
/// so importing it costs policy nothing: a mis-mapped arm — counting a delete
/// failure as a status failure — would otherwise be invisible to every gate,
/// because the adapter that owned the walk is deliberately outside
/// `examine_globs`.
#[must_use]
pub(super) fn grouped_orphan_cleanup_failure_message(
    failures: &[lushtext_services::persistence::draft_service::DraftOrphanCleanupFailure],
) -> String {
    use lushtext_services::persistence::draft_service::DraftOrphanCleanupFailure;

    let mut status = 0usize;
    let mut delete = 0usize;
    let mut manifest = 0usize;
    for failure in failures {
        match failure {
            DraftOrphanCleanupFailure::Status(_) => status += 1,
            DraftOrphanCleanupFailure::Delete(_) => delete += 1,
            DraftOrphanCleanupFailure::Manifest(_) => manifest += 1,
        }
    }
    orphan_cleanup_failure_message(status, delete, manifest)
}

// --- main-thread mutation ordering -----------------------------------------

/// User intent assigned before a draft snapshot or deletion starts background work.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct DraftMutationIntent {
    pub(crate) draft_id: lushtext_model::values::DraftId,
    pub(crate) sequence: u64,
    pub(crate) epoch: u64,
}

/// Per-window allocator for globally ordered commands and per-draft freshness epochs.
#[derive(Debug, Default)]
pub(crate) struct DraftMutationOrder {
    next_sequence: u64,
    epochs: HashMap<lushtext_model::values::DraftId, u64>,
}

impl DraftMutationOrder {
    /// Assign intent synchronously, before document-sized or filesystem work can reorder it.
    pub(crate) fn advance(
        &mut self,
        draft_id: &lushtext_model::values::DraftId,
    ) -> DraftMutationIntent {
        self.next_sequence = self.next_sequence.wrapping_add(1);
        let epoch = self
            .epochs
            .entry(draft_id.clone())
            .and_modify(|epoch| *epoch = epoch.wrapping_add(1))
            .or_insert(1);
        DraftMutationIntent {
            draft_id: draft_id.clone(),
            sequence: self.next_sequence,
            epoch: *epoch,
        }
    }

    /// Equality, rather than numeric ordering, keeps freshness correct across wraparound.
    pub(crate) fn is_current(&self, intent: &DraftMutationIntent) -> bool {
        self.epochs.get(&intent.draft_id).copied() == Some(intent.epoch)
    }

    /// Drop a completed identity only when no later user intent superseded it.
    pub(crate) fn retire_if_current(&mut self, intent: &DraftMutationIntent) {
        if self.is_current(intent) {
            self.epochs.remove(&intent.draft_id);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stale_draft_status_message_names_each_destination() {
        use lushtext_model::persistence::draft::StaleDraftPreservation;
        let dir = std::path::Path::new("/data/drafts/set-aside");
        assert!(
            stale_draft_status_message(StaleDraftPreservation::LocalHistory, dir)
                .contains("Local History")
        );
        assert!(
            stale_draft_status_message(StaleDraftPreservation::SetAside, dir)
                .contains("/data/drafts/set-aside")
        );
        assert!(
            stale_draft_status_message(StaleDraftPreservation::Kept, dir)
                .contains("recovery drafts")
        );
    }

    #[test]
    fn stale_draft_alert_names_each_destination() {
        use lushtext_model::persistence::draft::StaleDraftPreservation;
        let dir = std::path::Path::new("/data/lushtext/drafts/set-aside");
        assert!(
            stale_draft_alert_body(StaleDraftPreservation::LocalHistory, dir)
                .contains("kept in Local History")
        );
        assert!(
            stale_draft_alert_body(StaleDraftPreservation::SetAside, dir)
                .contains("kept in /data/lushtext/drafts/set-aside")
        );
        assert!(
            stale_draft_alert_body(StaleDraftPreservation::Kept, dir)
                .contains("remain in the recovery drafts")
        );
    }

    /// The enum-to-count mapping is pinned against **real** service variants,
    /// one category at a time, with an exact expected string.
    ///
    /// Counting a delete failure as a status failure would be invisible without
    /// this: the grouped message is the only user-visible output, and every
    /// category renders into the same sentence shape. Distinct multiplicities
    /// (1 status, 2 delete, 3 manifest) mean a swapped pair of arms cannot
    /// produce the expected text.
    #[test]
    fn grouped_cleanup_message_maps_each_service_variant_to_its_own_category() {
        use lushtext_services::persistence::draft_service::{
            DraftOrphanCleanupDeleteError, DraftOrphanCleanupFailure,
            DraftOrphanCleanupManifestError, DraftOrphanCleanupStatusError,
        };
        use std::path::PathBuf;

        let status = DraftOrphanCleanupFailure::Status(DraftOrphanCleanupStatusError {
            path: PathBuf::from("/drafts/a.draft"),
            detail: "denied".to_string(),
        });
        let delete = DraftOrphanCleanupFailure::Delete(DraftOrphanCleanupDeleteError {
            draft_id: lushtext_model::values::DraftId::from("a"),
            path: PathBuf::from("/drafts/a.draft"),
            detail: "busy".to_string(),
        });
        let manifest =
            DraftOrphanCleanupFailure::Manifest(DraftOrphanCleanupManifestError::Write {
                path: PathBuf::from("/drafts/manifest.json"),
                detail: "no space".to_string(),
            });

        let failures = vec![
            status,
            delete.clone(),
            delete,
            manifest.clone(),
            manifest.clone(),
            manifest,
        ];

        assert_eq!(
            grouped_orphan_cleanup_failure_message(&failures),
            "Draft recovery cleanup preserved retryable items \
             (status: 1, delete: 2, manifest: 3)"
                .replace("             ", ""),
        );
    }

    /// No failures still renders zeros rather than panicking or omitting a
    /// category, because the caller only reaches this path when it has a
    /// grouped status to report.
    #[test]
    fn grouped_cleanup_message_with_no_failures_reports_zero_for_every_category() {
        assert_eq!(
            grouped_orphan_cleanup_failure_message(&[]),
            "Draft recovery cleanup preserved retryable items (status: 0, delete: 0, manifest: 0)"
        );
    }

    /// A manifest `Load` failure counts in the same category as a `Write`
    /// failure: both mean the durable record could not be advanced.
    #[test]
    fn grouped_cleanup_message_counts_both_manifest_variants_as_manifest() {
        use lushtext_services::persistence::draft_service::{
            DraftOrphanCleanupFailure, DraftOrphanCleanupManifestError,
        };
        use std::path::PathBuf;

        let failures = vec![
            DraftOrphanCleanupFailure::Manifest(DraftOrphanCleanupManifestError::Load {
                path: PathBuf::from("/drafts/manifest.json"),
                detail: "corrupt".to_string(),
            }),
            DraftOrphanCleanupFailure::Manifest(DraftOrphanCleanupManifestError::Write {
                path: PathBuf::from("/drafts/manifest.json"),
                detail: "no space".to_string(),
            }),
        ];

        assert_eq!(
            grouped_orphan_cleanup_failure_message(&failures),
            "Draft recovery cleanup preserved retryable items (status: 0, delete: 0, manifest: 2)"
        );
    }

    #[test]
    fn orphan_cleanup_manifest_write_failure_revokes_authority() {
        use lushtext_services::persistence::draft_service::{
            DraftOrphanCleanupDeleteError, DraftOrphanCleanupFailure,
            DraftOrphanCleanupManifestError,
        };
        use std::path::PathBuf;

        let body_delete_only = vec![DraftOrphanCleanupFailure::Delete(
            DraftOrphanCleanupDeleteError {
                draft_id: lushtext_model::values::DraftId::from("a"),
                path: PathBuf::from("/drafts/a.draft"),
                detail: "busy".to_string(),
            },
        )];
        assert!(!orphan_cleanup_revokes_authority(&body_delete_only));

        let manifest_write = vec![DraftOrphanCleanupFailure::Manifest(
            DraftOrphanCleanupManifestError::Write {
                path: PathBuf::from("/drafts/manifest.json"),
                detail: "sync failed".to_string(),
            },
        )];
        assert!(orphan_cleanup_revokes_authority(&manifest_write));
    }

    #[test]
    fn an_incomplete_installation_is_never_an_autosave_candidate() {
        let base = DraftCandidateFacts {
            modified: true,
            draft_dirty: true,
            evicted: false,
            buffer_untrusted: true,
            require_draft_dirty: true,
        };
        // The data-safety guard. Everything else about the tab says "write me".
        assert!(!draft_candidate_is_eligible(base));
        assert!(!draft_candidate_is_eligible(DraftCandidateFacts {
            require_draft_dirty: false,
            ..base
        }));
        // And the same tab without that flag is eligible.
        assert!(draft_candidate_is_eligible(DraftCandidateFacts {
            buffer_untrusted: false,
            ..base
        }));
    }

    #[test]
    fn autosave_requires_draft_dirty_while_close_takes_every_modified_tab() {
        // Modified but the draft is already current: autosave skips, close writes.
        let clean_draft = DraftCandidateFacts {
            modified: true,
            draft_dirty: false,
            evicted: false,
            buffer_untrusted: false,
            require_draft_dirty: true,
        };
        assert!(!draft_candidate_is_eligible(clean_draft));
        assert!(draft_candidate_is_eligible(DraftCandidateFacts {
            require_draft_dirty: false,
            ..clean_draft
        }));
    }

    #[test]
    fn an_unmodified_or_evicted_tab_is_never_a_candidate() {
        let unmodified = DraftCandidateFacts {
            modified: false,
            draft_dirty: true,
            evicted: false,
            buffer_untrusted: false,
            require_draft_dirty: true,
        };
        assert!(!draft_candidate_is_eligible(unmodified));
        assert!(!draft_candidate_is_eligible(DraftCandidateFacts {
            require_draft_dirty: false,
            ..unmodified
        }));
        let evicted = DraftCandidateFacts {
            modified: true,
            evicted: true,
            ..unmodified
        };
        assert!(!draft_candidate_is_eligible(evicted));
        assert!(!draft_candidate_is_eligible(DraftCandidateFacts {
            require_draft_dirty: false,
            ..evicted
        }));
    }

    #[test]
    fn a_captured_snapshot_is_rejected_on_every_identity_dimension() {
        let healthy = SnapshotLivenessFacts {
            modified: true,
            evicted: false,
            buffer_untrusted: false,
        };
        let draft_a = lushtext_model::values::DraftId::from("draft-a");
        let draft_b = lushtext_model::values::DraftId::from("draft-b");
        assert!(captured_snapshot_is_current(
            Some(&draft_a),
            &draft_a,
            DraftGeneration::new(7),
            DraftGeneration::new(7),
            healthy,
        ));
        // Identity swapped, or lost entirely.
        assert!(!captured_snapshot_is_current(
            Some(&draft_b),
            &draft_a,
            DraftGeneration::new(7),
            DraftGeneration::new(7),
            healthy,
        ));
        assert!(!captured_snapshot_is_current(
            None,
            &draft_a,
            DraftGeneration::new(7),
            DraftGeneration::new(7),
            healthy,
        ));
        // A newer edit landed during the capture.
        assert!(!captured_snapshot_is_current(
            Some(&draft_a),
            &draft_a,
            DraftGeneration::new(8),
            DraftGeneration::new(7),
            healthy,
        ));
        // Went clean, was evicted, or a load installation was cancelled mid-capture.
        assert!(!captured_snapshot_is_current(
            Some(&draft_a),
            &draft_a,
            DraftGeneration::new(7),
            DraftGeneration::new(7),
            SnapshotLivenessFacts {
                modified: false,
                ..healthy
            },
        ));
        assert!(!captured_snapshot_is_current(
            Some(&draft_a),
            &draft_a,
            DraftGeneration::new(7),
            DraftGeneration::new(7),
            SnapshotLivenessFacts {
                evicted: true,
                ..healthy
            },
        ));
        assert!(!captured_snapshot_is_current(
            Some(&draft_a),
            &draft_a,
            DraftGeneration::new(7),
            DraftGeneration::new(7),
            SnapshotLivenessFacts {
                buffer_untrusted: true,
                ..healthy
            },
        ));
    }

    #[test]
    fn an_autosave_tick_marks_pending_rather_than_queueing() {
        assert_eq!(
            autosave_admission(AutosaveLaneState {
                autosave_inflight: false,
                mutation_inflight: false,
                cleanup_inflight: false,
            }),
            AutosaveAdmission::Start
        );
        for (autosave, mutation, cleanup) in [
            (true, false, false),
            (false, true, false),
            (false, false, true),
            (true, true, true),
        ] {
            assert_eq!(
                autosave_admission(AutosaveLaneState {
                    autosave_inflight: autosave,
                    mutation_inflight: mutation,
                    cleanup_inflight: cleanup,
                }),
                AutosaveAdmission::MarkPending
            );
        }
    }

    #[test]
    fn close_flush_waits_for_any_lane_owner() {
        assert!(!close_flush_must_wait(CloseFlushWaitFacts {
            mutation_inflight: false,
            cleanup_inflight: false,
            pending_deletes: false,
            restores_inflight: false,
        }));
        for (m, c, d, r) in [
            (true, false, false, false),
            (false, true, false, false),
            (false, false, true, false),
            (false, false, false, true),
        ] {
            assert!(close_flush_must_wait(CloseFlushWaitFacts {
                mutation_inflight: m,
                cleanup_inflight: c,
                pending_deletes: d,
                restores_inflight: r,
            }));
        }
    }

    #[test]
    fn readiness_is_blocked_by_every_recovery_lane() {
        assert!(!draft_workflow_blocks_readiness(DraftReadinessFacts {
            autosave_inflight: false,
            mutation_inflight: false,
            pending_deletes: false,
            restores_inflight: false,
            lazy_restore_inflight: false,
            lazy_queue_non_empty: false,
        }));
        for index in 0..6 {
            let mut flags = [false; 6];
            flags[index] = true;
            assert!(
                draft_workflow_blocks_readiness(DraftReadinessFacts {
                    autosave_inflight: flags[0],
                    mutation_inflight: flags[1],
                    pending_deletes: flags[2],
                    restores_inflight: flags[3],
                    lazy_restore_inflight: flags[4],
                    lazy_queue_non_empty: flags[5],
                }),
                "flag {index} must block readiness"
            );
        }
    }

    #[test]
    fn pipeline_failures_report_every_category_and_stay_silent_when_clean() {
        let clean = DraftPipelineFailures::default();
        assert!(clean.all_confirmed());
        assert_eq!(clean.total(), 0);
        assert!(clean.retryable_status_message().is_none());

        let failures = DraftPipelineFailures {
            snapshot_cancelled: 2,
            over_limit: 1,
            body_write: vec!["disk full".to_string()],
        };
        assert!(!failures.all_confirmed());
        assert_eq!(failures.total(), 4);
        let message = failures
            .retryable_status_message()
            .expect("failures report a message");
        assert!(message.contains("4 document(s)"));
        assert!(message.contains("cancelled: 2"));
        assert!(message.contains("over limit: 1"));
        assert!(message.contains("write: 1"));
    }

    #[test]
    fn cleanup_follow_up_stops_when_there_is_nothing_left() {
        assert_eq!(
            orphan_cleanup_follow_up(
                OrphanCleanupWork::Exhausted,
                Some(9),
                OrphanCleanupFailureKind::Retryable,
                5
            ),
            OrphanCleanupFollowUp::Stop
        );
    }

    #[test]
    fn cleanup_follow_up_resumes_pagination_and_resets_a_clean_streak() {
        assert_eq!(
            orphan_cleanup_follow_up(
                OrphanCleanupWork::More,
                Some(42),
                OrphanCleanupFailureKind::Clean,
                7
            ),
            OrphanCleanupFollowUp::Schedule {
                manifest_offset: 42,
                delay: ORPHAN_CLEANUP_FOLLOWUP_DELAY,
                next_failure_streak: 0,
            }
        );
    }

    #[test]
    fn a_cursorless_failure_restarts_from_zero_rather_than_guessing() {
        assert_eq!(
            orphan_cleanup_follow_up(
                OrphanCleanupWork::More,
                None,
                OrphanCleanupFailureKind::Retryable,
                0
            ),
            OrphanCleanupFollowUp::Schedule {
                manifest_offset: 0,
                delay: ORPHAN_CLEANUP_FOLLOWUP_DELAY,
                next_failure_streak: 1,
            }
        );
    }

    #[test]
    fn unrestored_copy_retries_double_from_one_tick() {
        let delays: Vec<u64> = (1..=4).map(unrestored_copy_retry_delay_ticks).collect();
        assert_eq!(delays, vec![1, 2, 4, 8]);
        assert_eq!(
            unrestored_copy_retry_delay_ticks(0),
            1,
            "no failure yet: the next tick"
        );
    }

    #[test]
    fn unrestored_copy_retries_cap_at_one_minute_of_ticks() {
        assert_eq!(unrestored_copy_retry_delay_ticks(5), 12);
        assert_eq!(unrestored_copy_retry_delay_ticks(32), 12);
        assert_eq!(unrestored_copy_retry_delay_ticks(u32::MAX), 12);
        // Pinned as a concrete count: a minute of 5 s ticks is the contract.
        assert_eq!(UNRESTORED_COPY_MAX_RETRY_TICKS, 12);
        assert_eq!(
            AUTOSAVE_TICK_INTERVAL * 12,
            Duration::from_secs(60),
            "the cap is one minute"
        );
    }

    #[test]
    fn unrestored_copy_retries_follow_the_documented_schedule() {
        // Each attempt fails and records the next due tick as now plus the
        // delay for its failure count; the first failure is at tick 0.
        let mut due = 0u64;
        let mut attempts = Vec::new();
        for failures in 1..=6u32 {
            due += unrestored_copy_retry_delay_ticks(failures);
            attempts.push(due);
        }
        assert_eq!(attempts, vec![1, 3, 7, 15, 27, 39]);
    }

    #[test]
    fn cleanup_backoff_doubles_and_then_caps() {
        let OrphanCleanupFollowUp::Schedule { delay, .. } = orphan_cleanup_follow_up(
            OrphanCleanupWork::More,
            Some(0),
            OrphanCleanupFailureKind::Retryable,
            1,
        ) else {
            panic!("a retryable failure schedules a follow-up");
        };
        assert_eq!(delay, ORPHAN_CLEANUP_FOLLOWUP_DELAY * 2);

        let OrphanCleanupFollowUp::Schedule { delay, .. } = orphan_cleanup_follow_up(
            OrphanCleanupWork::More,
            Some(0),
            OrphanCleanupFailureKind::Retryable,
            999,
        ) else {
            panic!("a retryable failure schedules a follow-up");
        };
        assert_eq!(delay, ORPHAN_CLEANUP_MAX_FAILURE_BACKOFF);
        // Pinned as a concrete duration, not only against the constant: asserting
        // `delay == CONST` alone cannot detect the constant itself changing,
        // because both sides move together. Fifteen minutes is the contract — a
        // user whose storage came back should not wait an hour for cleanup to
        // resume, and a permanently unavailable volume should not be retried
        // every thirty seconds forever.
        assert_eq!(
            ORPHAN_CLEANUP_MAX_FAILURE_BACKOFF,
            Duration::from_secs(900),
            "the retry backoff cap is fifteen minutes"
        );
        // And the base delay it caps, for the same reason.
        assert_eq!(ORPHAN_CLEANUP_FOLLOWUP_DELAY, Duration::from_secs(30));
    }

    #[test]
    fn cleanup_failure_message_groups_categories_without_naming_files() {
        let message = orphan_cleanup_failure_message(1, 2, 3);
        assert!(message.contains("status: 1"));
        assert!(message.contains("delete: 2"));
        assert!(message.contains("manifest: 3"));
        assert!(!message.contains('/'), "no path may reach the user");
    }

    #[test]
    fn later_delete_invalidates_older_autosave_intent() {
        let mut order = DraftMutationOrder::default();
        let draft_a = lushtext_model::values::DraftId::from("draft-a");
        let autosave = order.advance(&draft_a);
        let delete = order.advance(&draft_a);

        assert!(!order.is_current(&autosave));
        assert!(order.is_current(&delete));
        assert_eq!(delete.sequence, autosave.sequence + 1);
    }

    #[test]
    fn later_edit_can_create_recovery_after_delete() {
        let mut order = DraftMutationOrder::default();
        let draft_a = lushtext_model::values::DraftId::from("draft-a");
        let _autosave = order.advance(&draft_a);
        let delete = order.advance(&draft_a);
        let later_edit = order.advance(&draft_a);

        assert!(!order.is_current(&delete));
        assert!(order.is_current(&later_edit));
    }

    #[test]
    fn one_draft_does_not_invalidate_another() {
        let mut order = DraftMutationOrder::default();
        let draft_a = lushtext_model::values::DraftId::from("draft-a");
        let draft_b = lushtext_model::values::DraftId::from("draft-b");
        let first = order.advance(&draft_a);
        let second = order.advance(&draft_b);

        assert!(order.is_current(&first));
        assert!(order.is_current(&second));
        assert!(second.sequence > first.sequence);
    }

    #[test]
    fn wraparound_uses_exact_epoch_equality() {
        let draft_a = lushtext_model::values::DraftId::from("draft-a");
        let mut order = DraftMutationOrder {
            next_sequence: u64::MAX,
            epochs: HashMap::from([(draft_a.clone(), u64::MAX)]),
        };
        let wrapped = order.advance(&draft_a);

        assert_eq!(wrapped.sequence, 0);
        assert_eq!(wrapped.epoch, 0);
        assert!(order.is_current(&wrapped));
        assert!(!order.is_current(&DraftMutationIntent {
            draft_id: draft_a,
            sequence: u64::MAX,
            epoch: u64::MAX,
        }));
    }

    #[test]
    fn completed_delete_retires_only_the_current_identity() {
        let mut order = DraftMutationOrder::default();
        let draft_a = lushtext_model::values::DraftId::from("draft-a");
        let draft_b = lushtext_model::values::DraftId::from("draft-b");
        let current = order.advance(&draft_a);
        let stale = order.advance(&draft_b);
        let later = order.advance(&draft_b);

        order.retire_if_current(&current);
        order.retire_if_current(&stale);

        assert!(!order.is_current(&current));
        assert!(order.is_current(&later));
    }
}
