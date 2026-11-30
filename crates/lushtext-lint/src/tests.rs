use std::fs;

use crate::check_source_snippet;
use crate::config::{LintConfig, RuleId, RulePolicy};
use crate::{LintReport, scan_workspace, verify_policy};

fn assert_rule_fires(rel_path: &str, src: &str, expected: RuleId) {
    let config = LintConfig::default();
    let violations = check_source_snippet(rel_path, src, &config).expect("valid snippet");
    assert!(
        violations.iter().any(|v| v.rule == expected),
        "expected {expected:?}, got: {violations:?}",
    );
}

fn assert_rule_clean(rel_path: &str, src: &str, rule: RuleId) {
    let config = LintConfig::default();
    let violations = check_source_snippet(rel_path, src, &config).expect("valid snippet");
    assert!(
        violations.iter().all(|v| v.rule != rule),
        "expected no {rule:?}, got: {violations:?}",
    );
}

#[test]
fn mutable_state_bag_flags_five_cells_and_allows_enum_wrapper() {
    assert_rule_fires(
        "crates/lushtext-ui/src/ui/window/foo.rs",
        r#"
        struct FooRuntime {
            a: Cell<bool>,
            b: Rc<RefCell<u32>>,
            c: RefCell<Option<String>>,
            d: Arc<AtomicU64>,
            e: Cell<usize>,
        }
        "#,
        RuleId::MutableStateBag,
    );

    assert_rule_clean(
        "crates/lushtext-ui/src/ui/window/foo.rs",
        r#"
        struct FooRuntime {
            state: RefCell<FooState>,
            queue: Cell<usize>,
        }
        "#,
        RuleId::MutableStateBag,
    );
}

#[test]
fn imp_boxed_callbacks_resolves_recursive_type_aliases() {
    assert_rule_fires(
        "crates/lushtext-ui/src/ui/widget/imp.rs",
        r#"
        type ActionCb = Box<dyn Fn(u32)>;
        type SlotAlias = RefCell<Option<ActionCb>>;
        struct WidgetImp {
            on_action: SlotAlias,
        }
        "#,
        RuleId::ImpBoxedCallbacks,
    );

    assert_rule_clean(
        "crates/lushtext-ui/src/ui/widget/imp.rs",
        r#"
        struct WidgetImp {
            on_action: RefCell<Option<Rc<dyn Fn(u32)>>>,
        }
        "#,
        RuleId::ImpBoxedCallbacks,
    );
}

#[test]
fn kind_tagged_union_distinguishes_int_discriminants_from_wire_strs() {
    assert_rule_fires(
        "crates/lushtext-ui/src/ui/palette/item.rs",
        r#"
        pub const KIND_FILE: u8 = 1;
        "#,
        RuleId::KindTaggedUnion,
    );

    assert_rule_fires(
        "crates/lushtext-services/src/search/node.rs",
        r#"
        struct Node {
            kind: NodeKind,
            a: Option<u32>,
            b: Option<String>,
            c: Option<bool>,
        }
        "#,
        RuleId::KindTaggedUnion,
    );

    assert_rule_clean(
        "crates/lushtext-services/src/persistence/json_format.rs",
        r#"
        pub const KIND_SESSION: &str = "session";
        "#,
        RuleId::KindTaggedUnion,
    );
}

#[test]
fn boundary_primitive_units_flags_exposed_signatures_only() {
    assert_rule_fires(
        "crates/lushtext-ui/src/ui/preview.rs",
        r#"
        pub struct PreviewState {
            pub render_generation: Arc<AtomicU64>,
            pub max_lifetime: u64,
            pub max_bytes: usize,
        }
        pub fn schedule_refresh(delay_ms: u64, draft_id: String, tab_width: u32) {}
        "#,
        RuleId::BoundaryPrimitiveUnits,
    );

    assert_rule_clean(
        "crates/lushtext-ui/src/ui/preview.rs",
        r#"
        fn internal_helper() {
            let line_number: usize = 0;
            let delay_ms: u64 = 10;
            let _ = (line_number, delay_ms);
        }

        pub struct FfiWrapper {
            /// lushtext-lint: allow(boundary_primitive_units) — GTK FFI byte length.
            pub max_bytes: usize,
        }

        impl FfiWrapper {
            /// lushtext-lint: allow(boundary_primitive_units) — GTK IM contract.
            pub fn delete_surrounding(&mut self, offset: i32, n_chars: i32) -> bool {
                let _ = (offset, n_chars);
                false
            }
        }
        "#,
        RuleId::BoundaryPrimitiveUnits,
    );
}

#[test]
fn ungated_test_seams_respects_cfg_gates() {
    assert_rule_fires(
        "crates/lushtext-ui/src/ui/window/shell.rs",
        r#"
        pub struct DraftFailureSeams;
        pub fn inject_state_for_test() {}
        "#,
        RuleId::UngatedTestSeams,
    );

    assert_rule_clean(
        "crates/lushtext-ui/src/ui/window/shell.rs",
        r#"
        #[cfg(any(test, feature = "test-utils"))]
        pub fn inject_state_for_test() {}

        #[cfg(kani)]
        pub fn seed_for_test() {}
        "#,
        RuleId::UngatedTestSeams,
    );
}

