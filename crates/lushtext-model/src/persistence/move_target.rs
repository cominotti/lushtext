// SPDX-License-Identifier: GPL-3.0-or-later

//! Pure, `Arc`-free authorization policy for in-app sidebar `Move to Folder…`
//! target validation.

#[cfg(kani)]
mod kani_proofs;

use std::path::Path;

/// Whether a sidebar entry scheduled for `Move to Folder…` is a top-level
/// configured workspace folder or a nested workspace item.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum MoveSourceScope {
    /// Mounted top-level workspace folder (never movable as a filesystem child).
    TopLevelFolder,
    /// Non-root file or subdirectory inside a workspace folder.
    NestedWorkspaceItem,
}

/// Kind of filesystem entry targeted by `Move to Folder…`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum MoveEntryKind {
    /// Regular file or symlink entry.
    File,
    /// Directory subtree entry.
    Directory,
}

/// Structural path relation between the moving item and the chosen folder.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum DestinationRelation {
    /// Target folder differs from the current parent and is outside the moved subtree.
    DistinctFolder,
    /// Target folder is already the item's parent directory (no-op).
    SameParent,
    /// Target folder is the moved folder itself or one of its descendants.
    SelfOrDescendant,
}

/// Destination entry occupancy and filesystem locality at `destination_dir/<name>`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum DestinationTargetState {
    /// Destination path does not exist yet and shares the source filesystem.
    FreeSameFilesystem,
    /// Destination path does not exist yet and lies on another filesystem (`EXDEV`).
    FreeCrossDevice,
    /// An entry already exists at `destination_dir/<name>`.
    Occupied,
}

/// Pure facts needed to authorize or refuse an in-app `Move to Folder…` request.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct MoveTargetFacts {
    /// Whether the source item is a top-level workspace folder or nested entry.
    pub source_scope: MoveSourceScope,
    /// Whether the source entry is a file or directory.
    pub entry_kind: MoveEntryKind,
    /// Path containment relationship with the destination folder.
    pub relation: DestinationRelation,
    /// Destination slot occupancy and filesystem locality.
    pub target_state: DestinationTargetState,
}

/// User-facing refusal reason for an invalid `Move to Folder…` target.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum MoveRefusal {
    /// Top-level workspace folders must be managed via folder membership, not moved.
    TopLevelFolderCannotMove,
    /// Moving into the item's existing parent folder is a no-op.
    SameParentFolder,
    /// Moving a directory into itself or a descendant would create a cycle.
    SelfOrDescendantTarget,
    /// Destination already contains an entry with the same name.
    DestinationAlreadyExists,
    /// Directory moves across filesystems are refused rather than half-copied.
    CrossDeviceDirectoryUnsupported,
}

impl MoveRefusal {
    /// Concise user-facing explanation shown inline or in status toast feedback.
    #[must_use]
    pub const fn message(self) -> &'static str {
        match self {
            Self::TopLevelFolderCannotMove => {
                "Top-level workspace folders cannot be moved from the sidebar."
            }
            Self::SameParentFolder => "Item is already in the selected folder.",
            Self::SelfOrDescendantTarget => {
                "Cannot move a folder into itself or one of its subfolders."
            }
            Self::DestinationAlreadyExists => {
                "An item with the same name already exists in that folder."
            }
            Self::CrossDeviceDirectoryUnsupported => {
                "Moving a folder across different filesystems is not supported."
            }
        }
    }
}

/// Authorization outcome for `Move to Folder…`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum MoveTargetVerdict {
    /// Same-filesystem move/rename can proceed atomically.
    AllowSameFilesystem,
    /// Single-file move across filesystems can use `move_durable`.
    AllowCrossDeviceFile,
    /// Request must be refused before any filesystem mutation.
    Refuse(MoveRefusal),
}

