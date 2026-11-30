//! AST visitor implementing all 8 deterministic policy rules for `lushtext-lint`.

use std::collections::BTreeSet;

use syn::visit::{self, Visit};
use syn::{
    Expr, ExprCast, ExprMethodCall, Fields, File, FnArg, ImplItemFn, ItemConst, ItemEnum, ItemFn,
    ItemImpl, ItemMod, ItemStruct, ItemType, Pat, PatIdent, ReturnType, Signature, TraitItemFn,
    Type, Visibility,
};

use crate::cfg_gate::{
    attrs_have_negated_test_gate, attrs_have_verification_gate, suppressed_rules,
};
use crate::config::{LintConfig, RuleId};
use crate::type_analysis::{
    AliasMap, contains_imp_boxed_callback, is_bool_type, is_boundary_visibility,
    is_integer_primitive, is_mutable_cell_field, is_option_or_result_bool, is_raw_generation_type,
    is_string_primitive, line_of, peel_option, resolve_alias,
};

/// Single diagnostic violation emitted by a rule.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Violation {
    pub rule: RuleId,
    pub path: String,
    pub line: usize,
    pub symbol: String,
    pub message: String,
}

/// Inspects a parsed Rust source file and appends all rule violations.
pub fn check_file(
    file: &File,
    rel_path: &str,
    config: &LintConfig,
    violations: &mut Vec<Violation>,
) {
    let local_aliases = collect_level_type_aliases(&file.items);
    let mut visitor = FileRuleVisitor {
        rel_path,
        config,
        aliases: local_aliases,
        gated_depth: usize::from(crate::cfg_gate::file_has_crate_test_gate(file)),
        suppressed: suppressed_rules(&file.attrs),
        in_exempt_fn: false,
        in_evidence_type: false,
        violations,
    };
    visitor.visit_file(file);
}

fn collect_level_type_aliases(items: &[syn::Item]) -> AliasMap<'_> {
    let mut map = AliasMap::new();
    extend_level_type_aliases(items, &mut map);
    map
}

fn extend_level_type_aliases<'a>(items: &'a [syn::Item], map: &mut AliasMap<'a>) {
    for item in items {
        if let syn::Item::Type(ItemType { ident, ty, .. }) = item {
            map.insert(ident.to_string(), ty);
        }
    }
}

struct FileRuleVisitor<'a, 'ast> {
    rel_path: &'a str,
    config: &'a LintConfig,
    aliases: AliasMap<'ast>,
    gated_depth: usize,
    suppressed: BTreeSet<RuleId>,
    in_exempt_fn: bool,
    in_evidence_type: bool,
    violations: &'a mut Vec<Violation>,
}

impl<'a, 'ast> FileRuleVisitor<'a, 'ast> {
    fn is_gated(&self) -> bool {
        self.gated_depth > 0
    }

    fn emit(&mut self, rule: RuleId, line: usize, symbol: impl Into<String>, message: String) {
        if self.is_gated()
            || self.suppressed.contains(&rule)
            || self.config.is_allowlisted(rule, self.rel_path)
        {
            return;
        }
        self.violations.push(Violation {
            rule,
            path: self.rel_path.to_string(),
            line,
            symbol: symbol.into(),
            message,
        });
    }

    fn check_struct_mutable_bag(&mut self, item: &ItemStruct) {
        let name = item.ident.to_string();
        let in_ui = self.rel_path.contains("crates/lushtext-ui/");
        let is_state_holder = in_ui
            || self.rel_path.ends_with("/imp.rs")
            || name.ends_with("Runtime")
            || name.ends_with("State")
            || name.ends_with("Imp")
            || name.ends_with("Coordinator")
            || name.ends_with("Controller")
            || name.ends_with("Store");
        if !is_state_holder {
            return;
        }

        let Fields::Named(fields) = &item.fields else {
            return;
        };
        let mut_count = fields
            .named
            .iter()
            .filter(|f| is_mutable_cell_field(&f.ty, &self.aliases))
            .count();

        if mut_count >= self.config.thresholds.mutable_state_bag_min_fields {
            self.emit(
                RuleId::MutableStateBag,
                line_of(item),
                name.clone(),
                format!(
                    "struct `{name}` owns {mut_count} interior-mutable cells; group coherent state into an enum/state machine"
                ),
            );
        }
    }

