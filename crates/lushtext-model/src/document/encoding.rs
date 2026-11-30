// SPDX-License-Identifier: GPL-3.0-or-later

//! Domain types for document encoding, line endings, and file-health state.
//!
//! These values stay in `model/` because both background I/O services and GTK
//! adapters need the same vocabulary when they talk about how a document was
//! decoded, how it should be saved, and which encoding-adjacent warnings are
//! active for the current tab.

use encoding_rs::{Encoding, SHIFT_JIS, UTF_8, UTF_16BE, UTF_16LE, WINDOWS_1252};
use std::fmt;

/// Concrete text encodings that LushText can expose in its document workflow.
///
/// The set is intentionally small for the first release: it covers the common
/// reopen/save cases in developer workflows without turning the status-bar UI
/// into an exhaustive legacy-charset picker.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum DocumentEncoding {
    /// UTF-8 without a byte-order mark.
    Utf8,
    /// UTF-8 with a leading byte-order mark on save.
    Utf8Bom,
    /// Windows-1252, the common fallback for "ANSI" text on Windows.
    Windows1252,
    /// Shift_JIS for common Japanese text workflows.
    ShiftJis,
    /// UTF-16 little-endian with a byte-order mark.
    Utf16Le,
    /// UTF-16 big-endian with a byte-order mark.
    Utf16Be,
}

impl DocumentEncoding {
    /// Compact stable identifier used by GTK actions and persisted settings.
    #[must_use]
    pub fn id(self) -> &'static str {
        match self {
            Self::Utf8 => "utf-8",
            Self::Utf8Bom => "utf-8-bom",
            Self::Windows1252 => "windows-1252",
            Self::ShiftJis => "shift-jis",
            Self::Utf16Le => "utf-16le",
            Self::Utf16Be => "utf-16be",
        }
    }

    /// User-facing short label shown in status-bar controls and dialogs.
    #[must_use]
    pub fn label(self) -> &'static str {
        match self {
            Self::Utf8 => "UTF-8",
            Self::Utf8Bom => "UTF-8 BOM",
            Self::Windows1252 => "Windows-1252",
            Self::ShiftJis => "Shift_JIS",
            Self::Utf16Le => "UTF-16 LE",
            Self::Utf16Be => "UTF-16 BE",
        }
    }

    /// Return the `encoding_rs` decoder/encoder for this document encoding.
    ///
    /// UTF-8 with and without BOM share the same codec; BOM handling remains an
    /// explicit policy on top of the byte conversion.
    #[must_use]
    pub fn codec(self) -> &'static Encoding {
        match self {
            Self::Utf8 | Self::Utf8Bom => UTF_8,
            Self::Windows1252 => WINDOWS_1252,
            Self::ShiftJis => SHIFT_JIS,
            Self::Utf16Le => UTF_16LE,
            Self::Utf16Be => UTF_16BE,
        }
    }

    /// Whether saving in this encoding writes a byte-order mark prefix.
    #[must_use]
    pub fn writes_bom(self) -> bool {
        matches!(self, Self::Utf8Bom | Self::Utf16Le | Self::Utf16Be)
    }

    /// Parse a stable identifier back into a document encoding.
    #[must_use]
    pub fn from_id(id: &str) -> Option<Self> {
        match id {
            "utf-8" => Some(Self::Utf8),
            "utf-8-bom" => Some(Self::Utf8Bom),
            "windows-1252" => Some(Self::Windows1252),
            "shift-jis" => Some(Self::ShiftJis),
            "utf-16le" => Some(Self::Utf16Le),
            "utf-16be" => Some(Self::Utf16Be),
            _ => None,
        }
    }

    /// Shortlist used by the first status-bar encoding picker.
    pub const COMMON: [Self; 6] = [
        Self::Utf8,
        Self::Utf8Bom,
        Self::Windows1252,
        Self::ShiftJis,
        Self::Utf16Le,
        Self::Utf16Be,
    ];
}

impl fmt::Display for DocumentEncoding {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.label())
    }
}

/// How certain the load pipeline is about the chosen decoding.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DecodeConfidence {
    /// The bytes clearly identified one decoding, for example via BOM or
    /// successful UTF-8 validation.
    Exact,
    /// The bytes matched a heuristic such as UTF-16-without-BOM detection.
    Heuristic,
    /// The bytes required a lossy or weak fallback guess.
    Low,
}

