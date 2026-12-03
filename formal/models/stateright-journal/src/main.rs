// SPDX-License-Identifier: GPL-3.0-or-later

//! CLI runner for `stateright-journal`.

use std::process::ExitCode;
use std::time::Instant;

use lushtext_services::persistence::draft_service::journal_model::{Scope, SingleWindowScope};
use stateright::{Checker, HasDiscoveries, Model};
use stateright_journal::{
    K3Scope, SharedJournalModel, TwoWindowScope, check_l1_prefix3, install_quiet_model_panic_hook,
};

const MAX_WORKERS: usize = 4;

#[derive(Clone, Copy, PartialEq, Eq)]
enum ExpectedVerdict {
    Hold,
    Violated,
}

fn run_model<
    S: Scope + Clone + std::fmt::Debug + std::hash::Hash + Eq + Send + Sync + 'static,
    const IDS: usize,
    const W: usize,
    const P: usize,
>(
    label: &str,
    model: SharedJournalModel<S, IDS, W, P>,
    threads: usize,
    strategy: &str,
    finish_when_k8: bool,
    expect: ExpectedVerdict,
) -> bool {
    if !model.count_steps {
        assert!(
            threads == 1 && strategy == "bfs",
            "--depth-bound is sound only with --threads 1 --strategy bfs"
        );
    }
    println!(
        "harness={label} max_steps={} threads={threads} strategy={strategy} depth_bound={} finish_when_k8={finish_when_k8}",
        model.max_steps, !model.count_steps,
    );
    let started = Instant::now();
    let mut builder = model.clone().checker().threads(threads);
    if finish_when_k8 {
        builder = builder.finish_when(HasDiscoveries::AllOf(
            ["S1", "NoBodyWithoutEntry"].into_iter().collect(),
        ));
    }
    let checker: Box<dyn Checker<SharedJournalModel<S, IDS, W, P>>> = match strategy {
        "bfs" => Box::new(builder.spawn_bfs().join()),
        "dfs" => Box::new(builder.spawn_dfs().join()),
        other => panic!("unknown strategy {other}"),
    };
    let elapsed = started.elapsed();
    println!("unique_states={}", checker.unique_state_count());
    println!("states_visited={}", checker.state_count());
    println!("max_depth={}", checker.max_depth());
    let mut any_violated = false;
    for property in model.properties() {
        match checker.discovery(property.name) {
            None => println!("{}: HOLDS", property.name),
            Some(path) => {
                any_violated = true;
                println!("{}: VIOLATED; counterexample:", property.name);
                let steps = path.into_vec();
                for (idx, (_state, step)) in steps.iter().enumerate() {
                    if let Some(step) = step {
                        println!(
                            "  step {idx}: p={} w={} {:?} id={} fault={:?} flag_bits={:#b}{}",
                            step.p,
                            step.w,
                            step.action,
                            step.id,
                            step.fault,
                            step.flag_bits,
                            step.ending
                                .map(|e| format!(" ending={e:?}"))
                                .unwrap_or_default()
                        );
                    }
                }
            }
        }
    }
    println!("wall_seconds={:.3}", elapsed.as_secs_f64());
    if any_violated {
        println!("verdict=VIOLATED");
    } else {
        println!("verdict=HOLDS");
    }
    match expect {
        ExpectedVerdict::Hold => !any_violated,
        ExpectedVerdict::Violated => any_violated,
    }
}

fn main() -> ExitCode {
    install_quiet_model_panic_hook();

    let mut mode = String::from("two-window");
    let mut max_steps: Option<usize> = None;
    let mut threads = MAX_WORKERS;
    let mut strategy = String::from("dfs");
    let mut depth_bound = false;
    let mut finish_when_k8 = false;
    let mut l1_steps = 7usize;
    let mut expect = ExpectedVerdict::Hold;

    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        let mut value = || args.next().unwrap_or_else(|| panic!("{arg} needs a value"));
        match arg.as_str() {
            "--mode" => mode = value(),
            "--max-steps" => max_steps = Some(value().parse().expect("--max-steps N")),
            "--threads" | "--workers" => threads = value().parse().expect("--threads N"),
            "--strategy" => strategy = value(),
            "--depth-bound" => depth_bound = true,
            "--finish-when-k8" => finish_when_k8 = true,
            "--l1-steps" => l1_steps = value().parse().expect("--l1-steps N"),
            "--expect" => {
                expect = match value().as_str() {
                    "hold" | "pass" => ExpectedVerdict::Hold,
                    "violated" | "violation" => ExpectedVerdict::Violated,
                    other => panic!("unknown --expect {other} (expected hold|violated)"),
                };
            }
            other => panic!("unknown argument {other}"),
        }
    }

    assert!(
        (1..=MAX_WORKERS).contains(&threads),
        "--threads/--workers must be within 1..={MAX_WORKERS} (got {threads})"
    );

    let ok = match mode.as_str() {
        "single-window" => {
            let steps = max_steps.unwrap_or(8);
            run_model(
                "single-window (SingleWindowScope, 3 ids, 1 window, 1 process)",
                SharedJournalModel::<SingleWindowScope, 3, 1, 1>::new(steps, true, !depth_bound),
                threads,
                &strategy,
                finish_when_k8,
                expect,
            )
        }
        "k3-k8" => {
            let steps = max_steps.unwrap_or(6);
            run_model(
                "k3-k8 (K3Scope, 3 ids, 1 window, 2 processes)",
                SharedJournalModel::<K3Scope, 3, 1, 2>::new(steps, false, !depth_bound),
                threads,
                &strategy,
                finish_when_k8,
                expect,
            )
        }
        "two-window" => {
            let steps = max_steps.unwrap_or(7);
            run_model(
                "two-window (TwoWindowScope, 2 ids, 2 windows, 1 process)",
                SharedJournalModel::<TwoWindowScope, 2, 2, 1>::new(steps, true, !depth_bound),
                threads,
                &strategy,
                finish_when_k8,
                expect,
            )
        }
        "l1" => {
            let started = Instant::now();
            let res = check_l1_prefix3(l1_steps);
            let elapsed = started.elapsed();
            println!(
                "harness=l1-prefix3 l1_steps={l1_steps} unique_states={} dirty_cases={} violations={} lane_drain_failures={}",
                res.unique_prefix_states,
                res.dirty_cases_checked,
                res.violations,
                res.lane_drain_failures,
            );
            let violated = res.violations > 0 || res.lane_drain_failures > 0;
            if let Some(sample) = res.sample_violation {
                println!("L1: VIOLATED; sample: {sample}");
            } else if res.lane_drain_failures > 0 {
                println!("L1: VIOLATED; lane did not drain");
            } else {
                println!("L1: HOLDS");
            }
            println!("wall_seconds={:.3}", elapsed.as_secs_f64());
            match expect {
                ExpectedVerdict::Hold => !violated,
                ExpectedVerdict::Violated => violated,
            }
        }
        other => panic!("unknown --mode {other}"),
    };

    if ok {
        ExitCode::SUCCESS
    } else {
        eprintln!("stateright-journal: verdict did not match expected outcome");
        ExitCode::FAILURE
    }
}