    fn check_struct_imp_callbacks(&mut self, item: &ItemStruct) {
        let name = item.ident.to_string();
        let looks_like_imp = self.rel_path.ends_with("/imp.rs")
            || self.rel_path == "imp.rs"
            || name.ends_with("Imp");
        if !looks_like_imp {
            return;
        }
        let Fields::Named(fields) = &item.fields else {
            return;
        };
        for field in &fields.named {
            if contains_imp_boxed_callback(&field.ty, &self.aliases) {
                let fname = field
                    .ident
                    .as_ref()
                    .map_or_else(|| String::from("<unnamed>"), ToString::to_string);
                self.emit(
                    RuleId::ImpBoxedCallbacks,
                    line_of(field),
                    format!("{name}::{fname}"),
                    format!(
                        "widget Imp field `{fname}` stores boxed closure (`Box<dyn Fn...>`); emit typed signal or clone Rc/callback handle"
                    ),
                );
            }
        }
    }

    fn check_struct_tagged_union(&mut self, item: &ItemStruct) {
        let Fields::Named(fields) = &item.fields else {
            return;
        };
        let struct_name = item.ident.to_string();
        let mut has_primitive_kind = None;
        let mut has_kind_field = false;
        let mut option_count = 0usize;

        for field in &fields.named {
            let Some(ident) = &field.ident else {
                continue;
            };
            let fname = ident.to_string();
            let is_discriminant_name = fname == "kind"
                || fname.ends_with("_kind")
                || fname == "tag"
                || fname == "entry_kind"
                || fname == "node_kind";
            if is_discriminant_name {
                has_kind_field = true;
                if is_integer_primitive(&field.ty, &self.aliases)
                    || is_bool_type(&field.ty, &self.aliases)
                {
                    has_primitive_kind = Some(fname);
                }
            } else if peel_option(&field.ty, &self.aliases).is_some() {
                option_count += 1;
            }
        }

        if let Some(tag_field) = has_primitive_kind {
            self.emit(
                RuleId::KindTaggedUnion,
                line_of(item),
                format!("{struct_name}::{tag_field}"),
                format!(
                    "struct `{struct_name}` uses primitive tag `{tag_field}`; model variants as an enum"
                ),
            );
        } else if has_kind_field
            && option_count >= self.config.thresholds.tagged_union_min_option_fields
        {
            self.emit(
                RuleId::KindTaggedUnion,
                line_of(item),
                struct_name.clone(),
                format!(
                    "struct `{struct_name}` pairs discriminant `kind` with {option_count} sibling Option fields; replace tagged union with an enum"
                ),
            );
        }
    }

    fn check_struct_gtk_lush_sentinels(&mut self, item: &ItemStruct) {
        if !self.rel_path.starts_with("crates/gtk-lush/") {
            return;
        }
        let Fields::Named(fields) = &item.fields else {
            return;
        };
        let mut sentinel_cells = 0usize;
        for field in &fields.named {
            let Some(ident) = &field.ident else {
                continue;
            };
            let fname = ident.to_string();
            let resolved = resolve_alias(&field.ty, &self.aliases);
            if let Some(("Cell", inner)) =
                crate::type_analysis::peel_interior_mut(resolved, &self.aliases)
                && (is_bool_type(inner, &self.aliases)
                    || (is_integer_primitive(inner, &self.aliases)
                        && is_sentinel_state_name(&fname)))
            {
                sentinel_cells += 1;
            }
        }
        if sentinel_cells >= self.config.thresholds.gtk_lush_min_sentinel_cells {
            let sname = item.ident.to_string();
            self.emit(
                RuleId::GtkLushStateSentinels,
                line_of(item),
                sname.clone(),
                format!(
                    "gtk-lush struct `{sname}` splits {sentinel_cells} primitive Cell state/sentinel fields; unify into a state enum"
                ),
            );
        }
    }

