// SPDX-License-Identifier: GPL-3.0-or-later

//! Visual proof policy checks for the Rust proof tool.
//!
//! The Rust policy checker owns the visual-sensitive mapping used by both the
//! Current-tree policy gate for the visual-geometry smoke lane (`invowk cmd check visual-proof-policy` / `smoke visual-geometry`).
//! Keeping that
//! logic in one module prevents summaries from drifting away from enforcement.

use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::Command;

use serde_json::Value;
use sha2::{Digest, Sha256};

use crate::read_json_value;

/// Paths whose changes require a fresh Rust visual proof because they affect rendering or proof logic.
const VISUAL_SENSITIVE_PREFIXES: &[&str] = &[
    "crates/cargo-gtk-proof/src/",
    "crates/lushtext-ui/src/ui/",
    "resources/ui/",
    "resources/style/",
    "scripts/visual-geometry-scenarios/",
];
/// Single files outside broad prefixes that still affect visual proof trust.
///
/// Every path the workspace-tree rendered-row invariant keys on is
/// visual-sensitive as well, through [`is_visual_sensitive`], so those paths
/// are not repeated here.
const VISUAL_SENSITIVE_EXACT: &[&str] = &[
    "crates/gtk-lush/widgets/src/render_hold.rs",
    "crates/lushtext-model/src/automation/mod.rs",
    "scripts/check-visual-proof-policy.py",
    "scripts/lushtext-automation.py",
];
/// File suffixes that change visual layout even when they appear outside known prefixes.
const VISUAL_SENSITIVE_SUFFIXES: &[&str] = &[".blp", ".css", ".ui"];

/// Minimap workflow role home, keyed as a prefix rather than one file path.
///
/// A gate keyed on a literal file name stops protecting anything the moment that
/// file is renamed, and keeps reporting success while it does. The prefix keeps
/// both minimap invariants required after a later split inside the directory.
/// `scripts/check-visual-proof-policy.py` delegates to this module so policy
/// evaluation stays single-sourced here.
const NATIVE_MINIMAP_ROLE_HOME_PREFIX: &str = "crates/lushtext-ui/src/ui/editor_page/minimap/";
/// `WFR-SHELL-GEOMETRY`'s role home, added by slot 7b's §E3 re-key.
///
/// The geometry code that drives the workspace-sidebar and document-properties
/// transitions used to live in `ui/window/imp.rs` and `ui/window/actions.rs`,
/// which are still keys here because both retain protected code. This prefix is
/// the **narrowest** key that also selects the code that moved. A
/// `crates/lushtext-ui/src/ui/window/` prefix is deliberately not used: it
/// would demand two pixel invariants and the sidebar animation matrix of seven
/// subdirectories, four of them migrated role homes no predicate has ever
/// protected.
const SHELL_GEOMETRY_ROLE_HOME_PREFIX: &str = "crates/lushtext-ui/src/ui/window/geometry/";
/// Invariant proving the workspace sidebar's rendered rows against screenshot
/// anchors after a `win.reveal-workspace-path` reveal.
const WORKSPACE_TREE_ROW_ANCHORS_INVARIANT: &str = "workspace-tree-rendered-row-anchors";
/// The `ViewportSliceBin` widget directory, keyed as a prefix so a later split
/// of its `imp.rs` cannot disarm the gate.
const WORKSPACE_TREE_SLICE_BIN_PREFIX: &str = "crates/gtk-lush/widgets/src/viewport_slice_bin/";
/// Prefix shared by both reveal manifests (`workspace-tree-reveal.json` and
/// `workspace-tree-reveal-at-rest.json`).
const WORKSPACE_TREE_REVEAL_SCENARIO_PREFIX: &str =
    "scripts/visual-geometry-scenarios/workspace-tree-reveal";
/// Single files whose changes can move the sidebar's rendered rows: the slice
/// bin's pure geometry and request forwarding, the workspace section's list
/// host, the reveal coordination, and the section template.
///
/// The whole of `ui/sidebar/` is deliberately **not** a key: dialog and
/// persistence edits cannot move a rendered row and must not demand a live
/// session. `scripts/check-visual-proof-policy.py` delegates here.
const WORKSPACE_TREE_ROW_ANCHOR_EXACT: &[&str] = &[
    "crates/gtk-lush/widgets/src/scroll_request.rs",
    "crates/gtk-lush/widgets/src/slice_geometry.rs",
    "crates/lushtext-ui/src/ui/sidebar/reveal_execution.rs",
    "crates/lushtext-ui/src/ui/sidebar/workspace_section/folder_execution.rs",
    "crates/lushtext-ui/src/ui/sidebar/workspace_section/imp.rs",
    "crates/lushtext-ui/src/ui/sidebar/workspace_section/row_factory.rs",
    "resources/ui/workspace-section.blp",
    "resources/ui/workspace-section.ui",
];
/// Invariant proving the staged window composition's first frame
/// (`first-frame-window-shell`): the protected chrome is pixel-identical
/// between the held first frame and the composed frame, and the rail and pane
/// edges did not move.
const FIRST_FRAME_SHELL_INVARIANT: &str = "first-frame-shell-chrome";
/// The window-composition role home, keyed as a prefix so a later split inside
/// it cannot disarm the gate.
const WINDOW_COMPOSITION_ROLE_HOME_PREFIX: &str = "crates/lushtext-ui/src/ui/window/composition/";
/// The `ClipBin` widget directory, keyed as a prefix so a later split cannot
/// disarm the first-frame shell gate.
const CLIP_BIN_PREFIX: &str = "crates/gtk-lush/widgets/src/clip_bin/";
/// Prefix of the first-frame-shell manifest.
const FIRST_FRAME_SHELL_SCENARIO_PREFIX: &str =
    "scripts/visual-geometry-scenarios/first-frame-shell";
/// The window template and single-child parenting contract for `ClipBin`.
const FIRST_FRAME_SHELL_EXACT: &[&str] = &[
    "crates/gtk-lush/widgets/src/single_child.rs",
    "resources/ui/window.blp",
    "resources/ui/window.ui",
];
/// Invariant id recorded in Rust live-runner and policy summaries.
const NATIVE_MINIMAP_HIGHLIGHT_INVARIANT: &str = "native-minimap-highlight-anchors";
/// Invariant proving minimap width and editor geometry stay valid across editor zoom steps.
const MINIMAP_ZOOM_INVARIANT: &str = "zoom-minimap-and-editor-geometry";
/// Paths guarding font zoom, hinting, editor-page wrapping/minimap, theme CSS, and zoom scenario.
const MINIMAP_ZOOM_EXACT: &[&str] = &[
    "crates/lushtext-ui/src/ui/font_zoom.rs",
    "crates/lushtext-ui/src/ui/theme.rs",
    "crates/lushtext-ui/src/ui/editor_page/formatting.rs",
    "crates/lushtext-ui/src/ui/editor_page/imp.rs",
    "resources/style/style.css",
    "resources/ui/editor-page.blp",
    "resources/ui/editor-page.ui",
    "scripts/visual-geometry-scenarios/minimap-zoom-invariants.json",
];
const FONT_ZOOM_PREFIX: &str = "crates/lushtext-ui/src/ui/font_zoom/";
const ZOOM_ROLE_HOME_PREFIX: &str = "crates/lushtext-ui/src/ui/window/zoom/";
/// Animation invariant id shared with existing smoke evidence.
const NATIVE_MINIMAP_ANIMATION_INVARIANT: &str = "native-minimap-animation-highlight-anchors";
/// Animation invariant id proving smooth monotonic minimap viewport indicator updates across zoom.
const MINIMAP_ZOOM_ANIMATION_INVARIANT: &str = "zoom-minimap-viewport-animation";
/// Required animation cases that prove both compact and intermediate sidebar layouts.
const WORKSPACE_SIDEBAR_ANIMATION_CASE_IDS: &[&str] = &[
    "minimap-sidebar-workspace-animation--compact-overlay--force-light--wrap-true--hide",
    "minimap-sidebar-workspace-animation--compact-overlay--force-light--wrap-true--show",
    "minimap-sidebar-workspace-animation--intermediate-1100sp--force-light--wrap-true--hide",
    "minimap-sidebar-workspace-animation--intermediate-1100sp--force-light--wrap-true--show",
    "minimap-sidebar-workspace-animation--wide-desktop--force-light--wrap-true--hide",
    "minimap-sidebar-workspace-animation--wide-desktop--force-light--wrap-true--show",
];

#[derive(Debug, Eq, PartialEq)]
pub(crate) struct PolicyOutcome {
    pub(crate) ok: bool,
    pub(crate) detail: String,
}