impl DecodeConfidence {
    /// User-facing label for health details.
    #[must_use]
    pub fn label(self) -> &'static str {
        match self {
            Self::Exact => "Exact",
            Self::Heuristic => "Heuristic",
            Self::Low => "Low",
        }
    }

    /// Whether the confidence is low enough to surface a warning-level finding.
    #[must_use]
    pub fn needs_warning(self) -> bool {
        matches!(self, Self::Heuristic | Self::Low)
    }
}

/// Whether saving a document may silently replace characters unrepresentable in
/// the target [`DocumentEncoding`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum LossyEncodingPolicy {
    /// Reject lossy conversion without blocking only when explicitly overridden.
    #[default]
    Reject,
    /// Allow encoding replacement characters without blocking the save.
    Allow,
}

impl LossyEncodingPolicy {
    /// Whether this policy permits lossy transcoding without rejection.
    #[must_use]
    pub const fn allows_lossy(self) -> bool {
        matches!(self, Self::Allow)
    }
}

/// Line-ending styles that can be selected for save and written to disk.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SaveLineEnding {
    /// Unix-style line feed.
    Lf,
    /// Windows-style carriage-return + line-feed.
    Crlf,
    /// Legacy carriage-return-only line endings.
    Cr,
}

impl SaveLineEnding {
    /// All save-capable line-ending styles shown in the picker.
    pub const ALL: [Self; 3] = [Self::Lf, Self::Crlf, Self::Cr];

    /// Stable identifier used by settings and GTK callbacks.
    #[must_use]
    pub const fn id(self) -> &'static str {
        match self {
            Self::Lf => "lf",
            Self::Crlf => "crlf",
            Self::Cr => "cr",
        }
    }

    /// Compact user-facing label for status-bar controls.
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Lf => "LF",
            Self::Crlf => "CRLF",
            Self::Cr => "CR",
        }
    }

    /// The textual separator written to disk.
    #[must_use]
    pub const fn separator(self) -> &'static str {
        match self {
            Self::Lf => "\n",
            Self::Crlf => "\r\n",
            Self::Cr => "\r",
        }
    }

    /// Parse a stable identifier back into a save line-ending variant.
    #[must_use]
    pub fn from_id(id: &str) -> Option<Self> {
        match id {
            "lf" => Some(Self::Lf),
            "crlf" => Some(Self::Crlf),
            "cr" => Some(Self::Cr),
            _ => None,
        }
    }
}

/// Line-ending classification detected when loading a document.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DetectedLineEnding {
    /// Every line break in the loaded document shares one consistent style.
    Uniform(SaveLineEnding),
    /// Multiple line-ending styles were present in the loaded document.
    Mixed,
}

impl DetectedLineEnding {
    /// All line-ending classifications.
    pub const ALL: [Self; 4] = [
        Self::Uniform(SaveLineEnding::Lf),
        Self::Uniform(SaveLineEnding::Crlf),
        Self::Uniform(SaveLineEnding::Cr),
        Self::Mixed,
    ];

    /// Stable identifier used by settings and GTK callbacks.
    #[must_use]
    pub const fn id(self) -> &'static str {
        match self {
            Self::Uniform(style) => style.id(),
            Self::Mixed => "mixed",
        }
    }

    /// Compact user-facing label for status-bar and dialog surfaces.
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Uniform(style) => style.label(),
            Self::Mixed => "Mixed",
        }
    }

    /// Parse a stable identifier back into a detected line-ending state.
    #[must_use]
    pub fn from_id(id: &str) -> Option<Self> {
        match id {
            "mixed" => Some(Self::Mixed),
            _ => SaveLineEnding::from_id(id).map(Self::Uniform),
        }
    }

    /// Whether multiple line-ending styles were observed on load.
    #[must_use]
    pub const fn is_mixed(self) -> bool {
        matches!(self, Self::Mixed)
    }
}

/// Per-tab invisible-character rendering mode.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum InvisibleCharactersMode {
    /// Draw no extra whitespace or anomaly hints.
    #[default]
    Off,
    /// Draw ordinary spaces and tabs using GtkSourceView's native space drawer.
    WhitespaceOnly,
    /// Draw whitespace plus the extra encoding-adjacent markers supported by
    /// the current document workflow.
    All,
}