    fn check_boundary_field(
        &mut self,
        parent: &str,
        vis: &Visibility,
        name: &str,
        ty: &Type,
        line: usize,
    ) {
        if !is_boundary_visibility(vis) {
            return;
        }
        if !self.rel_path.starts_with("crates/gtk-lush/")
            && let Some(reason) = primitive_unit_reason(name, ty, &self.aliases)
        {
            self.emit(
                RuleId::BoundaryPrimitiveUnits,
                line,
                format!("{parent}::{name}"),
                format!("boundary field `{parent}::{name}` uses raw primitive ({reason})"),
            );
        }
        if !self.is_bool_boundary_exempt(parent)
            && let Some(kind) = is_option_or_result_bool(ty, &self.aliases)
        {
            self.emit(
                RuleId::BoundaryOptionResultBool,
                line,
                format!("{parent}::{name}"),
                format!(
                    "boundary field `{parent}::{name}` exposes `{kind}`; replace with semantic enum"
                ),
            );
        }
    }

    fn check_signature_types_only(
        &mut self,
        sig: &Signature,
        vis: Option<&Visibility>,
        owner: &str,
    ) {
        let exposed = vis.is_none_or(is_boundary_visibility);
        if !exposed {
            return;
        }
        let fn_name = sig.ident.to_string();
        let symbol = if owner.is_empty() {
            fn_name
        } else {
            format!("{owner}::{fn_name}")
        };

        if !self.rel_path.starts_with("crates/gtk-lush/") {
            for arg in &sig.inputs {
                let FnArg::Typed(pat_ty) = arg else {
                    continue;
                };
                let Some(param_name) = extract_pat_ident(&pat_ty.pat) else {
                    continue;
                };
                if let Some(reason) = primitive_unit_reason(&param_name, &pat_ty.ty, &self.aliases)
                {
                    self.emit(
                        RuleId::BoundaryPrimitiveUnits,
                        line_of(&pat_ty.ty),
                        format!("{symbol}({param_name})"),
                        format!("boundary parameter `{param_name}` in `{symbol}` uses raw primitive ({reason})"),
                    );
                }
            }
        }

        if !self.is_bool_boundary_exempt(owner)
            && let ReturnType::Type(_, ret_ty) = &sig.output
            && let Some(kind) = is_option_or_result_bool(ret_ty, &self.aliases)
        {
            self.emit(
                RuleId::BoundaryOptionResultBool,
                line_of(ret_ty),
                symbol.clone(),
                format!(
                    "boundary function `{symbol}` returns `{kind}`; replace with semantic enum"
                ),
            );
        }
    }

    fn is_bool_boundary_exempt(&self, owner: &str) -> bool {
        self.in_evidence_type
            || owner.ends_with("Evidence")
            || self.rel_path.contains("/automation")
            || self.rel_path.ends_with("/accessibility.rs")
            || self.rel_path.ends_with("/evidence.rs")
    }
}

