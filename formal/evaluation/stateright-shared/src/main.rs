// SPDX-License-Identifier: GPL-3.0-or-later

//! CLI runner for `lushtext-journal-stateright-shared` (Track B2).

use std::time::Instant;

use lushtext_journal_stateright_shared::{
    K3Scope, SharedJournalModel, TwoWindowScope, check_l1_prefix3, install_quiet_model_panic_hook,
};
use lushtext_services::persistence::draft_service::journal_model::{Scope, SingleWindowScope};
use stateright::{Checker, HasDiscoveries, Model};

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
) {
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
}

fn main() {
    install_quiet_model_panic_hook();

    let mut mode = String::from("single-window");
    let mut max_steps: Option<usize> = None;
    let mut threads = 8usize;
    let mut strategy = String::from("dfs");
    let mut depth_bound = false;
    let mut finish_when_k8 = false;
    let mut l1_steps = 7usize;

    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        let mut value = || args.next().unwrap_or_else(|| panic!("{arg} needs a value"));
        match arg.as_str() {
            "--mode" => mode = value(),
            "--max-steps" => max_steps = Some(value().parse().expect("--max-steps N")),
            "--threads" => threads = value().parse().expect("--threads N"),
            "--strategy" => strategy = value(),
            "--depth-bound" => depth_bound = true,
            "--finish-when-k8" => finish_when_k8 = true,
            "--l1-steps" => l1_steps = value().parse().expect("--l1-steps N"),
            other => panic!("unknown argument {other}"),
        }
    }

    match mode.as_str() {
        "single-window" => {
            let steps = max_steps.unwrap_or(8);
            run_model(
                "single-window (SingleWindowScope, 3 ids, 1 window, 1 process)",
                SharedJournalModel::<SingleWindowScope, 3, 1, 1>::new(steps, true, !depth_bound),
                threads,
                &strategy,
                finish_when_k8,
            );
        }
        "k3-k8" => {
            let steps = max_steps.unwrap_or(6);
            run_model(
                "k3-k8 (K3Scope, 3 ids, 1 window, 2 processes)",
                SharedJournalModel::<K3Scope, 3, 1, 2>::new(steps, false, !depth_bound),
                threads,
                &strategy,
                finish_when_k8,
            );
        }
        "two-window" => {
            let steps = max_steps.unwrap_or(7);
            run_model(
                "two-window (TwoWindowScope, 2 ids, 2 windows, 1 process)",
                SharedJournalModel::<TwoWindowScope, 2, 2, 1>::new(steps, true, !depth_bound),
                threads,
                &strategy,
                finish_when_k8,
            );
        }
        "l1" => {
            let started = Instant::now();
            let res = check_l1_prefix3(l1_steps, threads);
            let elapsed = started.elapsed();
            println!(
                "harness=l1-prefix3 l1_steps={l1_steps} unique_states={} dirty_cases={} violations={} lane_drain_failures={}",
                res.unique_prefix_states,
                res.dirty_cases_checked,
                res.violations,
                res.lane_drain_failures,
            );
            if let Some(sample) = res.sample_violation {
                println!("L1: VIOLATED; sample: {sample}");
            } else if res.lane_drain_failures > 0 {
                println!("L1: VIOLATED; lane did not drain");
            } else {
                println!("L1: HOLDS");
            }
            println!("wall_seconds={:.3}", elapsed.as_secs_f64());
        }
        other => panic!("unknown --mode {other}"),
    }
}
