// SPDX-License-Identifier: GPL-3.0-or-later

//! Pure plan builder for app-owned metadata upgrade decisions.
//!
//! Planning is query-shaped: it reads the inventory value already produced by
//! `inventory::scan` and returns action groups without touching the filesystem.

use std::collections::BTreeMap;

use crate::persistence::format_upgrade::diagnostics::{
    FormatClassification, FormatInventoryDiagnostic, FormatMetadataKind,
};
use crate::persistence::format_upgrade::inventory::{FormatInventory, FormatInventoryItem};
use crate::persistence::format_upgrade::legacy::ConverterRegistry;

pub mod policy;

pub use policy::FormatPlanGroupKind;
use policy::{ItemClassificationKind, ItemDependencyRole, PlanActionKind};

/// User-visible plan assembled from one read-only inventory.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct FormatPlan {
    /// Groups keep dependent metadata together for UI and apply semantics.
    pub groups: Vec<FormatPlanGroup>,
    /// Bounded-scan diagnostics preserved from inventory (`M-5`).
    pub diagnostics: Vec<FormatInventoryDiagnostic>,
}

impl FormatPlan {
    /// Return whether the plan is completely clean (zero actions and zero scan diagnostics).
    #[must_use]
    pub fn is_clean(&self) -> bool {
        let has_planned_actions = self.has_planned_actions();
        policy::plan_is_clean(has_planned_actions, self.diagnostics.len())
    }

    /// Return whether the plan has any planned per-item actions.
    #[must_use]
    pub fn has_planned_actions(&self) -> bool {
        self.groups.iter().any(|group| !group.actions.is_empty())
    }

    /// Return whether the plan carried bounded-scan diagnostics (`M-5`).
    #[must_use]
    pub fn has_diagnostics(&self) -> bool {
        !self.diagnostics.is_empty()
    }

    /// Return whether the plan has no conversion, preservation, or scan-diagnostic issues.
    #[must_use]
    pub fn has_no_action(&self) -> bool {
        self.is_clean()
    }

    /// Return whether startup must ask the user before normal metadata consumers run.
    #[must_use]
    pub fn requires_startup_decision(&self) -> bool {
        self.groups.iter().any(|group| {
            group.actions.iter().any(|action| {
                action.item.kind.startup_critical()
                    && matches!(
                        action.action,
                        FormatPlanAction::ConvertToLatest { .. } | FormatPlanAction::StartFreshOnly
                    )
            })
        })
    }

    /// Return whether at least one deterministic Convert action exists.
    #[must_use]
    pub fn offers_convert(&self) -> bool {
        self.groups.iter().any(|group| {
            group
                .actions
                .iter()
                .any(|action| matches!(action.action, FormatPlanAction::ConvertToLatest { .. }))
        })
    }

    /// Return whether future-version data blocks conversion.
    #[must_use]
    pub fn has_future_version_blocker(&self) -> bool {
        self.groups.iter().any(|group| {
            group.actions.iter().any(|action| {
                matches!(
                    action.item.classification,
                    FormatClassification::FutureVersion { .. }
                )
            })
        })
    }

    /// Return action items in stable group order.
    pub fn actions(&self) -> impl Iterator<Item = &FormatPlannedItem> {
        self.groups.iter().flat_map(|group| group.actions.iter())
    }
}

/// Cohesive group of format plan actions.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct FormatPlanGroup {
    /// Group kind controls partial-apply safety.
    pub kind: FormatPlanGroupKind,
    /// Metadata category shown in grouped UI summaries.
    pub metadata_kind: FormatMetadataKind,
    /// Planned actions for this group.
    pub actions: Vec<FormatPlannedItem>,
}

/// One inventory item paired with the command it supports.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct FormatPlannedItem {
    /// Inventory item that produced this planned action.
    pub item: FormatInventoryItem,
    /// Action exposed by the service for this item.
    pub action: FormatPlanAction,
}

/// Actionability derived from one item classification.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum FormatPlanAction {
    /// No command is needed for current or missing metadata.
    NoAction,
    /// Convert is safe because a deterministic converter path exists.
    ConvertToLatest {
        /// Older version read from the metadata envelope.
        from_version: u32,
        /// Latest version this binary will write.
        to_version: u32,
    },
    /// Preserve and remove from active app data because this binary cannot read it safely.
    StartFreshOnly,
    /// Show the issue but do not expose Convert.
    ReportOnly,
}

/// Build a plan using the production converter registry.
#[must_use]
pub fn build_plan(inventory: &FormatInventory) -> FormatPlan {
    let registry = ConverterRegistry::production();
    build_plan_with_registry(inventory, &registry)
}