/// Pure policy deciding whether `Move to Folder…` may proceed for `facts`.
#[must_use]
pub const fn move_target_disposition(facts: MoveTargetFacts) -> MoveTargetVerdict {
    if matches!(facts.source_scope, MoveSourceScope::TopLevelFolder) {
        return MoveTargetVerdict::Refuse(MoveRefusal::TopLevelFolderCannotMove);
    }
    if matches!(facts.relation, DestinationRelation::SameParent) {
        return MoveTargetVerdict::Refuse(MoveRefusal::SameParentFolder);
    }
    if matches!(facts.relation, DestinationRelation::SelfOrDescendant) {
        return MoveTargetVerdict::Refuse(MoveRefusal::SelfOrDescendantTarget);
    }
    match facts.target_state {
        DestinationTargetState::Occupied => {
            MoveTargetVerdict::Refuse(MoveRefusal::DestinationAlreadyExists)
        }
        DestinationTargetState::FreeCrossDevice => match facts.entry_kind {
            MoveEntryKind::File => MoveTargetVerdict::AllowCrossDeviceFile,
            MoveEntryKind::Directory => {
                MoveTargetVerdict::Refuse(MoveRefusal::CrossDeviceDirectoryUnsupported)
            }
        },
        DestinationTargetState::FreeSameFilesystem => MoveTargetVerdict::AllowSameFilesystem,
    }
}

/// Pure path classification between `source_path` and `destination_dir` (lexical).
#[must_use]
pub fn classify_destination_relation(
    source_path: &Path,
    destination_dir: &Path,
) -> DestinationRelation {
    if source_path
        .parent()
        .is_some_and(|parent| parent == destination_dir)
    {
        DestinationRelation::SameParent
    } else if destination_dir == source_path || destination_dir.starts_with(source_path) {
        DestinationRelation::SelfOrDescendant
    } else {
        DestinationRelation::DistinctFolder
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn move_target_disposition_enforces_root_cycle_collision_and_exdev_rules() {
        let base = MoveTargetFacts {
            source_scope: MoveSourceScope::NestedWorkspaceItem,
            entry_kind: MoveEntryKind::File,
            relation: DestinationRelation::DistinctFolder,
            target_state: DestinationTargetState::FreeSameFilesystem,
        };
        assert_eq!(
            move_target_disposition(base),
            MoveTargetVerdict::AllowSameFilesystem
        );
        assert_eq!(
            move_target_disposition(MoveTargetFacts {
                target_state: DestinationTargetState::FreeCrossDevice,
                ..base
            }),
            MoveTargetVerdict::AllowCrossDeviceFile
        );
        assert_eq!(
            move_target_disposition(MoveTargetFacts {
                entry_kind: MoveEntryKind::Directory,
                target_state: DestinationTargetState::FreeCrossDevice,
                ..base
            }),
            MoveTargetVerdict::Refuse(MoveRefusal::CrossDeviceDirectoryUnsupported)
        );
        assert_eq!(
            move_target_disposition(MoveTargetFacts {
                source_scope: MoveSourceScope::TopLevelFolder,
                ..base
            }),
            MoveTargetVerdict::Refuse(MoveRefusal::TopLevelFolderCannotMove)
        );
        assert_eq!(
            move_target_disposition(MoveTargetFacts {
                relation: DestinationRelation::SameParent,
                ..base
            }),
            MoveTargetVerdict::Refuse(MoveRefusal::SameParentFolder)
        );
        assert_eq!(
            move_target_disposition(MoveTargetFacts {
                entry_kind: MoveEntryKind::Directory,
                relation: DestinationRelation::SelfOrDescendant,
                ..base
            }),
            MoveTargetVerdict::Refuse(MoveRefusal::SelfOrDescendantTarget)
        );
        assert_eq!(
            move_target_disposition(MoveTargetFacts {
                target_state: DestinationTargetState::Occupied,
                ..base
            }),
            MoveTargetVerdict::Refuse(MoveRefusal::DestinationAlreadyExists)
        );
    }

    #[test]
    fn classify_destination_relation_detects_same_parent_and_descendant_cycles() {
        let src_dir = Path::new("/ws/alpha/sub");
        assert_eq!(
            classify_destination_relation(src_dir, Path::new("/ws/alpha")),
            DestinationRelation::SameParent
        );
        assert_eq!(
            classify_destination_relation(src_dir, src_dir),
            DestinationRelation::SelfOrDescendant
        );
        assert_eq!(
            classify_destination_relation(src_dir, Path::new("/ws/alpha/sub/deep")),
            DestinationRelation::SelfOrDescendant
        );
        assert_eq!(
            classify_destination_relation(src_dir, Path::new("/ws/alpha/sub-other")),
            DestinationRelation::DistinctFolder
        );
    }
}
