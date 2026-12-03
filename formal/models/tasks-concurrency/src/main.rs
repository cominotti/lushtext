// SPDX-License-Identifier: GPL-3.0-or-later

//! `stateright` CLI runner for `tasks-concurrency`.

use std::process::ExitCode;
use std::time::Instant;

use stateright::{Checker, Model};
use tasks_concurrency::{Mutant, TasksModel};

const MAX_WORKERS: usize = 4;

#[derive(Clone, Copy, PartialEq, Eq)]
enum ExpectedVerdict {
    Hold,
    Violated,
}

fn main() -> ExitCode {
    let mut mutant = Mutant::None;
    let mut max_concurrent = 2usize;
    let mut max_spawns = 3u8;
    let mut before_yield = 2usize;
    let mut threads = MAX_WORKERS;
    let mut chained = false;
    let mut no_panics = false;
    let mut expect = ExpectedVerdict::Hold;

    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        let mut value = || args.next().unwrap_or_else(|| panic!("{arg} needs a value"));
        match arg.as_str() {
            "--mutant" => {
                mutant = match value().as_str() {
                    "none" => Mutant::None,
                    "skip-rearm" => Mutant::SkipPostDrainRearm,
                    "skip-unwind-guard" => Mutant::SkipCompletionUnwindGuard,
                    "worker-slab" => Mutant::WorkerTouchesSlab,
                    other => panic!("unknown mutant {other}"),
                };
            }
            "--limit" => max_concurrent = value().parse().expect("--limit N"),
            "--spawns" => max_spawns = value().parse().expect("--spawns N"),
            "--before-yield" => before_yield = value().parse().expect("--before-yield N"),
            "--threads" | "--workers" => threads = value().parse().expect("--threads N"),
            "--chained" => chained = true,
            "--no-panics" => no_panics = true,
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

    let model = TasksModel {
        max_concurrent_spawns: max_concurrent,
        max_initial_spawns: max_spawns,
        max_total_spawns: max_spawns,
        completions_before_yield: before_yield,
        allow_panics: !no_panics,
        allow_chained_spawn: chained,
        with_validation_backlog: true,
        mutant,
    };

    println!(
        "harness=tasks-stateright mutant={mutant:?} limit={max_concurrent} spawns={max_spawns} before_yield={before_yield} threads={threads}"
    );
    let started = Instant::now();
    let checker = model.clone().checker().threads(threads).spawn_bfs().join();
    let elapsed = started.elapsed();

    println!("unique_states={}", checker.unique_state_count());
    println!("states_visited={}", checker.state_count());
    println!("max_depth={}", checker.max_depth());
    let mut any_violated = false;
    for prop in model.properties() {
        match checker.discovery(prop.name) {
            None => println!("{}: HOLDS", property_name(prop.name)),
            Some(path) => {
                any_violated = true;
                let steps = path.into_vec();
                println!("{}: VIOLATED ({} steps)", prop.name, steps.len());
                for (i, (_state, act)) in steps.iter().enumerate() {
                    if let Some(a) = act {
                        println!("  step {i}: {a:?}");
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

    let ok = match expect {
        ExpectedVerdict::Hold => !any_violated,
        ExpectedVerdict::Violated => any_violated,
    };
    if ok {
        ExitCode::SUCCESS
    } else {
        eprintln!("tasks-concurrency: verdict did not match expected outcome");
        ExitCode::FAILURE
    }
}

fn property_name(name: &str) -> &str {
    name
}
