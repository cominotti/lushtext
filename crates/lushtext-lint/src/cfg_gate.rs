//! Module-tree and item-level `#[cfg(...)]` gating resolution for `lushtext-lint`.

use std::collections::{BTreeSet, HashSet};
use std::fs;
use std::path::{Path, PathBuf};

use syn::meta::ParseNestedMeta;
use syn::{Attribute, File, Item};

use crate::config::RuleId;

/// Returns `true` if a normalized workspace-relative path lives in a non-production crate/harness tree.
pub fn is_non_production_path(rel_path: &str) -> bool {
    if rel_path.starts_with("crates/gtk-axioms/")
        || rel_path.starts_with("crates/gtk-lush-adoption-lab/")
        || rel_path.starts_with("crates/cargo-gtk-proof/")
        || rel_path.starts_with("crates/lushtext-lint/")
        || rel_path.starts_with("crates/gtk-lush/proof-")
    {
        return true;
    }

    let segments: Vec<&str> = rel_path.split('/').collect();
    segments
        .iter()
        .any(|seg| matches!(*seg, "tests" | "benches" | "fuzz" | "examples"))
        || rel_path.ends_with("/tests.rs")
        || rel_path.ends_with("_tests.rs")
        || rel_path.ends_with("/test_harness.rs")
}

/// Walks crate roots (`src/lib.rs`, `src/main.rs`) and collects every `.rs` file path
/// whose module chain carries a `#[cfg(test)]`, `#[cfg(kani)]`, `#[cfg(fuzzing)]`,
/// or `#[cfg(feature = "test-utils" | "smoke-tests")]` gate.
pub fn collect_gated_module_files(root: &Path, scan_roots: &[String]) -> HashSet<PathBuf> {
    let mut gated_files = HashSet::new();
    let mut visited = HashSet::new();

    for rel_root in scan_roots {
        let base = root.join(rel_root);
        if !base.exists() {
            continue;
        }
        for entry in walkdir::WalkDir::new(&base)
            .into_iter()
            .filter_map(Result::ok)
            .filter(|e| e.file_type().is_file())
        {
            let path = entry.path();
            let Some(name) = path.file_name().and_then(|n| n.to_str()) else {
                continue;
            };
            if matches!(name, "lib.rs" | "main.rs")
                && path
                    .parent()
                    .and_then(|p| p.file_name())
                    .and_then(|n| n.to_str())
                    == Some("src")
            {
                walk_module_file(path, false, &mut gated_files, &mut visited);
            }
        }
    }

    gated_files
}

fn walk_module_file(
    file_path: &Path,
    parent_gated: bool,
    gated_files: &mut HashSet<PathBuf>,
    visited: &mut HashSet<PathBuf>,
) {
    let Ok(canonical) = fs::canonicalize(file_path) else {
        return;
    };
    if parent_gated {
        gated_files.insert(canonical.clone());
    }
    if !visited.insert(canonical) && !parent_gated {
        return;
    }

    let Ok(src) = fs::read_to_string(file_path) else {
        return;
    };
    let Ok(parsed) = syn::parse_file(&src) else {
        return;
    };

    let mod_dir = module_children_dir(file_path);
    walk_items_for_modules(&parsed.items, &mod_dir, parent_gated, gated_files, visited);
}

fn walk_items_for_modules(
    items: &[Item],
    current_dir: &Path,
    parent_gated: bool,
    gated_files: &mut HashSet<PathBuf>,
    visited: &mut HashSet<PathBuf>,
) {
    for item in items {
        let Item::Mod(item_mod) = item else {
            continue;
        };
        let is_gated = parent_gated || attrs_have_verification_gate(&item_mod.attrs);
        let child_name = item_mod.ident.to_string();

        if let Some((_, inline_items)) = &item_mod.content {
            let nested_dir = current_dir.join(&child_name);
            walk_items_for_modules(inline_items, &nested_dir, is_gated, gated_files, visited);
            continue;
        }

        if let Some(target) = resolve_external_mod_file(&item_mod.attrs, current_dir, &child_name) {
            walk_module_file(&target, is_gated, gated_files, visited);
        }
    }
}

fn module_children_dir(file_path: &Path) -> PathBuf {
    let parent = file_path.parent().unwrap_or_else(|| Path::new("."));
    let stem = file_path.file_stem().and_then(|s| s.to_str()).unwrap_or("");
    if matches!(stem, "lib" | "main" | "mod") {
        parent.to_path_buf()
    } else {
        parent.join(stem)
    }
}

fn resolve_external_mod_file(attrs: &[Attribute], dir: &Path, name: &str) -> Option<PathBuf> {
    for attr in attrs {
        if attr.path().is_ident("path")
            && let Ok(nv) = attr.meta.require_name_value()
            && let syn::Expr::Lit(expr_lit) = &nv.value
            && let syn::Lit::Str(lit) = &expr_lit.lit
        {
            let candidate = dir.join(lit.value());
            if candidate.exists() {
                return Some(candidate);
            }
        }
    }
    let direct = dir.join(format!("{name}.rs"));
    if direct.exists() {
        return Some(direct);
    }
    let nested = dir.join(name).join("mod.rs");
    if nested.exists() {
        return Some(nested);
    }
    None
}

