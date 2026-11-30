// SPDX-License-Identifier: GPL-3.0-or-later

//! Session persistence: save/restore open tabs across restarts.
//!
//! Uses a single global session file (`session.json`) because tabs are
//! not workspace-scoped in the UI — all tabs share one `AdwTabView`.

use crate::coordination::sync::lock_unpoisoned;
use crate::persistence::app_data_layout::{AppDataLayout, AppDataLocation};
use crate::persistence::json_format::KIND_SESSION;
use crate::persistence::recovery_metadata::{
    RecoveryLoad, RecoveryLoadConfig, RecoveryMetadataClass, RecoveryMetadataError,
    load_enveloped_json_or_default, save_enveloped_json_path,
};
use lushtext_model::persistence::session::SessionData;
use lushtext_model::values::SessionGeneration;
use std::collections::HashMap;
use std::path::Path;
use std::sync::{Mutex, OnceLock};

/// Typed errors returned when persisting the global session file.
#[derive(Debug, thiserror::Error)]
pub enum SessionServiceError {
    /// Recovery-aware JSON metadata validation or durable write failed.
    #[error(transparent)]
    Recovery(#[from] RecoveryMetadataError),
}

/// `AppDataLocation::Session` under the data home `data_dir`.
fn session_path(data_dir: &std::path::Path) -> std::path::PathBuf {
    AppDataLayout::new(data_dir).path(AppDataLocation::Session)
}

fn ordered_session_saves() -> &'static Mutex<HashMap<std::path::PathBuf, SessionGeneration>> {
    static SAVES: OnceLock<Mutex<HashMap<std::path::PathBuf, SessionGeneration>>> = OnceLock::new();
    SAVES.get_or_init(|| Mutex::new(HashMap::new()))
}

/// Load the global session, returning recovered/default state when metadata is
/// missing, unreadable, or malformed.
///
/// This compatibility wrapper does not propagate recovery diagnostics. Use
/// [`load_recovering`] when the caller must surface preserved evidence.
///
/// # Errors
///
/// The current recovery-aware implementation does not return `Err`; the
/// `Result` shape is retained for compatibility with existing callers.
pub fn load(data_dir: &Path) -> Result<SessionData, SessionServiceError> {
    Ok(load_recovering(data_dir).value)
}

/// Load the global session through recovery-aware metadata handling.
///
/// Startup restore uses this path so malformed session JSON becomes a
/// diagnostic and preserved evidence instead of silently behaving like a normal
/// empty session.
#[must_use]
pub fn load_recovering(data_dir: &Path) -> RecoveryLoad<SessionData> {
    let path = session_path(data_dir);
    load_enveloped_json_or_default(
        &RecoveryLoadConfig::new(data_dir, &path, RecoveryMetadataClass::Session),
        KIND_SESSION,
    )
}

/// Save the global session to disk.
///
/// # Errors
///
/// Returns an error if the session file cannot be serialized or written.
pub fn save(data_dir: &Path, session: &SessionData) -> Result<(), SessionServiceError> {
    let path = session_path(data_dir);
    let config = RecoveryLoadConfig::new(data_dir, &path, RecoveryMetadataClass::Session);
    let diagnostics = save_enveloped_json_path(&config, KIND_SESSION, session)?;
    for diagnostic in diagnostics {
        tracing::warn!("{}", diagnostic.summary());
    }
    Ok(())
}

/// Outcome of an ordered session save attempt.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum OrderedSaveOutcome {
    /// Snapshot generation was current and was written to disk.
    Saved,
    /// Snapshot was ignored because a strictly newer generation already persisted.
    Superseded,
}

/// Save the global session unless a newer snapshot has already been persisted.
///
/// Window close uses this to outrank older debounced background saves that may
/// still be queued behind filesystem I/O. The lock is scoped per process and
/// per data directory so widget tests using isolated data homes do not interfere
/// with each other.
///
/// If an earlier ordered save panicked and poisoned the process-local ordering
/// lock, this recovers the guard through `services::sync::lock_unpoisoned`
/// (crate-internal, so it is not linkable from this public item) rather than
/// panicking a second time, so a close-time session save cannot be lost to a
/// prior panic. The generation map is rebuildable, so recovering it keeps
/// ordering semantics correct for subsequent saves.
///
/// # Errors
///
/// Returns an error if the session file cannot be serialized or written.
pub fn save_ordered(
    data_dir: &Path,
    session: &SessionData,
    generation: SessionGeneration,
) -> Result<OrderedSaveOutcome, SessionServiceError> {
    let mut generations = lock_unpoisoned(ordered_session_saves());
    let accepted_generation = generations
        .get(data_dir)
        .copied()
        .unwrap_or(SessionGeneration::ZERO);
    if generation < accepted_generation {
        return Ok(OrderedSaveOutcome::Superseded);
    }

    save(data_dir, session)?;
    generations.insert(data_dir.to_path_buf(), generation);
    drop(generations);
    Ok(OrderedSaveOutcome::Saved)
}

