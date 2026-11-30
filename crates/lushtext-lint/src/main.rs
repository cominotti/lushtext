//! CLI binary for `lushtext-lint`.

use std::env;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use lushtext_lint::config::{LintConfig, RuleId};
use lushtext_lint::{scan_workspace, verify_policy};

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(msg) => {
            eprintln!("error: {msg}");
            ExitCode::FAILURE
        }
    }
}

fn run() -> Result<(), String> {
    let mut config_path: Option<PathBuf> = None;
    let mut list_only = false;
    let mut self_test = false;
    let mut strict = false;
    let mut explicit_paths = Vec::new();

    let mut args = env::args().skip(1);
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--config" => {
                let p = args
                    .next()
                    .ok_or_else(|| String::from("--config requires a path argument"))?;
                config_path = Some(PathBuf::from(p));
            }
            "--list" => list_only = true,
            "--self-test" => self_test = true,
            "--strict" => strict = true,
            "--help" | "-h" => {
                print_usage();
                return Ok(());
            }
            other if other.starts_with('-') => {
                return Err(format!("unknown flag: {other}"));
            }
            path => explicit_paths.push(PathBuf::from(path)),
        }
    }

    let root = env::current_dir().map_err(|err| format!("failed to read cwd: {err}"))?;
    let default_cfg = root.join("scripts/rust-ast-policy.toml");
    let config = match config_path {
        Some(path) => LintConfig::from_file(&resolve_from(&root, &path))?,
        None if default_cfg.exists() => LintConfig::from_file(&default_cfg)?,
        None => LintConfig::default(),
    };

    let report = scan_workspace(&root, &config, &explicit_paths)?;
    let counts = report.counts_by_rule();

    if list_only || !self_test {
        println!("Scanned {} Rust production files:", report.files_scanned);
        for &rule in RuleId::all() {
            let count = counts.get(&rule).copied().unwrap_or(0);
            let max = config.policy_for(rule).max_count;
            println!("  {:30} found={count:4} max={max:4}", rule.as_str());
        }
        for v in &report.violations {
            println!(
                "  [{}] {}:{} ({}) — {}",
                v.rule.as_str(),
                v.path,
                v.line,
                v.symbol,
                v.message
            );
        }
    }

    if list_only && !self_test && !strict {
        return Ok(());
    }

    if let Err(err) = verify_policy(&report, &config, strict) {
        if self_test || !list_only {
            for v in &report.violations {
                eprintln!(
                    "  [{}] {}:{} ({}) — {}",
                    v.rule.as_str(),
                    v.path,
                    v.line,
                    v.symbol,
                    v.message
                );
            }
        }
        return Err(err);
    }

    if self_test {
        println!(
            "lushtext-lint self-test passed ({} files checked, all rules within policy ceilings).",
            report.files_scanned
        );
    }
    Ok(())
}

fn resolve_from(root: &Path, path: &Path) -> PathBuf {
    if path.is_absolute() {
        path.to_path_buf()
    } else {
        root.join(path)
    }
}

fn print_usage() {
    println!("Usage: lushtext-lint [--config <toml>] [--list] [--self-test] [--strict] [PATH...]");
}