/// Build a plan using explicit converter knowledge.
#[must_use]
pub(crate) fn build_plan_with_registry(
    inventory: &FormatInventory,
    _registry: &ConverterRegistry,
) -> FormatPlan {
    let mut groups = BTreeMap::<FormatMetadataKind, Vec<FormatPlannedItem>>::new();
    let draft_bodies = if inventory.items.iter().any(|item| {
        matches!(
            dependency_role(item.kind),
            ItemDependencyRole::SessionOrDraftManifest
        ) && matches!(
            action_for_item(
                item,
                policy::DraftBodyPreservation::KeepActive,
                policy::UndoBodyPreservation::KeepActive,
            ),
            FormatPlanAction::StartFreshOnly
        )
    }) {
        policy::DraftBodyPreservation::PreserveWithSession
    } else {
        policy::DraftBodyPreservation::KeepActive
    };
    // Likewise, an undo journal whose manifest or entries move aside takes
    // its bodies with it: a body is the only copy of a file's original bytes.
    let undo_bodies = if inventory.items.iter().any(|item| {
        matches!(
            dependency_role(item.kind),
            ItemDependencyRole::ReplaceUndoHeaderOrEntry
        ) && matches!(
            action_for_item(
                item,
                policy::DraftBodyPreservation::KeepActive,
                policy::UndoBodyPreservation::KeepActive,
            ),
            FormatPlanAction::StartFreshOnly
        )
    }) {
        policy::UndoBodyPreservation::PreserveWithManifest
    } else {
        policy::UndoBodyPreservation::KeepActive
    };
    for item in &inventory.items {
        // If session or draft-manifest metadata must move aside, preserve
        // current draft bodies with it so unsaved text is not stranded behind
        // fresh startup defaults.
        let action = action_for_item(item, draft_bodies, undo_bodies);
        if matches!(action, FormatPlanAction::NoAction) {
            continue;
        }
        groups
            .entry(item.kind)
            .or_default()
            .push(FormatPlannedItem {
                item: item.clone(),
                action,
            });
    }

    let groups = groups
        .into_iter()
        .map(|(metadata_kind, actions)| FormatPlanGroup {
            kind: group_kind(metadata_kind),
            metadata_kind,
            actions,
        })
        .collect();
    FormatPlan {
        groups,
        diagnostics: inventory.diagnostics.clone(),
    }
}

const fn classification_kind(classification: &FormatClassification) -> ItemClassificationKind {
    match classification {
        FormatClassification::Missing => ItemClassificationKind::Missing,
        FormatClassification::Current { .. } => ItemClassificationKind::Current,
        FormatClassification::Upgradeable { .. } => ItemClassificationKind::Upgradeable,
        FormatClassification::FutureVersion { .. } => ItemClassificationKind::FutureVersion,
        FormatClassification::UnsupportedOld { .. } => ItemClassificationKind::UnsupportedOld,
        FormatClassification::Damaged { .. } => ItemClassificationKind::Damaged,
        FormatClassification::UnsafeToReplace { .. } => ItemClassificationKind::UnsafeToReplace,
    }
}

const fn dependency_role(kind: FormatMetadataKind) -> ItemDependencyRole {
    match kind {
        FormatMetadataKind::Session | FormatMetadataKind::DraftManifest => {
            ItemDependencyRole::SessionOrDraftManifest
        }
        FormatMetadataKind::DraftBody => ItemDependencyRole::DraftBody,
        FormatMetadataKind::ReplaceUndoManifest
        | FormatMetadataKind::ReplaceUndoEntry
        | FormatMetadataKind::ReplaceUndoStreamEntry => {
            ItemDependencyRole::ReplaceUndoHeaderOrEntry
        }
        FormatMetadataKind::ReplaceUndoBody => ItemDependencyRole::ReplaceUndoBody,
        FormatMetadataKind::ReplaceUndoCleanupMarker => {
            ItemDependencyRole::ReplaceUndoCleanupMarker
        }
        _ => ItemDependencyRole::Independent,
    }
}

fn action_for_item(
    item: &FormatInventoryItem,
    draft_bodies: policy::DraftBodyPreservation,
    undo_bodies: policy::UndoBodyPreservation,
) -> FormatPlanAction {
    let kind = policy::plan_item_action(
        classification_kind(&item.classification),
        dependency_role(item.kind),
        draft_bodies,
        undo_bodies,
    );
    match kind {
        PlanActionKind::NoAction => FormatPlanAction::NoAction,
        PlanActionKind::ConvertToLatest => match item.classification {
            FormatClassification::Upgradeable {
                from_version,
                to_version,
            } => FormatPlanAction::ConvertToLatest {
                from_version,
                to_version,
            },
            _ => FormatPlanAction::ReportOnly,
        },
        PlanActionKind::StartFreshOnly => FormatPlanAction::StartFreshOnly,
        PlanActionKind::ReportOnly => FormatPlanAction::ReportOnly,
    }
}