pub(crate) fn run_self_tests() -> Result<(), String> {
    if !is_visual_sensitive("crates/lushtext-ui/src/ui/window/imp.rs")
        || !is_visual_sensitive("crates/lushtext-model/src/automation/mod.rs")
        || !is_visual_sensitive("resources/ui/window.blp")
        || !is_visual_sensitive("resources/style/style.css")
        || !is_visual_sensitive("scripts/visual-geometry-scenarios/example.json")
        || !is_visual_sensitive("scripts/check-visual-proof-policy.py")
        || !is_visual_sensitive("crates/cargo-gtk-proof/src/live.rs")
        || is_visual_sensitive("docs/automation.md")
        || is_visual_sensitive("crates/lushtext/tests/widget/window.rs")
    {
        return Err("visual-sensitive path classification failed".to_string());
    }
    for (path, required) in [
        ("crates/gtk-lush/widgets/src/scroll_request.rs", true),
        (
            "scripts/visual-geometry-scenarios/workspace-tree-reveal-at-rest.json",
            true,
        ),
        (
            "crates/lushtext-services/src/persistence/draft_service.rs",
            false,
        ),
    ] {
        let requires = required_invariants_for_changes(&[path.to_string()])
            .contains(&WORKSPACE_TREE_ROW_ANCHORS_INVARIANT.to_string());
        if requires != required || (required && !is_visual_sensitive(path)) {
            return Err(format!(
                "workspace-tree rendered-row invariant mapping failed for {path}"
            ));
        }
    }
    assert_eq_detail(
        &required_invariants_for_changes(&["resources/style/style.css".to_string()]),
        &[
            NATIVE_MINIMAP_HIGHLIGHT_INVARIANT.to_string(),
            MINIMAP_ZOOM_INVARIANT.to_string(),
        ],
        "minimap pixel invariant mapping failed",
    )?;
    assert_eq_detail(
        &required_invariants_for_changes(&["crates/cargo-gtk-proof/src/live.rs".to_string()]),
        &[
            NATIVE_MINIMAP_HIGHLIGHT_INVARIANT.to_string(),
            MINIMAP_ZOOM_INVARIANT.to_string(),
        ],
        "Rust proof engine pixel invariant mapping failed",
    )?;
    assert_eq_detail(
        &required_animation_invariants_for_changes(&[
            "crates/lushtext-ui/src/ui/editor_page/overscroll.rs".to_string(),
        ]),
        &[
            NATIVE_MINIMAP_ANIMATION_INVARIANT.to_string(),
            MINIMAP_ZOOM_ANIMATION_INVARIANT.to_string(),
        ],
        "minimap animation invariant mapping failed",
    )?;
    assert_eq_detail(
        &required_animation_invariants_for_changes(&[
            "crates/cargo-gtk-proof/src/live.rs".to_string()
        ]),
        &[
            NATIVE_MINIMAP_ANIMATION_INVARIANT.to_string(),
            MINIMAP_ZOOM_ANIMATION_INVARIANT.to_string(),
        ],
        "Rust proof engine animation invariant mapping failed",
    )?;
    assert_eq_detail(
        &required_animation_invariants_for_changes(&[
            "crates/lushtext-ui/src/ui/window/zoom/execution.rs".to_string(),
        ]),
        &[MINIMAP_ZOOM_ANIMATION_INVARIANT.to_string()],
        "zoom workflow animation invariant mapping failed",
    )?;
    for (path, expected_invariants, expected_animations, label) in [
        (
            "crates/gtk-lush/widgets/src/render_hold.rs",
            &[NATIVE_MINIMAP_HIGHLIGHT_INVARIANT][..],
            &[NATIVE_MINIMAP_ANIMATION_INVARIANT][..],
            "render_hold",
        ),
        (
            "crates/gtk-lush/widgets/src/clip_bin/imp.rs",
            &[FIRST_FRAME_SHELL_INVARIANT, MINIMAP_ZOOM_INVARIANT][..],
            &[MINIMAP_ZOOM_ANIMATION_INVARIANT][..],
            "clip_bin",
        ),
        (
            "crates/gtk-lush/widgets/src/single_child.rs",
            &[FIRST_FRAME_SHELL_INVARIANT][..],
            &[][..],
            "single_child",
        ),
    ] {
        if !is_visual_sensitive(path) {
            return Err(format!("{path} must be visual-sensitive"));
        }
        let expected_inv: Vec<String> = expected_invariants
            .iter()
            .map(|s| (*s).to_string())
            .collect();
        let expected_anim: Vec<String> = expected_animations
            .iter()
            .map(|s| (*s).to_string())
            .collect();
        assert_eq_detail(
            &required_invariants_for_changes(&[path.to_string()]),
            &expected_inv,
            &format!("{label} invariant mapping failed"),
        )?;
        assert_eq_detail(
            &required_animation_invariants_for_changes(&[path.to_string()]),
            &expected_anim,
            &format!("{label} animation invariant mapping failed"),
        )?;
    }
    let root = default_repo_root();
    if visual_change_fingerprint(&["docs/automation.md".to_string()], &root)?
        == visual_change_fingerprint(&["missing-visual-proof-file.rs".to_string()], &root)?
    {
        return Err("visual change fingerprint failed to distinguish file sets".to_string());
    }

    let mut summary = serde_json::json!({
        "status": "passed",
        "case_count": 1,
        "passed": 1,
        "failed": 0,
        "skipped": 0,
        "cases": []
    });
    proof_is_verified(&summary)?;
    expect_err_contains(
        proof_matches_current_changes(&summary, &["docs/automation.md".to_string()], &root),
        "fingerprint",
    )?;

    let digest = visual_change_fingerprint(&["docs/automation.md".to_string()], &root)?;
    summary["visual_proof_policy"] = serde_json::json!({ "changed_files_digest": digest });
    proof_matches_current_changes(&summary, &["docs/automation.md".to_string()], &root)?;
    expect_err_contains(
        proof_covers_required_invariants(&summary, &["resources/style/style.css".to_string()]),
        "pixel_verified_invariant_ids",
    )?;
    summary["verified_invariant_ids"] = serde_json::json!([
        FIRST_FRAME_SHELL_INVARIANT,
        NATIVE_MINIMAP_HIGHLIGHT_INVARIANT,
        MINIMAP_ZOOM_INVARIANT
    ]);
    expect_err_contains(
        proof_covers_required_invariants(&summary, &["resources/style/style.css".to_string()]),
        "pixel_verified_invariant_ids",
    )?;
    summary["pixel_verified_invariant_ids"] = serde_json::json!([
        FIRST_FRAME_SHELL_INVARIANT,
        NATIVE_MINIMAP_HIGHLIGHT_INVARIANT,
        MINIMAP_ZOOM_INVARIANT
    ]);
    expect_err_contains(
        proof_covers_required_invariants(&summary, &["resources/style/style.css".to_string()]),
        "pixel-evidence case",
    )?;
    summary["cases"] = serde_json::json!([{
        "status": "passed",
        "pixel_verified_invariant_ids": [
            FIRST_FRAME_SHELL_INVARIANT,
            NATIVE_MINIMAP_HIGHLIGHT_INVARIANT,
            MINIMAP_ZOOM_INVARIANT
        ],
        "pixel_anchor_evidence": [{
            "name": "minimap-native-viewport-top-edge",
            "before_row_y": 10,
            "after_row_y": 10
        }],
        "final_geometry": {
            "before": [{"name": "workspace-sidebar"}],
            "after": [{"name": "workspace-sidebar"}]
        }
    }]);
    proof_covers_required_invariants(
        &summary,
        &["crates/gtk-lush/widgets/src/single_child.rs".to_string()],
    )?;
    expect_err_contains(
        proof_covers_required_invariants(
            &summary,
            &["crates/gtk-lush/widgets/src/render_hold.rs".to_string()],
        ),
        "animation_verified_invariant_ids",
    )?;
    summary["animation_verified_invariant_ids"] =
        serde_json::json!([NATIVE_MINIMAP_ANIMATION_INVARIANT]);
    expect_err_contains(
        proof_covers_required_invariants(
            &summary,
            &["crates/gtk-lush/widgets/src/render_hold.rs".to_string()],
        ),
        "animation-evidence case",
    )?;
    summary["cases"][0]["animation_verified_invariant_ids"] =
        serde_json::json!([NATIVE_MINIMAP_ANIMATION_INVARIANT]);
    summary["cases"][0]["animation_frame_evidence"] = serde_json::json!({
        "status": "passed",
        "sampled_frame_count": 2,
        "frames": [{
            "frame_index": 0,
            "status": "passed",
            "anchors": [{
                "name": "minimap-native-viewport-top-edge",
                "status": "passed",
                "baseline_row_y": 10,
                "frame_row_y": 10
            }]
        }]
    });
    expect_err_contains(
        proof_covers_required_invariants(
            &summary,
            &["crates/gtk-lush/widgets/src/render_hold.rs".to_string()],
        ),
        "animation frame rows",
    )?;
    summary["cases"][0]["animation_frame_evidence"]["capture_mode"] = serde_json::json!("stream");
    summary["cases"][0]["animation_frame_evidence"]["mapped_intermediate_frame_count"] =
        serde_json::json!(1);
    summary["cases"][0]["animation_frame_evidence"]["max_sample_skew_ms"] = serde_json::json!(80);
    summary["cases"][0]["animation_frame_evidence"]["max_sample_skew_observed_ms"] =
        serde_json::json!(12);
    summary["cases"][0]["animation_frame_evidence"]["frames"][0]["mapped_sample_elapsed_ms"] =
        serde_json::json!(48);
    summary["cases"][0]["animation_frame_evidence"]["frames"][0]["sample_skew_ms"] =
        serde_json::json!(12);
    summary["cases"][0]["animation_frame_evidence"]["frames"][0]["sidebar_phase"] =
        serde_json::json!("intermediate");

    let valid_animation = summary["cases"][0]["animation_frame_evidence"].clone();
    for invalid in invalid_animation_evidence_cases(&valid_animation) {
        summary["cases"][0]["animation_frame_evidence"] = invalid;
        expect_err_contains(
            proof_covers_required_invariants(
                &summary,
                &["crates/gtk-lush/widgets/src/render_hold.rs".to_string()],
            ),
            "animation frame rows",
        )?;
    }
    summary["cases"][0]["animation_frame_evidence"] = valid_animation.clone();
    proof_covers_required_invariants(
        &summary,
        &["crates/gtk-lush/widgets/src/render_hold.rs".to_string()],
    )?;
    expect_err_contains(
        proof_covers_required_invariants(
            &summary,
            &["crates/lushtext-ui/src/ui/font_zoom.rs".to_string()],
        ),
        "did not animation-verify",
    )?;
    summary["animation_verified_invariant_ids"] = serde_json::json!([
        NATIVE_MINIMAP_ANIMATION_INVARIANT,
        MINIMAP_ZOOM_ANIMATION_INVARIANT
    ]);
    summary["cases"][0]["animation_verified_invariant_ids"] = serde_json::json!([
        NATIVE_MINIMAP_ANIMATION_INVARIANT,
        MINIMAP_ZOOM_ANIMATION_INVARIANT
    ]);
    summary["cases"][0]["animation_frame_evidence"]["frames"][0]["transition_phase"] =
        serde_json::json!("intermediate");
    proof_covers_required_invariants(
        &summary,
        &[
            "crates/lushtext-ui/src/ui/font_zoom.rs".to_string(),
            "crates/lushtext-ui/src/ui/theme.rs".to_string(),
            "resources/style/style.css".to_string(),
            "crates/lushtext-ui/src/ui/editor_page/overscroll.rs".to_string(),
        ],
    )?;
    expect_err_contains(
        proof_covers_required_invariants(
            &summary,
            &["crates/lushtext-ui/src/ui/window/imp.rs".to_string()],
        ),
        "workspace-sidebar animation matrix",
    )?;
    let pixel_anchor_evidence = summary["cases"][0]["pixel_anchor_evidence"].clone();
    let final_geometry = summary["cases"][0]["final_geometry"].clone();
    summary["cases"] = Value::Array(
        WORKSPACE_SIDEBAR_ANIMATION_CASE_IDS
            .iter()
            .map(|case_id| {
                serde_json::json!({
                    "case_id": case_id,
                    "status": "passed",
                    "pixel_verified_invariant_ids": [NATIVE_MINIMAP_HIGHLIGHT_INVARIANT],
                    "animation_verified_invariant_ids": [NATIVE_MINIMAP_ANIMATION_INVARIANT],
                    "pixel_anchor_evidence": pixel_anchor_evidence.clone(),
                    "animation_frame_evidence": valid_animation.clone(),
                    "final_geometry": final_geometry.clone(),
                })
            })
            .collect(),
    );
    summary["case_count"] = serde_json::json!(WORKSPACE_SIDEBAR_ANIMATION_CASE_IDS.len());
    summary["passed"] = serde_json::json!(WORKSPACE_SIDEBAR_ANIMATION_CASE_IDS.len());
    proof_covers_required_invariants(
        &summary,
        &["crates/lushtext-ui/src/ui/window/imp.rs".to_string()],
    )?;
    expect_err_contains(proof_has_rust_engine_metadata(&summary), "engine metadata")?;
    summary["engine"] = serde_json::json!({
        "name": "python-visual-oracle",
        "authoritative": false,
    });
    expect_err_contains(
        proof_has_rust_engine_metadata(&summary),
        "not cargo-gtk-proof",
    )?;
    summary["engine"] = serde_json::json!({
        "name": "cargo-gtk-proof",
        "authoritative": true,
        "tool_version": "0.0.0",
    });
    expect_err_contains(proof_has_rust_engine_metadata(&summary), "schema_version")?;
    summary["schema_version"] = serde_json::json!(1);
    expect_err_contains(proof_has_rust_engine_metadata(&summary), "scenario_source")?;
    summary["scenario_source"] = serde_json::json!({
        "scenario_dir": "scripts/visual-geometry-scenarios",
        "manifest_count": 1,
        "expanded_case_count": 1,
    });
    proof_has_rust_engine_metadata(&summary)?;

    let skipped = serde_json::json!({
        "status": "passed",
        "case_count": 1,
        "passed": 0,
        "failed": 0,
        "skipped": 1
    });
    expect_err_contains(proof_is_verified(&skipped), "skipped")?;
    Ok(())
}