#[cfg(test)]
mod tests {
    use super::*;
    use lushtext_model::persistence::session::SessionTab;
    use lushtext_model::values::{DraftId, LineIndex};
    use tempfile::TempDir;

    /// Create a file-backed session tab.
    fn tab(path: impl Into<std::path::PathBuf>, cursor_line: u32) -> SessionTab {
        SessionTab {
            path: Some(path.into()),
            draft_id: None,
            cursor_line: LineIndex::new(cursor_line),
            cursor_col: 0,
            scroll_line: 0,
            pinned: false,
        }
    }

    /// Create an untitled session tab.
    fn untitled(draft_id: &str) -> SessionTab {
        SessionTab {
            path: None,
            draft_id: Some(DraftId::new(draft_id)),
            cursor_line: LineIndex::ZERO,
            cursor_col: 0,
            scroll_line: 0,
            pinned: false,
        }
    }

    #[test]
    fn test_load_missing_returns_default() {
        let dir = TempDir::new().expect("expected operation to succeed");
        let session = load(dir.path()).expect("expected operation to succeed");
        assert!(session.tabs.is_empty());
        assert_eq!(session.active_tab_index, None);
    }

    #[test]
    fn recovering_load_preserves_malformed_session_with_diagnostics() {
        let dir = TempDir::new().expect("expected operation to succeed");
        crate::filesystem::fixture::write_text(&session_path(dir.path()), "bad");

        let load = load_recovering(dir.path());

        assert!(load.value.tabs.is_empty());
        assert_eq!(load.diagnostics.len(), 1);
        assert!(matches!(
            load.diagnostics[0].problem,
            crate::persistence::recovery_metadata::RecoveryProblem::Malformed { .. }
        ));
        assert!(load.replacement_allowed());
        let quarantine_path = load.diagnostics[0]
            .preservation
            .quarantine_path()
            .expect("quarantine path");
        crate::filesystem::fixture::assert_text(quarantine_path, "bad");
    }

    #[test]
    fn test_save_and_load_roundtrip() {
        let dir = TempDir::new().expect("expected operation to succeed");
        let session = SessionData {
            tabs: vec![SessionTab {
                path: Some("/tmp/file.rs".into()),
                draft_id: None,
                cursor_line: LineIndex::new(10),
                cursor_col: 5,
                scroll_line: 8,
                pinned: true,
            }],
            active_tab_index: Some(0),
        };

        save(dir.path(), &session).expect("expected operation to succeed");
        let loaded = load(dir.path()).expect("expected operation to succeed");

        assert_eq!(loaded.tabs.len(), 1);
        assert_eq!(loaded.tabs[0].cursor_line, LineIndex::new(10));
        assert_eq!(loaded.active_tab_index, Some(0));
        assert!(loaded.tabs[0].pinned);
    }

    #[test]
    fn test_save_and_load_with_untitled_tabs() {
        let dir = TempDir::new().expect("expected operation to succeed");
        let session = SessionData {
            tabs: vec![
                tab("/tmp/file.rs", 1),
                untitled("untitled-0"),
                untitled("untitled-1"),
            ],
            active_tab_index: Some(1),
        };

        save(dir.path(), &session).expect("expected operation to succeed");
        let loaded = load(dir.path()).expect("expected operation to succeed");

        assert_eq!(loaded.tabs.len(), 3);
        assert_eq!(loaded.tabs[0].path, Some("/tmp/file.rs".into()));
        assert_eq!(loaded.tabs[1].path, None);
        assert_eq!(loaded.tabs[1].draft_id, Some(DraftId::new("untitled-0")));
        assert_eq!(loaded.tabs[2].draft_id, Some(DraftId::new("untitled-1")));
        assert_eq!(loaded.active_tab_index, Some(1));
    }

    #[test]
    fn test_save_overwrites_previous_session() {
        let dir = TempDir::new().expect("expected operation to succeed");

        let session1 = SessionData {
            tabs: vec![tab("/old.rs", 1)],
            active_tab_index: Some(0),
        };
        save(dir.path(), &session1).expect("expected operation to succeed");

        let session2 = SessionData {
            tabs: vec![tab("/new.rs", 5), tab("/also.rs", 10)],
            active_tab_index: Some(1),
        };
        save(dir.path(), &session2).expect("expected operation to succeed");

        let loaded = load(dir.path()).expect("expected operation to succeed");
        assert_eq!(loaded.tabs.len(), 2);
        assert_eq!(loaded.tabs[0].path, Some("/new.rs".into()));
        assert_eq!(loaded.active_tab_index, Some(1));
    }

