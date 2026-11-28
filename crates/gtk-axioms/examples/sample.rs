// SPDX-License-Identifier: MIT OR Apache-2.0

//! Unified interactive and headless `--check` CLI for every catalogued GTK axiom.
//!
//! Run with `--axiom <id>` (e.g. `sample --axiom A9` or `sample --axiom A109 --check`).

#[path = "sample/registry.rs"]
mod registry;
mod support;

use std::process::ExitCode;

fn main() -> ExitCode {
    support::dispatch(registry::SAMPLES)
}