/// Return the visual-sensitive changed files for the current branch/worktree.
pub(crate) fn query_required(
    base_ref: Option<&str>,
    repo_root: Option<&Path>,
) -> Result<Vec<String>, String> {
    let root = repo_root.map_or_else(default_repo_root, Path::to_path_buf);
    Ok(changed_files(base_ref, &root)?
        .into_iter()
        .filter(|path| is_visual_sensitive(path))
        .collect())
}

/// Evaluate whether the current proof artifacts satisfy the visual-proof policy.
///
/// Visual-sensitive diffs require a current Rust-engine proof unless the caller
/// explicitly relaxes that requirement for diagnostic-only runs.
pub(crate) fn check_policy(
    artifact_dir: &Path,
    base_ref: Option<&str>,
    require_rust_engine: bool,
    repo_root: Option<&Path>,
) -> PolicyOutcome {
    let root = repo_root.map_or_else(default_repo_root, Path::to_path_buf);
    let visual_changes = match query_required(base_ref, Some(&root)) {
        Ok(changed) => changed,
        Err(detail) => {
            return PolicyOutcome { ok: false, detail };
        }
    };
    if visual_changes.is_empty() {
        return PolicyOutcome {
            ok: true,
            detail: "No local visual-sensitive changes require visual geometry proof.".to_string(),
        };
    }

    let summary_path = artifact_dir.join("summary.json");
    let summary = match read_summary(&summary_path) {
        Ok(summary) => summary,
        Err(error) => {
            return PolicyOutcome {
                ok: false,
                detail: visual_failure_detail(
                    "Visual-sensitive changes require same-session visual geometry proof.",
                    &visual_changes,
                    &format!(
                        "{error}\nRun `invowk cmd smoke visual-geometry` and rerun this check."
                    ),
                    &summary_path,
                ),
            };
        }
    };

    let detail = proof_is_verified(&summary)
        .and_then(|detail| {
            proof_matches_current_changes(&summary, &visual_changes, &root)
                .map(|match_detail| format!("{detail}; {match_detail}"))
        })
        .and_then(|detail| {
            proof_covers_required_invariants(&summary, &visual_changes)
                .map(|coverage_detail| format!("{detail}; {coverage_detail}"))
        })
        .and_then(|detail| {
            if require_rust_engine {
                proof_has_rust_engine_metadata(&summary)
                    .map(|engine_detail| format!("{detail}; {engine_detail}"))
            } else {
                Ok(detail)
            }
        });

    match detail {
        Ok(detail) => PolicyOutcome {
            ok: true,
            detail: format!("{detail}: {}", summary_path.display()),
        },
        Err(detail) => PolicyOutcome {
            ok: false,
            detail: visual_failure_detail(
                "Visual-sensitive changes require a passing visual geometry proof.",
                &visual_changes,
                &detail,
                &summary_path,
            ),
        },
    }
}

/// Build the current visual-sensitive diff metadata recorded in proof summaries.
pub(crate) fn current_visual_proof_policy_metadata(
    base_ref: Option<&str>,
) -> Result<Value, String> {
    let root = default_repo_root();
    let visual_changes: Vec<String> = changed_files(base_ref, &root)?
        .into_iter()
        .filter(|path| is_visual_sensitive(path))
        .collect();
    Ok(serde_json::json!({
        "schema_version": crate::model::SUPPORTED_SCHEMA_VERSION,
        "visual_sensitive_changes": visual_changes,
        "changed_files_digest": visual_change_fingerprint(&visual_changes, &root)?,
    }))
}

fn proof_has_rust_engine_metadata(summary: &Value) -> Result<String, String> {
    let Some(engine) = summary.get("engine").and_then(Value::as_object) else {
        return Err(
            "summary has no Rust proof engine metadata; rerun Rust visual geometry smoke"
                .to_string(),
        );
    };
    if engine.get("name").and_then(Value::as_str) != Some("cargo-gtk-proof") {
        return Err("summary engine is not cargo-gtk-proof Rust proof".to_string());
    }
    if engine.get("authoritative").and_then(Value::as_bool) != Some(true) {
        return Err("summary Rust engine metadata is not authoritative".to_string());
    }
    if !summary.get("schema_version").is_some_and(Value::is_u64) {
        return Err("summary has no supported schema_version".to_string());
    }
    if summary.get("scenario_source").is_none_or(Value::is_null) {
        return Err("summary has no scenario_source metadata".to_string());
    }
    Ok("summary identifies authoritative Rust proof engine".to_string())
}

