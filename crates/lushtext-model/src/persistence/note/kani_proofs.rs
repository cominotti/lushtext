// SPDX-License-Identifier: GPL-3.0-or-later

//! Kani proofs over [`super::NoteEditorPresentation::discard_decision`].
//!
//! Domain: bounded representative loaded notes (`None`, `Some("")`, `Some("  ")`,
//! `Some(" a ")`, `Some("ab")`) paired with bounded representative editor
//! buffer strings (`""`, `" "`, `"\n\t"`, `"a"`, `" a\n"`, `"ab"`, `"b"`).
//! Proves that `discard_decision` returns `CloseCleanly` if and only if
//! normalized `current_text` matches normalized `loaded_text`.
//!
//! Compiled only under `cfg(kani)`.

use super::{NoteDiscardDecision, NoteEditorPresentation, normalize_note_text};

#[kani::proof]
#[kani::unwind(8)]
fn discard_decision_matches_normalized_equality_over_bounded_domain() {
    const LOADED: [Option<&str>; 5] = [None, Some(""), Some("  "), Some(" a "), Some("ab")];
    const CURRENT: [&str; 6] = ["", "\n\t", "a", " a\n", "ab", "b"];

    let i: usize = kani::any();
    let j: usize = kani::any();
    kani::assume(i < LOADED.len());
    kani::assume(j < CURRENT.len());

    let loaded = LOADED[i];
    let current = CURRENT[j];
    let presentation = NoteEditorPresentation::from_loaded_text(loaded);
    let decision = presentation.discard_decision(current);

    let loaded_normalized = loaded.map_or_default(normalize_note_text);
    let current_normalized = normalize_note_text(current);
    let expected_clean = current_normalized == loaded_normalized;

    if expected_clean {
        assert_eq!(decision, NoteDiscardDecision::CloseCleanly);
    } else {
        assert_eq!(decision, NoteDiscardDecision::PromptConfirm);
    }

    kani::cover!(loaded_normalized.is_empty() && decision == NoteDiscardDecision::CloseCleanly);
    kani::cover!(loaded_normalized.is_empty() && decision == NoteDiscardDecision::PromptConfirm);
    kani::cover!(!loaded_normalized.is_empty() && decision == NoteDiscardDecision::CloseCleanly);
    kani::cover!(
        !loaded_normalized.is_empty()
            && current_normalized.is_empty()
            && decision == NoteDiscardDecision::PromptConfirm
    );
    kani::cover!(
        !loaded_normalized.is_empty()
            && !current_normalized.is_empty()
            && decision == NoteDiscardDecision::PromptConfirm
    );
}
