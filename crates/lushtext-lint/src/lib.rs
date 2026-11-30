//! Deterministic AST policy linter for LushText (`syn`-based).

mod cfg_gate;
pub mod config;
pub mod rules;
mod type_analysis;

#[cfg(test)]
mod tests;

use std::collections::{BTreeMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};

use config::{LintConfig, RuleId};
use rules::{Violation, check_file};

/// Aggregated lint output across a workspace or explicit set of paths.
#[derive(Debug, Default)]
pub struct LintReport {
    pub files_scanned: usize,
    pub violations: Vec<Violation>,
}

impl LintReport {
    /// Groups violation counts by rule ID.
    #[must_use]
    pub fn counts_by_rule(&self) -> BTreeMap<RuleId, usize> {
        let mut counts = BTreeMap::new();
        for &rule in RuleId::all() {
            counts.insert(rule, 0);
        }
        for v in &self.violations {
            *counts.entry(v.rule).or_insert(0) += 1;
        }
        counts
    }
}

/// Scans a workspace root using `config.scan_roots` or explicit `explicit_paths`.
///
/// # Errors
/// Returns an error if a target directory/file is missing or any source file fails to read or parse.
pub fn scan_workspace(
    root: &Path,
    config: &LintConfig,
    explicit_paths: &[PathBuf],
) -> Result<LintReport, String> {
    let scan_roots: Vec<String> = if explicit_paths.is_empty() {
        config.scan_roots.clone()
    } else {
        explicit_paths
            .iter()
            .map(|p| normalize_rel_path(root, p))
            .collect()
    };

    let gated_files = cfg_gate::collect_gated_module_files(root, &config.scan_roots);
    let mut files = collect_rust_files(root, &scan_roots)?;
    files.sort();
    files.dedup();

    let mut report = LintReport::default();
    for abs_path in files {
        let rel_path = normalize_rel_path(root, &abs_path);
        if cfg_gate::is_non_production_path(&rel_path) {
            continue;
        }
        if let Ok(canon) = fs::canonicalize(&abs_path)
            && gated_files.contains(&canon)
        {
            continue;
        }
        let src = fs::read_to_string(&abs_path)
            .map_err(|err| format!("failed to read {}: {err}", abs_path.display()))?;
        let parsed = syn::parse_file(&src)
            .map_err(|err| format!("failed to parse {}: {err}", abs_path.display()))?;
        report.files_scanned += 1;
        check_file(&parsed, &rel_path, config, &mut report.violations);
    }

    Ok(report)
}

/// Evaluates whether a `LintReport` satisfies `config` (or strict zero-tolerance).
///
/// # Errors
/// Returns a summary error string listing every rule whose count exceeds its policy ceiling.
pub fn verify_policy(report: &LintReport, config: &LintConfig, strict: bool) -> Result<(), String> {
    let counts = report.counts_by_rule();
    let mut failures = Vec::new();
    for &rule in RuleId::all() {
        let found = counts.get(&rule).copied().unwrap_or(0);
        let max = if strict {
            0
        } else {
            config.policy_for(rule).max_count
        };
        if found > max {
            failures.push(format!(
                "rule `{}` has {found} violation(s), exceeding limit {max}",
                rule.as_str()
            ));
        }
    }
    if failures.is_empty() {
        Ok(())
    } else {
        Err(failures.join("\n"))
    }
}

/// Parses an in-memory Rust source snippet for deterministic unit testing.
///
/// # Errors
/// Returns an error if `syn::parse_file` fails on `src`.
pub fn check_source_snippet(
    rel_path: &str,
    src: &str,
    config: &LintConfig,
) -> Result<Vec<Violation>, String> {
    if cfg_gate::is_non_production_path(rel_path) {
        return Ok(Vec::new());
    }
    let parsed = syn::parse_file(src).map_err(|err| format!("syn parse failure: {err}"))?;
    let mut violations = Vec::new();
    check_file(&parsed, rel_path, config, &mut violations);
    Ok(violations)
}

fn collect_rust_files(root: &Path, scan_roots: &[String]) -> Result<Vec<PathBuf>, String> {
    let mut out = Vec::new();
    let mut seen = HashSet::new();

    for rel in scan_roots {
        let candidate = if Path::new(rel).is_absolute() {
            PathBuf::from(rel)
        } else {
            root.join(rel)
        };
        if !candidate.exists() {
            return Err(format!(
                "scan target does not exist: {}",
                candidate.display()
            ));
        }
        if candidate.is_file() {
            if candidate.extension().and_then(std::ffi::OsStr::to_str) == Some("rs")
                && seen.insert(candidate.clone())
            {
                out.push(candidate);
            }
            continue;
        }
        for entry in walkdir::WalkDir::new(&candidate)
            .into_iter()
            .filter_map(Result::ok)
            .filter(|e| e.file_type().is_file())
        {
            let p = entry.path();
            if p.extension().and_then(std::ffi::OsStr::to_str) == Some("rs")
                && !p.components().any(|c| c.as_os_str() == "target")
            {
                let pb = p.to_path_buf();
                if seen.insert(pb.clone()) {
                    out.push(pb);
                }
            }
        }
    }
    Ok(out)
}

fn normalize_rel_path(root: &Path, path: &Path) -> String {
    let rel = path.strip_prefix(root).unwrap_or(path);
    rel.to_string_lossy()
        .replace('\\', "/")
        .trim_start_matches("./")
        .to_string()
}
