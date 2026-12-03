// SPDX-License-Identifier: GPL-3.0-or-later

//! Recent-document persistence and search for the Open popover.
//!
//! The service is GTK-free and uses the shared JSON/filesystem boundary. The
//! window adapter decides when an open was explicit enough to record; this
//! service only maintains the app-owned recent history once asked.

use std::cmp::Ordering;
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};

use crate::filesystem::metadata as fs_metadata;
use crate::filesystem::read as fs_read;
use crate::filesystem::types::PathStatus;
#[cfg(test)]
use crate::filesystem::write as fs_write;
use crate::palette::fuzzy_query::FuzzyQuery;
use crate::persistence::app_data_layout::AppDataLocation;
use crate::persistence::json_format::{self, KIND_RECENT_DOCUMENTS};
use crate::persistence::json_store::JsonStoreError;
use crate::persistence::recovery_metadata::{
    RecoveryLoadConfig, RecoveryMetadataClass, RecoveryMetadataError, save_enveloped_json_path_as,
};
use lushtext_model::persistence::recent_document::{
    RecentDocumentEntry, RecentDocumentFile, RecentDocumentRow,
};
use lushtext_model::values::UnixSecs;

/// Typed errors returned when persisting recent-document history.
#[derive(Debug, thiserror::Error)]
pub enum RecentDocumentsError {
    /// Underlying JSON store operation failed.
    #[error(transparent)]
    Store(#[from] JsonStoreError),
    /// Enveloped metadata write or preservation failed.
    #[error(transparent)]
    Recovery(#[from] RecoveryMetadataError),
}

/// Recent-document storage filename under the app data directory.
///
/// Spelled by the app-data layout; kept as a name for callers outside
/// `services` (UI and tests).
pub const RECENT_DOCUMENTS_FILE: &str = AppDataLocation::RecentDocuments.relative_str();
/// Keep the full history bounded while still far exceeding the Open popover view.
///
/// Kind: retention tier; 200 rounded up to a power of two
/// (`power-of-two-thresholds` D6).
const MAX_RECENTS: usize = 256;
/// Refuse oversized app-owned recent metadata before parsing or path probing.
///
/// Kind: coverage window; 4 MiB, so a full store of `MAX_RECENTS` worst-case
/// entries (a 4,096-byte path and canonical path each, about 2.03 MiB) loads in
/// full (`power-of-two-thresholds` D6; 1 MiB already reset a full 200-entry
/// store).
pub const MAX_RECENT_DOCUMENTS_BYTES: u64 = 4 * 1024 * 1024;
/// Bound externally modified files before filesystem status probes run.
///
/// Kind: derived; computed from the constants it names, not rounded.
const MAX_RECENT_LOAD_CANDIDATES: usize = MAX_RECENTS * 2;
/// Keep startup diagnostics useful without allocating one warning per bad row.
///
/// Kind: presentation cap; 20 rounded up to a power of two
/// (`power-of-two-thresholds` D12): 32 bounded messages, no timed path.
const MAX_RECENT_LOAD_DIAGNOSTICS: usize = 32;

#[cfg(any(test, feature = "test-utils"))]
type RecentMetadataHook = Box<dyn FnOnce(&Path) + Send + 'static>;
#[cfg(any(test, feature = "test-utils"))]
static RECENT_AFTER_METADATA_HOOK: OnceLock<Mutex<Option<RecentMetadataHook>>> = OnceLock::new();

/// Install a one-shot race seam after recent-file metadata but before ingestion.
#[cfg(any(test, feature = "test-utils"))]
pub fn set_recent_after_metadata_hook_for_test(hook: impl FnOnce(&Path) + Send + 'static) {
    let slot = RECENT_AFTER_METADATA_HOOK.get_or_init(|| Mutex::new(None));
    *slot
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner) = Some(Box::new(hook));
}

#[cfg(any(test, feature = "test-utils"))]
fn run_recent_after_metadata_hook_for_test(path: &Path) {
    let slot = RECENT_AFTER_METADATA_HOOK.get_or_init(|| Mutex::new(None));
    let hook = slot
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .take();
    if let Some(hook) = hook {
        hook(path);
    }
}

#[cfg(not(any(test, feature = "test-utils")))]
fn run_recent_after_metadata_hook_for_test(_path: &Path) {}

/// Result of loading and pruning recent-document persistence.
#[derive(Debug, Clone)]
pub struct RecentDocumentsLoad {
    /// Newest-first supported, existing local file entries.
    pub entries: Vec<RecentDocumentEntry>,
    /// Whether missing/unsupported/duplicate rows were removed while loading.
    pub pruned: bool,
    /// Recoverable diagnostics suitable for tracing.
    pub diagnostics: Vec<String>,
}

/// Plain service-level representation of a requested recent-document target.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RecentOpenTarget {
    /// Supported local filesystem path.
    Local(PathBuf),
    /// Unsupported URI retained only long enough to reject it.
    UnsupportedUri(String),
}

impl RecentOpenTarget {
    /// Build a local target from a filesystem path.
    #[must_use]
    pub fn local(path: PathBuf) -> Self {
        Self::Local(path)
    }

    /// Build an unsupported target from a non-local URI.
    #[must_use]
    pub fn unsupported_uri(uri: impl Into<String>) -> Self {
        Self::UnsupportedUri(uri.into())
    }
}

/// Load recent documents from disk, recovering corrupt files as an empty list.
#[must_use]
pub fn load(data_dir: &Path) -> RecentDocumentsLoad {
    let mut diagnostics = Vec::new();
    let path = data_dir.join(RECENT_DOCUMENTS_FILE);
    let (file, file_pruned) = load_recent_file(&path, &mut diagnostics);
    let (entries, entries_pruned) = dedupe_sort_prune_existing(file.entries, &mut diagnostics);
    RecentDocumentsLoad {
        pruned: file_pruned || entries_pruned,
        entries,
        diagnostics,
    }
}

fn recent_documents_lock() -> &'static Mutex<()> {
    static LOCK: OnceLock<Mutex<()>> = OnceLock::new();
    LOCK.get_or_init(|| Mutex::new(()))
}

/// Save recent documents to disk inside the `KIND_RECENT_DOCUMENTS` v1 envelope.
///
/// # Errors
///
/// Returns an error if pre-existing damaged data cannot be quarantined or the
/// envelope file cannot be serialized or written.
pub fn save(data_dir: &Path, entries: &[RecentDocumentEntry]) -> Result<(), RecentDocumentsError> {
    let _lock = recent_documents_lock()
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let path = data_dir.join(RECENT_DOCUMENTS_FILE);
    let _guard = crate::persistence::recovery_metadata::acquire_guarded_parent_and_target(&path)?;
    save_locked(data_dir, &path, entries)
}

