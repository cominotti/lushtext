// SPDX-License-Identifier: GPL-3.0-or-later

use super::*;

fn any_move_target_facts() -> MoveTargetFacts {
    let source_scope = if kani::any::<bool>() {
        MoveSourceScope::TopLevelFolder
    } else {
        MoveSourceScope::NestedWorkspaceItem
    };
    let entry_kind = if kani::any::<bool>() {
        MoveEntryKind::File
    } else {
        MoveEntryKind::Directory
    };
    let relation = match kani::any::<u8>() % 3 {
        0 => DestinationRelation::DistinctFolder,
        1 => DestinationRelation::SameParent,
        _ => DestinationRelation::SelfOrDescendant,
    };
    let target_state = match kani::any::<u8>() % 3 {
        0 => DestinationTargetState::FreeSameFilesystem,
        1 => DestinationTargetState::FreeCrossDevice,
        _ => DestinationTargetState::Occupied,
    };
    MoveTargetFacts {
        source_scope,
        entry_kind,
        relation,
        target_state,
    }
}

#[kani::proof]
fn move_target_refuses_roots_cycles_collisions_and_cross_device_dirs() {
    let facts = any_move_target_facts();
    let verdict = move_target_disposition(facts);
    let invalid = matches!(facts.source_scope, MoveSourceScope::TopLevelFolder)
        || !matches!(facts.relation, DestinationRelation::DistinctFolder)
        || matches!(facts.target_state, DestinationTargetState::Occupied)
        || (matches!(facts.entry_kind, MoveEntryKind::Directory)
            && matches!(facts.target_state, DestinationTargetState::FreeCrossDevice));
    assert_eq!(matches!(verdict, MoveTargetVerdict::Refuse(_)), invalid);
    kani::cover!(verdict == MoveTargetVerdict::AllowSameFilesystem);
    kani::cover!(verdict == MoveTargetVerdict::AllowCrossDeviceFile);
    kani::cover!(matches!(verdict, MoveTargetVerdict::Refuse(_)));
}