fn assert_eq_detail<T>(left: &[T], right: &[T], detail: &str) -> Result<(), String>
where
    T: Eq + std::fmt::Debug,
{
    if left == right {
        Ok(())
    } else {
        Err(format!("{detail}: left={left:?} right={right:?}"))
    }
}

fn expect_err_contains(result: Result<String, String>, needle: &str) -> Result<(), String> {
    match result {
        Ok(detail) => Err(format!(
            "expected error containing {needle:?}, got ok: {detail}"
        )),
        Err(detail) if detail.contains(needle) => Ok(()),
        Err(detail) => Err(format!(
            "expected error containing {needle:?}, got: {detail}"
        )),
    }
}

fn invalid_animation_evidence_cases(valid: &Value) -> Vec<Value> {
    let mut screenshot = valid.clone();
    screenshot["capture_mode"] = serde_json::json!("screenshot");
    let mut no_intermediate = valid.clone();
    no_intermediate["mapped_intermediate_frame_count"] = serde_json::json!(0);
    let mut stale_skew = valid.clone();
    stale_skew["max_sample_skew_observed_ms"] = serde_json::json!(120);
    let mut unmapped_frame = valid.clone();
    unmapped_frame["frames"][0]["mapped_sample_elapsed_ms"] = Value::Null;
    let mut missing_anchor = valid.clone();
    missing_anchor["frames"][0]["anchors"] = serde_json::json!([]);
    vec![
        screenshot,
        no_intermediate,
        stale_skew,
        unmapped_frame,
        missing_anchor,
    ]
}

fn visual_failure_detail(
    heading: &str,
    visual_changes: &[String],
    detail: &str,
    summary_path: &Path,
) -> String {
    let mut lines = vec![heading.to_string(), "Changed files:".to_string()];
    lines.extend(visual_changes.iter().map(|path| format!("  - {path}")));
    let required = required_invariants_for_changes(visual_changes);
    if !required.is_empty() {
        lines.push(format!(
            "Required pixel invariants: {}",
            required.join(", ")
        ));
    }
    lines.push(detail.to_string());
    lines.push(format!("Artifact summary: {}", summary_path.display()));
    lines.join("\n")
}

fn read_summary(path: &Path) -> Result<Value, String> {
    let value = read_json_value(path, "visual geometry summary")?;
    if value.is_object() {
        Ok(value)
    } else {
        Err(format!(
            "visual geometry summary is not an object: {}",
            path.display()
        ))
    }
}

fn proof_is_verified(summary: &Value) -> Result<String, String> {
    let status = summary.get("status").and_then(Value::as_str);
    let case_count = summary.get("case_count").and_then(Value::as_i64);
    let passed = summary.get("passed").and_then(Value::as_i64);
    let failed = summary.get("failed").and_then(Value::as_i64);
    let skipped = summary.get("skipped").and_then(Value::as_i64);
    if status != Some("passed") {
        return Err(format!("summary status is {status:?}, not 'passed'"));
    }
    if case_count.is_none_or(|count| count <= 0) {
        return Err("summary has no executed visual geometry cases".to_string());
    }
    if failed.is_some_and(|count| count != 0) {
        return Err(format!("summary reports failed cases: {failed:?}"));
    }
    if skipped.is_some_and(|count| count != 0) {
        return Err(format!(
            "summary reports skipped cases: {skipped:?}; skipped coverage is not proof"
        ));
    }
    if passed.is_none_or(|count| count <= 0) {
        return Err("summary reports no passing visual geometry cases".to_string());
    }
    if summary
        .get("case_filter")
        .is_some_and(|filter| !filter.is_null())
    {
        return Err("filtered visual geometry runs do not satisfy visual proof policy".to_string());
    }
    Ok("visual geometry proof summary passed".to_string())
}

fn proof_matches_current_changes(
    summary: &Value,
    visual_changes: &[String],
    root: &Path,
) -> Result<String, String> {
    let Some(metadata) = summary
        .get("visual_proof_policy")
        .and_then(Value::as_object)
    else {
        return Err(
            "summary has no current-diff fingerprint; rerun visual geometry smoke".to_string(),
        );
    };
    let Some(recorded_digest) = metadata.get("changed_files_digest").and_then(Value::as_str) else {
        return Err("summary has no changed-files digest; rerun visual geometry smoke".to_string());
    };
    let current_digest = visual_change_fingerprint(visual_changes, root)?;
    if current_digest != recorded_digest {
        return Err(
            "summary changed-files digest does not match current visual-sensitive diff; rerun visual geometry smoke"
                .to_string(),
        );
    }
    Ok("summary matches current visual-sensitive diff".to_string())
}

fn proof_covers_required_invariants(
    summary: &Value,
    visual_changes: &[String],
) -> Result<String, String> {
    let required = required_invariants_for_changes(visual_changes);
    if required.is_empty() {
        return proof_covers_required_animation_invariants(summary, visual_changes);
    }
    let Some(verified) = string_array(summary.get("pixel_verified_invariant_ids")) else {
        return Err(
            "summary has no pixel_verified_invariant_ids; rerun visual geometry smoke".to_string(),
        );
    };
    let missing: Vec<_> = required
        .iter()
        .filter(|required| !verified.contains(*required))
        .cloned()
        .collect();
    if !missing.is_empty() {
        return Err(format!(
            "summary did not pixel-verify required visual invariant ids: {}",
            missing.join(", ")
        ));
    }
    proof_has_required_case_evidence(summary, &required)?;
    let animation_detail = proof_covers_required_animation_invariants(summary, visual_changes)?;
    Ok(format!(
        "summary pixel-verified required visual invariant ids: {}; {animation_detail}",
        required.join(", ")
    ))
}

fn proof_covers_required_animation_invariants(
    summary: &Value,
    visual_changes: &[String],
) -> Result<String, String> {
    let required = required_animation_invariants_for_changes(visual_changes);
    if required.is_empty() {
        return Ok("no animation-frame invariants required by current diff".to_string());
    }
    let Some(verified) = string_array(summary.get("animation_verified_invariant_ids")) else {
        return Err(
            "summary has no animation_verified_invariant_ids; rerun visual geometry smoke with animation sampling"
                .to_string(),
        );
    };
    let missing: Vec<_> = required
        .iter()
        .filter(|required| !verified.contains(*required))
        .cloned()
        .collect();
    if !missing.is_empty() {
        return Err(format!(
            "summary did not animation-verify required visual invariant ids: {}",
            missing.join(", ")
        ));
    }
    proof_has_required_animation_case_evidence(summary, &required)?;
    let mut details = vec![format!(
        "summary animation-verified required visual invariant ids: {}",
        required.join(", ")
    )];
    if workspace_sidebar_animation_matrix_required(visual_changes) {
        details.push(proof_has_workspace_sidebar_animation_matrix(summary)?);
    }
    Ok(details.join("; "))
}

fn proof_has_required_case_evidence(
    summary: &Value,
    required: &[String],
) -> Result<String, String> {
    let Some(cases) = summary.get("cases").and_then(Value::as_array) else {
        return Err(
            "summary has no case rows with pixel evidence; rerun visual geometry smoke".to_string(),
        );
    };
    for invariant_id in required {
        let matching_cases: Vec<_> = cases
            .iter()
            .filter(|case| {
                case.get("status").and_then(Value::as_str) == Some("passed")
                    && string_array(case.get("pixel_verified_invariant_ids"))
                        .is_some_and(|ids| ids.contains(invariant_id))
            })
            .collect();
        if matching_cases.is_empty() {
            return Err(format!(
                "summary has no passing pixel-evidence case for {invariant_id}"
            ));
        }
        if !matching_cases
            .iter()
            .any(|case| case_has_actionable_pixel_evidence(case))
        {
            return Err(format!(
                "summary case for {invariant_id} lacks pixel rows or final geometry"
            ));
        }
    }
    Ok("required visual invariant cases include pixel rows and final geometry".to_string())
}

fn proof_has_required_animation_case_evidence(
    summary: &Value,
    required: &[String],
) -> Result<String, String> {
    let Some(cases) = summary.get("cases").and_then(Value::as_array) else {
        return Err(
            "summary has no case rows with animation evidence; rerun visual geometry smoke"
                .to_string(),
        );
    };
    for invariant_id in required {
        let matching_cases: Vec<_> = cases
            .iter()
            .filter(|case| {
                case.get("status").and_then(Value::as_str) == Some("passed")
                    && string_array(case.get("animation_verified_invariant_ids"))
                        .is_some_and(|ids| ids.contains(invariant_id))
            })
            .collect();
        if matching_cases.is_empty() {
            return Err(format!(
                "summary has no passing animation-evidence case for {invariant_id}"
            ));
        }
        if !matching_cases
            .iter()
            .any(|case| case_has_actionable_animation_evidence(case))
        {
            return Err(format!(
                "summary case for {invariant_id} lacks animation frame rows"
            ));
        }
    }
    Ok("required visual animation cases include sampled frame rows".to_string())
}

