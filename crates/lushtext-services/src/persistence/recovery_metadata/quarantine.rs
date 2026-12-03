// SPDX-License-Identifier: GPL-3.0-or-later

//! Human-inspectable quarantine filename formatting for recovery metadata.

use std::collections::hash_map::DefaultHasher;
use std::ffi::OsStr;
use std::hash::{Hash, Hasher};
use std::path::Path;
use std::time::{SystemTime, UNIX_EPOCH};

use super::{RecoveryLoadConfig, RecoveryProblem};

/// Build the human-inspectable quarantine filename for one recovery problem.
pub(super) fn quarantine_file_name(
    config: &RecoveryLoadConfig<'_>,
    problem: &RecoveryProblem,
    attempt: u32,
) -> String {
    let now_nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos();
    let hash = quarantine_hash(config, problem);
    let extension = sanitized_extension(config.path);
    let suffix = if attempt == 0 {
        String::new()
    } else {
        format!("-{attempt}")
    };
    format!(
        "{now_nanos}-{}-{}-{hash:016x}{suffix}.{extension}",
        config.class.slug(),
        problem.category()
    )
}

pub(super) fn quarantine_hash(config: &RecoveryLoadConfig<'_>, problem: &RecoveryProblem) -> u64 {
    let mut hasher = DefaultHasher::new();
    config.path.hash(&mut hasher);
    config.class.slug().hash(&mut hasher);
    problem.category().hash(&mut hasher);
    hasher.finish()
}

pub(super) fn sanitized_extension(path: &Path) -> String {
    let extension = path
        .extension()
        .and_then(OsStr::to_str)
        .map(sanitize_component)
        .filter(|extension| !extension.is_empty());

    extension.unwrap_or_else(|| "metadata".to_string())
}

pub(super) fn sanitize_component(component: &str) -> String {
    component
        .chars()
        .map(|ch| {
            if ch.is_ascii_alphanumeric() || ch == '-' || ch == '_' {
                ch
            } else {
                '-'
            }
        })
        .collect()
}