impl<'a, 'ast> Visit<'ast> for FileRuleVisitor<'a, 'ast> {
    fn visit_item_mod(&mut self, node: &'ast ItemMod) {
        let prev_gated = self.gated_depth;
        let prev_supp = self.suppressed.clone();
        let prev_aliases = self.aliases.clone();
        if attrs_have_verification_gate(&node.attrs) {
            self.gated_depth += 1;
        }
        self.suppressed.extend(suppressed_rules(&node.attrs));
        if self.gated_depth == 0
            && let Some((_, inner)) = &node.content
        {
            extend_level_type_aliases(inner, &mut self.aliases);
        }

        let name = node.ident.to_string();
        if is_ungated_test_seam_name(&name) {
            self.emit(
                RuleId::UngatedTestSeams,
                line_of(node),
                name.clone(),
                format!("module `{name}` is a test seam without verification #[cfg(...)] gate"),
            );
        }

        visit::visit_item_mod(self, node);
        self.gated_depth = prev_gated;
        self.suppressed = prev_supp;
        self.aliases = prev_aliases;
    }

    fn visit_item_struct(&mut self, node: &'ast ItemStruct) {
        let prev_gated = self.gated_depth;
        let prev_supp = self.suppressed.clone();
        if attrs_have_verification_gate(&node.attrs) {
            self.gated_depth += 1;
        }
        self.suppressed.extend(suppressed_rules(&node.attrs));

        let name = node.ident.to_string();
        if is_ungated_test_seam_name(&name) {
            self.emit(
                RuleId::UngatedTestSeams,
                line_of(node),
                name.clone(),
                format!("struct `{name}` is a test seam without verification #[cfg(...)] gate"),
            );
        }

        self.check_struct_mutable_bag(node);
        self.check_struct_imp_callbacks(node);
        self.check_struct_tagged_union(node);
        self.check_struct_gtk_lush_sentinels(node);

        // Evidence telemetry structs intentionally project plain scalar counters
        // (`*_us`, `*_bytes`, `*_chars`) for observability snapshots.
        if is_boundary_visibility(&node.vis)
            && !name.ends_with("Evidence")
            && let Fields::Named(fields) = &node.fields
        {
            for field in &fields.named {
                if attrs_have_verification_gate(&field.attrs) {
                    continue;
                }
                if let Some(ident) = &field.ident {
                    let prev_field_supp = self.suppressed.clone();
                    self.suppressed.extend(suppressed_rules(&field.attrs));
                    self.check_boundary_field(
                        &name,
                        &field.vis,
                        &ident.to_string(),
                        &field.ty,
                        line_of(field),
                    );
                    self.suppressed = prev_field_supp;
                }
            }
        }

        visit::visit_item_struct(self, node);
        self.gated_depth = prev_gated;
        self.suppressed = prev_supp;
    }

    fn visit_item_enum(&mut self, node: &'ast ItemEnum) {
        let prev_gated = self.gated_depth;
        let prev_supp = self.suppressed.clone();
        if attrs_have_verification_gate(&node.attrs) {
            self.gated_depth += 1;
        }
        self.suppressed.extend(suppressed_rules(&node.attrs));

        let enum_name = node.ident.to_string();
        if is_ungated_test_seam_name(&enum_name) {
            self.emit(
                RuleId::UngatedTestSeams,
                line_of(node),
                enum_name.clone(),
                format!("enum `{enum_name}` is a test seam without verification #[cfg(...)] gate"),
            );
        }

        // Evidence telemetry enums intentionally project plain scalar counters.
        if is_boundary_visibility(&node.vis) && !enum_name.ends_with("Evidence") {
            for variant in &node.variants {
                if attrs_have_verification_gate(&variant.attrs) {
                    continue;
                }
                let prev_var_supp = self.suppressed.clone();
                self.suppressed.extend(suppressed_rules(&variant.attrs));
                if let Fields::Named(fields) = &variant.fields {
                    let vname = format!("{enum_name}::{}", variant.ident);
                    for field in &fields.named {
                        if attrs_have_verification_gate(&field.attrs) {
                            continue;
                        }
                        if let Some(ident) = &field.ident {
                            let prev_field_supp = self.suppressed.clone();
                            self.suppressed.extend(suppressed_rules(&field.attrs));
                            self.check_boundary_field(
                                &vname,
                                &node.vis,
                                &ident.to_string(),
                                &field.ty,
                                line_of(field),
                            );
                            self.suppressed = prev_field_supp;
                        }
                    }
                }
                self.suppressed = prev_var_supp;
            }
        }

        visit::visit_item_enum(self, node);
        self.gated_depth = prev_gated;
        self.suppressed = prev_supp;
    }

    fn visit_item_const(&mut self, node: &'ast ItemConst) {
        let prev_gated = self.gated_depth;
        let prev_supp = self.suppressed.clone();
        if attrs_have_verification_gate(&node.attrs) {
            self.gated_depth += 1;
        }
        self.suppressed.extend(suppressed_rules(&node.attrs));

        let name = node.ident.to_string();
        if name.starts_with("KIND_") && is_integer_primitive(&node.ty, &self.aliases) {
            self.emit(
                RuleId::KindTaggedUnion,
                line_of(node),
                name.clone(),
                format!("integer constant discriminant `{name}` duplicates an enum variant"),
            );
        }
        if is_ungated_test_seam_name(&name) {
            self.emit(
                RuleId::UngatedTestSeams,
                line_of(node),
                name.clone(),
                format!("constant `{name}` is a test seam without verification #[cfg(...)] gate"),
            );
        }

        visit::visit_item_const(self, node);
        self.gated_depth = prev_gated;
        self.suppressed = prev_supp;
    }

    fn visit_item_fn(&mut self, node: &'ast ItemFn) {
        let prev_gated = self.gated_depth;
        let prev_supp = self.suppressed.clone();
        let prev_exempt = self.in_exempt_fn;
        if attrs_have_verification_gate(&node.attrs) {
            self.gated_depth += 1;
        }
        self.suppressed.extend(suppressed_rules(&node.attrs));

        let fname = node.sig.ident.to_string();
        self.in_exempt_fn = is_ptr_identity_constructor(self.rel_path, &fname);
        let is_fallback_noop =
            attrs_have_negated_test_gate(&node.attrs) && fn_body_is_pure_noop(&node.block);
        if is_ungated_test_seam_name(&fname)
            && !is_fallback_noop
            && !fn_body_is_gated_stub(&node.block)
        {
            self.emit(
                RuleId::UngatedTestSeams,
                line_of(&node.sig),
                fname.clone(),
                format!("test seam `{fname}` is compiled without #[cfg(test | feature = \"test-utils\" | kani)]"),
            );
        }
        self.check_signature_types_only(&node.sig, Some(&node.vis), "");

        visit::visit_item_fn(self, node);
        self.gated_depth = prev_gated;
        self.suppressed = prev_supp;
        self.in_exempt_fn = prev_exempt;
    }

    fn visit_item_impl(&mut self, node: &'ast ItemImpl) {
        let prev_gated = self.gated_depth;
        let prev_supp = self.suppressed.clone();
        let prev_ev = self.in_evidence_type;
        if attrs_have_verification_gate(&node.attrs) {
            self.gated_depth += 1;
        }
        self.suppressed.extend(suppressed_rules(&node.attrs));

        let owner = impl_owner_name(&node.self_ty);
        self.in_evidence_type = owner.ends_with("Evidence");

        for item in &node.items {
            if let syn::ImplItem::Fn(ImplItemFn {
                attrs,
                vis,
                sig,
                block,
                ..
            }) = item
            {
                let gated_here = attrs_have_verification_gate(attrs);
                if !gated_here {
                    let prev_fn_supp = self.suppressed.clone();
                    self.suppressed.extend(suppressed_rules(attrs));
                    let fn_name = sig.ident.to_string();
                    let sym = if owner.is_empty() {
                        fn_name.clone()
                    } else {
                        format!("{owner}::{fn_name}")
                    };
                    let is_fallback_noop =
                        attrs_have_negated_test_gate(attrs) && fn_body_is_pure_noop(block);
                    if is_ungated_test_seam_name(&fn_name)
                        && !is_fallback_noop
                        && !fn_body_is_gated_stub(block)
                    {
                        self.emit(
                            RuleId::UngatedTestSeams,
                            line_of(sig),
                            sym.clone(),
                            format!("test seam `{sym}` is compiled without #[cfg(test | feature = \"test-utils\" | kani)]"),
                        );
                    }
                    self.check_signature_types_only(
                        sig,
                        if node.trait_.is_some() {
                            None
                        } else {
                            Some(vis)
                        },
                        &owner,
                    );
                    self.suppressed = prev_fn_supp;
                }
            }
        }

        visit::visit_item_impl(self, node);
        self.gated_depth = prev_gated;
        self.suppressed = prev_supp;
        self.in_evidence_type = prev_ev;
    }

    fn visit_impl_item_fn(&mut self, node: &'ast ImplItemFn) {
        let prev_gated = self.gated_depth;
        let prev_supp = self.suppressed.clone();
        let prev_exempt = self.in_exempt_fn;
        if attrs_have_verification_gate(&node.attrs) {
            self.gated_depth += 1;
        }
        self.suppressed.extend(suppressed_rules(&node.attrs));
        self.in_exempt_fn = is_ptr_identity_constructor(self.rel_path, &node.sig.ident.to_string());
        visit::visit_impl_item_fn(self, node);
        self.gated_depth = prev_gated;
        self.suppressed = prev_supp;
        self.in_exempt_fn = prev_exempt;
    }

    fn visit_trait_item_fn(&mut self, node: &'ast TraitItemFn) {
        let prev_gated = self.gated_depth;
        let prev_supp = self.suppressed.clone();
        if attrs_have_verification_gate(&node.attrs) {
            self.gated_depth += 1;
        }
        self.suppressed.extend(suppressed_rules(&node.attrs));
        if is_ungated_test_seam_name(&node.sig.ident.to_string()) {
            let fn_name = node.sig.ident.to_string();
            self.emit(
                RuleId::UngatedTestSeams,
                line_of(&node.sig),
                fn_name.clone(),
                format!("trait test seam `{fn_name}` lacks #[cfg(test | feature = \"test-utils\" | kani)]"),
            );
        }
        self.check_signature_types_only(&node.sig, None, "<trait>");
        visit::visit_trait_item_fn(self, node);
        self.gated_depth = prev_gated;
        self.suppressed = prev_supp;
    }

    fn visit_expr_cast(&mut self, node: &'ast ExprCast) {
        if !self.in_exempt_fn
            && is_integer_primitive(&node.ty, &self.aliases)
            && is_as_ptr_call(&node.expr)
        {
            self.emit(
                RuleId::RawWidgetPtrCast,
                line_of(node),
                String::from("as_ptr() as integer"),
                String::from(
                    "raw `.as_ptr() as usize` widget identity cast; use typed `WidgetPtrKey`/`StoreKey`/`EditorId` helper",
                ),
            );
        }
        visit::visit_expr_cast(self, node);
    }

    fn visit_expr_binary(&mut self, node: &'ast syn::ExprBinary) {
        if self.rel_path.starts_with("crates/gtk-lush/")
            && matches!(node.op, syn::BinOp::Eq(_) | syn::BinOp::Ne(_))
            && (is_sentinel_literal(&node.left) || is_sentinel_literal(&node.right))
            && (expr_looks_like_state_or_gen(&node.left)
                || expr_looks_like_state_or_gen(&node.right))
        {
            self.emit(
                RuleId::GtkLushStateSentinels,
                line_of(node),
                String::from("sentinel comparison"),
                String::from(
                    "gtk-lush compares state/generation with sentinel `-1` or `::MAX`; model absence/state explicitly with Option/enum",
                ),
            );
        }
        visit::visit_expr_binary(self, node);
    }
}