fn proof_has_workspace_sidebar_animation_matrix(summary: &Value) -> Result<String, String> {
    let Some(cases) = summary.get("cases").and_then(Value::as_array) else {
        return Err(
            "summary has no workspace-sidebar animation matrix cases; rerun visual geometry smoke"
                .to_string(),
        );
    };
    for case_id in WORKSPACE_SIDEBAR_ANIMATION_CASE_IDS {
        let Some(case) = cases
            .iter()
            .find(|case| case.get("case_id").and_then(Value::as_str) == Some(case_id))
        else {
            return Err(format!(
                "summary is missing workspace-sidebar animation matrix case {case_id}"
            ));
        };
        if case.get("status").and_then(Value::as_str) != Some("passed") {
            return Err(format!(
                "workspace-sidebar animation matrix case {case_id} did not pass"
            ));
        }
        if !string_array(case.get("pixel_verified_invariant_ids")).is_some_and(|ids| {
            ids.iter()
                .any(|id| id == NATIVE_MINIMAP_HIGHLIGHT_INVARIANT)
        }) || !case_has_actionable_pixel_evidence(case)
        {
            return Err(format!(
                "workspace-sidebar animation matrix case {case_id} lacks pixel evidence"
            ));
        }
        if !string_array(case.get("animation_verified_invariant_ids")).is_some_and(|ids| {
            ids.iter()
                .any(|id| id == NATIVE_MINIMAP_ANIMATION_INVARIANT)
        }) || !case_has_actionable_animation_evidence(case)
        {
            return Err(format!(
                "workspace-sidebar animation matrix case {case_id} lacks animation frame rows"
            ));
        }
    }
    Ok(format!(
        "workspace-sidebar animation matrix verified {} cases",
        WORKSPACE_SIDEBAR_ANIMATION_CASE_IDS.len()
    ))
}

fn case_has_actionable_pixel_evidence(case: &Value) -> bool {
    let Some(evidence) = case.get("pixel_anchor_evidence").and_then(Value::as_array) else {
        return false;
    };
    if evidence.is_empty() || !case.get("final_geometry").is_some_and(Value::is_object) {
        return false;
    }
    evidence.iter().any(|row| {
        let has = |field: &str| row.get(field).is_some_and(|value| !value.is_null());
        // A before/after anchor compares two detections; a reference anchor
        // compares one after detection with the app's reported row.
        row.is_object() && has("after_row_y") && (has("before_row_y") || has("reference_top_y"))
    })
}

fn case_has_actionable_animation_evidence(case: &Value) -> bool {
    let Some(evidence) = case
        .get("animation_frame_evidence")
        .and_then(Value::as_object)
    else {
        return false;
    };
    if evidence.get("status").and_then(Value::as_str) != Some("passed")
        || evidence.get("capture_mode").and_then(Value::as_str) != Some("stream")
        || !positive_i64(evidence.get("sampled_frame_count"))
        || !positive_i64(evidence.get("mapped_intermediate_frame_count"))
    {
        return false;
    }
    let Some(max_skew) = evidence.get("max_sample_skew_ms").and_then(Value::as_i64) else {
        return false;
    };
    let Some(observed_skew) = evidence
        .get("max_sample_skew_observed_ms")
        .and_then(Value::as_i64)
    else {
        return false;
    };
    if observed_skew > max_skew {
        return false;
    }
    let Some(frames) = evidence.get("frames").and_then(Value::as_array) else {
        return false;
    };
    let mut has_mapped_intermediate_anchor = false;
    for frame in frames {
        if frame.get("status").and_then(Value::as_str) != Some("passed")
            || frame
                .get("mapped_sample_elapsed_ms")
                .is_none_or(Value::is_null)
        {
            return false;
        }
        let Some(sample_skew) = frame.get("sample_skew_ms").and_then(Value::as_i64) else {
            return false;
        };
        if sample_skew > max_skew {
            return false;
        }
        let has_passed_anchor = frame
            .get("anchors")
            .and_then(Value::as_array)
            .is_some_and(|anchors| anchors.iter().any(anchor_passed_with_rows));
        if (frame.get("sidebar_phase").and_then(Value::as_str) == Some("intermediate")
            || frame.get("transition_phase").and_then(Value::as_str) == Some("intermediate"))
            && has_passed_anchor
        {
            has_mapped_intermediate_anchor = true;
        }
    }
    has_mapped_intermediate_anchor
}

fn anchor_passed_with_rows(anchor: &Value) -> bool {
    anchor.get("status").and_then(Value::as_str) == Some("passed")
        && anchor
            .get("baseline_row_y")
            .is_some_and(|value| !value.is_null())
        && anchor
            .get("frame_row_y")
            .is_some_and(|value| !value.is_null())
}

fn positive_i64(value: Option<&Value>) -> bool {
    value.and_then(Value::as_i64).is_some_and(|value| value > 0)
}

fn string_array(value: Option<&Value>) -> Option<Vec<String>> {
    value.and_then(Value::as_array).map(|items| {
        items
            .iter()
            .filter_map(|item| item.as_str().map(ToOwned::to_owned))
            .collect()
    })
}

pub(crate) fn is_visual_sensitive(path: &str) -> bool {
    let normalized = path.replace('\\', "/");
    VISUAL_SENSITIVE_EXACT.contains(&normalized.as_str())
        || VISUAL_SENSITIVE_PREFIXES
            .iter()
            .any(|prefix| normalized.starts_with(prefix))
        || VISUAL_SENSITIVE_SUFFIXES
            .iter()
            .any(|suffix| normalized.ends_with(suffix))
        || workspace_tree_row_anchor_path(&normalized)
        || first_frame_shell_path(&normalized)
}

fn required_invariants_for_changes(paths: &[String]) -> Vec<String> {
    let mut required = Vec::new();
    for path in paths.iter().map(|item| item.replace('\\', "/")) {
        if (path.starts_with(NATIVE_MINIMAP_ROLE_HOME_PREFIX)
            || path == "crates/gtk-lush/widgets/src/render_hold.rs"
            || path == "crates/lushtext-ui/src/ui/window/actions.rs"
            || path.starts_with(SHELL_GEOMETRY_ROLE_HOME_PREFIX)
            || path == "crates/lushtext-ui/src/ui/window/imp.rs"
            || path == "crates/lushtext-ui/src/ui/automation.rs"
            || path == "crates/lushtext-model/src/automation/mod.rs"
            || path == "resources/style/style.css"
            || path == "scripts/check-visual-proof-policy.py"
            || path == "scripts/lushtext-automation.py"
            || path.starts_with("crates/cargo-gtk-proof/src/")
            || path.starts_with("scripts/visual-geometry-scenarios/minimap-sidebar-"))
            && !required
                .iter()
                .any(|item| item == NATIVE_MINIMAP_HIGHLIGHT_INVARIANT)
        {
            required.push(NATIVE_MINIMAP_HIGHLIGHT_INVARIANT.to_string());
        }
        if workspace_tree_row_anchor_path(&path)
            && !required
                .iter()
                .any(|item| item == WORKSPACE_TREE_ROW_ANCHORS_INVARIANT)
        {
            required.push(WORKSPACE_TREE_ROW_ANCHORS_INVARIANT.to_string());
        }
        if first_frame_shell_path(&path)
            && !required
                .iter()
                .any(|item| item == FIRST_FRAME_SHELL_INVARIANT)
        {
            required.push(FIRST_FRAME_SHELL_INVARIANT.to_string());
        }
        if minimap_zoom_path(&path) && !required.iter().any(|item| item == MINIMAP_ZOOM_INVARIANT) {
            required.push(MINIMAP_ZOOM_INVARIANT.to_string());
        }
    }
    required.sort();
    required
}

/// Whether `path` can alter font zoom scaling, minimap width capping, or hinted glyph metrics.
fn minimap_zoom_path(path: &str) -> bool {
    path.starts_with(FONT_ZOOM_PREFIX)
        || path.starts_with(ZOOM_ROLE_HOME_PREFIX)
        || path.starts_with(NATIVE_MINIMAP_ROLE_HOME_PREFIX)
        || path.starts_with(CLIP_BIN_PREFIX)
        || path.starts_with("crates/cargo-gtk-proof/src/")
        || MINIMAP_ZOOM_EXACT.contains(&path)
}

/// Whether `path` can change what the staged window's first frame draws.
fn first_frame_shell_path(path: &str) -> bool {
    path.starts_with(WINDOW_COMPOSITION_ROLE_HOME_PREFIX)
        || path.starts_with(CLIP_BIN_PREFIX)
        || path.starts_with(FIRST_FRAME_SHELL_SCENARIO_PREFIX)
        || FIRST_FRAME_SHELL_EXACT.contains(&path)
}

/// Whether `path` can move the workspace sidebar's rendered rows.
fn workspace_tree_row_anchor_path(path: &str) -> bool {
    path.starts_with(WORKSPACE_TREE_SLICE_BIN_PREFIX)
        || path.starts_with(WORKSPACE_TREE_REVEAL_SCENARIO_PREFIX)
        || WORKSPACE_TREE_ROW_ANCHOR_EXACT.contains(&path)
}

