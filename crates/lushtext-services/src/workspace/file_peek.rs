// SPDX-License-Identifier: GPL-3.0-or-later

//! Bounded, read-only file snapshots for sidebar file peek.
//!
//! This service owns the filesystem-facing part of file peek: metadata reads,
//! size-policy alignment, bounded text sampling, UTF-8 checks, and explicit
//! fallback classification. It stays GTK-free so the sidebar adapter can render
//! the result without accidentally creating editor, draft, or monitor state.

use lushtext_model::document::protected_fold::HEAD_CAP;
use std::path::{Path, PathBuf};

use crate::filesystem::{metadata, read};

use lushtext_model::document::document_scale::DocumentScale;
use lushtext_model::values::{Bytes, UnixSecs};

/// Maximum bytes read for one preview sample.
///
/// 16 KB is enough to identify most text files while keeping rapid Up/Down
/// navigation well below the cost of loading a full editor tab.
///
/// Kind: presentation cap; a power of two, never rounded down (`power-of-two-thresholds` D12).
pub const PEEK_SAMPLE_BYTE_LIMIT: usize = 16 * 1024;

/// Maximum number of rendered lines in one preview sample.
///
/// Capping line count keeps minified files or giant single-prefix headers from
/// turning the popover into a long scroll target.
pub const PEEK_SAMPLE_LINE_LIMIT: usize = 60;

/// Monotonic request token used to drop stale async peek completions.
///
/// The sidebar stores the latest token in its widget state. Any completion that
/// arrives with an older token is ignored, which keeps fast selection changes
/// from reviving an outdated preview.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct PeekRequestToken(u32);

impl PeekRequestToken {
    /// Return the zero token used before the first request is started.
    #[must_use]
    pub const fn initial() -> Self {
        Self(0)
    }

    /// Advance to the next request token, wrapping on overflow.
    #[must_use]
    pub const fn next(self) -> Self {
        Self(self.0.wrapping_add(1))
    }

    /// Whether `self` still matches the currently active request token.
    #[must_use]
    pub const fn matches(self, active: Self) -> bool {
        self.0 == active.0
    }
}

/// UI-facing classification for one resolved preview snapshot.
///
/// The sidebar renders one of these states directly instead of inferring
/// behavior from raw I/O errors or byte-level heuristics.
/// Rendered body state carried by [`PeekSnapshot`].
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum PeekBody {
    /// A request was started but the bounded filesystem read has not finished yet.
    Loading,
    /// A bounded UTF-8 text sample is available for rendering.
    Text {
        /// Read-only UTF-8 sample text.
        sample_text: String,
        /// Number of lines rendered in `sample_text`.
        sample_line_count: usize,
        /// Whether the service intentionally clipped the sample.
        truncated: bool,
    },
    /// The bytes are not suitable for inline text preview.
    BinaryOrUnsupported,
    /// Metadata or file reads failed, usually because the path is gone or unreadable.
    Unreadable,
    /// The existing large-file policy would refuse normal open, so peek refuses too.
    TooLargeToOpen,
}

impl PeekBody {
    /// Coarse state kind without payload text, for diagnostics and assertions.
    #[must_use]
    pub const fn preview_state(&self) -> PeekPreviewState {
        match self {
            Self::Loading => PeekPreviewState::Loading,
            Self::Text { .. } => PeekPreviewState::Text,
            Self::BinaryOrUnsupported => PeekPreviewState::BinaryOrUnsupported,
            Self::Unreadable => PeekPreviewState::Unreadable,
            Self::TooLargeToOpen => PeekPreviewState::TooLargeToOpen,
        }
    }
}

/// Resolved state of one file peek request.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PeekPreviewState {
    /// A request was started but the bounded filesystem read has not finished yet.
    Loading,
    /// A bounded UTF-8 text sample is available for rendering.
    Text,
    /// The bytes are not suitable for inline text preview.
    BinaryOrUnsupported,
    /// Metadata or file reads failed, usually because the path is gone or unreadable.
    Unreadable,
    /// The existing large-file policy would refuse normal open, so peek refuses too.
    TooLargeToOpen,
}

/// Resolved snapshot payload rendered by the sidebar peek card.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PeekSnapshot {
    /// Absolute path of the preview target on disk.
    pub absolute_path: PathBuf,
    /// Basename shown as the title of the preview card.
    pub display_name: String,
    /// Absolute path shown under the title.
    pub display_path: String,
    /// File size read from metadata.
    pub byte_size: u64,
    /// Last modification time from the same metadata stat, if available.
    pub modified_at_secs: Option<UnixSecs>,
    /// Typed body variant holding text-only payload fields when applicable.
    pub body: PeekBody,
    /// Whether the existing normal open workflow should still be offered.
    pub open_allowed: bool,
}