fn fn_body_is_pure_noop(block: &syn::Block) -> bool {
    block.stmts.is_empty() || (block.stmts.len() == 1 && is_trivial_stub_stmt(&block.stmts[0]))
}

fn fn_body_is_gated_stub(block: &syn::Block) -> bool {
    let mut saw_gated = false;
    for stmt in &block.stmts {
        if stmt_has_verification_gate(stmt) {
            saw_gated = true;
            continue;
        }
        if is_trivial_stub_stmt(stmt) {
            continue;
        }
        return false;
    }
    saw_gated
}

fn stmt_has_verification_gate(stmt: &syn::Stmt) -> bool {
    let attrs: &[syn::Attribute] = match stmt {
        syn::Stmt::Local(l) => &l.attrs,
        syn::Stmt::Item(item) => return item_has_verification_gate(item),
        syn::Stmt::Expr(expr, _) => expr_attrs(expr),
        syn::Stmt::Macro(m) => &m.attrs,
    };
    attrs_have_verification_gate(attrs)
}

fn item_has_verification_gate(item: &syn::Item) -> bool {
    match item {
        syn::Item::Fn(i) => attrs_have_verification_gate(&i.attrs),
        syn::Item::Mod(i) => attrs_have_verification_gate(&i.attrs),
        syn::Item::Use(i) => attrs_have_verification_gate(&i.attrs),
        _ => false,
    }
}