fn required_animation_invariants_for_changes(paths: &[String]) -> Vec<String> {
    let mut required = Vec::new();
    for path in paths.iter().map(|item| item.replace('\\', "/")) {
        if (path == "crates/lushtext-ui/src/ui/editor_page/imp.rs"
            || path.starts_with(NATIVE_MINIMAP_ROLE_HOME_PREFIX)
            || path == "crates/gtk-lush/widgets/src/render_hold.rs"
            || path == "crates/lushtext-ui/src/ui/editor_page/overscroll.rs"
            || path == "crates/lushtext-ui/src/ui/window/actions.rs"
            || path.starts_with(SHELL_GEOMETRY_ROLE_HOME_PREFIX)
            || path == "crates/lushtext-ui/src/ui/window/imp.rs"
            || path == "crates/lushtext-ui/src/ui/automation.rs"
            || path == "crates/lushtext-model/src/automation/mod.rs"
            || path == "scripts/check-visual-proof-policy.py"
            || path == "scripts/lushtext-automation.py"
            || path.starts_with("crates/cargo-gtk-proof/src/")
            || path.starts_with("scripts/visual-geometry-scenarios/minimap-sidebar-"))
            && !required
                .iter()
                .any(|item| item == NATIVE_MINIMAP_ANIMATION_INVARIANT)
        {
            required.push(NATIVE_MINIMAP_ANIMATION_INVARIANT.to_string());
        }
        if (minimap_zoom_path(&path)
            || path == "crates/lushtext-ui/src/ui/editor_page/imp.rs"
            || path == "crates/lushtext-ui/src/ui/editor_page/overscroll.rs"
            || path == "crates/lushtext-ui/src/ui/editor_page/restyle.rs"
            || path == "scripts/visual-geometry-scenarios/minimap-zoom-invariants.json")
            && !required
                .iter()
                .any(|item| item == MINIMAP_ZOOM_ANIMATION_INVARIANT)
        {
            required.push(MINIMAP_ZOOM_ANIMATION_INVARIANT.to_string());
        }
    }
    required.sort();
    required
}

fn workspace_sidebar_animation_matrix_required(paths: &[String]) -> bool {
    paths
        .iter()
        .map(|item| item.replace('\\', "/"))
        .any(|path| {
            path == "crates/lushtext-ui/src/ui/window/actions.rs"
                || path == "crates/lushtext-ui/src/ui/window/imp.rs"
                || path.starts_with(SHELL_GEOMETRY_ROLE_HOME_PREFIX)
                || path == "scripts/check-visual-proof-policy.py"
                || path
                    == "scripts/visual-geometry-scenarios/minimap-sidebar-workspace-animation.json"
                || path.starts_with("crates/cargo-gtk-proof/src/")
        })
}

fn visual_change_fingerprint(paths: &[String], root: &Path) -> Result<String, String> {
    let mut entries = Vec::new();
    let mut sorted = paths
        .iter()
        .map(|path| path.replace('\\', "/"))
        .collect::<Vec<_>>();
    sorted.sort();
    sorted.dedup();
    for path in sorted {
        let absolute = root.join(&path);
        let mut entry = serde_json::json!({ "path": path });
        if absolute.is_file() {
            match hash_file_sha256(&absolute) {
                Ok((size, digest)) => {
                    entry["state"] = serde_json::json!("file");
                    entry["size"] = serde_json::json!(size);
                    entry["sha256"] = serde_json::json!(digest);
                }
                Err(error) => {
                    entry["state"] = serde_json::json!("error");
                    entry["error"] = serde_json::json!(error.kind().to_string());
                }
            }
        } else if absolute.exists() {
            entry["state"] = serde_json::json!("non-file");
        } else {
            entry["state"] = serde_json::json!("missing");
        }
        entries.push(entry);
    }
    let encoded = serde_json::to_vec(&entries).map_err(|error| error.to_string())?;
    Ok(hex_sha256(&encoded))
}

fn hash_file_sha256(path: &Path) -> Result<(u64, String), std::io::Error> {
    let mut file = fs::File::open(path)?;
    let mut hasher = Sha256::new();
    let mut size = 0u64;
    let mut buffer = vec![0u8; 64 * 1024];
    loop {
        let count = file.read(&mut buffer)?;
        if count == 0 {
            break;
        }
        size += u64::try_from(count).unwrap_or(0);
        hasher.update(&buffer[..count]);
    }
    let digest = hasher.finalize();
    Ok((
        size,
        digest.iter().map(|byte| format!("{byte:02x}")).collect(),
    ))
}

fn hex_sha256(data: &[u8]) -> String {
    let digest = Sha256::digest(data);
    digest.iter().map(|byte| format!("{byte:02x}")).collect()
}

fn changed_files(base_ref: Option<&str>, root: &Path) -> Result<Vec<String>, String> {
    use std::collections::BTreeSet;

    let working = status_changed_files(root)?;
    if let Some(base_ref) = base_ref.filter(|value| !value.is_empty()) {
        let mut union: BTreeSet<String> = working.into_iter().collect();
        union.extend(base_ref_changed_files(base_ref, root)?);
        return Ok(union.into_iter().collect());
    }
    if let Ok(base_ref) = std::env::var("GITHUB_BASE_REF")
        && !base_ref.is_empty()
    {
        for candidate in [format!("origin/{base_ref}"), base_ref] {
            if run_git_checked(
                &[
                    "rev-parse",
                    "--verify",
                    "--quiet",
                    &format!("{candidate}^{{commit}}"),
                ],
                root,
            )
            .is_ok()
            {
                let mut union: BTreeSet<String> = working.into_iter().collect();
                union.extend(base_ref_changed_files(&candidate, root)?);
                return Ok(union.into_iter().collect());
            }
        }
    }
    Ok(working)
}

fn base_ref_changed_files(base_ref: &str, root: &Path) -> Result<Vec<String>, String> {
    run_git_checked(
        &[
            "rev-parse",
            "--verify",
            "--quiet",
            &format!("{base_ref}^{{commit}}"),
        ],
        root,
    )
    .map_err(|_| {
        format!("Visual proof policy failed: base ref '{base_ref}' could not be resolved.")
    })?;

    if run_git_checked(&["merge-base", base_ref, "HEAD"], root).is_ok() {
        run_git_checked(
            &[
                "diff",
                "--name-only",
                "--no-renames",
                &format!("{base_ref}...HEAD"),
            ],
            root,
        )
    } else {
        run_git_checked(
            &["diff", "--name-only", "--no-renames", base_ref, "HEAD"],
            root,
        )
    }
}

fn status_changed_files(root: &Path) -> Result<Vec<String>, String> {
    if !root.join(".git").exists() {
        return Ok(Vec::new());
    }
    let stdout = run_git_raw(
        &["status", "--porcelain=v1", "--untracked-files=all", "-z"],
        root,
    )?;
    Ok(parse_git_status_z(&stdout))
}

fn parse_git_status_z(stdout: &[u8]) -> Vec<String> {
    let mut files = Vec::new();
    let mut entries = stdout.split(|&byte| byte == 0);
    while let Some(entry) = entries.next() {
        if entry.len() < 4 || entry[2] != b' ' {
            continue;
        }
        let status_x = entry[0];
        let status_y = entry[1];
        let path = String::from_utf8_lossy(&entry[3..]).into_owned();
        if !path.is_empty() {
            files.push(path);
        }
        if (matches!(status_x, b'R' | b'C') || matches!(status_y, b'R' | b'C'))
            && let Some(orig) = entries.next()
        {
            let orig_path = String::from_utf8_lossy(orig).into_owned();
            if !orig_path.is_empty() {
                files.push(orig_path);
            }
        }
    }
    files.sort();
    files.dedup();
    files
}

fn canonical_or_raw(path: &Path) -> PathBuf {
    fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf())
}

fn run_git_raw(args: &[&str], root: &Path) -> Result<Vec<u8>, String> {
    let canonical_root = canonical_or_raw(root);
    let mut cmd = Command::new("git");
    cmd.arg("-c")
        .arg(format!("safe.directory={}", root.display()));
    if canonical_root != root {
        cmd.arg("-c")
            .arg(format!("safe.directory={}", canonical_root.display()));
    }
    cmd.args(args).current_dir(root);
    for var in [
        "GIT_DIR",
        "GIT_WORK_TREE",
        "GIT_COMMON_DIR",
        "GIT_OBJECT_DIRECTORY",
        "GIT_ALTERNATE_OBJECT_DIRECTORIES",
        "GIT_PREFIX",
    ] {
        cmd.env_remove(var);
    }
    if canonical_root != canonical_or_raw(&default_repo_root()) {
        cmd.env_remove("GIT_INDEX_FILE");
    }
    let output = cmd
        .output()
        .map_err(|error| format!("git {args:?} failed to run: {error}"))?;
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        return Err(format!("git {args:?} failed: {}", stderr.trim()));
    }
    Ok(output.stdout)
}

fn run_git_checked(args: &[&str], root: &Path) -> Result<Vec<String>, String> {
    let stdout = run_git_raw(args, root)?;
    Ok(String::from_utf8_lossy(&stdout)
        .lines()
        .map(str::trim_end)
        .filter(|line| !line.is_empty())
        .map(ToOwned::to_owned)
        .collect())
}

