// SPDX-License-Identifier: GPL-3.0-or-later

//! Kani proofs over [`super::retention_policy`].
//!
//! Verifies `(Bytes, ContentSha256)` snapshot deduplication and bounded
//! newest-first retention + first-seen ID-collision deduplication across
//! document and global caps. Compiled only under `cfg(kani)`.

use super::retention_policy::{RetentionSlotKey, is_duplicate_latest, plan_retained_slots_fixed};
use crate::values::{Bytes, ContentSha256, UnixMillis};

const SLOTS: usize = 4;

#[kani::proof]
fn retention_policy_dedup_requires_exact_size_and_sha256() {
    let len_a = Bytes::from_bytes(kani::any());
    let len_b = Bytes::from_bytes(kani::any());
    let sha_a: ContentSha256 = kani::any();
    let sha_b: ContentSha256 = kani::any();

    let dedup = is_duplicate_latest(len_a, &sha_a, len_b, &sha_b);
    assert_eq!(dedup, len_a == len_b && sha_a == sha_b);

    kani::cover!(dedup);
    kani::cover!(len_a == len_b && sha_a != sha_b && !dedup);
    kani::cover!(len_a != len_b && !dedup);
}

#[kani::proof]
#[kani::unwind(6)]
fn retention_policy_cap_and_collision_merge_invariants() {
    let slots: [RetentionSlotKey; SLOTS] = [
        RetentionSlotKey {
            present: kani::any(),
            captured_at_millis: UnixMillis::new(kani::any()),
            tie_id: kani::any(),
        },
        RetentionSlotKey {
            present: kani::any(),
            captured_at_millis: UnixMillis::new(kani::any()),
            tie_id: kani::any(),
        },
        RetentionSlotKey {
            present: kani::any(),
            captured_at_millis: UnixMillis::new(kani::any()),
            tie_id: kani::any(),
        },
        RetentionSlotKey {
            present: kani::any(),
            captured_at_millis: UnixMillis::new(kani::any()),
            tie_id: kani::any(),
        },
    ];
    let cap: usize = kani::any();
    kani::assume(cap <= SLOTS + 1);

    let keep = plan_retained_slots_fixed(&slots, cap);

    // 1. Determine first-seen eligible slots (mirroring merge deduplication).
    let mut eligible = [false; SLOTS];
    let mut distinct_present = 0usize;
    let mut kept_count = 0usize;
    let mut i = 0usize;
    while i < SLOTS {
        if slots[i].present {
            let mut seen_earlier = false;
            let mut j = 0usize;
            while j < i {
                if slots[j].present && slots[j].tie_id == slots[i].tie_id {
                    seen_earlier = true;
                    break;
                }
                j += 1;
            }
            if !seen_earlier {
                eligible[i] = true;
                distinct_present += 1;
            }
        }
        if keep[i] {
            // Every kept slot must be eligible (never absent or a later collision).
            assert!(eligible[i]);
            kept_count += 1;
        }
        i += 1;
    }

    // 2. Kept count is exact min(distinct_present, cap) and respects cap.
    let expected_kept = if distinct_present < cap {
        distinct_present
    } else {
        cap
    };
    assert_eq!(kept_count, expected_kept);

    // 3. No two kept slots share a tie_id, and every kept slot is >= every
    //    dropped eligible slot in newest-first `(captured_at_millis, tie_id)` order.
    let mut a = 0usize;
    while a < SLOTS {
        let mut b = 0usize;
        while b < SLOTS {
            if a != b && keep[a] && keep[b] {
                assert_ne!(slots[a].tie_id, slots[b].tie_id);
            }
            if keep[a] && eligible[b] && !keep[b] {
                let a_key = (slots[a].captured_at_millis.get(), slots[a].tie_id);
                let b_key = (slots[b].captured_at_millis.get(), slots[b].tie_id);
                assert!(
                    a_key.0 > b_key.0 || (a_key.0 == b_key.0 && a_key.1 >= b_key.1),
                    "kept snapshot must never be older than a pruned eligible snapshot"
                );
            }
            b += 1;
        }
        a += 1;
    }

    kani::cover!(distinct_present > cap && cap > 0 && kept_count == cap);
    kani::cover!(cap == 0 && distinct_present > 0 && kept_count == 0);
    kani::cover!(slots[0].present && slots[1].present && slots[0].tie_id == slots[1].tie_id);
}
