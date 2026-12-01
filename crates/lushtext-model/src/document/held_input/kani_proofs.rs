// SPDX-License-Identifier: GPL-3.0-or-later

//! Kani harnesses over the held-typing policy and bounded [`HeldText`]
//! operations (`crates/lushtext-model/src/document/held_input.rs`).
//!
//! Domain:
//! - Policy tables ([`insert_disposition`], [`removal_disposition`],
//!   [`settle_verdict`], [`close_disposition`], [`HeldEpisode`]): exhaustive over
//!   all finite enum and boolean inputs.
//! - [`HeldText::hold`]: small bounded UTF-8 chunks (`0..=4` bytes) plus the
//!   near-cap concrete boundary (`HELD_TEXT_CAP_BYTES - 1` = 4095 bytes
//!   followed by a 1..=4 byte UTF-8 scalar).
//! - [`HeldText::truncate_to`]: bounded UTF-8 buffers up to 8 bytes with
//!   arbitrary `len` (`0..=10` and `usize::MAX`).
//! - [`HeldText::delete_surrounding`]: arbitrary `(offset: i32, n_chars: i32)`
//!   (including `i32::MIN`) over empty and multi-byte UTF-8 buffers (`""`,
//!   `"aé€"`).
//!
//! Compiled only under `cfg(kani)` (`invowk cmd kani`).

use super::{
    BufferWorkflowOwnership, CloseDisposition, ContentDisposition, HELD_TEXT_CAP_BYTES,
    HeldEpisode, HeldText, HeldTextPresence, HoldOutcome, InsertDisposition, InsertFacts,
    NoDocumentCause, RefuseNotice, RemovalFacts, ReplayAnchor, SettleFacts, SettleVerdict,
    close_disposition, insert_disposition, removal_disposition, settle_verdict,
};

fn any_non_empty_utf8() -> &'static str {
    match kani::any::<u8>() % 4 {
        0 => "a", // 1 byte
        1 => "é", // 2 bytes
        2 => "€", // 3 bytes
        _ => "𝄞", // 4 bytes
    }
}

/// Scalar RFC-3629 UTF-8 check without word-alignment pointer loops (so CBMC
/// unwinds directly in `bytes.len()` steps).
fn is_valid_utf8(bytes: &[u8]) -> bool {
    let mut i = 0;
    while i < bytes.len() {
        let b0 = bytes[i];
        if b0 <= 0x7F {
            i += 1;
        } else if (0xC2..=0xDF).contains(&b0) {
            if i + 1 >= bytes.len() || !(0x80..=0xBF).contains(&bytes[i + 1]) {
                return false;
            }
            i += 2;
        } else if (0xE0..=0xEF).contains(&b0) {
            if i + 2 >= bytes.len() {
                return false;
            }
            let (b1, b2) = (bytes[i + 1], bytes[i + 2]);
            let valid_b1 = match b0 {
                0xE0 => (0xA0..=0xBF).contains(&b1),
                0xED => (0x80..=0x9F).contains(&b1),
                _ => (0x80..=0xBF).contains(&b1),
            };
            if !valid_b1 || !(0x80..=0xBF).contains(&b2) {
                return false;
            }
            i += 3;
        } else if (0xF0..=0xF4).contains(&b0) {
            if i + 3 >= bytes.len() {
                return false;
            }
            let (b1, b2, b3) = (bytes[i + 1], bytes[i + 2], bytes[i + 3]);
            let valid_b1 = match b0 {
                0xF0 => (0x90..=0xBF).contains(&b1),
                0xF4 => (0x80..=0x8F).contains(&b1),
                _ => (0x80..=0xBF).contains(&b1),
            };
            if !valid_b1 || !(0x80..=0xBF).contains(&b2) || !(0x80..=0xBF).contains(&b3) {
                return false;
            }
            i += 4;
        } else {
            return false;
        }
    }
    true
}

fn bytes_eq(lhs: &[u8], rhs: &[u8]) -> bool {
    if lhs.len() != rhs.len() {
        return false;
    }
    let mut i = 0;
    while i < lhs.len() {
        if lhs[i] != rhs[i] {
            return false;
        }
        i += 1;
    }
    true
}

const NEAR_CAP_BYTES: [u8; HELD_TEXT_CAP_BYTES - 1] = [b'x'; HELD_TEXT_CAP_BYTES - 1];
const NEAR_CAP_PREFIX: &str = match core::str::from_utf8(&NEAR_CAP_BYTES) {
    Ok(s) => s,
    Err(_) => panic!("ASCII bytes are valid UTF-8"),
};

