// SPDX-License-Identifier: GPL-3.0-or-later

//! Integration tests for LushText non-GUI services.
//!
//! Tests run against lushtext-ui directly (pure filesystem operations,
//! no display server needed). Split into submodules for parallel compilation.
//!
//! Run with: `cargo test --test integration` or `invowk cmd test int`

#[path = "integration/common.rs"]
mod common;

#[path = "integration/workspace.rs"]
mod workspace;

#[path = "integration/session.rs"]
mod session;

#[path = "integration/file_tree.rs"]
mod file_tree;

#[path = "integration/draft.rs"]
mod draft;

#[path = "integration/editorconfig.rs"]
mod editorconfig;

#[path = "integration/notes.rs"]
mod notes;

#[path = "integration/local_history.rs"]
mod local_history;

#[path = "integration/move_and_relink.rs"]
mod move_and_relink;

#[path = "integration/search_replace.rs"]
mod search_replace;

#[path = "integration/format_upgrade.rs"]
mod format_upgrade;

#[path = "integration/instance_lock.rs"]
mod instance_lock;

#[path = "integration/document_scale.rs"]
mod document_scale;
