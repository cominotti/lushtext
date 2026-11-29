// SPDX-License-Identifier: GPL-3.0-or-later

//! The headless probe runner for `gtk-lush-axioms`.
//!
//! One test per catalogue entry that has a probe, each in its own child
//! process under a private `mutter --headless` session (the
//! `gtk-lush-proof-harness` contract), so a probe inherits the harness's
//! isolation and loud `FLAKY` reporting. Each test prints its observation as
//! one JSON line and fails unless the axiom holds. Adding an axiom to the
//! catalogue adds its test here with no edit. A probe marked slow is
//! registered only when `GTK_LUSH_AXIOMS_INCLUDE_SLOW=1`; otherwise the
//! runner prints `skipped (slow): <id>` for it.
//!
//! This test binary lives in `crates/gtk-axioms/` (outside `crates/gtk-lush/`
//! as a workspace verification crate, so it may depend on
//! `gtk-lush-proof-harness` as a dev-dependency without violating family leaf
//! rules). Run it with `invowk cmd gtk-axioms`, never against a live desktop.

use std::process::ExitCode;

use gtk_lush_axioms::{
    Verdict, catalogue, include_slow_probes, init_toolkit, run_control_child_if_requested,
    slow_skip_line,
};
use gtk_lush_proof_harness::{HarnessConfig, RegisteredTest, run_registered_tests};

const CHILD_TEST_ENV: &str = "GTK_LUSH_AXIOMS_PROBE_CHILD";
const HEADLESS_RUNNER_ENV: &str = "GTK_LUSH_AXIOMS_PROBE_HEADLESS_RUNNER";
const HEADLESS_MONITOR_ENV: &str = "GTK_LUSH_AXIOMS_PROBE_HEADLESS_MONITOR";

/// Run the probe the harness named in this child process.
fn run_named_probe() {
    let name = std::env::var(CHILD_TEST_ENV).expect("the harness names the probe to run");
    let axiom = catalogue()
        .iter()
        .find(|axiom| axiom.name == name)
        .expect("the named probe is catalogued");
    let probe = axiom.probe.expect("only probed axioms are registered");
    init_toolkit().expect("GTK and Libadwaita initialize in the headless session");
    let observation = probe();
    println!("{}", observation.to_json_line());
    assert_eq!(
        observation.verdict,
        Verdict::Holds,
        "{} ({}) did not hold: {}",
        axiom.id,
        axiom.statement,
        observation.to_json_line()
    );
}

fn main() -> ExitCode {
    // A probe's nested control child (A115, A116) is this binary re-run:
    // run the control and exit before the harness parses anything.
    if let Some(code) = run_control_child_if_requested() {
        return code;
    }
    // The session launcher sets the pre-GTK environment, `GTK_A11Y=test`
    // included, before the private bus starts; the harness verifies it in
    // each probe child.
    let args: Vec<String> = std::env::args().skip(1).collect();
    let config = HarnessConfig::new(CHILD_TEST_ENV, HEADLESS_RUNNER_ENV, HEADLESS_MONITOR_ENV)
        .with_runner_label("GTK axiom probes");
    let include_slow = include_slow_probes();
    // Report each skip once: from the supervisor inside the headless session,
    // not from the outer launcher, a probe child, or a `--list` run.
    let reports_skips = std::env::var_os(HEADLESS_RUNNER_ENV).is_some()
        && std::env::var_os(CHILD_TEST_ENV).is_none()
        && !args.iter().any(|argument| argument == "--list");
    let tests: Vec<RegisteredTest> = catalogue()
        .iter()
        .filter(|axiom| axiom.probe.is_some())
        .filter(|axiom| {
            if axiom.slow && !include_slow {
                if reports_skips {
                    println!("{}", slow_skip_line(axiom));
                }
                return false;
            }
            true
        })
        .map(|axiom| RegisteredTest::new(axiom.name, run_named_probe))
        .collect();
    run_registered_tests(&tests, &config, &args)
}