fn group_kind(kind: FormatMetadataKind) -> FormatPlanGroupKind {
    match kind {
        // Multi-file workflows are guarded because partial apply can orphan
        // draft bodies or leave Replace All undo state without its manifest or
        // cleanup marker.
        FormatMetadataKind::Session
        | FormatMetadataKind::DraftManifest
        | FormatMetadataKind::DraftBody
        | FormatMetadataKind::ReplaceUndoManifest
        | FormatMetadataKind::ReplaceUndoEntry
        | FormatMetadataKind::ReplaceUndoStreamEntry
        | FormatMetadataKind::ReplaceUndoBody
        | FormatMetadataKind::ReplaceUndoCleanupMarker => FormatPlanGroupKind::Guarded,
        _ => FormatPlanGroupKind::Independent,
    }
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use crate::filesystem::fixture;
    use crate::persistence::format_upgrade::diagnostics::{FormatClassification, FormatScanBounds};
    use crate::persistence::format_upgrade::inventory::scan_with_registry;
    use crate::persistence::format_upgrade::legacy::ConverterRegistry;
    use crate::persistence::json_format::KIND_SESSION;
    use serde_json::json;
    use tempfile::TempDir;

    use super::*;

    fn write_json(path: &Path, value: &serde_json::Value) {
        fixture::write_text(path, &serde_json::to_string_pretty(&value).expect("json"));
    }

    #[test]
    fn current_and_missing_inventory_produces_no_plan_actions() {
        let dir = TempDir::new().expect("temp dir");
        write_json(
            &dir.path().join("session.json"),
            &json!({"kind": KIND_SESSION, "version": 1, "data": {"tabs": []}}),
        );
        let inventory = crate::persistence::format_upgrade::scan(dir.path());

        let plan = build_plan(&inventory);

        assert!(plan.has_no_action());
        assert!(!plan.requires_startup_decision());
    }

    #[test]
    fn future_version_never_offers_convert() {
        let dir = TempDir::new().expect("temp dir");
        write_json(
            &dir.path().join("session.json"),
            &json!({"kind": KIND_SESSION, "version": 2, "data": {"tabs": []}}),
        );
        let inventory = crate::persistence::format_upgrade::scan(dir.path());

        let plan = build_plan(&inventory);

        assert!(!plan.has_no_action());
        assert!(!plan.offers_convert());
        assert!(plan.has_future_version_blocker());
        assert!(plan.requires_startup_decision());
    }

    #[test]
    fn damaged_metadata_reports_without_startup_decision() {
        let dir = TempDir::new().expect("temp dir");
        fixture::write_text(&dir.path().join("session.json"), "{not-json");
        let inventory = crate::persistence::format_upgrade::scan(dir.path());

        let plan = build_plan(&inventory);

        assert!(!plan.offers_convert());
        assert!(!plan.has_future_version_blocker());
        assert!(!plan.requires_startup_decision());
        assert!(
            plan.actions()
                .any(|item| matches!(item.action, FormatPlanAction::ReportOnly))
        );
    }

    #[test]
    fn unsupported_old_without_converter_reports_without_startup_decision() {
        let dir = TempDir::new().expect("temp dir");
        write_json(
            &dir.path().join("session.json"),
            &json!({"kind": KIND_SESSION, "version": 0, "data": {"tabs": []}}),
        );
        let inventory = crate::persistence::format_upgrade::scan(dir.path());

        let plan = build_plan(&inventory);

        assert!(!plan.offers_convert());
        assert!(!plan.has_future_version_blocker());
        assert!(!plan.requires_startup_decision());
        assert!(
            plan.actions()
                .any(|item| matches!(item.action, FormatPlanAction::ReportOnly))
        );
    }

    #[test]
    fn converter_backed_older_version_offers_convert() {
        fn convert(
            bytes: &[u8],
        ) -> Result<Vec<u8>, crate::persistence::format_upgrade::FormatConverterError> {
            Ok(bytes.to_vec())
        }

        let dir = TempDir::new().expect("temp dir");
        write_json(
            &dir.path().join("session.json"),
            &json!({"kind": KIND_SESSION, "version": 0, "data": {"tabs": []}}),
        );
        let registry = ConverterRegistry::production().with_converter(KIND_SESSION, 0, 1, convert);
        let inventory = scan_with_registry(dir.path(), FormatScanBounds::default(), &registry);
        assert!(matches!(
            inventory
                .items
                .iter()
                .find(|item| item.path.relative() == Path::new("session.json"))
                .expect("session")
                .classification,
            FormatClassification::Upgradeable { .. }
        ));

        let plan = build_plan_with_registry(&inventory, &registry);

        assert!(plan.offers_convert());
        assert!(!plan.has_future_version_blocker());
        assert!(plan.requires_startup_decision());
    }

    #[test]
    fn group_kind_guards_multifile_session_draft_and_replace_workflows() {
        for kind in [
            FormatMetadataKind::Session,
            FormatMetadataKind::DraftManifest,
            FormatMetadataKind::DraftBody,
            FormatMetadataKind::ReplaceUndoManifest,
            FormatMetadataKind::ReplaceUndoEntry,
            FormatMetadataKind::ReplaceUndoStreamEntry,
            FormatMetadataKind::ReplaceUndoBody,
            FormatMetadataKind::ReplaceUndoCleanupMarker,
        ] {
            assert_eq!(group_kind(kind), FormatPlanGroupKind::Guarded);
        }

        for kind in [
            FormatMetadataKind::WorkspaceState,
            FormatMetadataKind::RecentDocuments,
            FormatMetadataKind::SavedSearches,
            FormatMetadataKind::SearchHistory,
            FormatMetadataKind::BookmarkSidecar,
            FormatMetadataKind::DocumentNoteSidecar,
            FormatMetadataKind::FolderNoteSidecar,
            FormatMetadataKind::LegacyFolderNoteSidecar,
            FormatMetadataKind::LocalHistoryIndex,
            FormatMetadataKind::MigrationLedger,
            FormatMetadataKind::RetiredReplaceUndoBackup,
        ] {
            assert_eq!(group_kind(kind), FormatPlanGroupKind::Independent);
        }
    }

    /// Task 3.6: the data `invowk cmd dev manual-format-upgrade --mode newer` prepares
    /// (a session of version 999 and a draft body), plus an undo journal whose
    /// streamed entry a newer build wrote. The entry is a future-version
    /// blocker that never offers Convert, and Start Fresh moves its raw body
    /// aside with it: the body is the only copy of the file's original bytes.
    #[test]
    fn a_newer_streamed_undo_entry_blocks_and_start_fresh_keeps_its_body() {
        let dir = TempDir::new().expect("temp dir");
        write_json(
            &dir.path().join("session.json"),
            &json!({"kind": KIND_SESSION, "version": 999, "data": {"tabs": [], "active_tab_index": null}}),
        );
        fixture::create_dir_all(&dir.path().join("drafts"));
        fixture::write_text(
            &dir.path().join("drafts/manual-test.draft"),
            "manual draft body preserved by Start Fresh\n",
        );
        let target = dir.path().join("target.txt");
        crate::search::search_backup::fixture::write_stream_journal(
            dir.path(),
            &[(&target, b"before\n", b"after\n")],
        )
        .expect("journal");
        let entry = crate::search::search_backup::entry_path(dir.path(), &target);
        let mut value: serde_json::Value =
            serde_json::from_str(&fixture::read_text(&entry)).expect("entry json");
        value["version"] = json!(999);
        write_json(&entry, &value);

        let inventory = crate::persistence::format_upgrade::scan(dir.path());
        let plan = build_plan(&inventory);

        assert!(plan.has_future_version_blocker());
        assert!(!plan.offers_convert());
        let item = |kind: FormatMetadataKind| {
            plan.actions()
                .find(|planned| planned.item.kind == kind)
                .unwrap_or_else(|| panic!("{} planned", kind.label()))
        };
        let stream_entry = item(FormatMetadataKind::ReplaceUndoStreamEntry);
        assert!(stream_entry.item.classification.is_future_version());
        assert_eq!(stream_entry.item.kind.label(), "replace undo stream entry");
        let body = item(FormatMetadataKind::ReplaceUndoBody);
        assert_eq!(body.action, FormatPlanAction::StartFreshOnly);
        assert_eq!(
            body.item.path.relative().extension(),
            Some(std::ffi::OsStr::new("body"))
        );
        assert_eq!(
            item(FormatMetadataKind::DraftBody).action,
            FormatPlanAction::StartFreshOnly
        );
    }

    #[test]
    fn directory_unavailable_diagnostic_prevents_clean_no_action_plan() {
        let dir = TempDir::new().expect("temp dir");
        fixture::write_text(&dir.path().join("bookmarks"), "not a directory");
        let inventory = crate::persistence::format_upgrade::scan(dir.path());
        assert!(!inventory.diagnostics.is_empty());

        let plan = build_plan(&inventory);

        assert!(!plan.has_no_action());
    }
}