impl PeekSnapshot {
    /// Build the immediate loading-state payload rendered before I/O completes.
    #[must_use]
    pub fn loading(path: &Path, display_path: impl Into<String>) -> Self {
        Self {
            absolute_path: path.to_path_buf(),
            display_name: display_name_for_path(path),
            display_path: display_path.into(),
            byte_size: 0,
            modified_at_secs: None,
            body: PeekBody::Loading,
            open_allowed: false,
        }
    }

    /// Resolved coarse preview state for callers checking state identity.
    #[must_use]
    pub const fn preview_state(&self) -> PeekPreviewState {
        self.body.preview_state()
    }
}

/// Load one bounded preview snapshot from disk.
///
/// This function performs blocking I/O and must run on a background thread via
/// `spawn_blocking_then`. It never mutates app state; every unsupported or
/// failing case becomes an explicit fallback snapshot.
#[must_use]
pub fn load_snapshot(path: &Path, display_path: impl Into<String>) -> PeekSnapshot {
    let display_path = display_path.into();
    let display_name = display_name_for_path(path);

    let Ok(facts) = metadata::file_facts(path) else {
        return unresolved_snapshot(
            path,
            display_name,
            display_path,
            PeekPreviewState::Unreadable,
            0,
            None,
            false,
        );
    };

    let byte_size = facts.byte_size;
    let modified_at_secs = facts.modified_at().map(|ts| ts.secs);
    // Peek knows the file only by its byte size.
    if !DocumentScale::for_total_bytes(Bytes::from_bytes(byte_size)).open_allowed {
        return unresolved_snapshot(
            path,
            display_name,
            display_path,
            PeekPreviewState::TooLargeToOpen,
            byte_size,
            modified_at_secs,
            false,
        );
    }

    let Ok(sample) = read_bounded_bytes(path, PEEK_SAMPLE_BYTE_LIMIT) else {
        return unresolved_snapshot(
            path,
            display_name,
            display_path,
            PeekPreviewState::Unreadable,
            byte_size,
            modified_at_secs,
            false,
        );
    };

    if sample.bytes.contains(&0) {
        return unresolved_snapshot(
            path,
            display_name,
            display_path,
            PeekPreviewState::BinaryOrUnsupported,
            byte_size,
            modified_at_secs,
            false,
        );
    }

    let Ok(text) = simdutf8::basic::from_utf8(&sample.bytes) else {
        return unresolved_snapshot(
            path,
            display_name,
            display_path,
            PeekPreviewState::BinaryOrUnsupported,
            byte_size,
            modified_at_secs,
            false,
        );
    };

    let (sample_text, sample_line_count, truncated) =
        truncate_preview_text(text, sample.truncated_by_bytes);

    PeekSnapshot {
        absolute_path: path.to_path_buf(),
        display_name,
        display_path,
        byte_size,
        modified_at_secs,
        body: PeekBody::Text {
            sample_text,
            sample_line_count,
            truncated,
        },
        open_allowed: true,
    }
}

/// Read at most `byte_limit + 1` bytes so the caller can tell whether the
/// preview was clipped by the byte budget.
fn read_bounded_bytes(path: &Path, byte_limit: usize) -> std::io::Result<BoundedBytes> {
    let mut bytes = read::prefix_bytes(path, byte_limit.saturating_add(1))?;
    let truncated_by_bytes = bytes.len() > byte_limit;
    if truncated_by_bytes {
        bytes.truncate(byte_limit);
    }
    Ok(BoundedBytes {
        bytes,
        truncated_by_bytes,
    })
}

/// Clip preview text by line count while preserving whether the byte cap
/// already forced truncation.
fn truncate_preview_text(text: &str, truncated_by_bytes: bool) -> (String, usize, bool) {
    // A line is cut at the Protected View head cap: the sample is laid out
    // like a protected document's visible head, never longer
    // (`protected-view-inspector-and-surfaces` task 3.2).
    let line_cap = usize::try_from(HEAD_CAP.as_chars()).unwrap_or(usize::MAX);
    let mut rendered = Vec::new();
    let mut truncated_by_line_length = false;
    let mut lines = text.lines();
    for _ in 0..PEEK_SAMPLE_LINE_LIMIT {
        let Some(line) = lines.next() else {
            break;
        };
        let line = match line.char_indices().nth(line_cap) {
            Some((cut, _)) => {
                truncated_by_line_length = true;
                &line[..cut]
            }
            None => line,
        };
        rendered.push(line);
    }

    let sample_line_count = rendered.len();
    let truncated_by_lines = lines.next().is_some();
    let mut sample_text = rendered.join("\n");

    if text.ends_with('\n')
        && !sample_text.is_empty()
        && !sample_text.ends_with('\n')
        && !truncated_by_lines
        && !truncated_by_bytes
        && !truncated_by_line_length
    {
        sample_text.push('\n');
    }

    (
        sample_text,
        sample_line_count,
        truncated_by_bytes || truncated_by_lines || truncated_by_line_length,
    )
}