fn default_repo_root() -> PathBuf {
    canonical_or_raw(&PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../.."))
}

#[cfg(test)]
mod tests {

    /// Regression assertion for the §E3 re-key (slot 7b).
    ///
    /// `WFR-SHELL-GEOMETRY`'s role home is `ui/window/geometry/`. Before the
    /// re-key, moving the geometry code there disarmed both named pixel
    /// invariants and the sidebar animation matrix **while this gate still
    /// exited 0** — a path-keyed gate that matches nothing does not fail.
    ///
    /// `crates/cargo-gtk-proof/src/policy.rs` is the sole predicate source of
    /// truth (delegated to by `scripts/check-visual-proof-policy.py`).
    #[test]
    fn geometry_role_home_requires_the_native_minimap_invariants_and_the_sidebar_matrix() {
        let moved = vec![
            "crates/lushtext-ui/src/ui/window/geometry/mod.rs".to_string(),
            "crates/lushtext-ui/src/ui/window/geometry/execution.rs".to_string(),
        ];
        assert_eq!(
            super::required_invariants_for_changes(&moved),
            vec![super::NATIVE_MINIMAP_HIGHLIGHT_INVARIANT.to_string()],
            "the geometry role home must require the native minimap highlight invariant"
        );
        assert_eq!(
            super::required_animation_invariants_for_changes(&moved),
            vec![super::NATIVE_MINIMAP_ANIMATION_INVARIANT.to_string()],
            "the geometry role home must require the native minimap animation invariant"
        );
        assert!(
            super::workspace_sidebar_animation_matrix_required(&moved),
            "the geometry role home must require the workspace-sidebar animation matrix"
        );
    }

    /// The re-key must stay **narrow**. A `crates/lushtext-ui/src/ui/window/`
    /// prefix would demand two pixel invariants and the sidebar animation
    /// matrix of seven subdirectories, four of them migrated role homes no
    /// predicate has ever protected. Broadening a gate to files it did not
    /// protect is a scope change, not a side effect of a rename.
    #[test]
    fn the_geometry_rekey_does_not_reach_sibling_window_role_homes() {
        let moved = vec![
            "crates/lushtext-ui/src/ui/window/focus_mode/mod.rs".to_string(),
            "crates/lushtext-ui/src/ui/window/transient_dismissal/mod.rs".to_string(),
            "crates/lushtext-ui/src/ui/window/notes/browser.rs".to_string(),
        ];
        assert!(
            super::required_invariants_for_changes(&moved).is_empty(),
            "non-geometry sibling window modules must stay exempt"
        );
    }

    #[test]
    fn minimap_zoom_paths_require_zoom_invariance() {
        for path in [
            "crates/lushtext-ui/src/ui/font_zoom.rs",
            "crates/lushtext-ui/src/ui/font_zoom/policy.rs",
            "crates/lushtext-ui/src/ui/window/zoom/execution.rs",
            "crates/lushtext-ui/src/ui/theme.rs",
            "crates/lushtext-ui/src/ui/editor_page/minimap/mod.rs",
            "crates/lushtext-ui/src/ui/editor_page/formatting.rs",
            "crates/gtk-lush/widgets/src/clip_bin/imp.rs",
            "resources/style/style.css",
            "resources/ui/editor-page.blp",
            "crates/cargo-gtk-proof/src/live.rs",
            "scripts/visual-geometry-scenarios/minimap-zoom-invariants.json",
        ] {
            assert!(is_visual_sensitive(path), "{path} must be visual-sensitive");
            assert!(
                required_invariants_for_changes(&[path.to_string()])
                    .contains(&MINIMAP_ZOOM_INVARIANT.to_string()),
                "{path} must require {MINIMAP_ZOOM_INVARIANT}"
            );
        }
        for anim_path in [
            "crates/lushtext-ui/src/ui/font_zoom.rs",
            "crates/lushtext-ui/src/ui/theme.rs",
            "resources/style/style.css",
            "crates/lushtext-ui/src/ui/editor_page/overscroll.rs",
            "crates/lushtext-ui/src/ui/editor_page/minimap/viewport_execution.rs",
            "scripts/visual-geometry-scenarios/minimap-zoom-invariants.json",
        ] {
            assert!(
                super::required_animation_invariants_for_changes(&[anim_path.to_string()])
                    .contains(&super::MINIMAP_ZOOM_ANIMATION_INVARIANT.to_string()),
                "{anim_path} must require MINIMAP_ZOOM_ANIMATION_INVARIANT"
            );
        }
    }

    /// Original test preserving exact sibling exclusion list.
    #[test]
    fn the_geometry_rekey_original_siblings_stay_clean() {
        for sibling in [
            "crates/lushtext-ui/src/ui/window/focus_mode/mod.rs",
            "crates/lushtext-ui/src/ui/window/tab_strip/mod.rs",
            "crates/lushtext-ui/src/ui/window/transient_dismissal/mod.rs",
            "crates/lushtext-ui/src/ui/window/notes/browser.rs",
        ] {
            let paths = vec![sibling.to_string()];
            assert!(
                super::required_invariants_for_changes(&paths).is_empty(),
                "{sibling} must not have been pulled into the pixel-invariant key"
            );
            assert!(
                !super::workspace_sidebar_animation_matrix_required(&paths),
                "{sibling} must not have been pulled into the animation matrix key"
            );
        }
    }

    /// The retained literal keys must survive the re-key. Both files keep
    /// protected code: `actions.rs` keeps the two toggle action bodies and
    /// `imp.rs` keeps the `size_allocate` vfunc and its template-child half.
    #[test]
    fn the_retained_actions_and_imp_keys_still_protect_their_files() {
        for retained in [
            "crates/lushtext-ui/src/ui/window/actions.rs",
            "crates/lushtext-ui/src/ui/window/imp.rs",
        ] {
            let paths = vec![retained.to_string()];
            assert_eq!(
                super::required_invariants_for_changes(&paths),
                vec![super::NATIVE_MINIMAP_HIGHLIGHT_INVARIANT.to_string()],
                "{retained} must still require the highlight invariant"
            );
            assert!(
                super::workspace_sidebar_animation_matrix_required(&paths),
                "{retained} must still require the animation matrix"
            );
        }
    }
    use super::*;

    /// Path-keyed gate coverage exercised directly by Rust unit and `--self-test`
    /// checks.
    #[test]
    fn slice_bin_sensitive_paths_require_the_workspace_tree_row_invariant() {
        for path in [
            "crates/gtk-lush/widgets/src/scroll_request.rs",
            "crates/gtk-lush/widgets/src/slice_geometry.rs",
            "crates/gtk-lush/widgets/src/viewport_slice_bin/imp.rs",
            "crates/lushtext-ui/src/ui/sidebar/workspace_section/row_factory.rs",
            "crates/lushtext-ui/src/ui/sidebar/reveal_execution.rs",
            "resources/ui/workspace-section.blp",
            "scripts/visual-geometry-scenarios/workspace-tree-reveal.json",
            "scripts/visual-geometry-scenarios/workspace-tree-reveal-at-rest.json",
        ] {
            assert!(is_visual_sensitive(path), "{path} must be visual-sensitive");
            assert!(
                required_invariants_for_changes(&[path.to_string()])
                    .contains(&WORKSPACE_TREE_ROW_ANCHORS_INVARIANT.to_string()),
                "{path} must require the workspace-tree rendered-row invariant"
            );
        }
        for path in [
            "crates/lushtext-services/src/persistence/draft_service.rs",
            "crates/lushtext-ui/src/ui/sidebar/dialogs.rs",
            "crates/lushtext-ui/src/ui/sidebar/persist_execution.rs",
            "crates/gtk-lush/widgets/src/clip_bin/mod.rs",
        ] {
            assert!(
                !required_invariants_for_changes(&[path.to_string()])
                    .contains(&WORKSPACE_TREE_ROW_ANCHORS_INVARIANT.to_string()),
                "{path} must not require the workspace-tree rendered-row invariant"
            );
        }
    }

    #[test]
    fn first_frame_shell_paths_require_the_first_frame_invariant() {
        for path in [
            "crates/lushtext-ui/src/ui/window/composition/execution.rs",
            "crates/lushtext-ui/src/ui/window/composition/policy.rs",
            "crates/gtk-lush/widgets/src/clip_bin/mod.rs",
            "crates/gtk-lush/widgets/src/clip_bin/imp.rs",
            "crates/gtk-lush/widgets/src/single_child.rs",
            "resources/ui/window.blp",
            "resources/ui/window.ui",
            "scripts/visual-geometry-scenarios/first-frame-shell.json",
        ] {
            assert!(is_visual_sensitive(path), "{path} must be visual-sensitive");
            assert!(
                required_invariants_for_changes(&[path.to_string()])
                    .contains(&FIRST_FRAME_SHELL_INVARIANT.to_string()),
                "{path} must require the first-frame-shell invariant"
            );
        }
        for path in [
            "crates/lushtext-ui/src/ui/window/construction.rs",
            "crates/lushtext-ui/src/ui/window/session_restore/policy.rs",
            "resources/ui/status-bar.blp",
        ] {
            assert!(
                !required_invariants_for_changes(&[path.to_string()])
                    .contains(&FIRST_FRAME_SHELL_INVARIANT.to_string()),
                "{path} must not require the first-frame-shell invariant"
            );
        }
    }

    #[test]
    fn reference_anchor_rows_count_as_actionable_pixel_evidence() {
        let case = serde_json::json!({
            "status": "passed",
            "pixel_anchor_evidence": [{
                "name": "workspace-revealed-row-ink",
                "mode": "after-against-reference-surface",
                "after_row_y": 210,
                "reference_top_y": 210,
                "status": "passed"
            }],
            "final_geometry": {"before": [], "after": []}
        });
        assert!(case_has_actionable_pixel_evidence(&case));
        let mut missing_reference = case;
        missing_reference["pixel_anchor_evidence"][0]["reference_top_y"] = Value::Null;
        assert!(!case_has_actionable_pixel_evidence(&missing_reference));
    }

    #[test]
    fn a_missing_summary_names_the_required_invariants() {
        let detail = visual_failure_detail(
            "heading",
            &["crates/gtk-lush/widgets/src/scroll_request.rs".to_string()],
            "missing summary",
            Path::new("build/smoke/visual-geometry/summary.json"),
        );
        assert!(
            detail.contains(WORKSPACE_TREE_ROW_ANCHORS_INVARIANT),
            "{detail}"
        );
    }

    #[test]
    fn self_tests_cover_policy_negative_cases() {
        run_self_tests().expect("policy self-tests");
    }

    /// Assert `scripts/check-visual-proof-policy.py` delegates to this module
    /// without breaking the minimap role-home invariants.
    #[test]
    fn minimap_role_home_still_requires_both_native_minimap_invariants() {
        for path in [
            "crates/lushtext-ui/src/ui/editor_page/minimap/mod.rs",
            "crates/lushtext-ui/src/ui/editor_page/minimap/policy.rs",
            "crates/lushtext-ui/src/ui/editor_page/minimap/reflow_execution.rs",
        ] {
            assert!(is_visual_sensitive(path), "{path} must be visual-sensitive");
            assert_eq!(
                required_invariants_for_changes(&[path.to_string()]),
                vec![
                    NATIVE_MINIMAP_HIGHLIGHT_INVARIANT.to_string(),
                    MINIMAP_ZOOM_INVARIANT.to_string(),
                ],
                "{path} must require both the native minimap highlight and zoom invariants"
            );
            assert_eq!(
                required_animation_invariants_for_changes(&[path.to_string()]),
                vec![
                    NATIVE_MINIMAP_ANIMATION_INVARIANT.to_string(),
                    MINIMAP_ZOOM_ANIMATION_INVARIANT.to_string(),
                ],
                "{path} must require both the native minimap and zoom animation invariants"
            );
        }
        assert!(
            is_visual_sensitive("crates/gtk-lush/widgets/src/render_hold.rs"),
            "render_hold.rs must be visual-sensitive"
        );
        assert_eq!(
            required_invariants_for_changes(&[
                "crates/gtk-lush/widgets/src/render_hold.rs".to_string()
            ]),
            vec![NATIVE_MINIMAP_HIGHLIGHT_INVARIANT.to_string()],
            "render_hold.rs must require the native minimap highlight invariant"
        );
        assert_eq!(
            required_animation_invariants_for_changes(&[
                "crates/gtk-lush/widgets/src/render_hold.rs".to_string()
            ]),
            vec![NATIVE_MINIMAP_ANIMATION_INVARIANT.to_string()],
            "render_hold.rs must require the native minimap animation invariant"
        );
    }

    #[test]
    fn changed_files_union_keeps_visual_digest_identical_across_commit() {
        let dir = tempfile::tempdir().expect("tempdir");
        let root = dir.path();
        let git = |args: &[&str]| {
            let mut cmd = Command::new("git");
            cmd.args(args).current_dir(root);
            for (key, _) in std::env::vars() {
                if key.starts_with("GIT_") {
                    cmd.env_remove(&key);
                }
            }
            cmd.env("GIT_CONFIG_GLOBAL", "/dev/null")
                .env("GIT_CONFIG_NOSYSTEM", "1");
            let status = cmd.status().expect("git");
            assert!(status.success(), "git {args:?} failed");
        };
        git(&["init", "-q"]);
        git(&["config", "user.name", "t"]);
        git(&["config", "user.email", "t@example.invalid"]);
        git(&["config", "commit.gpgsign", "false"]);
        fs::create_dir_all(root.join("resources/ui")).expect("mkdir");
        fs::write(root.join("resources/ui/a.blp"), "base\n").expect("write");
        git(&["add", "-A"]);
        git(&[
            "-c",
            "core.hooksPath=/dev/null",
            "commit",
            "-q",
            "-m",
            "base",
        ]);
        let base_sha = run_git_checked(&["rev-parse", "HEAD"], root).expect("HEAD")[0].clone();
        fs::write(root.join("resources/ui/a.blp"), "edited\n").expect("write");
        let dirty_files: Vec<String> = changed_files(Some(&base_sha), root)
            .expect("changed_files dirty")
            .into_iter()
            .filter(|p| is_visual_sensitive(p))
            .collect();
        let dirty_digest = visual_change_fingerprint(&dirty_files, root).expect("digest");
        git(&["add", "-A"]);
        git(&["-c", "core.hooksPath=/dev/null", "commit", "-q", "-m", "ui"]);
        let clean_files: Vec<String> = changed_files(Some(&base_sha), root)
            .expect("changed_files clean")
            .into_iter()
            .filter(|p| is_visual_sensitive(p))
            .collect();
        let clean_digest = visual_change_fingerprint(&clean_files, root).expect("digest");
        assert_eq!(dirty_files, vec!["resources/ui/a.blp".to_string()]);
        assert_eq!(clean_files, dirty_files);
        assert_eq!(clean_digest, dirty_digest);

        let err = changed_files(Some("refs/heads/does-not-exist"), root);
        assert!(err.is_err(), "unresolvable --base-ref must fail closed");
        let invalid_outcome = check_policy(
            &root.join("build/smoke/visual-geometry"),
            Some("refs/heads/does-not-exist"),
            false,
            Some(root),
        );
        assert!(
            !invalid_outcome.ok,
            "check_policy must fail closed on unresolvable --base-ref"
        );

        fs::create_dir_all(root.join("docs")).expect("mkdir docs");
        git(&["mv", "resources/ui/a.blp", "docs/a.blp"]);
        let moved_dirty: Vec<String> = changed_files(Some(&base_sha), root)
            .expect("moved dirty")
            .into_iter()
            .filter(|p| is_visual_sensitive(p))
            .collect();
        assert!(
            moved_dirty.contains(&"resources/ui/a.blp".to_string()),
            "renaming a visual file out of ui/ must still trigger visual proof: {moved_dirty:?}"
        );
    }

    #[test]
    fn gitless_tarball_allows_none_base_ref_and_fails_closed_with_base_ref() {
        let dir = tempfile::tempdir().expect("tempdir");
        let no_base = changed_files(None, dir.path()).expect("gitless None base_ref must succeed");
        assert!(no_base.is_empty());
        assert!(
            changed_files(Some("origin/main"), dir.path()).is_err(),
            "explicit --base-ref on gitless directory must fail closed"
        );
    }

    #[test]
    fn status_changed_files_handles_quoted_and_spaced_paths() {
        let dir = tempfile::tempdir().expect("tempdir");
        let root = dir.path();
        let git = |args: &[&str]| {
            let mut cmd = Command::new("git");
            cmd.args(args).current_dir(root);
            for (key, _) in std::env::vars() {
                if key.starts_with("GIT_") {
                    cmd.env_remove(&key);
                }
            }
            cmd.env("GIT_CONFIG_GLOBAL", "/dev/null")
                .env("GIT_CONFIG_NOSYSTEM", "1");
            let status = cmd.status().expect("git");
            assert!(status.success(), "git {args:?} failed");
        };
        git(&["init", "-q"]);
        git(&["config", "user.name", "t"]);
        git(&["config", "user.email", "t@example.invalid"]);
        git(&["config", "commit.gpgsign", "false"]);
        fs::create_dir_all(root.join("resources/ui")).expect("mkdir");
        fs::write(root.join("resources/ui/old name.blp"), "base\n").expect("write");
        git(&["add", "-A"]);
        git(&[
            "-c",
            "core.hooksPath=/dev/null",
            "commit",
            "-q",
            "-m",
            "base",
        ]);

        git(&[
            "mv",
            "resources/ui/old name.blp",
            "resources/ui/new \"quoted\".blp",
        ]);
        fs::write(root.join("resources/ui/extra \"untracked\".blp"), "x\n").expect("write");

        let changed = status_changed_files(root).expect("status_changed_files");
        assert!(
            changed.contains(&"resources/ui/old name.blp".to_string()),
            "missing unquoted old path: {changed:?}"
        );
        assert!(
            changed.contains(&"resources/ui/new \"quoted\".blp".to_string()),
            "missing unquoted new path: {changed:?}"
        );
        assert!(
            changed.contains(&"resources/ui/extra \"untracked\".blp".to_string()),
            "missing unquoted untracked path: {changed:?}"
        );
    }
}