fn expr_attrs(expr: &Expr) -> &[syn::Attribute] {
    match expr {
        Expr::Block(e) => &e.attrs,
        Expr::Call(e) => &e.attrs,
        Expr::If(e) => &e.attrs,
        Expr::Match(e) => &e.attrs,
        Expr::Return(e) => &e.attrs,
        _ => &[],
    }
}

fn is_trivial_stub_stmt(stmt: &syn::Stmt) -> bool {
    let syn::Stmt::Expr(expr, _) = stmt else {
        return false;
    };
    is_trivial_stub_expr(expr)
}

fn is_trivial_stub_expr(expr: &Expr) -> bool {
    match expr {
        Expr::Lit(_) => true,
        Expr::Tuple(t) => t.elems.is_empty(),
        Expr::Path(p) => p.path.is_ident("None") || p.path.is_ident("Default"),
        Expr::Call(c) => {
            if let Expr::Path(p) = &*c.func
                && p.path.is_ident("Ok")
                && c.args.len() == 1
            {
                return is_trivial_stub_expr(&c.args[0]);
            }
            false
        }
        _ => false,
    }
}

fn is_ptr_identity_constructor(rel_path: &str, name: &str) -> bool {
    matches!(
        (rel_path, name),
        (
            "crates/lushtext-ui/src/ui/mod.rs",
            "widget_ptr_key" | "store_key"
        ) | ("crates/lushtext-ui/src/ui/editor_page/mod.rs", "editor_id")
    )
}

