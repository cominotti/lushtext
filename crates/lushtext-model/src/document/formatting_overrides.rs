// SPDX-License-Identifier: GPL-3.0-or-later

//! Per-file formatting and save-policy overrides resolved from EditorConfig.
//!
//! Pure domain type with no GTK dependencies. `None` on each field means no
//! override, so the editor falls back to its loaded-document state or global
//! preferences depending on the setting.

use crate::document::encoding::{DocumentEncoding, SaveLineEnding};
use crate::values::TabWidth;

/// Domain override for per-file indent width (`EditorConfig` `indent_size`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum IndentWidthSetting {
    /// Inherit `tab-width` (mapped to GtkSourceView's `-1` only at the UI setter).
    InheritTabWidth,
    /// Explicit indent width in spaces (`1..=12`).
    Spaces(TabWidth),
}

/// Domain override for whether indentation inserts spaces or tab characters
/// (`EditorConfig` `indent_style`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum IndentStyleSetting {
    /// Indent with spaces (`indent_style = space`).
    Spaces,
    /// Indent with tab characters (`indent_style = tab`).
    Tabs,
}

impl IndentStyleSetting {
    /// Convert to GTKSourceView's `insert-spaces-instead-of-tabs` boolean.
    #[must_use]
    pub const fn uses_spaces(self) -> bool {
        matches!(self, Self::Spaces)
    }
}

/// Domain override for whether save strips trailing spaces and tabs before
/// line endings (`EditorConfig` `trim_trailing_whitespace`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TrailingWhitespacePolicy {
    /// Strip spaces and tabs before line endings on save.
    Trim,
    /// Keep trailing spaces and tabs untouched on save.
    Preserve,
}

/// Domain override for whether save ensures a trailing newline
/// (`EditorConfig` `insert_final_newline`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FinalNewlinePolicy {
    /// Ensure a non-empty document ends with a line ending on save.
    Ensure,
    /// Strip trailing line endings on save (`insert_final_newline = false`).
    Strip,
}

/// Per-file formatting overrides from EditorConfig.
///
/// Only covers settings that can vary per-file (formatting). Visual-only
/// settings (line numbers, current line highlight, color scheme, font)
/// are not overrideable and stay as direct GSettings bindings.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct FormattingOverrides {
    /// Override for GtkSourceView `tab-width` property (1..=12).
    pub tab_width: Option<TabWidth>,
    /// Override for GtkSourceView `insert-spaces-instead-of-tabs` property.
    pub insert_spaces: Option<IndentStyleSetting>,
    /// Override for GtkSourceView `indent-width` property.
    pub indent_width: Option<IndentWidthSetting>,
    /// Save-time line ending requested by EditorConfig `end_of_line`.
    pub line_ending: Option<SaveLineEnding>,
    /// Save-time encoding requested by EditorConfig `charset`.
    ///
    /// Unsupported EditorConfig charsets are ignored instead of approximated,
    /// so `latin1` does not silently become Windows-1252.
    pub save_encoding: Option<DocumentEncoding>,
    /// Whether save should strip spaces and tabs before line endings.
    pub trim_trailing_whitespace: Option<TrailingWhitespacePolicy>,
    /// Whether save should ensure a non-empty document ends with one newline.
    pub insert_final_newline: Option<FinalNewlinePolicy>,
}

impl FormattingOverrides {
    /// True when no overrides are active (all fields are `None`).
    #[must_use]
    pub fn is_empty(self) -> bool {
        self.tab_width.is_none()
            && self.insert_spaces.is_none()
            && self.indent_width.is_none()
            && self.line_ending.is_none()
            && self.save_encoding.is_none()
            && self.trim_trailing_whitespace.is_none()
            && self.insert_final_newline.is_none()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_is_empty() {
        assert!(FormattingOverrides::default().is_empty());
    }

    #[test]
    fn non_empty_when_any_field_set() {
        let o = FormattingOverrides {
            tab_width: Some(TabWidth::from_u8_clamped(2)),
            ..Default::default()
        };
        assert!(!o.is_empty());

        let o = FormattingOverrides {
            insert_spaces: Some(IndentStyleSetting::Tabs),
            ..Default::default()
        };
        assert!(!o.is_empty());

        let o = FormattingOverrides {
            indent_width: Some(IndentWidthSetting::Spaces(TabWidth::FOUR)),
            ..Default::default()
        };
        assert!(!o.is_empty());

        let o = FormattingOverrides {
            line_ending: Some(SaveLineEnding::Crlf),
            ..Default::default()
        };
        assert!(!o.is_empty());

        let o = FormattingOverrides {
            save_encoding: Some(DocumentEncoding::Utf8Bom),
            ..Default::default()
        };
        assert!(!o.is_empty());

        let o = FormattingOverrides {
            trim_trailing_whitespace: Some(TrailingWhitespacePolicy::Trim),
            ..Default::default()
        };
        assert!(!o.is_empty());

        let o = FormattingOverrides {
            insert_final_newline: Some(FinalNewlinePolicy::Ensure),
            ..Default::default()
        };
        assert!(!o.is_empty());
    }

    #[test]
    fn copy_semantics() {
        let a = FormattingOverrides {
            tab_width: Some(TabWidth::FOUR),
            insert_spaces: Some(IndentStyleSetting::Spaces),
            indent_width: Some(IndentWidthSetting::Spaces(TabWidth::from_u8_clamped(2))),
            line_ending: Some(SaveLineEnding::Lf),
            save_encoding: Some(DocumentEncoding::Utf8),
            trim_trailing_whitespace: Some(TrailingWhitespacePolicy::Trim),
            insert_final_newline: Some(FinalNewlinePolicy::Ensure),
        };
        let b = a;
        assert_eq!(a, b);
    }
}