    #[test]
    fn ordered_save_ignores_older_generation_after_newer_snapshot() {
        let dir = TempDir::new().expect("expected operation to succeed");
        let older = SessionData {
            tabs: vec![tab("/tmp/older.rs", 1)],
            active_tab_index: Some(0),
        };
        let newer = SessionData {
            tabs: vec![tab("/tmp/newer.rs", 2)],
            active_tab_index: Some(0),
        };

        assert_eq!(
            save_ordered(dir.path(), &newer, SessionGeneration::new(2))
                .expect("expected operation to succeed"),
            OrderedSaveOutcome::Saved,
            "newer save should be accepted"
        );
        assert_eq!(
            save_ordered(dir.path(), &older, SessionGeneration::new(1))
                .expect("expected operation to succeed"),
            OrderedSaveOutcome::Superseded,
            "older save should be ignored"
        );

        let loaded = load(dir.path()).expect("expected operation to succeed");
        assert_eq!(loaded.tabs[0].path, Some("/tmp/newer.rs".into()));
    }

    #[test]
    fn ordered_save_accepts_equal_generation_snapshot() {
        let dir = TempDir::new().expect("expected operation to succeed");
        let first = SessionData {
            tabs: vec![tab("/tmp/first.rs", 1)],
            active_tab_index: Some(0),
        };
        let replacement = SessionData {
            tabs: vec![tab("/tmp/replacement.rs", 2)],
            active_tab_index: Some(0),
        };

        assert_eq!(
            save_ordered(dir.path(), &first, SessionGeneration::new(7))
                .expect("expected operation to succeed"),
            OrderedSaveOutcome::Saved
        );
        assert_eq!(
            save_ordered(dir.path(), &replacement, SessionGeneration::new(7))
                .expect("expected operation to succeed"),
            OrderedSaveOutcome::Saved,
            "equal generations are accepted because only strictly older snapshots are stale"
        );

        let loaded = load(dir.path()).expect("expected operation to succeed");
        assert_eq!(loaded.tabs[0].path, Some("/tmp/replacement.rs".into()));
    }

    #[test]
    fn ordered_save_recovers_from_poisoned_lock() {
        // Poison the process-local ordering lock by panicking while its guard is
        // held. Under nextest (process-per-test) this global is fresh, so the
        // poison cannot leak into sibling tests.
        let poisoned = std::thread::spawn(|| {
            let _guard = ordered_session_saves()
                .lock()
                .expect("uncontended lock acquire");
            panic!("intentionally poison the ordering lock");
        })
        .join();
        assert!(poisoned.is_err(), "helper thread should have panicked");
        assert!(
            ordered_session_saves().is_poisoned(),
            "the ordering lock should now be poisoned"
        );

        // A close-time save after the poison must still complete and keep
        // correct generation ordering instead of panicking a second time.
        let dir = TempDir::new().expect("expected operation to succeed");
        let newer = SessionData {
            tabs: vec![tab("/tmp/newer.rs", 2)],
            active_tab_index: Some(0),
        };
        let older = SessionData {
            tabs: vec![tab("/tmp/older.rs", 1)],
            active_tab_index: Some(0),
        };

        assert_eq!(
            save_ordered(dir.path(), &newer, SessionGeneration::new(2))
                .expect("ordered save should complete despite the poisoned lock"),
            OrderedSaveOutcome::Saved,
            "newer save should be accepted after poison recovery"
        );
        assert_eq!(
            save_ordered(dir.path(), &older, SessionGeneration::new(1))
                .expect("ordered save should complete despite the poisoned lock"),
            OrderedSaveOutcome::Superseded,
            "older save should still be ignored after poison recovery"
        );

        let loaded = load(dir.path()).expect("expected operation to succeed");
        assert_eq!(loaded.tabs[0].path, Some("/tmp/newer.rs".into()));
    }

    #[test]
    fn recovering_load_preserves_pre_public_bare_session() {
        let dir = TempDir::new().expect("expected operation to succeed");
        crate::filesystem::fixture::write_text(
            &session_path(dir.path()),
            r#"{"tabs":[],"active_tab_index":null}"#,
        );

        let load = load_recovering(dir.path());

        assert!(load.value.tabs.is_empty());
        assert!(matches!(
            load.diagnostics[0].problem,
            crate::persistence::recovery_metadata::RecoveryProblem::UnsupportedFormat { .. }
        ));
        assert!(load.replacement_allowed());
    }

    #[test]
    fn save_returns_recovery_error_when_quarantine_is_blocked() {
        let dir = TempDir::new().expect("tempdir");
        crate::filesystem::fixture::write_text(&session_path(dir.path()), "corrupt");
        crate::filesystem::fixture::write_text(
            &dir.path()
                .join(crate::persistence::recovery_metadata::QUARANTINE_DIR),
            "blocker",
        );

        let error = save(dir.path(), &SessionData::default())
            .expect_err("blocked quarantine must surface typed error");
        assert!(matches!(
            error,
            SessionServiceError::Recovery(RecoveryMetadataError::UnsafeReplacement { .. })
        ));
    }
}