fn is_as_ptr_call(expr: &Expr) -> bool {
    match expr {
        Expr::MethodCall(ExprMethodCall { method, .. }) => method == "as_ptr",
        Expr::Paren(p) => is_as_ptr_call(&p.expr),
        _ => false,
    }
}

fn is_sentinel_literal(expr: &Expr) -> bool {
    match expr {
        Expr::Unary(u) if matches!(u.op, syn::UnOp::Neg(_)) => {
            matches!(&*u.expr, Expr::Lit(syn::ExprLit { lit: syn::Lit::Int(i), .. }) if i.base10_digits() == "1")
        }
        Expr::Path(ep) => ep
            .path
            .segments
            .last()
            .is_some_and(|seg| seg.ident == "MAX"),
        Expr::Paren(p) => is_sentinel_literal(&p.expr),
        _ => false,
    }
}

fn expr_looks_like_state_or_gen(expr: &Expr) -> bool {
    let text = quote_free_expr_hint(expr);
    let lower = text.to_ascii_lowercase();
    lower.contains("gen")
        || lower.contains("epoch")
        || lower.contains("state")
        || lower.contains("token")
        || lower.contains("sentinel")
        || lower.contains("pending")
}

fn quote_free_expr_hint(expr: &Expr) -> String {
    match expr {
        Expr::Path(ep) => ep
            .path
            .segments
            .iter()
            .map(|s| s.ident.to_string())
            .collect::<Vec<_>>()
            .join("::"),
        Expr::Field(ef) => match &ef.member {
            syn::Member::Named(id) => id.to_string(),
            syn::Member::Unnamed(idx) => idx.index.to_string(),
        },
        Expr::MethodCall(mc) => format!("{}.{}", quote_free_expr_hint(&mc.receiver), mc.method),
        Expr::Paren(p) => quote_free_expr_hint(&p.expr),
        _ => String::new(),
    }
}