/// Build a non-text or error snapshot while preserving file metadata.
fn unresolved_snapshot(
    path: &Path,
    display_name: String,
    display_path: String,
    preview_state: PeekPreviewState,
    byte_size: u64,
    modified_at_secs: Option<UnixSecs>,
    open_allowed: bool,
) -> PeekSnapshot {
    let body = match preview_state {
        PeekPreviewState::Loading | PeekPreviewState::Text => PeekBody::Loading,
        PeekPreviewState::BinaryOrUnsupported => PeekBody::BinaryOrUnsupported,
        PeekPreviewState::Unreadable => PeekBody::Unreadable,
        PeekPreviewState::TooLargeToOpen => PeekBody::TooLargeToOpen,
    };
    PeekSnapshot {
        absolute_path: path.to_path_buf(),
        display_name,
        display_path,
        byte_size,
        modified_at_secs,
        body,
        open_allowed,
    }
}

/// Lightweight bounded-read result used only inside this module.
struct BoundedBytes {
    bytes: Vec<u8>,
    truncated_by_bytes: bool,
}

/// Return the file-system display name used in peek headers.
fn display_name_for_path(path: &Path) -> String {
    path.file_name().map_or_else(
        || path.display().to_string(),
        |name| name.to_string_lossy().into_owned(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::filesystem::fixture;

    #[test]
    fn request_token_advances_and_matches() {
        let initial = PeekRequestToken::initial();
        let next = initial.next();
        let later = next.next();

        assert!(initial.matches(PeekRequestToken::initial()));
        assert!(next.matches(next));
        assert!(!next.matches(initial));
        assert!(!next.matches(later));
    }

    #[test]
    fn sample_byte_limit_matches_expected_budget() {
        assert_eq!(PEEK_SAMPLE_BYTE_LIMIT, 16 * 1024);
    }

    #[test]
    fn load_snapshot_returns_text_preview_for_utf8_file() {
        let file = tempfile::NamedTempFile::new().expect("expected operation to succeed");
        fixture::write_text(file.path(), "alpha\nbeta\n");

        let display_path = file.path().display().to_string();
        let snapshot = load_snapshot(file.path(), display_path.clone());

        assert_eq!(snapshot.preview_state(), PeekPreviewState::Text);
        assert_eq!(
            snapshot.display_name,
            file.path()
                .file_name()
                .expect("expected operation to succeed")
                .to_string_lossy()
                .into_owned()
        );
        assert_eq!(snapshot.display_path, display_path);
        assert_eq!(
            snapshot.body,
            PeekBody::Text {
                sample_text: "alpha\nbeta\n".to_string(),
                sample_line_count: 2,
                truncated: false,
            }
        );
        assert!(snapshot.open_allowed);
    }

    #[test]
    fn load_snapshot_marks_byte_truncation() {
        let file = tempfile::NamedTempFile::new().expect("expected operation to succeed");
        let mut content = String::new();
        while content.len() <= PEEK_SAMPLE_BYTE_LIMIT.saturating_add(20) {
            content.push_str("abcdefghijklmnopqrstuvwxyz\n");
        }
        fixture::write_text(file.path(), &content);

        let snapshot = load_snapshot(file.path(), "long.txt");

        let PeekBody::Text {
            sample_text,
            truncated,
            ..
        } = &snapshot.body
        else {
            panic!("expected PeekBody::Text");
        };
        assert!(*truncated);
        assert!(sample_text.len() <= PEEK_SAMPLE_BYTE_LIMIT);
    }

    #[test]
    fn bounded_read_marks_only_content_beyond_the_limit_as_truncated() {
        let exact = tempfile::NamedTempFile::new().expect("expected operation to succeed");
        fixture::write_bytes(exact.path(), b"abcd");
        let exact_sample = read_bounded_bytes(exact.path(), 4).expect("read exact sample");

        assert_eq!(exact_sample.bytes, b"abcd");
        assert!(!exact_sample.truncated_by_bytes);

        let over = tempfile::NamedTempFile::new().expect("expected operation to succeed");
        fixture::write_bytes(over.path(), b"abcde");
        let over_sample = read_bounded_bytes(over.path(), 4).expect("read over-limit sample");

        assert_eq!(over_sample.bytes, b"abcd");
        assert!(over_sample.truncated_by_bytes);
    }

    #[test]
    fn load_snapshot_marks_line_truncation() {
        let file = tempfile::NamedTempFile::new().expect("expected operation to succeed");
        let mut content = String::new();
        for line in 0..(PEEK_SAMPLE_LINE_LIMIT + 5) {
            content.push_str(&format!("line-{line}\n"));
        }
        fixture::write_text(file.path(), &content);

        let snapshot = load_snapshot(file.path(), "lines.txt");

        let PeekBody::Text {
            sample_text,
            sample_line_count,
            truncated,
        } = &snapshot.body
        else {
            panic!("expected PeekBody::Text");
        };
        assert!(*truncated);
        assert_eq!(*sample_line_count, PEEK_SAMPLE_LINE_LIMIT);
        assert_eq!(sample_text.lines().count(), PEEK_SAMPLE_LINE_LIMIT);
    }

    #[test]
    fn truncate_preview_text_preserves_newline_only_for_complete_nonempty_samples() {
        let (plain, plain_lines, plain_truncated) = truncate_preview_text("alpha", false);
        assert_eq!(plain, "alpha");
        assert_eq!(plain_lines, 1);
        assert!(!plain_truncated);

        let (newline_only, newline_only_lines, newline_only_truncated) =
            truncate_preview_text("\n", false);
        assert_eq!(newline_only, "");
        assert_eq!(newline_only_lines, 1);
        assert!(!newline_only_truncated);

        let (byte_truncated, _, byte_was_truncated) = truncate_preview_text("alpha\n", true);
        assert_eq!(byte_truncated, "alpha");
        assert!(byte_was_truncated);

        let mut line_limited_source = String::new();
        for _ in 0..=PEEK_SAMPLE_LINE_LIMIT {
            line_limited_source.push_str("line\n");
        }
        let (line_truncated, line_count, line_was_truncated) =
            truncate_preview_text(&line_limited_source, false);
        assert_eq!(line_count, PEEK_SAMPLE_LINE_LIMIT);
        assert!(!line_truncated.ends_with('\n'));
        assert!(line_was_truncated);

        let (complete, complete_lines, complete_truncated) =
            truncate_preview_text("alpha\n", false);
        assert_eq!(complete, "alpha\n");
        assert_eq!(complete_lines, 1);
        assert!(!complete_truncated);
    }

    #[test]
    fn no_sample_line_shows_more_than_the_protected_head_cap() {
        // `protected-view-inspector-and-surfaces` task 3.2: the peek sample of
        // a giant-line file is laid out like a protected head, so its longest
        // line is cut at `HEAD_CAP` characters (multibyte included).
        let giant = "é".repeat(
            usize::try_from(lushtext_model::document::protected_fold::HEAD_CAP.as_chars())
                .expect("fits")
                + 500,
        );
        let source = format!("short\n{giant}\nshort\n");
        let (sample, lines, truncated) = truncate_preview_text(&source, false);
        let longest = sample
            .lines()
            .map(|line| line.chars().count())
            .max()
            .expect("lines");
        assert!(
            u64::try_from(longest).expect("fits")
                <= lushtext_model::document::protected_fold::HEAD_CAP.as_chars(),
            "longest sample line {longest}"
        );
        assert_eq!(lines, 3);
        assert!(truncated, "a cut line marks the sample truncated");
    }

    #[test]
    fn load_snapshot_rejects_invalid_utf8_as_unsupported() {
        let file = tempfile::NamedTempFile::new().expect("expected operation to succeed");
        fixture::write_bytes(file.path(), [0xff, 0xfe, 0xfd]);

        let snapshot = load_snapshot(file.path(), "binary.bin");

        assert_eq!(snapshot.body, PeekBody::BinaryOrUnsupported);
        assert!(!snapshot.open_allowed);
    }

    #[test]
    fn load_snapshot_rejects_nul_bytes_as_unsupported() {
        let file = tempfile::NamedTempFile::new().expect("expected operation to succeed");
        fixture::write_bytes(file.path(), b"abc\0def");

        let snapshot = load_snapshot(file.path(), "nul.bin");

        assert_eq!(snapshot.body, PeekBody::BinaryOrUnsupported);
        assert!(!snapshot.open_allowed);
    }

    #[test]
    fn load_snapshot_reports_unreadable_when_missing() {
        let dir = tempfile::tempdir().expect("expected operation to succeed");
        let path = dir.path().join("missing.txt");

        let snapshot = load_snapshot(&path, "missing.txt");

        assert_eq!(snapshot.body, PeekBody::Unreadable);
        assert!(!snapshot.open_allowed);
    }

    #[test]
    fn load_snapshot_reports_too_large_without_reading_contents() {
        let file = tempfile::NamedTempFile::new().expect("expected operation to succeed");
        fixture::create_sparse_file(
            file.path(),
            lushtext_model::document::document_scale::REFUSE_TO_OPEN + 1,
        );

        let snapshot = load_snapshot(file.path(), "huge.txt");

        assert_eq!(snapshot.body, PeekBody::TooLargeToOpen);
        assert!(!snapshot.open_allowed);
        assert_eq!(
            snapshot.byte_size,
            lushtext_model::document::document_scale::REFUSE_TO_OPEN + 1
        );
    }
}