/// Returns `true` if `#[cfg(...)]` or test/proof attributes gate this item out of production.
pub fn attrs_have_verification_gate(attrs: &[Attribute]) -> bool {
    attrs.iter().any(|attr| {
        if attr.path().is_ident("test") {
            return true;
        }
        let path_str = path_to_string(attr.path());
        if path_str == "kani::proof" || path_str == "cfg_attr" {
            if path_str == "kani::proof" {
                return true;
            }
            return cfg_attr_has_gate(attr);
        }
        if attr.path().is_ident("cfg") {
            return cfg_predicate_is_gated(attr);
        }
        false
    })
}

/// Returns `true` if `#[cfg(not(...))]` negates a test/verification flag for a fallback no-op stub.
#[must_use]
pub fn attrs_have_negated_test_gate(attrs: &[Attribute]) -> bool {
    attrs.iter().any(|attr| {
        if !attr.path().is_ident("cfg") {
            return false;
        }
        let mut negated_test = false;
        let _ = attr.parse_nested_meta(|meta| {
            if meta.path.is_ident("not") {
                let mut inner = false;
                let _ = meta.parse_nested_meta(|nested| {
                    inner = meta_is_gated(&nested);
                    Ok(())
                });
                negated_test = inner;
            }
            Ok(())
        });
        negated_test
    })
}

/// Parses `#[allow(lushtext_lint::<rule>)]` or doc `lushtext-lint: allow(<rule>)` exemptions.
pub fn suppressed_rules(attrs: &[Attribute]) -> BTreeSet<RuleId> {
    let mut rules = BTreeSet::new();
    for attr in attrs {
        if attr.path().is_ident("doc")
            && let Ok(nv) = attr.meta.require_name_value()
            && let syn::Expr::Lit(expr_lit) = &nv.value
            && let syn::Lit::Str(lit) = &expr_lit.lit
        {
            let text = lit.value();
            if let Some((_, rest)) = text.split_once("lushtext-lint: allow(")
                && let Some((name, _)) = rest.split_once(')')
                && let Some(rule) = RuleId::parse(name.trim())
            {
                rules.insert(rule);
            }
            continue;
        }
        if !(attr.path().is_ident("allow") || attr.path().is_ident("expect")) {
            continue;
        }
        let _ = attr.parse_nested_meta(|meta| {
            extract_rule_from_meta(&meta, &mut rules);
            Ok(())
        });
    }
    rules
}

fn extract_rule_from_meta(meta: &ParseNestedMeta<'_>, rules: &mut BTreeSet<RuleId>) {
    let mut segs = meta.path.segments.iter();
    if let (Some(first), Some(second), None) = (segs.next(), segs.next(), segs.next())
        && first.ident == "lushtext_lint"
        && let Some(rule) = RuleId::parse(&second.ident.to_string())
    {
        rules.insert(rule);
    }
}

/// Returns `true` if the parsed Rust file contains a top-level `#![cfg(test)]`.
pub fn file_has_crate_test_gate(file: &File) -> bool {
    attrs_have_verification_gate(&file.attrs)
}

fn cfg_attr_has_gate(attr: &Attribute) -> bool {
    let mut gated = false;
    let mut first = true;
    let _ = attr.parse_nested_meta(|meta| {
        if first {
            first = false;
            gated = meta_is_gated(&meta);
        }
        Ok(())
    });
    gated
}

fn cfg_predicate_is_gated(attr: &Attribute) -> bool {
    let mut gated = false;
    let _ = attr.parse_nested_meta(|meta| {
        gated = meta_is_gated(&meta);
        Ok(())
    });
    gated
}

fn meta_is_gated(meta: &ParseNestedMeta<'_>) -> bool {
    if meta.path.is_ident("test") || meta.path.is_ident("kani") || meta.path.is_ident("fuzzing") {
        return true;
    }
    if meta.path.is_ident("feature") {
        if let Ok(value) = meta.value()
            && let Ok(syn::Lit::Str(lit)) = value.parse::<syn::Lit>()
        {
            return matches!(
                lit.value().as_str(),
                "test-utils" | "smoke-tests" | "testing" | "bench" | "property-tests" | "fuzzing"
            );
        }
        return false;
    }
    if meta.path.is_ident("any") || meta.path.is_ident("all") {
        let mut inner_results = Vec::new();
        let _ = meta.parse_nested_meta(|nested| {
            inner_results.push(meta_is_gated(&nested));
            Ok(())
        });
        if meta.path.is_ident("any") {
            return !inner_results.is_empty() && inner_results.into_iter().all(|v| v);
        }
        return inner_results.into_iter().any(|v| v);
    }
    false
}

fn path_to_string(path: &syn::Path) -> String {
    path.segments
        .iter()
        .map(|s| s.ident.to_string())
        .collect::<Vec<_>>()
        .join("::")
}
