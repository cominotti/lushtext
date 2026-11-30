// SPDX-License-Identifier: GPL-3.0-or-later

//! Property tests for EditorConfig save-only formatting rewrites.
//!
//! Save-time whitespace and final-newline policy is pure string processing.
//! Keeping it in the property lane exercises mixed line endings and awkward
//! trailing whitespace without involving GTK buffers or filesystem writes.

use lushtext_model::document::encoding::{DocumentEncoding, SaveLineEnding};
use lushtext_model::document::formatting_overrides::{
    FinalNewlinePolicy, FormattingOverrides, IndentStyleSetting, IndentWidthSetting,
    TrailingWhitespacePolicy,
};
use lushtext_model::values::TabWidth;
use lushtext_services::editor_io::apply_save_formatting_overrides;
use proptest::prelude::*;

use crate::support;

proptest! {
    #![proptest_config(support::property_config())]

    #[test]
    fn editorconfig_save_formatting_is_idempotent(
        text in support::save_formatting_text(),
        overrides in formatting_overrides(),
    ) {
        let once = apply_save_formatting_overrides(&text, overrides);
        let twice = apply_save_formatting_overrides(&once, overrides);

        prop_assert_eq!(twice, once);
    }
}

/// Generate all EditorConfig override fields, including ones the save-formatting helper ignores.
fn formatting_overrides() -> impl Strategy<Value = FormattingOverrides> {
    (
        prop::option::of((1u8..=12).prop_map(TabWidth::from_u8_clamped)),
        prop::option::of(prop_oneof![
            Just(IndentStyleSetting::Spaces),
            Just(IndentStyleSetting::Tabs),
        ]),
        prop::option::of(indent_width()),
        prop::option::of(prop::sample::select(&SaveLineEnding::ALL)),
        prop::option::of(prop::sample::select(&DocumentEncoding::COMMON)),
        prop::option::of(prop_oneof![
            Just(TrailingWhitespacePolicy::Trim),
            Just(TrailingWhitespacePolicy::Preserve),
        ]),
        prop::option::of(prop_oneof![
            Just(FinalNewlinePolicy::Ensure),
            Just(FinalNewlinePolicy::Strip),
        ]),
    )
        .prop_map(
            |(
                tab_width,
                insert_spaces,
                indent_width,
                line_ending,
                save_encoding,
                trim_trailing_whitespace,
                insert_final_newline,
            )| FormattingOverrides {
                tab_width,
                insert_spaces,
                indent_width,
                line_ending,
                save_encoding,
                trim_trailing_whitespace,
                insert_final_newline,
            },
        )
}

/// Generate the domain indent-width override used by EditorConfig.
fn indent_width() -> impl Strategy<Value = IndentWidthSetting> {
    prop_oneof![
        Just(IndentWidthSetting::InheritTabWidth),
        (1u8..=12).prop_map(|w| IndentWidthSetting::Spaces(TabWidth::from_u8_clamped(w))),
    ]
}