fn is_sentinel_state_name(name: &str) -> bool {
    name.contains("state")
        || name.contains("phase")
        || name.contains("stage")
        || name.contains("epoch")
        || name.contains("gen")
        || name.contains("pending")
        || name.contains("active")
        || name.contains("sentinel")
        || name.contains("mode")
}

fn is_ungated_test_seam_name(name: &str) -> bool {
    name.ends_with("_for_test")
        || name.ends_with("_for_tests")
        || name.ends_with("ForTest")
        || name.ends_with("ForTests")
        || name.ends_with("FailureSeams")
        || name.ends_with("TestSeams")
        || name.ends_with("TestPolicy")
        || name.ends_with("_test_helper")
        || name.ends_with("_test_harness")
        || name.starts_with("test_only_")
        || name.starts_with("mock_")
        || name.starts_with("fake_")
        || name.starts_with("stub_")
}

fn primitive_unit_reason(name: &str, ty: &Type, aliases: &AliasMap<'_>) -> Option<&'static str> {
    if (name == "generation" || name.ends_with("_generation"))
        && is_raw_generation_type(ty, aliases)
    {
        return Some("raw integer/Atomic generation; use typed Generation");
    }
    if (name.ends_with("_us")
        || name.ends_with("_ms")
        || name.ends_with("_secs")
        || name.ends_with("_millis")
        || name.ends_with("_micros")
        || name == "timestamp"
        || name.ends_with("_timestamp"))
        && is_integer_primitive(ty, aliases)
    {
        return Some(
            "raw integer timestamp/duration; use typed duration or FileTimestamp/MonotonicMicros",
        );
    }
    if (name.ends_with("_bytes") || name.ends_with("_chars") || name.ends_with("_lifetime"))
        && is_integer_primitive(ty, aliases)
    {
        return Some(
            "raw integer unit/lifetime count; use typed Bytes/CharCount/Generation wrapper",
        );
    }
    if matches!(name, "tab_width") && is_integer_primitive(ty, aliases) {
        return Some("raw integer tab_width; use TabWidth");
    }
    if matches!(name, "draft_id" | "snapshot_id" | "sidecar_id") && is_string_primitive(ty, aliases)
    {
        return Some("raw String/&str identifier; use DraftId/SnapshotId");
    }
    if matches!(name, "editor_id" | "store_key" | "widget_ptr_key")
        && is_integer_primitive(ty, aliases)
    {
        return Some("raw integer key/id; use EditorId/StoreKey/WidgetPtrKey");
    }
    if matches!(name, "line_number" | "cursor_line" | "target_line")
        && is_integer_primitive(ty, aliases)
    {
        return Some("raw integer line number; use LineNumber/LineIndex");
    }
    None
}

fn extract_pat_ident(pat: &Pat) -> Option<String> {
    match pat {
        Pat::Ident(PatIdent { ident, .. }) => Some(ident.to_string()),
        _ => None,
    }
}

fn impl_owner_name(ty: &Type) -> String {
    if let Type::Path(tp) = ty
        && let Some(seg) = tp.path.segments.last()
    {
        return seg.ident.to_string();
    }
    String::new()
}