/// [`HeldText::hold`] appends whole-or-nothing under `HELD_TEXT_CAP_BYTES`
/// (4096 bytes), preserves valid UTF-8, and refuses multi-byte overflow
/// atomically at the near-cap boundary (`4095 + "é"` -> `Overflow`).
#[kani::proof]
#[kani::unwind(12)]
fn held_text_hold_respects_cap_atomically() {
    assert_eq!(HELD_TEXT_CAP_BYTES, 4096);

    // Small UTF-8 appends from empty and non-empty buffers (1..=4 byte scalars).
    let mut from_empty = HeldText::default();
    assert_eq!(from_empty.hold(""), HoldOutcome::Held);
    assert!(from_empty.is_empty());
    assert_eq!(from_empty.char_count(), 0);

    let mut small = HeldText::default();
    assert_eq!(small.hold("a"), HoldOutcome::Held);
    assert_eq!(small.hold("é"), HoldOutcome::Held);
    assert_eq!(small.hold("€"), HoldOutcome::Held);
    assert_eq!(small.hold("𝄞"), HoldOutcome::Held);
    assert_eq!(small.len_bytes(), 10);
    assert_eq!(small.char_count(), 4);
    assert!(bytes_eq(small.as_str().as_bytes(), "aé€𝄞".as_bytes()));
    assert!(is_valid_utf8(small.as_str().as_bytes()));
    let taken = small.take();
    assert!(bytes_eq(taken.as_bytes(), "aé€𝄞".as_bytes()));
    assert!(small.is_empty());
    assert_eq!(small.char_count(), 0);

    // Concrete near-cap boundary: 4095 bytes + symbolic 1..=4 byte scalar.
    let mut text = String::with_capacity(HELD_TEXT_CAP_BYTES + 4);
    text.push_str(NEAR_CAP_PREFIX);
    let mut near_cap = HeldText { text };
    assert_eq!(near_cap.len_bytes(), HELD_TEXT_CAP_BYTES - 1);

    let choice = kani::any::<u8>() % 4;
    let (scalar_len, outcome) = match choice {
        0 => (1usize, near_cap.hold("a")),
        1 => (2usize, near_cap.hold("é")),
        2 => (3usize, near_cap.hold("€")),
        _ => (4usize, near_cap.hold("𝄞")),
    };
    if scalar_len == 1 {
        assert_eq!(outcome, HoldOutcome::Held);
        assert_eq!(near_cap.len_bytes(), HELD_TEXT_CAP_BYTES);
        assert_eq!(near_cap.hold("x"), HoldOutcome::Overflow);
        assert_eq!(near_cap.len_bytes(), HELD_TEXT_CAP_BYTES);
    } else {
        assert_eq!(outcome, HoldOutcome::Overflow);
        assert_eq!(near_cap.len_bytes(), HELD_TEXT_CAP_BYTES - 1);
    }

    kani::cover!(outcome == HoldOutcome::Held);
    kani::cover!(outcome == HoldOutcome::Overflow);
    kani::cover!(scalar_len == 2 && outcome == HoldOutcome::Overflow);
}

/// [`HeldText::truncate_to`] restores an earlier boundary and ignores any
/// non-char-boundary or out-of-range length while preserving valid UTF-8.
#[kani::proof]
#[kani::unwind(12)]
fn held_text_truncate_to_preserves_utf8_and_ignores_non_boundaries() {
    // 1-byte ('a'), 2-byte ('é'), 3-byte ('€'), and 4-byte ('𝄞') scalars:
    // boundaries at 0, 1, 3, 6, 10; non-boundaries at 2, 4, 5, 7, 8, 9.
    let mut restored = HeldText::default();
    assert_eq!(restored.hold("aé"), HoldOutcome::Held);
    let mark = restored.len_bytes();
    assert_eq!(restored.hold("€𝄞"), HoldOutcome::Held);
    restored.truncate_to(mark);
    assert!(bytes_eq(restored.as_str().as_bytes(), "aé".as_bytes()));

    let mut held = HeldText::default();
    assert_eq!(held.hold("aé€𝄞"), HoldOutcome::Held);
    let before_len = held.len_bytes();
    assert_eq!(before_len, 10);

    let target: usize = if kani::any() {
        usize::MAX
    } else {
        usize::from(kani::any::<u8>() % 12)
    };
    let expected_boundary = held.as_str().is_char_boundary(target);
    held.truncate_to(target);

    assert!(is_valid_utf8(held.as_str().as_bytes()));
    if expected_boundary {
        assert_eq!(held.len_bytes(), target);
        assert!(held.len_bytes() <= before_len);
    } else {
        assert_eq!(held.len_bytes(), before_len);
        assert!(bytes_eq(held.as_str().as_bytes(), "aé€𝄞".as_bytes()));
    }

    kani::cover!(expected_boundary && target < before_len);
    kani::cover!(!expected_boundary && target < before_len);
    kani::cover!(target == usize::MAX);
}