fn save_locked(
    data_dir: &Path,
    path: &Path,
    entries: &[RecentDocumentEntry],
) -> Result<(), RecentDocumentsError> {
    #[derive(serde::Serialize)]
    struct RecentDocumentFileRef<'a> {
        entries: &'a [RecentDocumentEntry],
    }
    let config = RecoveryLoadConfig::new(data_dir, path, RecoveryMetadataClass::RecentDocuments);
    let diagnostics = save_enveloped_json_path_as::<RecentDocumentFile, _>(
        &config,
        KIND_RECENT_DOCUMENTS,
        &RecentDocumentFileRef { entries },
    )?;
    for diagnostic in diagnostics {
        tracing::warn!("{}", diagnostic.summary());
    }
    Ok(())
}

/// Add or update a recent entry, moving the matching path identity to the top.
pub fn add_or_update(
    entries: &mut Vec<RecentDocumentEntry>,
    path: PathBuf,
    canonical_path: Option<PathBuf>,
    last_opened_secs: UnixSecs,
) {
    let new_entry = RecentDocumentEntry::new(path, canonical_path, last_opened_secs);
    entries.retain(|entry| !entry.shares_identity_with(&new_entry));
    entries.insert(0, new_entry);
    entries.sort_by(sort_newest_first);
    entries.truncate(MAX_RECENTS);
}

/// Remove one recent entry by display or canonical path.
pub fn remove(entries: &mut Vec<RecentDocumentEntry>, path: &Path) {
    entries.retain(|entry| !entry.matches_path(path));
}

fn rebase_path_candidate(candidate: &Path, old_path: &Path, new_path: &Path) -> Option<PathBuf> {
    if candidate == old_path {
        return Some(new_path.to_path_buf());
    }
    let rel = candidate.strip_prefix(old_path).ok()?;
    if rel.as_os_str().is_empty() {
        Some(new_path.to_path_buf())
    } else {
        Some(new_path.join(rel))
    }
}

/// Rebase in-memory recent entries across an in-app file or directory rename.
///
/// Returns the number of entries whose display or canonical path updated.
pub fn rebase_entries(
    entries: &mut Vec<RecentDocumentEntry>,
    old_path: &Path,
    new_path: &Path,
) -> usize {
    if old_path == new_path {
        return 0;
    }

    let mut rebased_count = 0usize;
    for entry in entries.iter_mut() {
        let mut changed = false;
        if let Some(rebased) = rebase_path_candidate(&entry.path, old_path, new_path) {
            entry.path = rebased;
            changed = true;
        }
        if let Some(canonical) = entry.canonical_path.as_ref()
            && let Some(rebased) = rebase_path_candidate(canonical, old_path, new_path)
        {
            entry.canonical_path = Some(rebased);
            changed = true;
        } else if changed {
            entry.canonical_path = fs_metadata::canonical_path(&entry.path).ok();
        }
        if changed {
            rebased_count += 1;
        }
    }

    if rebased_count > 0 {
        entries.sort_by(sort_newest_first);
        let mut deduped: Vec<RecentDocumentEntry> = Vec::with_capacity(entries.len());
        for entry in entries.drain(..) {
            if !deduped
                .iter()
                .any(|existing| existing.shares_identity_with(&entry))
            {
                deduped.push(entry);
            }
        }
        deduped.truncate(MAX_RECENTS);
        *entries = deduped;
    }

    rebased_count
}

/// Migrate persisted `recent-documents.json` entries across an in-app rename of
/// `old_path` to `new_path` without pruning entries whose source path already moved.
///
/// # Errors
///
/// Returns an error if saving the updated recent-documents envelope fails.
pub fn move_path_tree(
    data_dir: &Path,
    old_path: &Path,
    new_path: &Path,
) -> Result<usize, RecentDocumentsError> {
    if old_path == new_path {
        return Ok(0);
    }

    let _lock = recent_documents_lock()
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let path = data_dir.join(RECENT_DOCUMENTS_FILE);
    let Some(_guard) =
        crate::persistence::recovery_metadata::acquire_existing_parent_target_guard(&path)?
    else {
        return Ok(0);
    };
    let mut diagnostics = Vec::new();
    let (mut file, _pruned) = load_recent_file(&path, &mut diagnostics);
    for diagnostic in &diagnostics {
        tracing::warn!("{diagnostic}");
    }

    let moved = rebase_entries(&mut file.entries, old_path, new_path);
    if moved == 0 {
        return Ok(0);
    }

    save_locked(data_dir, &path, &file.entries)?;
    Ok(moved)
}

/// Convert recent entries into visible rows excluding already-open identities.
#[must_use]
pub fn visible_rows(
    entries: &[RecentDocumentEntry],
    open_identities: &[PathBuf],
    now_secs: UnixSecs,
) -> Vec<RecentDocumentRow> {
    let open_identities = open_identities.iter().cloned().collect::<HashSet<_>>();
    visible_rows_for_open_set(entries, &open_identities, now_secs)
}

/// Convert recent entries into visible rows using the window's open-path set directly.
#[must_use]
pub fn visible_rows_for_open_set(
    entries: &[RecentDocumentEntry],
    open_identities: &HashSet<PathBuf>,
    now_secs: UnixSecs,
) -> Vec<RecentDocumentRow> {
    entries
        .iter()
        .filter(|entry| !entry_is_open(entry, open_identities))
        .map(|entry| RecentDocumentRow::from_entry(entry, now_secs))
        .collect()
}

/// Merge loaded startup rows into current state without replacing newer mutations.
pub fn merge_loaded_entries(
    current: &mut Vec<RecentDocumentEntry>,
    loaded: Vec<RecentDocumentEntry>,
) -> bool {
    let mut changed = false;
    for entry in loaded {
        if current
            .iter()
            .any(|current_entry| current_entry.shares_identity_with(&entry))
        {
            continue;
        }
        current.push(entry);
        changed = true;
    }
    current.sort_by(sort_newest_first);
    if current.len() > MAX_RECENTS {
        current.truncate(MAX_RECENTS);
        changed = true;
    }
    changed
}