#[test]
fn raw_widget_ptr_cast_flags_direct_casts_and_allows_constructors() {
    assert_rule_fires(
        "crates/lushtext-ui/src/ui/tab_strip/surfaces.rs",
        r#"
        fn record_tab(w: &Widget) -> usize {
            w.as_ptr() as usize
        }
        "#,
        RuleId::RawWidgetPtrCast,
    );

    assert_rule_clean(
        "crates/lushtext-ui/src/ui/mod.rs",
        r#"
        pub(crate) fn widget_ptr_key(w: &Widget) -> usize {
            w.as_ptr() as usize
        }
        "#,
        RuleId::RawWidgetPtrCast,
    );
}

#[test]
fn gtk_lush_state_sentinels_checks_gtk_lush_only() {
    assert_rule_fires(
        "crates/gtk-lush/widgets/src/clip.rs",
        r#"
        struct ClipState {
            pending_mode: Cell<u8>,
            active_epoch: Cell<u64>,
        }
        fn poll(generation: u64) -> bool {
            generation == u64::MAX
        }
        "#,
        RuleId::GtkLushStateSentinels,
    );

    assert_rule_clean(
        "crates/lushtext-model/src/lib.rs",
        r#"
        struct ModelBox {
            pending_mode: Cell<u8>,
            active_epoch: Cell<u64>,
        }
        fn poll(generation: u64) -> bool {
            generation == u64::MAX
        }
        "#,
        RuleId::GtkLushStateSentinels,
    );
}

#[test]
fn boundary_option_result_bool_exempts_automation_and_evidence() {
    assert_rule_fires(
        "crates/lushtext-services/src/workspace/tree.rs",
        r#"
        pub fn is_clean() -> Option<bool> { None }
        pub fn try_match() -> Result<bool, ()> { Ok(true) }
        "#,
        RuleId::BoundaryOptionResultBool,
    );

    assert_rule_clean(
        "crates/lushtext-ui/src/ui/automation.rs",
        r#"
        pub fn snapshot_ready() -> Option<bool> { Some(true) }
        "#,
        RuleId::BoundaryOptionResultBool,
    );

    assert_rule_clean(
        "crates/lushtext-ui/src/ui/window/drafts/evidence.rs",
        r#"
        pub struct DraftEvidence {
            pub clean: Option<bool>,
        }
        "#,
        RuleId::BoundaryOptionResultBool,
    );
}

#[test]
fn verify_policy_enforces_max_count_and_strict_mode() {
    let mut config = LintConfig::default();
    config.rules.insert(
        RuleId::KindTaggedUnion.as_str().to_string(),
        RulePolicy {
            max_count: 1,
            allowlist_paths: Vec::new(),
            notes: String::new(),
        },
    );
    let violations = check_source_snippet(
        "crates/lushtext-ui/src/ui/foo.rs",
        "pub const KIND_ONE: u8 = 1;",
        &config,
    )
    .expect("snippet parses");
    let report = LintReport {
        files_scanned: 1,
        violations,
    };
    assert!(verify_policy(&report, &config, false).is_ok());
    assert!(verify_policy(&report, &config, true).is_err());
}

struct TempDirGuard(std::path::PathBuf);

impl Drop for TempDirGuard {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[test]
fn scan_workspace_inherits_module_tree_test_utils_gates() {
    let temp = TempDirGuard(
        std::env::temp_dir().join(format!("lushtext-lint-tree-{}", std::process::id())),
    );
    let _ = fs::remove_dir_all(&temp.0);
    fs::create_dir_all(temp.0.join("crates/demo/src")).expect("create temp dir");
    fs::write(
        temp.0.join("crates/demo/src/lib.rs"),
        r#"
        #[cfg(feature = "test-utils")]
        pub mod test_policy;
        "#,
    )
    .expect("write lib.rs");
    fs::write(
        temp.0.join("crates/demo/src/test_policy.rs"),
        r#"
        pub fn expose_for_test() {}
        "#,
    )
    .expect("write test_policy.rs");

    let config = LintConfig::default();
    let report = scan_workspace(&temp.0, &config, &[]).expect("scan succeeds");
    assert!(
        report.violations.is_empty(),
        "gated child module must inherit #[cfg(feature = \"test-utils\")], got: {:?}",
        report.violations
    );
}

#[test]
fn cfg_attr_does_not_gate_and_compound_cfg_and_test_aliases_stay_scoped() {
    assert_rule_fires(
        "crates/lushtext-ui/src/ui/window/sample/policy.rs",
        r#"
        #[cfg_attr(kani, derive(kani::Arbitrary))]
        pub struct RestoreFacts {
            pub legacy_flag: Option<bool>,
        }
        "#,
        RuleId::BoundaryOptionResultBool,
    );

    assert_rule_clean(
        "crates/lushtext-services/src/sample.rs",
        r#"
        #[cfg(all(target_os = "linux", test))]
        pub fn helper_for_test() {}
        "#,
        RuleId::UngatedTestSeams,
    );

    assert_rule_clean(
        "crates/lushtext-services/src/sample.rs",
        r#"
        #[cfg(test)]
        mod tests {
            type usize = u8;
        }
        pub fn byte_helper(count: usize) -> usize {
            count
        }
        "#,
        RuleId::RawWidgetPtrCast,
    );

    assert_eq!(
        crate::normalize_rel_path(
            std::path::Path::new("/repo"),
            std::path::Path::new("./crates/gtk-lush/widgets/src/sample.rs"),
        ),
        "crates/gtk-lush/widgets/src/sample.rs"
    );
    assert_rule_fires(
        "crates/gtk-lush/widgets/src/sample.rs",
        r#"
        fn check_sentinel(state: u64) -> bool {
            state == u64::MAX
        }
        "#,
        RuleId::GtkLushStateSentinels,
    );
}