/// [`HeldText::delete_surrounding`] is panic-free for arbitrary `(i32, i32)`
/// inputs (including `i32::MIN`), preserves valid UTF-8, and deletes only when
/// `1 <= n_chars <= -offset <= held_chars`.
#[kani::proof]
#[kani::unwind(9)]
fn held_text_delete_surrounding_is_panic_free_and_preserves_utf8() {
    let offset: i32 = kani::any();
    let n_chars: i32 = kani::any();

    let mut empty = HeldText::default();
    assert!(!empty.delete_surrounding(offset, n_chars));
    assert!(empty.is_empty());

    let mut held = HeldText::default();
    assert_eq!(held.hold("aé€"), HoldOutcome::Held);
    let applied = held.delete_surrounding(offset, n_chars);

    let valid_range = if n_chars <= 0 || offset >= 0 || offset == i32::MIN {
        false
    } else {
        let back = usize::try_from(-offset).expect("negative non-min i32 fits usize");
        let count = usize::try_from(n_chars).expect("positive i32 fits usize");
        count <= back && back <= 3
    };

    assert_eq!(applied, valid_range);
    assert!(is_valid_utf8(held.as_str().as_bytes()));
    if !applied {
        assert!(bytes_eq(held.as_str().as_bytes(), "aé€".as_bytes()));
    } else {
        let expected = match (offset, n_chars) {
            (-3, 3) => "",
            (-3, 2) => "€",
            (-3, 1) => "é€",
            (-2, 2) => "a",
            (-2, 1) => "a€",
            (-1, 1) => "aé",
            _ => unreachable!("initial has exactly 3 chars"),
        };
        assert!(bytes_eq(held.as_str().as_bytes(), expected.as_bytes()));
        if !held.is_empty() {
            assert!(held.backspace());
        } else {
            assert!(!held.backspace());
        }
    }

    kani::cover!(applied);
    kani::cover!(!applied);
    kani::cover!(offset == i32::MIN);
    kani::cover!(n_chars <= 0);
    kani::cover!(offset < 0 && offset != i32::MIN && n_chars > 0 && !applied);
}