impl InvisibleCharactersMode {
    /// Stable identifier for settings and action state.
    #[must_use]
    pub fn id(self) -> &'static str {
        match self {
            Self::Off => "off",
            Self::WhitespaceOnly => "whitespace-only",
            Self::All => "all",
        }
    }

    /// User-facing label shown in status messages and controls.
    #[must_use]
    pub fn label(self) -> &'static str {
        match self {
            Self::Off => "Off",
            Self::WhitespaceOnly => "Whitespace Only",
            Self::All => "All",
        }
    }

    /// Cycle order used by the keyboard shortcut.
    #[must_use]
    pub fn next(self) -> Self {
        match self {
            Self::Off => Self::WhitespaceOnly,
            Self::WhitespaceOnly => Self::All,
            Self::All => Self::Off,
        }
    }

    /// Parse a stable identifier back into an invisible-character mode.
    #[must_use]
    pub fn from_id(id: &str) -> Option<Self> {
        match id {
            "off" => Some(Self::Off),
            "whitespace-only" => Some(Self::WhitespaceOnly),
            "all" => Some(Self::All),
            _ => None,
        }
    }
}

/// Severity level for one file-health finding.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FileHealthSeverity {
    /// Informational finding that is useful context but not urgent.
    Info,
    /// Warning-level finding that may require user attention or a fix action.
    Warning,
}

/// Machine-readable categories for file-health findings.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum FileHealthFindingKind {
    /// The document carried a UTF-8 BOM.
    Utf8Bom,
    /// The document contained more than one line-ending style.
    MixedLineEndings,
    /// The document opened through a heuristic or low-confidence decoder.
    LowConfidenceDecode,
    /// Raw bytes suggest the file may not be plain text.
    BinaryLikeContent,
    /// The content contains non-breaking spaces.
    NonBreakingSpace,
    /// The content contains zero-width characters.
    ZeroWidthCharacter,
}

/// One surfaced encoding-adjacent health finding for the active document.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileHealthFinding {
    /// Stable category used by workflow code to look up follow-up actions.
    pub kind: FileHealthFindingKind,
    /// Severity used by the status-bar summary and popover ordering.
    pub severity: FileHealthSeverity,
    /// Short headline for the file-health surface.
    pub title: String,
    /// Longer explanation shown in details surfaces or warning bars.
    pub body: String,
}

/// Per-document encoding and line-ending facts that both the services and the
/// GTK adapter need to agree on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DocumentEncodingState {
    /// Encoding used to decode the bytes currently shown in the buffer.
    pub opened_encoding: DocumentEncoding,
    /// Encoding to use for the next save.
    pub save_encoding: DocumentEncoding,
    /// Line-ending style observed during the last load.
    pub detected_line_ending: DetectedLineEnding,
    /// Line-ending style the next save should write.
    pub save_line_ending: SaveLineEnding,
    /// How certain the load pipeline was about the chosen decoding.
    pub decode_confidence: DecodeConfidence,
}

impl Default for DocumentEncodingState {
    fn default() -> Self {
        Self {
            opened_encoding: DocumentEncoding::Utf8,
            save_encoding: DocumentEncoding::Utf8,
            detected_line_ending: DetectedLineEnding::Uniform(SaveLineEnding::Lf),
            save_line_ending: SaveLineEnding::Lf,
            decode_confidence: DecodeConfidence::Exact,
        }
    }
}