/// Search recent rows with prefix, substring, then fuzzy ranking.
#[must_use]
pub fn search_rows(rows: &[RecentDocumentRow], query: &str) -> Vec<RecentDocumentRow> {
    let trimmed = query.trim();
    if trimmed.is_empty() {
        let mut results = rows.to_vec();
        results.sort_by(sort_rows_newest_first);
        return results;
    }
    let folded_query = trimmed.to_lowercase();
    let mut fuzzy_query = FuzzyQuery::new(trimmed);
    let mut scored: Vec<_> = rows
        .iter()
        .filter_map(|row| {
            let path = row.path.display().to_string();
            best_rank(
                &folded_query,
                &mut fuzzy_query,
                [row.title.as_str(), row.subtitle.as_str(), path.as_str()],
            )
            .map(|rank| (rank, row.clone()))
        })
        .collect();
    scored.sort_by(|(left_rank, left), (right_rank, right)| {
        compare_match_ranks(*left_rank, *right_rank)
            .then_with(|| right.last_opened_secs.cmp(&left.last_opened_secs))
            .then_with(|| left.path.cmp(&right.path))
    });
    scored.into_iter().map(|(_, row)| row).collect()
}

/// Return a local path from a service-level target, rejecting unsupported URIs.
#[must_use]
pub fn local_path_from_target(target: RecentOpenTarget) -> Option<PathBuf> {
    match target {
        RecentOpenTarget::Local(path) => Some(path),
        RecentOpenTarget::UnsupportedUri(_) => None,
    }
}

fn load_recent_file(path: &Path, diagnostics: &mut Vec<String>) -> (RecentDocumentFile, bool) {
    match fs_metadata::path_status(path) {
        Ok(PathStatus::Missing) => return (RecentDocumentFile::default(), false),
        Ok(PathStatus::File) => {}
        Ok(status) => {
            push_diagnostic(
                diagnostics,
                format!(
                    "recent documents ignored {}: unsupported status {status:?}",
                    path.display()
                ),
            );
            return (RecentDocumentFile::default(), false);
        }
        Err(error) => {
            push_diagnostic(
                diagnostics,
                format!("recent documents ignored {}: {error}", path.display()),
            );
            return (RecentDocumentFile::default(), false);
        }
    }

    let facts = match fs_metadata::file_facts(path) {
        Ok(facts) if facts.byte_size > MAX_RECENT_DOCUMENTS_BYTES => {
            push_diagnostic(
                diagnostics,
                format!(
                    "recent documents reset: {} is {} bytes, above the {} byte cap",
                    path.display(),
                    facts.byte_size,
                    MAX_RECENT_DOCUMENTS_BYTES
                ),
            );
            return (RecentDocumentFile::default(), true);
        }
        Ok(facts) => facts,
        Err(error) => {
            push_diagnostic(
                diagnostics,
                format!("recent documents ignored {}: {error}", path.display()),
            );
            return (RecentDocumentFile::default(), false);
        }
    };

    run_recent_after_metadata_hook_for_test(path);

    let bytes =
        match fs_read::bounded_bytes(path, MAX_RECENT_DOCUMENTS_BYTES, facts.byte_size, || false) {
            Ok(bytes) => bytes,
            Err(fs_read::BoundedFileReadError::LimitExceeded { .. }) => {
                push_diagnostic(
                    diagnostics,
                    format!(
                        "recent documents reset: {} grew above the {} byte cap during ingestion",
                        path.display(),
                        MAX_RECENT_DOCUMENTS_BYTES
                    ),
                );
                return (RecentDocumentFile::default(), true);
            }
            #[expect(
                clippy::unreachable,
                reason = "ingestion calls non-cancelling read helper"
            )]
            Err(fs_read::BoundedFileReadError::Cancelled) => {
                unreachable!("recent metadata ingestion uses a non-cancelling bounded reader")
            }
            Err(fs_read::BoundedFileReadError::Io(error))
                if error.kind() == std::io::ErrorKind::NotFound =>
            {
                return (RecentDocumentFile::default(), false);
            }
            Err(fs_read::BoundedFileReadError::Io(error)) => {
                push_diagnostic(
                    diagnostics,
                    format!("recent documents ignored {}: {error}", path.display()),
                );
                return (RecentDocumentFile::default(), false);
            }
        };

    match json_format::parse_v1_payload::<RecentDocumentFile>(&bytes, KIND_RECENT_DOCUMENTS) {
        Ok(file) => (file, false),
        Err(error) => {
            push_diagnostic(
                diagnostics,
                format!(
                    "recent documents reset: failed to parse {}: {error:?}",
                    path.display()
                ),
            );
            (RecentDocumentFile::default(), true)
        }
    }
}

fn dedupe_sort_prune_existing(
    mut entries: Vec<RecentDocumentEntry>,
    diagnostics: &mut Vec<String>,
) -> (Vec<RecentDocumentEntry>, bool) {
    let mut pruned = false;
    entries.sort_by(sort_newest_first);
    if entries.len() > MAX_RECENT_LOAD_CANDIDATES {
        pruned = true;
        push_diagnostic(
            diagnostics,
            format!(
                "recent documents truncated before pruning: {} rows exceeded the {} row load cap",
                entries.len(),
                MAX_RECENT_LOAD_CANDIDATES
            ),
        );
        entries.truncate(MAX_RECENT_LOAD_CANDIDATES);
    }

    if entries.len() > MAX_RECENTS {
        pruned = true;
    }

    let mut retained: Vec<RecentDocumentEntry> = Vec::new();
    for entry in entries {
        match fs_metadata::path_status(&entry.path) {
            Ok(PathStatus::File) => {
                if retained
                    .iter()
                    .any(|retained_entry| retained_entry.shares_identity_with(&entry))
                {
                    // Entries are sorted newest-first; skipping later duplicates
                    // preserves the freshest spelling and timestamp for a path.
                    pruned = true;
                    continue;
                }
                add_or_update(
                    &mut retained,
                    entry.path,
                    entry.canonical_path,
                    entry.last_opened_secs,
                );
            }
            Ok(status) => {
                pruned = true;
                push_diagnostic(
                    diagnostics,
                    format!(
                        "recent document pruned {}: unsupported status {status:?}",
                        entry.path.display()
                    ),
                );
            }
            Err(error) => {
                pruned = true;
                push_diagnostic(
                    diagnostics,
                    format!("recent document pruned {}: {error}", entry.path.display()),
                );
            }
        }
    }
    retained.sort_by(sort_newest_first);
    retained.truncate(MAX_RECENTS);
    (retained, pruned)
}

fn entry_is_open(entry: &RecentDocumentEntry, open_identities: &HashSet<PathBuf>) -> bool {
    open_identities.contains(&entry.path)
        || entry
            .canonical_path
            .as_ref()
            .is_some_and(|path| open_identities.contains(path))
}