/// Exhaustive contract proof for [`HeldEpisode`], [`insert_disposition`],
/// [`removal_disposition`], [`settle_verdict`], and [`close_disposition`]:
/// foreign locked edits never pass, and held text is never discarded.
#[kani::proof]
fn held_episode_and_dispositions_satisfy_contracts() {
    // HeldEpisode transitions and replay anchors.
    let mut episode = HeldEpisode::new();
    assert_eq!(episode.anchor(), ReplayAnchor::FirstHold);
    assert!(!episode.is_broken());
    for _ in 0..2 {
        let release: ContentDisposition = kani::any();
        let prev = episode;
        episode = episode.after_release(release);
        match release {
            ContentDisposition::WholeContent => {
                assert_eq!(episode, HeldEpisode::RepublishedAtCaret);
                assert_eq!(episode.anchor(), ReplayAnchor::Caret);
                assert!(!episode.is_broken());
            }
            ContentDisposition::Unchanged => {
                assert_eq!(episode, prev);
                assert_eq!(episode.anchor(), prev.anchor());
            }
            ContentDisposition::Unpublished => {
                assert_eq!(episode, HeldEpisode::Broken);
                assert_eq!(episode.anchor(), ReplayAnchor::FirstHold);
                assert!(episode.is_broken());
            }
        }
    }

    // insert_disposition over all 64 combinations (plus lock => held check).
    let insert_facts: InsertFacts = kani::any();
    let insert_out = insert_disposition(insert_facts);
    if insert_facts.locked && !insert_facts.own_edit && insert_facts.held {
        assert_ne!(insert_out, InsertDisposition::Pass);
    }
    let expected_insert = if insert_facts.own_edit || !insert_facts.held {
        InsertDisposition::Pass
    } else if insert_facts.user_action {
        if insert_facts.at_caret && !insert_facts.tainted {
            InsertDisposition::Hold
        } else {
            InsertDisposition::Refuse(RefuseNotice::NotifyUser)
        }
    } else if insert_facts.locked {
        InsertDisposition::Refuse(RefuseNotice::Silent)
    } else {
        InsertDisposition::Pass
    };
    assert_eq!(insert_out, expected_insert);
    kani::cover!(insert_out == InsertDisposition::Pass);
    kani::cover!(insert_out == InsertDisposition::Hold);
    kani::cover!(insert_out == InsertDisposition::Refuse(RefuseNotice::Silent));
    kani::cover!(insert_out == InsertDisposition::Refuse(RefuseNotice::NotifyUser));

    assert!(RefuseNotice::NotifyUser.should_notify());
    assert!(!RefuseNotice::Silent.should_notify());

    // removal_disposition over all 16 combinations.
    let removal_facts: RemovalFacts = kani::any();
    let removal_out = removal_disposition(removal_facts);
    assert_ne!(removal_out, InsertDisposition::Hold);
    if removal_facts.locked && !removal_facts.own_edit {
        assert_ne!(removal_out, InsertDisposition::Pass);
    }
    let expected_removal = if removal_facts.own_edit {
        InsertDisposition::Pass
    } else if removal_facts.held && removal_facts.user_edit {
        InsertDisposition::Refuse(RefuseNotice::NotifyUser)
    } else if removal_facts.locked {
        InsertDisposition::Refuse(RefuseNotice::Silent)
    } else {
        InsertDisposition::Pass
    };
    assert_eq!(removal_out, expected_removal);
    kani::cover!(removal_out == InsertDisposition::Pass);
    kani::cover!(removal_out == InsertDisposition::Refuse(RefuseNotice::Silent));
    kani::cover!(removal_out == InsertDisposition::Refuse(RefuseNotice::NotifyUser));

    // settle_verdict over all 512 combinations: never discards held text.
    let settle_facts: SettleFacts = kani::any();
    let verdict = settle_verdict(settle_facts);
    let waiting = settle_facts.locked
        || settle_facts.loading
        || settle_facts.preedit
        || settle_facts.restore_pending;
    if waiting {
        assert_eq!(verdict, SettleVerdict::Wait);
    } else if settle_facts.view_only {
        assert_eq!(verdict, SettleVerdict::RescueViewOnly);
    } else if settle_facts.evicted {
        assert_eq!(
            verdict,
            SettleVerdict::RescueNoDocument(NoDocumentCause::Evicted)
        );
    } else if settle_facts.load_failed || settle_facts.installation_incomplete {
        assert_eq!(
            verdict,
            SettleVerdict::RescueNoDocument(NoDocumentCause::NotLoaded)
        );
    } else if settle_facts.broken {
        assert_eq!(
            verdict,
            SettleVerdict::RescueNoDocument(NoDocumentCause::Replaced)
        );
    } else {
        assert_eq!(verdict, SettleVerdict::Replay);
    }
    kani::cover!(verdict == SettleVerdict::Wait);
    kani::cover!(verdict == SettleVerdict::Replay);
    kani::cover!(verdict == SettleVerdict::RescueViewOnly);
    kani::cover!(verdict == SettleVerdict::RescueNoDocument(NoDocumentCause::Evicted));
    kani::cover!(verdict == SettleVerdict::RescueNoDocument(NoDocumentCause::NotLoaded));
    kani::cover!(verdict == SettleVerdict::RescueNoDocument(NoDocumentCause::Replaced));

    // close_disposition over all 4 combinations.
    let held_presence = if kani::any() {
        HeldTextPresence::Present
    } else {
        HeldTextPresence::Empty
    };
    let ownership = if kani::any() {
        BufferWorkflowOwnership::Owned
    } else {
        BufferWorkflowOwnership::Idle
    };
    let close_out = close_disposition(held_presence, ownership);
    match (held_presence, ownership) {
        (HeldTextPresence::Empty, _) => assert_eq!(close_out, CloseDisposition::Nothing),
        (HeldTextPresence::Present, BufferWorkflowOwnership::Owned) => {
            assert_eq!(close_out, CloseDisposition::Busy)
        }
        (HeldTextPresence::Present, BufferWorkflowOwnership::Idle) => {
            assert_eq!(close_out, CloseDisposition::Flush)
        }
    }
}

/// Pin: removing the [`HELD_TEXT_CAP_BYTES`] guard from [`HeldText::hold`]
/// allows a multi-byte UTF-8 append at 4095 bytes to exceed the 4096-byte cap.
#[kani::proof]
#[kani::should_panic]
#[kani::unwind(16)]
fn unguarded_hold_without_cap_check_exceeds_cap() {
    let mut held = HeldText::default();
    let prefix = "x".repeat(HELD_TEXT_CAP_BYTES - 1);
    assert_eq!(held.hold(&prefix), HoldOutcome::Held);
    let next = any_non_empty_utf8();
    kani::assume(next.len() > 1);
    assert_eq!(held.hold(next), HoldOutcome::Overflow);
    // Unguarded append bypassing HeldText::hold's HELD_TEXT_CAP_BYTES check:
    held.text.push_str(next);
    assert!(held.len_bytes() <= HELD_TEXT_CAP_BYTES);
}