impl DocumentEncodingState {
    /// Summary string for the properties panel when save and open encodings diverge.
    #[must_use]
    pub fn summary(self) -> String {
        if self.opened_encoding == self.save_encoding {
            self.opened_encoding.label().to_string()
        } else {
            format!(
                "{} (save as {})",
                self.opened_encoding.label(),
                self.save_encoding.label()
            )
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn document_encoding_round_trips_ids() {
        for encoding in DocumentEncoding::COMMON {
            assert_eq!(DocumentEncoding::from_id(encoding.id()), Some(encoding));
        }
        assert_eq!(DocumentEncoding::from_id("unknown"), None);
    }

    #[test]
    fn document_encoding_labels_codecs_and_bom_policy_are_stable() {
        let expected = [
            (DocumentEncoding::Utf8, "utf-8", "UTF-8", false),
            (DocumentEncoding::Utf8Bom, "utf-8-bom", "UTF-8 BOM", true),
            (
                DocumentEncoding::Windows1252,
                "windows-1252",
                "Windows-1252",
                false,
            ),
            (DocumentEncoding::ShiftJis, "shift-jis", "Shift_JIS", false),
            (DocumentEncoding::Utf16Le, "utf-16le", "UTF-16 LE", true),
            (DocumentEncoding::Utf16Be, "utf-16be", "UTF-16 BE", true),
        ];

        for (encoding, id, label, writes_bom) in expected {
            assert_eq!(encoding.id(), id);
            assert_eq!(encoding.label(), label);
            assert_eq!(encoding.to_string(), label);
            assert_eq!(encoding.writes_bom(), writes_bom);
            assert_eq!(
                encoding.codec(),
                DocumentEncoding::from_id(id)
                    .expect("test table IDs should stay in the encoding registry")
                    .codec()
            );
        }
    }

    #[test]
    fn decode_confidence_labels_and_warning_policy_are_stable() {
        let expected = [
            (DecodeConfidence::Exact, "Exact", false),
            (DecodeConfidence::Heuristic, "Heuristic", true),
            (DecodeConfidence::Low, "Low", true),
        ];

        for (confidence, label, needs_warning) in expected {
            assert_eq!(confidence.label(), label);
            assert_eq!(confidence.needs_warning(), needs_warning);
        }
    }

    #[test]
    fn line_endings_round_trip_ids_and_save_separators() {
        let expected_save = [
            (SaveLineEnding::Lf, "lf", "LF", "\n"),
            (SaveLineEnding::Crlf, "crlf", "CRLF", "\r\n"),
            (SaveLineEnding::Cr, "cr", "CR", "\r"),
        ];

        for (save_ending, id, label, separator) in expected_save {
            assert_eq!(save_ending.id(), id);
            assert_eq!(save_ending.label(), label);
            assert_eq!(save_ending.separator(), separator);
            assert_eq!(SaveLineEnding::from_id(id), Some(save_ending));
        }

        assert_eq!(SaveLineEnding::from_id("mixed"), None);
        assert_eq!(SaveLineEnding::from_id("unknown"), None);

        let expected_detected = [
            (DetectedLineEnding::Uniform(SaveLineEnding::Lf), "lf", "LF"),
            (
                DetectedLineEnding::Uniform(SaveLineEnding::Crlf),
                "crlf",
                "CRLF",
            ),
            (DetectedLineEnding::Uniform(SaveLineEnding::Cr), "cr", "CR"),
            (DetectedLineEnding::Mixed, "mixed", "Mixed"),
        ];

        for (detected, id, label) in expected_detected {
            assert_eq!(detected.id(), id);
            assert_eq!(detected.label(), label);
            assert_eq!(DetectedLineEnding::from_id(id), Some(detected));
        }

        assert_eq!(DetectedLineEnding::from_id("unknown"), None);
    }

    #[test]
    fn invisible_mode_ids_labels_and_parsing_are_stable() {
        let expected = [
            (InvisibleCharactersMode::Off, "off", "Off"),
            (
                InvisibleCharactersMode::WhitespaceOnly,
                "whitespace-only",
                "Whitespace Only",
            ),
            (InvisibleCharactersMode::All, "all", "All"),
        ];

        for (mode, id, label) in expected {
            assert_eq!(mode.id(), id);
            assert_eq!(mode.label(), label);
            assert_eq!(InvisibleCharactersMode::from_id(id), Some(mode));
        }

        assert_eq!(InvisibleCharactersMode::from_id("unknown"), None);
    }

    #[test]
    fn invisible_mode_cycles_in_order() {
        assert_eq!(
            InvisibleCharactersMode::Off.next(),
            InvisibleCharactersMode::WhitespaceOnly
        );
        assert_eq!(
            InvisibleCharactersMode::WhitespaceOnly.next(),
            InvisibleCharactersMode::All
        );
        assert_eq!(
            InvisibleCharactersMode::All.next(),
            InvisibleCharactersMode::Off
        );
    }

    #[test]
    fn encoding_summary_mentions_save_policy_when_needed() {
        let state = DocumentEncodingState {
            opened_encoding: DocumentEncoding::Utf8,
            save_encoding: DocumentEncoding::Windows1252,
            ..Default::default()
        };
        assert_eq!(state.summary(), "UTF-8 (save as Windows-1252)");
    }
}