fn push_diagnostic(diagnostics: &mut Vec<String>, message: String) {
    if diagnostics.len() < MAX_RECENT_LOAD_DIAGNOSTICS {
        diagnostics.push(message);
    } else if diagnostics.len() == MAX_RECENT_LOAD_DIAGNOSTICS {
        diagnostics.push("recent document diagnostics truncated".to_string());
    }
}

fn sort_newest_first(left: &RecentDocumentEntry, right: &RecentDocumentEntry) -> Ordering {
    right
        .last_opened_secs
        .cmp(&left.last_opened_secs)
        .then_with(|| left.path.cmp(&right.path))
}

fn sort_rows_newest_first(left: &RecentDocumentRow, right: &RecentDocumentRow) -> Ordering {
    right
        .last_opened_secs
        .cmp(&left.last_opened_secs)
        .then_with(|| left.path.cmp(&right.path))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum RecentMatchTier {
    Prefix,
    Substring,
    Fuzzy,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct RecentMatchRank {
    tier: RecentMatchTier,
    fuzzy_score: u32,
}

fn best_rank<'a>(
    folded_query: &str,
    fuzzy_query: &mut FuzzyQuery,
    haystacks: impl IntoIterator<Item = &'a str>,
) -> Option<RecentMatchRank> {
    let mut best = None;
    for haystack in haystacks {
        let folded_haystack = haystack.to_lowercase();
        let rank = if folded_haystack.starts_with(folded_query) {
            Some(RecentMatchRank {
                tier: RecentMatchTier::Prefix,
                fuzzy_score: 0,
            })
        } else if folded_haystack.contains(folded_query) {
            Some(RecentMatchRank {
                tier: RecentMatchTier::Substring,
                fuzzy_score: 0,
            })
        } else {
            fuzzy_query
                .score(haystack)
                .map(|fuzzy_score| RecentMatchRank {
                    tier: RecentMatchTier::Fuzzy,
                    fuzzy_score,
                })
        };
        best = match (best, rank) {
            (None, Some(rank)) => Some(rank),
            (Some(current), Some(rank)) => Some(if compare_match_ranks(rank, current).is_lt() {
                rank
            } else {
                current
            }),
            (best, None) => best,
        };
    }
    best
}

fn compare_match_ranks(left: RecentMatchRank, right: RecentMatchRank) -> Ordering {
    left.tier.cmp(&right.tier).then_with(|| {
        if left.tier == RecentMatchTier::Fuzzy {
            right.fuzzy_score.cmp(&left.fuzzy_score)
        } else {
            Ordering::Equal
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// No loss against `main` (`power-of-two-thresholds` D12): `main` kept 20
    /// diagnostics of one load, so 20 bad rows give 20 diagnostics.
    #[test]
    fn no_loss_a_recents_load_keeps_every_diagnostic_main_kept() {
        let mut diagnostics = Vec::new();
        for index in 0..20 {
            push_diagnostic(&mut diagnostics, format!("bad row {index}"));
        }
        assert_eq!(diagnostics.len(), 20);
        assert!(!diagnostics.iter().any(|d| d.contains("truncated")));
        for index in 20..40 {
            push_diagnostic(&mut diagnostics, format!("bad row {index}"));
        }
        assert_eq!(diagnostics.len(), 33);
        assert_eq!(diagnostics[32], "recent document diagnostics truncated");
    }
    use crate::filesystem::fixture;
    use tempfile::TempDir;

    fn entry(path: &str, secs: u64) -> RecentDocumentEntry {
        RecentDocumentEntry::new(PathBuf::from(path), None, UnixSecs::new(secs))
    }

    fn row(title: &str, subtitle: &str, path: &str, secs: u64) -> RecentDocumentRow {
        RecentDocumentRow {
            title: title.to_string(),
            subtitle: subtitle.to_string(),
            age_label: None,
            path: PathBuf::from(path),
            canonical_path: None,
            last_opened_secs: UnixSecs::new(secs),
        }
    }

    #[test]
    fn recent_document_policy_constants_are_stable() {
        assert_eq!(RECENT_DOCUMENTS_FILE, "recent-documents.json");
        assert_eq!(MAX_RECENTS, 256);
        assert_eq!(MAX_RECENT_DOCUMENTS_BYTES, 4 * 1024 * 1024);
        assert_eq!(MAX_RECENT_LOAD_CANDIDATES, 512);
        assert_eq!(MAX_RECENT_LOAD_DIAGNOSTICS, 32);
    }

    #[test]
    fn add_update_deduplicates_and_orders_newest_first() {
        let mut entries = vec![entry("/tmp/old.txt", 10), entry("/tmp/new.txt", 20)];

        add_or_update(
            &mut entries,
            PathBuf::from("/tmp/old.txt"),
            None,
            UnixSecs::new(30),
        );

        assert_eq!(
            entries
                .iter()
                .map(|entry| entry.path.as_path())
                .collect::<Vec<_>>(),
            vec![Path::new("/tmp/old.txt"), Path::new("/tmp/new.txt")]
        );
        assert_eq!(entries[0].last_opened_secs, UnixSecs::new(30));
    }

    #[test]
    fn add_update_deduplicates_canonical_identity() {
        let mut entries = vec![RecentDocumentEntry::new(
            PathBuf::from("/tmp/link.txt"),
            Some(PathBuf::from("/real/file.txt")),
            UnixSecs::new(10),
        )];

        add_or_update(
            &mut entries,
            PathBuf::from("/other/spelling.txt"),
            Some(PathBuf::from("/real/file.txt")),
            UnixSecs::new(50),
        );

        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0].path, PathBuf::from("/other/spelling.txt"));
    }

    #[test]
    fn remove_matches_display_or_canonical_path() {
        let mut entries = vec![RecentDocumentEntry::new(
            PathBuf::from("/tmp/link.txt"),
            Some(PathBuf::from("/real/file.txt")),
            UnixSecs::new(1),
        )];

        remove(&mut entries, Path::new("/real/file.txt"));

        assert!(entries.is_empty());
    }

    #[test]
    fn load_save_roundtrip_preserves_privacy_safe_fields() {
        let dir = TempDir::new().expect("recent tempdir");
        let path = dir.path().join("file.txt");
        fixture::write_text(&path, "content");
        let entries = vec![RecentDocumentEntry::new(
            path.clone(),
            Some(path),
            UnixSecs::new(123),
        )];

        save(dir.path(), &entries).expect("save recents");
        let loaded = load(dir.path());

        assert!(loaded.diagnostics.is_empty());
        assert_eq!(loaded.entries, entries);
        let raw = fixture::read_text(&dir.path().join(RECENT_DOCUMENTS_FILE));
        assert!(!raw.contains("content"));
        assert!(!raw.contains("draft"));
    }

    #[test]
    fn load_recovers_corrupt_json_as_empty() {
        let dir = TempDir::new().expect("recent tempdir");
        fixture::write_text(&dir.path().join(RECENT_DOCUMENTS_FILE), "{ not-json");

        let loaded = load(dir.path());

        assert!(loaded.entries.is_empty());
        assert!(loaded.pruned);
        assert!(!loaded.diagnostics.is_empty());
    }

    #[test]
    fn load_rejects_oversized_recent_file_before_parse() {
        let dir = TempDir::new().expect("recent tempdir");
        fixture::write_repeated_bytes(
            &dir.path().join(RECENT_DOCUMENTS_FILE),
            b"x",
            MAX_RECENT_DOCUMENTS_BYTES + 1,
        );

        let loaded = load(dir.path());

        assert!(loaded.entries.is_empty());
        assert!(loaded.pruned);
        assert!(
            loaded
                .diagnostics
                .iter()
                .any(|diagnostic| diagnostic.contains("above the"))
        );
    }

    #[test]
    fn load_bounds_external_rows_and_diagnostics_before_pruning() {
        let dir = TempDir::new().expect("recent tempdir");
        let entries = (0..(MAX_RECENT_LOAD_CANDIDATES + 5))
            .map(|idx| {
                RecentDocumentEntry::new(
                    dir.path().join(format!("missing-{idx}.txt")),
                    None,
                    UnixSecs::new(
                        u64::try_from(MAX_RECENT_LOAD_CANDIDATES + 5 - idx)
                            .expect("test timestamp fits u64"),
                    ),
                )
            })
            .collect::<Vec<_>>();
        crate::persistence::json_store::save(
            dir.path(),
            RECENT_DOCUMENTS_FILE,
            &json_format::JsonEnvelopeRef::new(
                KIND_RECENT_DOCUMENTS,
                &RecentDocumentFile { entries },
            ),
        )
        .expect("seed oversized recent list");

        let loaded = load(dir.path());

        assert!(loaded.entries.is_empty());
        assert!(loaded.pruned);
        assert!(loaded.diagnostics.len() <= MAX_RECENT_LOAD_DIAGNOSTICS + 1);
        assert!(
            loaded
                .diagnostics
                .iter()
                .any(|diagnostic| { diagnostic.contains("truncated before pruning") })
        );
        assert_eq!(
            loaded.diagnostics.last().map(String::as_str),
            Some("recent document diagnostics truncated")
        );
    }

    #[test]
    fn load_prunes_missing_and_unsupported_paths() {
        let dir = TempDir::new().expect("recent tempdir");
        let file = dir.path().join("present.txt");
        let missing = dir.path().join("missing.txt");
        let folder = dir.path().join("folder");
        fixture::write_text(&file, "present");
        fixture::create_dir(&folder);
        let entries = RecentDocumentFile {
            entries: vec![
                RecentDocumentEntry::new(file.clone(), None, UnixSecs::new(30)),
                RecentDocumentEntry::new(missing, None, UnixSecs::new(20)),
                RecentDocumentEntry::new(folder, None, UnixSecs::new(10)),
            ],
        };
        crate::persistence::json_store::save(
            dir.path(),
            RECENT_DOCUMENTS_FILE,
            &json_format::JsonEnvelopeRef::new(KIND_RECENT_DOCUMENTS, &entries),
        )
        .expect("seed recents");

        let loaded = load(dir.path());

        assert_eq!(loaded.entries.len(), 1);
        assert_eq!(loaded.entries[0].path, file);
        assert!(loaded.pruned);
        assert_eq!(loaded.diagnostics.len(), 2);
    }

    #[test]
    fn load_deduplicates_duplicate_persisted_path_spellings() {
        let dir = TempDir::new().expect("recent duplicate tempdir");
        let path = dir.path().join("duplicate.txt");
        fixture::write_text(&path, "duplicate");
        let entries = RecentDocumentFile {
            entries: vec![
                RecentDocumentEntry::new(path.clone(), None, UnixSecs::new(10)),
                RecentDocumentEntry::new(path.clone(), None, UnixSecs::new(30)),
            ],
        };
        crate::persistence::json_store::save(
            dir.path(),
            RECENT_DOCUMENTS_FILE,
            &json_format::JsonEnvelopeRef::new(KIND_RECENT_DOCUMENTS, &entries),
        )
        .expect("seed duplicate recents");

        let loaded = load(dir.path());

        assert_eq!(loaded.entries.len(), 1);
        assert_eq!(loaded.entries[0].path, path);
        assert_eq!(loaded.entries[0].last_opened_secs, UnixSecs::new(30));
        assert!(loaded.pruned);
    }

    #[test]
    fn visible_rows_excludes_open_tabs_by_display_or_canonical_identity() {
        let entries = vec![
            RecentDocumentEntry::new(PathBuf::from("/tmp/a.txt"), None, UnixSecs::new(30)),
            RecentDocumentEntry::new(
                PathBuf::from("/tmp/link.txt"),
                Some(PathBuf::from("/real/b.txt")),
                UnixSecs::new(20),
            ),
            RecentDocumentEntry::new(PathBuf::from("/tmp/c.txt"), None, UnixSecs::new(10)),
        ];

        let rows = visible_rows(
            &entries,
            &[PathBuf::from("/tmp/a.txt"), PathBuf::from("/real/b.txt")],
            UnixSecs::new(40),
        );

        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].path, PathBuf::from("/tmp/c.txt"));
    }

    #[test]
    fn visible_rows_reappears_after_live_identity_is_removed() {
        let entry =
            RecentDocumentEntry::new(PathBuf::from("/tmp/reopened.txt"), None, UnixSecs::new(30));
        let entries = vec![entry];

        let open_rows = visible_rows(
            &entries,
            &[PathBuf::from("/tmp/reopened.txt")],
            UnixSecs::new(40),
        );
        let closed_rows = visible_rows(&entries, &[], UnixSecs::new(50));

        assert!(open_rows.is_empty());
        assert_eq!(closed_rows.len(), 1);
        assert_eq!(closed_rows[0].path, PathBuf::from("/tmp/reopened.txt"));
    }

    #[test]
    fn visible_rows_keeps_display_and_canonical_entries_when_live_set_is_empty() {
        let entries = vec![
            RecentDocumentEntry::new(
                PathBuf::from("/tmp/stale-display.txt"),
                Some(PathBuf::from("/real/stale-display.txt")),
                UnixSecs::new(20),
            ),
            RecentDocumentEntry::new(PathBuf::from("/tmp/plain.txt"), None, UnixSecs::new(10)),
        ];

        let rows = visible_rows(&entries, &[], UnixSecs::new(30));

        assert_eq!(
            rows.iter()
                .map(|row| row.path.as_path())
                .collect::<Vec<_>>(),
            vec![
                Path::new("/tmp/stale-display.txt"),
                Path::new("/tmp/plain.txt")
            ]
        );
    }

    #[test]
    fn visible_rows_handles_mixed_open_and_closed_identity_sets() {
        let entries = vec![
            RecentDocumentEntry::new(
                PathBuf::from("/tmp/open-display.txt"),
                None,
                UnixSecs::new(40),
            ),
            RecentDocumentEntry::new(
                PathBuf::from("/tmp/open-link.txt"),
                Some(PathBuf::from("/real/open-target.txt")),
                UnixSecs::new(30),
            ),
            RecentDocumentEntry::new(
                PathBuf::from("/tmp/closed-link.txt"),
                Some(PathBuf::from("/real/closed-target.txt")),
                UnixSecs::new(20),
            ),
            RecentDocumentEntry::new(
                PathBuf::from("/tmp/closed-display.txt"),
                None,
                UnixSecs::new(10),
            ),
        ];

        let rows = visible_rows(
            &entries,
            &[
                PathBuf::from("/tmp/open-display.txt"),
                PathBuf::from("/real/open-target.txt"),
            ],
            UnixSecs::new(50),
        );

        assert_eq!(
            rows.iter()
                .map(|row| row.path.as_path())
                .collect::<Vec<_>>(),
            vec![
                Path::new("/tmp/closed-link.txt"),
                Path::new("/tmp/closed-display.txt")
            ]
        );
    }

    #[test]
    fn merge_loaded_entries_preserves_current_mutations_by_identity() {
        let mut current = vec![RecentDocumentEntry::new(
            PathBuf::from("/tmp/current-spelling.txt"),
            Some(PathBuf::from("/real/shared.txt")),
            UnixSecs::new(50),
        )];
        let loaded = vec![
            RecentDocumentEntry::new(
                PathBuf::from("/tmp/loaded-spelling.txt"),
                Some(PathBuf::from("/real/shared.txt")),
                UnixSecs::new(10),
            ),
            entry("/tmp/other.txt", 30),
        ];

        assert!(merge_loaded_entries(&mut current, loaded));

        assert_eq!(current.len(), 2);
        assert_eq!(current[0].path, PathBuf::from("/tmp/current-spelling.txt"));
        assert_eq!(current[1].path, PathBuf::from("/tmp/other.txt"));
    }

    #[test]
    fn merge_loaded_entries_deduplicates_loaded_canonical_path_against_current_display_path() {
        let mut current = vec![RecentDocumentEntry::new(
            PathBuf::from("/real/shared.txt"),
            None,
            UnixSecs::new(50),
        )];
        let loaded = vec![RecentDocumentEntry::new(
            PathBuf::from("/tmp/link.txt"),
            Some(PathBuf::from("/real/shared.txt")),
            UnixSecs::new(10),
        )];

        assert!(!merge_loaded_entries(&mut current, loaded));
        assert_eq!(current.len(), 1);
        assert_eq!(current[0].path, PathBuf::from("/real/shared.txt"));
    }

    #[test]
    fn merge_loaded_entries_at_exact_cap_without_new_rows_is_unchanged() {
        let mut current = (0..MAX_RECENTS)
            .map(|idx| entry(&format!("/tmp/current-{idx}.txt"), idx as u64))
            .collect::<Vec<_>>();
        let loaded = vec![current[0].clone()];

        let changed = merge_loaded_entries(&mut current, loaded);

        assert!(!changed);
        assert_eq!(current.len(), MAX_RECENTS);
    }

    #[test]
    fn local_targets_and_wall_clock_seconds_return_concrete_values() {
        let path = PathBuf::from("/tmp/local.txt");

        assert_eq!(
            local_path_from_target(RecentOpenTarget::local(path.clone())),
            Some(path)
        );
        assert!(UnixSecs::now().get() > 1);
    }

    #[test]
    fn exact_size_recent_file_is_parsed_or_reset_by_json_error_not_size_cap() {
        let dir = TempDir::new().expect("recent tempdir");
        let recent_path = dir.path().join(RECENT_DOCUMENTS_FILE);
        fixture::write_repeated_bytes(&recent_path, b"x", MAX_RECENT_DOCUMENTS_BYTES);
        let mut diagnostics = Vec::new();

        let (_file, pruned) = load_recent_file(&recent_path, &mut diagnostics);

        assert!(pruned);
        assert!(
            diagnostics
                .iter()
                .any(|diagnostic| diagnostic.contains("failed to parse")),
            "exact-size malformed file should reach JSON parsing: {diagnostics:?}"
        );
        assert!(
            diagnostics
                .iter()
                .all(|diagnostic| !diagnostic.contains("above the")),
            "exact-size file should not be classified as oversized: {diagnostics:?}"
        );
    }

    #[test]
    fn recent_file_growth_after_metadata_is_bounded_before_json_parsing() {
        let dir = TempDir::new().expect("recent tempdir");
        let recent_path = dir.path().join(RECENT_DOCUMENTS_FILE);
        fixture::write_text(&recent_path, r#"{"entries":[]}"#);
        set_recent_after_metadata_hook_for_test(|path| {
            fixture::write_repeated_bytes(path, b"x", MAX_RECENT_DOCUMENTS_BYTES + 1);
        });

        let loaded = load(dir.path());

        assert!(loaded.entries.is_empty());
        assert!(loaded.pruned);
        assert!(
            loaded
                .diagnostics
                .iter()
                .any(|diagnostic| diagnostic.contains("grew above")),
            "growth should be classified before parsing: {:?}",
            loaded.diagnostics
        );
    }

    #[test]
    fn dedupe_sort_prune_existing_reports_exact_and_overflow_caps() {
        let dir = TempDir::new().expect("recent tempdir");
        let exact_entries = (0..MAX_RECENTS)
            .map(|idx| {
                let path = dir.path().join(format!("exact-{idx}.txt"));
                fixture::write_text(&path, "recent");
                RecentDocumentEntry::new(path, None, UnixSecs::new(idx as u64))
            })
            .collect::<Vec<_>>();
        let mut diagnostics = Vec::new();

        let (retained, pruned) = dedupe_sort_prune_existing(exact_entries, &mut diagnostics);

        assert_eq!(retained.len(), MAX_RECENTS);
        assert!(!pruned);
        assert!(diagnostics.is_empty());

        let overflow_entries = (0..=MAX_RECENTS)
            .map(|idx| {
                let path = dir.path().join(format!("overflow-{idx}.txt"));
                fixture::write_text(&path, "recent");
                RecentDocumentEntry::new(path, None, UnixSecs::new(idx as u64))
            })
            .collect::<Vec<_>>();
        let (retained, pruned) = dedupe_sort_prune_existing(overflow_entries, &mut diagnostics);

        assert_eq!(retained.len(), MAX_RECENTS);
        assert!(pruned);
    }

    #[test]
    fn dedupe_sort_prune_existing_allows_exact_load_candidate_scan_without_truncation() {
        let dir = TempDir::new().expect("recent tempdir");
        let entries = (0..MAX_RECENT_LOAD_CANDIDATES)
            .map(|idx| {
                let path = dir.path().join(format!("candidate-{idx}.txt"));
                fixture::write_text(&path, "recent");
                RecentDocumentEntry::new(path, None, UnixSecs::new(idx as u64))
            })
            .collect::<Vec<_>>();
        let mut diagnostics = Vec::new();

        let (retained, pruned) = dedupe_sort_prune_existing(entries, &mut diagnostics);

        assert_eq!(retained.len(), MAX_RECENTS);
        assert!(pruned, "rows above the retained recents cap are pruned");
        assert!(
            diagnostics
                .iter()
                .all(|diagnostic| !diagnostic.contains("truncated before pruning")),
            "exact load-candidate cap should not emit scan truncation: {diagnostics:?}"
        );
    }

    #[test]
    fn search_ranks_prefix_before_substring_before_fuzzy() {
        let rows = vec![
            row("a-b-c.txt", "/fuzzy", "/fuzzy/a-b-c.txt", 30),
            row("notes-abc.txt", "/substring", "/substring/notes.txt", 20),
            row("ABC-notes.txt", "/prefix", "/prefix/notes.txt", 10),
        ];

        let results = search_rows(&rows, "abc");

        assert_eq!(
            results
                .iter()
                .map(|row| row.title.as_str())
                .collect::<Vec<_>>(),
            vec!["ABC-notes.txt", "notes-abc.txt", "a-b-c.txt"]
        );
    }

    #[test]
    fn best_matching_field_determines_the_row_tier() {
        let rows = vec![
            row(
                "a-b-c.txt",
                "archive abc section",
                "/best-field/first.txt",
                10,
            ),
            row("a_b_c.txt", "fuzzy only", "/best-field/second.txt", 20),
        ];

        let results = search_rows(&rows, "abc");

        assert_eq!(results[0].path, PathBuf::from("/best-field/first.txt"));
    }

    #[test]
    fn stronger_fuzzy_score_beats_recency() {
        let older_strong = row("a-b-c.txt", "", "/ranking/strong.txt", 10);
        let newer_weak = row("a very long b very long c.txt", "", "/ranking/weak.txt", 20);
        let mut query = FuzzyQuery::new("abc");
        let strong_score = query
            .score(&older_strong.title)
            .expect("strong fuzzy match");
        let weak_score = query.score(&newer_weak.title).expect("weak fuzzy match");
        assert!(strong_score > weak_score, "fixture must distinguish scores");

        let results = search_rows(&[newer_weak, older_strong], "abc");

        assert_eq!(results[0].path, PathBuf::from("/ranking/strong.txt"));
    }

    #[test]
    fn equal_fuzzy_scores_use_recency_then_path() {
        let rows = vec![
            row("a-b-c.txt", "", "/ties/z.txt", 20),
            row("a-b-c.txt", "", "/ties/a.txt", 20),
            row("a-b-c.txt", "", "/ties/newest.txt", 30),
        ];

        let results = search_rows(&rows, "abc");

        assert_eq!(
            results
                .iter()
                .map(|row| row.path.as_path())
                .collect::<Vec<_>>(),
            vec![
                Path::new("/ties/newest.txt"),
                Path::new("/ties/a.txt"),
                Path::new("/ties/z.txt")
            ]
        );
    }

    #[test]
    fn empty_and_whitespace_queries_sort_newest_then_path() {
        let rows = vec![
            row("older", "", "/empty/older.txt", 10),
            row("z", "", "/empty/z.txt", 20),
            row("a", "", "/empty/a.txt", 20),
        ];

        for query in ["", " \t\n "] {
            let results = search_rows(&rows, query);
            assert_eq!(
                results
                    .iter()
                    .map(|row| row.path.as_path())
                    .collect::<Vec<_>>(),
                vec![
                    Path::new("/empty/a.txt"),
                    Path::new("/empty/z.txt"),
                    Path::new("/empty/older.txt")
                ]
            );
        }
    }

    #[test]
    fn palette_and_recent_fuzzy_scores_share_semantics() {
        let fixtures = [
            ("mnr", "MainRunner.rs"),
            ("cafex", "Café Example.txt"),
            ("cafex", "Cafe\u{301} Example.txt"),
            ("sr+", "symbols/rust+notes.md"),
            ("zzq", "MainRunner.rs"),
        ];

        for (query_text, candidate) in fixtures {
            let palette_score = crate::palette::fuzzy_score(query_text, candidate);
            if query_text == "cafex" {
                assert!(palette_score.is_some(), "normalization fixture must match");
            }
            let mut recent_query = FuzzyQuery::new(query_text);
            let recent_score =
                best_rank(&query_text.to_lowercase(), &mut recent_query, [candidate]).and_then(
                    |rank| (rank.tier == RecentMatchTier::Fuzzy).then_some(rank.fuzzy_score),
                );
            assert_eq!(
                recent_score, palette_score,
                "shared acceptance/score drift for {query_text:?} against {candidate:?}"
            );
        }
    }

    #[test]
    fn unicode_mixed_case_symbols_and_deep_paths_remain_searchable() {
        let rows = vec![
            row(
                "CAFÉ Example.txt",
                "",
                "/workspace/alpha/beta/gamma/CAFÉ Example.txt",
                40,
            ),
            row(
                "Cafe\u{301} Example.txt",
                "",
                "/workspace/composed/Cafe\u{301} Example.txt",
                30,
            ),
            row(
                "rust+gtk@notes.md",
                "",
                "/workspace/symbols/rust+gtk@notes.md",
                20,
            ),
            row(
                "deep-file.txt",
                "",
                "/workspace/one/two/three/four/deep-file.txt",
                10,
            ),
        ];

        assert_eq!(search_rows(&rows, "café").len(), 1);
        assert_eq!(search_rows(&rows, "cafex").len(), 2);
        assert_eq!(search_rows(&rows, "R+G").len(), 1);
        assert_eq!(search_rows(&rows, "one/three").len(), 1);
    }

    #[test]
    fn search_handles_one_row_two_hundred_rows_and_no_results() {
        let one = vec![row("needle.txt", "", "/one/needle.txt", 1)];
        assert_eq!(search_rows(&one, "NEED").len(), 1);

        let many = (0..MAX_RECENTS)
            .map(|index| {
                row(
                    &format!("match-{index}.txt"),
                    "",
                    &format!("/many/match-{index}.txt"),
                    index as u64,
                )
            })
            .collect::<Vec<_>>();
        assert_eq!(search_rows(&many, "match").len(), MAX_RECENTS);

        assert!(search_rows(&many, "no-such-candidate").is_empty());
    }

    #[test]
    fn all_open_rows_stay_excluded_before_search() {
        let entries = vec![entry("/tmp/open-a.txt", 20), entry("/tmp/open-b.txt", 10)];
        let open = entries
            .iter()
            .map(|entry| entry.path.clone())
            .collect::<Vec<_>>();

        let rows = visible_rows(&entries, &open, UnixSecs::new(30));

        assert!(rows.is_empty());
        assert!(search_rows(&rows, "open").is_empty());
    }

    #[test]
    fn unsupported_non_local_target_returns_none() {
        let target = RecentOpenTarget::unsupported_uri("sftp://example.com/file.txt");

        assert!(local_path_from_target(target).is_none());
    }

    /// `power-of-two-thresholds` D6: raising the recents tier must keep a full
    /// store loadable. 256 entries whose path and canonical path are each
    /// 4,096 bytes serialize to about 2 MiB, over the former 1 MiB read bound.
    #[test]
    fn a_full_store_of_worst_case_paths_loads_in_full() {
        const ENTRIES: usize = 256;
        let dir = TempDir::new().expect("recent tempdir");
        // A deep directory so each file's path is about 4,000 bytes (the
        // platform's PATH_MAX is 4,096 including the terminator).
        let mut deep = dir.path().to_path_buf();
        while deep.as_os_str().len() < 3_700 {
            deep.push("d".repeat(200));
        }
        fixture::create_dir_all(&deep);
        let entries = (0..ENTRIES)
            .map(|index| {
                let name = format!("{index:03}-{}", "f".repeat(200));
                let path = deep.join(name);
                fixture::write_text(&path, "recent");
                let canonical = PathBuf::from(format!("/{index:03}{}", "c".repeat(4_092)));
                RecentDocumentEntry::new(path, Some(canonical), UnixSecs::new(index as u64))
            })
            .collect::<Vec<_>>();
        assert!(
            entries
                .iter()
                .all(|entry| entry.path.as_os_str().len() > 3_900)
        );
        save(dir.path(), &entries).expect("save a full store");

        let loaded = load(dir.path());

        assert_eq!(loaded.entries.len(), ENTRIES, "{:?}", loaded.diagnostics);
    }

    /// Upgrading keeps every stored recent: a 200-entry store keeps all 200
    /// after one more open.
    #[test]
    fn upgrading_keeps_a_200_entry_store_after_one_more_open() {
        let dir = TempDir::new().expect("recent tempdir");
        let mut entries = (0..200)
            .map(|index| {
                let path = dir.path().join(format!("stored-{index}.txt"));
                fixture::write_text(&path, "recent");
                RecentDocumentEntry::new(
                    path,
                    None,
                    UnixSecs::new(u64::try_from(index).expect("index")),
                )
            })
            .collect::<Vec<_>>();
        let opened = dir.path().join("opened.txt");
        fixture::write_text(&opened, "recent");
        add_or_update(&mut entries, opened, None, UnixSecs::new(1_000));
        assert_eq!(entries.len(), 201);
    }

    #[test]
    fn bare_recent_documents_json_without_envelope_is_rejected_and_reset() {
        let dir = TempDir::new().expect("recent tempdir");
        let path = dir.path().join("kept.txt");
        fixture::write_text(&path, "content");
        let bare = serde_json::json!({
            "entries": [{
                "path": path,
                "canonical_path": null,
                "last_opened_secs": 123
            }]
        });
        fixture::write_text(
            &dir.path().join(RECENT_DOCUMENTS_FILE),
            &serde_json::to_string_pretty(&bare).expect("json"),
        );

        let loaded = load(dir.path());

        assert!(
            loaded.entries.is_empty(),
            "bare JSON without v1 envelope must not load"
        );
        assert!(loaded.pruned);
        assert!(!loaded.diagnostics.is_empty());
    }

    #[test]
    fn move_path_tree_rebases_closed_recent_entries_without_pruning_moved_source() {
        let dir = TempDir::new().expect("recent tempdir");
        let data_dir = dir.path().join("data");
        let ws = dir.path().join("ws");
        let old_dir = ws.join("old_dir");
        let new_dir = ws.join("new_dir");
        fixture::create_dir_all(&old_dir);
        let old_file = old_dir.join("notes.md");
        let new_file = new_dir.join("notes.md");
        let unrelated = ws.join("other.md");
        fixture::write_text(&old_file, "hello");
        fixture::write_text(&unrelated, "world");

        save(
            &data_dir,
            &[
                RecentDocumentEntry::new(
                    old_file.clone(),
                    Some(old_file.clone()),
                    UnixSecs::new(200),
                ),
                RecentDocumentEntry::new(
                    unrelated.clone(),
                    Some(unrelated.clone()),
                    UnixSecs::new(150),
                ),
            ],
        )
        .expect("save recents");

        // Simulate filesystem directory rename before running recent-documents migration.
        fs_write::rename_durable(&old_dir, &new_dir).expect("rename dir");
        assert!(!crate::filesystem::metadata::exists(&old_file));

        let moved = move_path_tree(&data_dir, &old_dir, &new_dir).expect("move recents");
        assert_eq!(moved, 1);

        let loaded = load(&data_dir);
        assert_eq!(loaded.entries.len(), 2);
        assert_eq!(loaded.entries[0].path, new_file);
        assert_eq!(loaded.entries[1].path, unrelated);
    }
}
